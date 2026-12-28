mod animation;
mod packed;
mod session;
#[cfg(target_os = "macos")]
mod swipe;
mod view;
#[cfg(any(windows, test))]
mod windows_navigation;
pub use animation::{GifRequest, GifUpdate};
pub use session::{Bookmark, Session};
pub use view::Reader;

use crate::{i18n::Text, picture};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, GenericImageView, ImageDecoder, RgbaImage};
use std::{
    cmp::Ordering,
    fs,
    io::{BufRead, BufReader, Cursor, Read, Seek},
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
            picture::EXTENSIONS
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

pub const ARCHIVES: &[&str] = &["cbz", "zip", "cb7", "7z", "cbr", "rar", "cbt", "tar"];
fn page_name(name: &str) -> bool {
    supported(Path::new(name))
        && !name.split('/').any(|part| {
            part.is_empty()
                || part.starts_with('.')
                || part == "__MACOSX"
                || part.contains([':', '\\', '\0'])
        })
}
pub fn is_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ARCHIVES.iter().any(|e| ext.eq_ignore_ascii_case(e)))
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
                if is_archive(&entry.path()) {
                    chapters.push(entry.path());
                } else {
                    loose |= supported(&entry.path());
                }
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
    gif: bool,
    pub error: Option<Text>,
}

trait PageInput: BufRead + Seek {}
impl<T: BufRead + Seek> PageInput for T {}

fn zip_error(error: zip::result::ZipError) -> Text {
    use std::io::ErrorKind;
    use zip::result::ZipError;

    let damaged = Text::pair(
        "CBZ/ZIP 文件已损坏或不完整。",
        "The CBZ/ZIP file is damaged or incomplete",
    );
    match error {
        ZipError::InvalidArchive(_) => damaged,
        ZipError::Io(e)
            if matches!(e.kind(), ErrorKind::InvalidData | ErrorKind::UnexpectedEof) =>
        {
            damaged
        }
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) | ZipError::InvalidPassword => {
            Text::pair(
                "此 CBZ/ZIP 文件需要密码。请先解压再阅读。",
                "This CBZ/ZIP file requires a password. Extract it before reading",
            )
        }
        ZipError::UnsupportedArchive(_) => Text::pair(
            "此 CBZ/ZIP 文件使用了不支持的格式。",
            "This CBZ/ZIP file uses an unsupported format",
        ),
        ZipError::Io(e) if e.kind() == ErrorKind::PermissionDenied => {
            Text::pair("没有访问权限", "Permission denied")
        }
        ZipError::FileNotFound => Text::pair("文件或文件夹不存在", "File or folder not found"),
        _ => Text::pair("无法读取 CBZ/ZIP 文件。", "Couldn’t read the CBZ/ZIP file"),
    }
}

#[derive(Debug)]
pub struct PasswordNeeded(pub bool);
impl std::fmt::Display for PasswordNeeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Archive password required")
    }
}
impl std::error::Error for PasswordNeeded {}

type Input = Box<dyn PageInput + Send + Sync>;

// A playing GIF needs a seekable stream for repeats, possibly for minutes.
// Spill large members to an anonymous file instead of pinning their bytes.
fn archive_input(mut source: impl Read, spool: bool) -> std::io::Result<Input> {
    if spool {
        let mut file = tempfile::spooled_tempfile(animation::INPUT_LIMIT);
        std::io::copy(&mut source, &mut file)?;
        file.rewind()?;
        Ok(Box::new(BufReader::new(file)))
    } else {
        let mut bytes = Vec::new();
        source.read_to_end(&mut bytes)?;
        Ok(Box::new(Cursor::new(bytes)))
    }
}

impl Decoder {
    fn input(&mut self, path: &Path, playback: bool) -> Result<Input> {
        let spool = playback
            || path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        if let Some(cache) = &mut self.packed {
            Ok(archive_input(cache.member(path)?, spool)?)
        } else if let Some((chapter, archive)) = &mut self.archive {
            let name = path
                .strip_prefix(chapter)?
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let member = match self.password.as_deref() {
                Some(p) => archive.by_name_decrypt(&name, p.as_bytes()),
                None => archive.by_name(&name),
            }
            .map_err(|e| match e {
                zip::result::ZipError::UnsupportedArchive(
                    zip::result::ZipError::PASSWORD_REQUIRED,
                )
                | zip::result::ZipError::InvalidPassword => {
                    anyhow::Error::new(PasswordNeeded(self.password.is_some()))
                }
                _ => anyhow::Error::new(zip_error(e)),
            })?;
            const TOO_LARGE: Text = Text::Localized(
                "CBZ/ZIP 文件中的单页超过 256 MiB。",
                "The page in the CBZ/ZIP file exceeds 256 MiB",
            );
            const LIMIT: u64 = 256 * 1024 * 1024;
            ensure!(member.size() <= LIMIT, TOO_LARGE);
            let mut limited = member.take(LIMIT + 1);
            let input = archive_input(&mut limited, spool).map_err(|e| zip_error(e.into()))?;
            ensure!(limited.limit() > 0, TOO_LARGE);
            Ok(input)
        } else {
            Ok(Box::new(BufReader::new(fs::File::open(path)?)))
        }
    }

