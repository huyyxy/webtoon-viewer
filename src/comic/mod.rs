mod session;
mod view;
pub use session::{Bookmark, Session, location};
pub use view::Reader;

use crate::i18n::Text;
use anyhow::{Result, ensure};
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageReader, RgbaImage};
use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
};

fn natural(mut a: &[u8], mut b: &[u8]) -> Ordering {
    while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let n = a.iter().take_while(|c| c.is_ascii_digit()).count();
            let m = b.iter().take_while(|c| c.is_ascii_digit()).count();
            let digits = |s: &[u8]| s.iter().position(|&c| c != b'0').unwrap_or(s.len());
            let left = &a[digits(&a[..n])..n];
            let right = &b[digits(&b[..m])..m];
            let order = left.len().cmp(&right.len()).then_with(|| left.cmp(right));
            if !order.is_eq() {
                return order;
            }
            a = &a[n..];
            b = &b[m..];
        } else {
            let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if !order.is_eq() {
                return order;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

fn sort(paths: &mut [PathBuf]) {
    paths.sort_by(|a, b| {
        natural(
            a.file_name().unwrap().as_encoded_bytes(),
            b.file_name().unwrap().as_encoded_bytes(),
        )
        .then_with(|| a.cmp(b))
    });
}

fn is_page(e: &fs::DirEntry) -> bool {
    !e.file_name().as_encoded_bytes().starts_with(b".")
        && supported(&e.path())
        && e.file_type().is_ok_and(|t| t.is_file())
}

fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

pub struct Book {
    pub root: PathBuf,
    pub chapters: Vec<PathBuf>,
}

impl Book {
    pub fn scan(root: &Path, cancelled: &impl Fn() -> bool) -> Result<Option<Self>> {
        let root = root.canonicalize()?;
        let mut chapters = Vec::new();
        let mut loose = false;
        for entry in fs::read_dir(&root)? {
            if cancelled() {
                return Ok(None);
            }
            let entry = entry?;
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_file() {
                loose |= supported(&entry.path());
            }
            if kind.is_dir()
                && fs::read_dir(entry.path()).is_ok_and(|mut files| {
                    files.any(|e| cancelled() || e.is_ok_and(|e| is_page(&e)))
                })
            {
                chapters.push(entry.path());
            }
        }
        if chapters.is_empty() {
            if !loose {
                return Ok(None);
            }
            chapters.push(root.clone());
        }
        sort(&mut chapters);
        Ok(Some(Self { root, chapters }))
    }
}

pub struct Page {
    pub path: PathBuf,
    pub size: [u32; 2],
    pub error: Option<String>,
}

fn decoder(path: &Path) -> Result<impl ImageDecoder> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP)
        ),
        Text::pair("不支持此图片格式", "Unsupported comic image format")
    );
    Ok(reader.into_decoder()?)
}

pub fn pages(dir: &Path, cancelled: impl Fn() -> bool) -> Result<Vec<Page>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if cancelled() {
            break;
        }
        if is_page(&e) {
            files.push(e.path());
        }
    }
    sort(&mut files);
    let mut pages = Vec::new();
    for path in files {
        if cancelled() {
            break;
        }
        let size = (|| -> Result<_> {
            let mut d = decoder(&path)?;
            let (w, h) = d.dimensions();
            ensure!(w > 0 && h > 0, "Invalid dimensions");
            Ok(if d.orientation()?.to_exif() >= 5 {
                [h, w]
            } else {
                [w, h]
            })
        })();
        let (size, error) = match size {
            Ok(s) => (s, None),
            Err(e) => ([4, 1], Some(e.to_string())),
        };
        pages.push(Page { path, size, error });
    }
    ensure!(
        !pages.is_empty(),
        Text::pair("本话没有可读图片", "No pages in this chapter")
    );
    Ok(pages)
}

// At most one full source page stays decoded. Only visible bands enter GPU memory.
#[derive(Default)]
pub struct Decoder {
    cached: Option<(PathBuf, DynamicImage)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Band {
    pub page: usize,
    pub index: u32,
}

pub fn band_height(width: u32) -> u32 {
    width.clamp(1, 2048)
}

impl Decoder {
    pub fn band(&mut self, path: &Path, size: [u32; 2], index: u32) -> Result<RgbaImage> {
        if self.cached.as_ref().is_none_or(|(p, _)| p != path) {
            self.cached = None;
            let mut d = decoder(path)?;
            let (w, h) = d.dimensions();
            ensure!(
                u64::from(w) * u64::from(h) <= 64 * 1024 * 1024
                    && d.total_bytes() <= 256 * 1024 * 1024,
                Text::pair("图片超出解码内存限制", "Page exceeds the decode budget")
            );
            let orientation = d.orientation()?;
            let mut img = DynamicImage::from_decoder(d)?;
            img.apply_orientation(orientation);
            ensure!(
                img.dimensions() == (size[0], size[1]),
                Text::pair("图片尺寸已更改", "Image dimensions changed")
            );
            self.cached = Some((path.to_owned(), img));
        }
        let img = &self.cached.as_ref().unwrap().1;
        let (w, h) = img.dimensions();
        let step = band_height(w);
        let y = index
            .checked_mul(step)
            .filter(|&y| y < h)
            .ok_or_else(|| anyhow::anyhow!("Invalid image band"))?;
        let region = img.crop_imm(0, y, w, step.min(h - y));
        Ok(if w > 2048 {
            region.resize(2048, 2048, image::imageops::FilterType::Triangle)
        } else {
            region
        }
        .into_rgba8())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_chapters_and_mixed_pages_with_cover_and_bad_page() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let chapter = root.join("第2话");
        fs::create_dir(&chapter)?;
        fs::create_dir(root.join("第10话"))?;
        fs::write(root.join("cover.png"), [])?;
        fs::write(root.join("第10话/001.webp"), [])?;
        let rgb = image::RgbImage::new(5, 12);
        for name in ["10.PNG", "1.jpg", "2.webp", "11.JPEG"] {
            rgb.save(chapter.join(name))?;
        }
        fs::write(chapter.join("12.jpg"), b"invalid")?;
        fs::write(chapter.join("13.tiff"), [])?;
        fs::write(chapter.join("notes.txt"), [])?;
        let book = Book::scan(root, &|| false)?.unwrap();
        assert_eq!(
            book.chapters,
            [chapter.canonicalize()?, root.join("第10话").canonicalize()?]
        );
        let direct = Book::scan(&chapter, &|| false)?.unwrap();
        assert_eq!(direct.chapters, [chapter.canonicalize()?]);
        let pages = pages(&chapter, || false)?;
        let names: Vec<_> = pages
            .iter()
            .map(|p| p.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["1.jpg", "2.webp", "10.PNG", "11.JPEG", "12.jpg"]);
        let mut decoder = Decoder::default();
        for page in &pages[..4] {
            assert_eq!(page.size, [5, 12]);
            assert_eq!(decoder.band(&page.path, page.size, 2)?.dimensions(), (5, 2));
        }
        assert!(pages[4].error.is_some());
        Ok(())
    }
}