    fn reader(&mut self, path: &Path) -> Result<(picture::Format, image::ImageReader<Input>)> {
        picture::reader(self.input(path, false)?, path)?.context(Text::pair(
            "不支持此图片格式",
            "Unsupported comic image format",
        ))
    }
    fn decoder(reader: image::ImageReader<Input>) -> Result<impl ImageDecoder + use<>> {
        // Reject oversized pages (including whole-slide TIFFs) before using
        // their dimensions in the chapter layout or allocating pixel buffers.
        let d = reader.into_decoder()?;
        let (w, h) = d.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= 64 * 1024 * 1024 && d.total_bytes() <= 256 * 1024 * 1024,
            Text::pair("图片超出解码内存限制", "Page exceeds the decode budget")
        );
        Ok(d)
    }

    #[cfg(test)]
    pub fn pages(&mut self, dir: &Path, cancelled: impl Fn() -> bool) -> Result<Vec<Page>> {
        self.open_pages(dir, None, cancelled)
    }
    pub fn open_pages(
        &mut self,
        dir: &Path,
        password: Option<String>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Page>> {
        self.password = None;
        let canonical = dir.canonicalize()?;
        let dir = canonical.as_path();
        let mut files = Vec::new();
        self.cached = None;
        self.players.clear();
        self.archive = None;
        self.packed = None;
        if dir.is_file() && is_archive(dir) {
            if ["zip", "cbz"]
                .iter()
                .any(|e| dir.extension().unwrap().eq_ignore_ascii_case(*e))
            {
                let archive = zip::ZipArchive::new(fs::File::open(dir)?)
                    .map_err(zip_error)
                    .with_context(|| {
                        Text::template(
                            "无法访问 {0}",
                            "Couldn’t access {0}",
                            &[dir.display().to_string()],
                        )
                    })?;
                for name in archive.file_names() {
                    if cancelled() {
                        return Ok(Vec::new());
                    }
                    if page_name(name) {
                        files.push(dir.join(name));
                    }
                }
                self.password = password;
                self.archive = Some((dir.to_owned(), archive));
            } else {
                let result = packed::Packed::open(dir, password.as_deref(), &cancelled);
                if cancelled() {
                    return Ok(Vec::new());
                }
                let cache = result.with_context(|| {
                    Text::template(
                        "无法访问 {0}",
                        "Couldn’t access {0}",
                        &[dir.display().to_string()],
                    )
                })?;
                files.extend(cache.pages.keys().cloned());
                self.packed = Some(cache);
            }
            files.sort_by(|a, b| {
                a.components()
                    .map(|c| c.as_os_str())
                    .zip(b.components().map(|c| c.as_os_str()))
                    .map(|(x, y)| natural(x.as_encoded_bytes(), y.as_encoded_bytes()))
                    .find(|ord| !ord.is_eq())
                    .unwrap_or_else(|| a.components().count().cmp(&b.components().count()))
                    .then_with(|| a.cmp(b))
            });
        } else {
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
        }
        let mut pages = Vec::new();
        for path in files {
            if cancelled() {
                break;
            }
            let size = (|| -> Result<_> {
                let (format, reader) = self.reader(&path)?;
                let mut d = Self::decoder(reader)?;
                let (w, h) = d.dimensions();
                ensure!(
                    w > 0 && h > 0,
                    Text::pair("图像尺寸无效", "Invalid dimensions")
                );
                let size = if d.orientation()?.to_exif() >= 5 {
                    [h, w]
                } else {
                    [w, h]
                };
                Ok((size, format == picture::Format::Gif))
            })();
            let (size, gif, error) = match size {
                Ok((s, gif)) => (s, gif, None),
                Err(e) if e.is::<PasswordNeeded>() => return Err(e),
                Err(e) => ([4, 1], false, Some(Text::image_error(e))),
            };
            pages.push(Page {
                path,
                size,
                gif,
                error,
            });
        }
        ensure!(
            !pages.is_empty(),
            Text::pair("本话没有可读图片", "No pages in this chapter")
        );
        Ok(pages)
    }
}

// One static source page plus a bounded set of visible GIF canvases.
#[derive(Default)]
pub struct Decoder {
    password: Option<String>,
    packed: Option<packed::Packed>,
    archive: Option<(PathBuf, zip::ZipArchive<fs::File>)>,
    cached: Option<(PathBuf, DynamicImage)>,
    players: std::collections::HashMap<usize, picture::gif::Player>,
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
            let (format, reader) = self.reader(path)?;
            let img = if format == picture::Format::Gif {
                picture::gif::first(reader.into_inner())?.into()
            } else {
                let mut d = Self::decoder(reader)?;
                let orientation = d.orientation()?;
                let mut img = picture::display_image(DynamicImage::from_decoder(d)?);
                img.apply_orientation(orientation);
                img
            };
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
            .ok_or_else(|| anyhow::anyhow!(Text::pair("图像分带无效", "Invalid image band")))?;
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
    fn bmp_and_primary_heif_pages_in_folders_and_archives() -> Result<()> {
        use std::io::Write;

        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("chapter");
        fs::create_dir(&folder)?;
        let mut zip = zip::ZipWriter::new(fs::File::create(temp.path().join("chapter.cbz"))?);
        let mut tar = tar::Builder::new(fs::File::create(temp.path().join("chapter.cbt"))?);
        let heif = fs::read("tests/fixtures/primary.heic")?;
        let mut bmp = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(3, 5, image::Rgb([12, 34, 56]))
            .write_to(&mut bmp, image::ImageFormat::Bmp)?;
        let files: [(&str, &[u8]); 5] = [
            ("10.HeIf", &heif),
            ("2.BMP", bmp.get_ref()),
            ("1.heic", &heif),
            ("11.heic", b"invalid"),
            (".hidden.bmp", bmp.get_ref()),
        ];
        for (name, bytes) in files {
            let path = folder.join(name);
            fs::write(&path, bytes)?;
            let member = format!("nested/{name}");
            zip.start_file(&member, zip::write::SimpleFileOptions::default())?;
            zip.write_all(bytes)?;
            tar.append_path_with_name(path, member)?;
        }
        zip.finish()?;
        tar.finish()?;

        let book = Book::scan(temp.path(), &|| false)?.unwrap();
        assert_eq!(book.chapters.len(), 3);
        let mut decoder = Decoder::default();
        for chapter in book.chapters {
            let pages = decoder.pages(&chapter, || false)?;
            assert_eq!(pages.len(), 4);
            assert!(pages[3].error.is_some());
            assert_eq!(pages[1].size, [3, 5]);
            let band = decoder.band(&pages[1].path, pages[1].size, 1)?;
            assert_eq!(band.dimensions(), (3, 2));
            assert_eq!(band.get_pixel(0, 0).0, [12, 34, 56, 255]);
            for page in [&pages[0], &pages[2]] {
                assert!(page.error.is_none());
                // The primary item is the red second image. The first is blue and 32 × 48.
                assert_eq!(page.size, [64, 48]);
                let band = decoder.band(&page.path, page.size, 0)?;
                assert_eq!(band.dimensions(), (64, 48));
                let [r, g, b, a] = band.get_pixel(32, 24).0;
                assert!(r > 180 && g < 80 && b < 80 && a == 255);
            }
        }
        Ok(())
    }

    #[test]
    fn damaged_archives_and_page_errors_use_the_selected_language() -> Result<()> {
        use crate::i18n::Language;
        use std::io::Write;
        use zip::{
            CompressionMethod, ZipWriter, unstable::write::FileOptionsExt, write::SimpleFileOptions,
        };

        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.cbz");
        fs::write(&path, b"broken directory")?;
        let mut decoder = Decoder::default();
        let err = decoder
            .pages(&path, || false)
            .err()
            .expect("invalid archive");
        let damaged = zip_error(zip::result::ZipError::InvalidArchive("detail".into()));
        for (lang, _) in Language::MENU {
            let prefix = lang.format(
                "无法访问 {0}",
                "Couldn’t access {0}",
                &[path.canonicalize()?.display().to_string()],
            );
            assert_eq!(
                lang.diagnostic(&err),
                format!("{prefix}: {}", damaged.get(lang))
            );
        }

        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file("1.png", options.with_deprecated_encryption(b"test"))?;
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 3).write_to(&mut png, image::ImageFormat::Png)?;
        writer.write_all(png.get_ref())?;
        writer.start_file("2.png", options)?;
        writer.write_all(b"page with bad CRC")?;
        writer.start_file("3.png", options)?;
        writer.write_all(b"unsupported method")?;
        let mut bytes = writer.finish()?.into_inner();
        // Mark the last entry with an unsupported compression method in both headers.
        for (signature, offset) in [(b"PK\x03\x04", 8), (b"PK\x01\x02", 10)] {
            let header = bytes.windows(4).rposition(|w| w == signature).unwrap();
            bytes[header + offset..header + offset + 2].copy_from_slice(&200u16.to_le_bytes());
        }
        let pos = bytes
            .windows(17)
            .position(|w| w == b"page with bad CRC")
            .unwrap();
        bytes[pos] ^= 1;
        fs::write(&path, bytes)?;
        for password in [None, Some("wrong".to_owned())] {
            let retry = password.is_some();
            let err = decoder.open_pages(&path, password, || false).err().unwrap();
            assert_eq!(err.downcast_ref::<PasswordNeeded>().unwrap().0, retry);
        }
        let pages = decoder.open_pages(&path, Some("test".into()), || false)?;
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].size, [2, 3]);
        let unsupported = zip_error(zip::result::ZipError::UnsupportedArchive("method"));
        for (page, cause) in pages[1..].iter().zip([damaged, unsupported]) {
            for (lang, _) in Language::MENU {
                let prefix = lang.text("影像文件无法读取", "Couldn’t read the image file");
                assert_eq!(
                    page.error.as_ref().unwrap().get(lang),
                    format!("{prefix}: {}", cause.get(lang))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn oversized_pages_are_rejected_during_layout() -> Result<()> {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("1.pgm"), b"P5\n10000 10000\n255\n")?;
        fs::write(folder.path().join("2.pgm"), b"P5\n1 1\n255\n\x80")?;
        let mut decoder = Decoder::default();
        let pages = decoder.pages(folder.path(), || false)?;
        assert!(pages[0].error.is_some());
        assert_eq!(pages[1].size, [1, 1]);
        let band = decoder.band(&pages[1].path, pages[1].size, 0)?;
        assert_eq!(band.get_pixel(0, 0).0, [128, 128, 128, 255]);
        Ok(())
    }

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
        rgb.save(chapter.join("13.tiff"))?;
        fs::write(chapter.join("notes.txt"), [])?;
        let book = Book::scan(root, &|| false)?.unwrap();
        assert_eq!(
            book.chapters,
            [chapter.canonicalize()?, root.join("第10话").canonicalize()?]
        );
        let direct = Book::scan(&chapter, &|| false)?.unwrap();
        assert_eq!(direct.chapters, [chapter.canonicalize()?]);
        let pages = Decoder::default().pages(&chapter, || false)?;
        let names: Vec<_> = pages
            .iter()
            .map(|p| p.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["1.jpg", "2.webp", "10.PNG", "11.JPEG", "12.jpg", "13.tiff"]
        );
        let mut decoder = Decoder::default();
        for page in &pages[..4] {
            assert_eq!(page.size, [5, 12]);
            assert_eq!(decoder.band(&page.path, page.size, 2)?.dimensions(), (5, 2));
        }
        assert!(pages[4].error.is_some());
        assert_eq!(pages[5].size, [5, 12]);
        assert_eq!(
            decoder.band(&pages[5].path, pages[5].size, 2)?.dimensions(),
            (5, 2)
        );
        Ok(())
    }
}

#[test]
fn encrypted_samples() {
    let d = "tests/fixtures/encrypted";
    for file in [
        "aes.zip",
        "headers-on.7z",
        "headers-off.7z",
        "rar4.cbr",
        "rar4.rar",
        "rar5.cbr",
        "rar5.rar",
    ] {
        let path = Path::new(d).join(file);
        let mut decoder = Decoder::default();
        for pass in [None, Some("bad".into())] {
            let e = decoder.open_pages(&path, pass, || false).err().unwrap();
            assert!(e.is::<PasswordNeeded>(), "{file} {e:?}");
        }
        let pages = decoder
            .open_pages(&path, Some("secret".into()), || false)
            .unwrap();
        assert_eq!(pages[0].size, [1, 1]);
        decoder.band(&pages[0].path, pages[0].size, 0).unwrap();
    }
}
