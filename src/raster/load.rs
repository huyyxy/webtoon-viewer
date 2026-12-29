//! The source worker owns all decoders. Preview rows are in display orientation,
//! while the camera and inspection always use full-resolution coordinates.
use super::{Metadata, Pixels, Raster, bands, png_rows, read_samples, webp};
use crate::{
    i18n::Text,
    picture::{self, Format, gif},
};
use anyhow::{Context, Result, ensure};
use eframe::egui;
use image::{DynamicImage, GenericImageView, ImageDecoder, RgbaImage, metadata::Orientation};
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

type Size = (u32, u32);
const SMALL: u64 = 1 << 24;
const FULL: u64 = 1 << 26;
const MAX_PIXELS: u64 = 1 << 28;
const BUDGET: Text = Text::Localized("图片超出解码内存限制", "Page exceeds the decode budget");
const CHANGED: Text = Text::Localized("图片尺寸已更改", "Image dimensions changed");

#[derive(Clone, Copy)]
pub struct Budget {
    pub(super) low: bool,
    edge: u32,
}
impl Budget {
    pub fn for_window(ctx: &egui::Context) -> Self {
        let low = std::thread::available_parallelism().is_ok_and(|n| n.get() <= 4)
            || memory_bytes().is_some_and(|n| n <= 8 << 30);
        let edge = ctx.input(|i| {
            let window = (i.content_rect().size().max_elem() * i.pixels_per_point()).round() as u32;
            window
                .clamp(if low { 1024 } else { 1536 }, if low { 1280 } else { 1920 })
                .min(i.max_texture_side as u32)
        });
        Self { low, edge }
    }

    fn target(self, (w, h): Size) -> Size {
        let edge = self.edge.min(w.max(h)).max(1);
        let scale = |a| ((a as f64 * edge as f64 / w.max(h) as f64).round() as u32).max(1);
        (scale(w), scale(h))
    }
    pub(super) fn tile_count(self) -> usize {
        if self.low { 32 } else { 96 }
    }
}
#[cfg(target_os = "macos")]
fn memory_bytes() -> Option<u64> {
    let mut size = 0u64;
    let mut len = size_of::<u64>();
    // SAFETY: hw.memsize returns a u64 in the caller-supplied buffer.
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut size as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && len == size_of::<u64>()).then_some(size)
}
#[cfg(windows)]
fn memory_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut info = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: initialized length and writable MEMORYSTATUSEX for this call.
    (unsafe { GlobalMemoryStatusEx(&mut info) } != 0).then_some(info.ullTotalPhys)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn memory_bytes() -> Option<u64> {
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    path: PathBuf,
    bytes: u64,
    modified: Option<SystemTime>,
    size: Size,
    format: Format,
}
impl Key {
    pub fn detail(&self, cancelled: &dyn Fn() -> bool) -> Result<Raster> {
        let source = probe(&self.path)?.context(CHANGED)?;
        ensure!(source.key == *self, CHANGED);
        source.full(cancelled)
    }
}

pub struct Source {
    key: Key,
    decoder: Box<dyn ImageDecoder>,
    orientation: Orientation,
    metadata: Metadata,
    rows: bool,
    rgb8: bool,
}

pub fn probe(path: &Path) -> Result<Option<Source>> {
    let file = File::open(path)?;
    let stat = file.metadata()?;
    let Some((format, reader)) = picture::reader(BufReader::new(file), path)? else {
        return Ok(None);
    };
    // The JPEG constructor may buffer the complete input before returning dimensions.
    if format != Format::Png {
        ensure!(stat.len() <= 256 << 20, BUDGET);
    }
    // Only still WebP images can use our incremental libwebp path. The image
    // decoder also handles the composited first frame of animated WebP.
    let (mut decoder, animated_webp): (Box<dyn ImageDecoder>, _) = if format == Format::WebP {
        let decoder = image::codecs::webp::WebPDecoder::new(reader.into_inner())?;
        let animated = decoder.has_animation();
        (Box::new(decoder), animated)
    } else {
        (Box::new(reader.into_decoder()?), false)
    };
    let (w, h) = decoder.dimensions();
    let count = u64::from(w) * u64::from(h);
    ensure!(
        (1..=MAX_PIXELS).contains(&count) && w.max(h) <= 1 << 20,
        BUDGET
    );
    let mut metadata = Metadata::default();
    metadata.add(
        "文件名",
        "File name",
        path.file_name().unwrap_or_default().to_string_lossy(),
    );
    metadata.add("文件大小", "File size", format!("{} B", stat.len()));
    metadata.add("原始尺寸", "Stored dimensions", format!("{w} × {h} px"));
    if animated_webp {
        metadata.0.push((
            "动态 WebP",
            "Animated WebP",
            Text::pair("首帧", "First frame"),
        ));
    }
    if format == Format::Gif && count > gif::MAX_PIXELS {
        metadata
            .0
            .push(("GIF", "GIF", Text::pair("首帧", "First frame")));
    }
    let mut rows = count > SMALL && format == Format::WebP && !animated_webp;
    let mut rgb8 = false;
    if format != Format::Png {
        let color = decoder.color_type();
        metadata.add("解码像素", "Decoded pixels", format!("{color:?}"));
        metadata.add(
            "解码位深",
            "Decoded sample depth",
            format!(
                "{} bit",
                color.bits_per_pixel() / u16::from(color.channel_count())
            ),
        );
    } else if count > SMALL {
        let png = png::Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
        let info = png.info();
        ensure!((info.width, info.height) == (w, h), CHANGED);
        rows = !info.interlaced;
        rgb8 = rows
            && info.bit_depth == png::BitDepth::Eight
            && matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba);
        if rows {
            metadata.png(info);
        }
    }
    if let Ok(Some(bytes)) = decoder.exif_metadata() {
        metadata.exif(bytes);
    }
    if let Ok(Some(profile)) = decoder.icc_profile() {
        metadata.add("ICC 配置", "ICC profile", format!("{} B", profile.len()));
    }
    let orientation = if format == Format::Jpeg {
        decoder.orientation()?
    } else {
        Orientation::NoTransforms
    };
    let size = if orientation.to_exif() >= 5 {
        (h, w)
    } else {
        (w, h)
    };
    if size != (w, h) {
        metadata.add("显示尺寸", "Display dimensions", format!("{h} × {w} px"));
    }
    let key = Key {
        path: path.to_owned(),
        bytes: stat.len(),
        modified: stat.modified().ok(),
        size,
        format,
    };
    Ok(Some(Source {
        key,
        decoder,
        metadata,
        orientation,
        rows,
        rgb8,
    }))
}

#[derive(Clone)]
pub struct Strip {
    pub(super) size: Size,
    pub(super) format: Format,
    pub(super) target: Size,
    pub(super) y: u32,
    pub(super) pixels: Arc<egui::ColorImage>,
}

// In-process only. Entries share the immutable strips already queued for upload.
#[derive(Default)]
pub struct Cache(VecDeque<(Key, Vec<Strip>)>);
impl Cache {
    fn remember(&mut self, key: Key, strips: Vec<Strip>, budget: Budget) {
        if key.modified.is_none() {
            return;
        }
        self.0.retain(|(k, _)| k.path != key.path);
        self.0.push_front((key, strips));
        let mut free = if budget.low { 12 << 20 } else { 32 << 20 };
        self.0.retain(|(_, rows)| {
            let bytes = rows
                .iter()
                .map(|s| s.pixels.pixels.len() * 4)
                .sum::<usize>();
            if bytes > free {
                return false;
            }
            free -= bytes;
            true
        });
    }
}

impl Source {
    fn gif_input(&self) -> Result<BufReader<File>> {
        let file = File::open(&self.key.path)?;
        let stat = file.metadata()?;
        ensure!(
            stat.len() == self.key.bytes && stat.modified().ok() == self.key.modified,
            CHANGED
        );
        Ok(BufReader::new(file))
    }
    pub fn gif_player(&self) -> Result<Option<gif::Player>> {
        if self.key.format != Format::Gif || self.count() > gif::MAX_PIXELS {
            return Ok(None);
        }
        let player = gif::Player::new(self.gif_input()?)?;
        let [width, height] = player.size();
        ensure!((width, height) == self.key.size, CHANGED);
        Ok(Some(player))
    }

    pub fn gif_first(self, image: RgbaImage) -> Raster {
        self.result(Some(Pixels {
            display: image.into(),
            samples: None,
        }))
    }

    fn count(&self) -> u64 {
        u64::from(self.key.size.0) * u64::from(self.key.size.1)
    }
    fn can_detail(&self) -> bool {
        self.count() <= FULL && self.decoder.total_bytes() <= 256 << 20
    }
    fn needs_bands(&self) -> bool {
        self.rgb8 && !self.can_detail()
    }
    fn result(self, pixels: Option<Pixels>) -> Raster {
        let detail = pixels.is_none() && self.can_detail();
        Raster {
            size: self.key.size,
            format: self.key.format,
            metadata: self.metadata,
            original: pixels.map(Arc::new),
            bands: None,
            detail: detail.then_some(self.key),
        }
    }
    pub fn full(mut self, cancelled: &dyn Fn() -> bool) -> Result<Raster> {
        if self.needs_bands() {
            let bands = png_rows::full_bands(&self.key.path, self.key.size, cancelled)?;
            let mut image = self.result(None);
            image.bands = Some(Arc::new(bands));
            return Ok(image);
        }
        ensure!(self.can_detail(), BUDGET);
        let size = self.decoder.dimensions();
        let large = self.count() > SMALL;
        let mut image = if self.key.format == Format::Gif {
            gif::first(self.gif_input()?)?.into()
        } else if self.rgb8 {
            png_rows::full(&self.key.path, size, cancelled)?
        } else if self.rows && self.key.format == Format::WebP {
            webp::decode(&self.key.path, size, size, cancelled, &mut |_, _| {})?.into()
        } else {
            picture::display_image(DynamicImage::from_decoder(self.decoder)?)
        };
        ensure!(!cancelled(), "Cancelled");
        image.apply_orientation(self.orientation);
        ensure!(image.dimensions() == self.key.size, CHANGED);
        let samples = if self.key.format == Format::Png && !self.rgb8 {
            read_samples(
                &self.key.path,
                size,
                &mut self.metadata,
                !self.rows,
                cancelled,
            )?
        } else {
            None
        };
        let display = if large {
            image
        } else {
            DynamicImage::ImageRgba8(image.into_rgba8())
        };
        Ok(Raster {
            size: self.key.size,
            format: self.key.format,
            metadata: self.metadata,
            original: Some(Arc::new(Pixels { display, samples })),
            bands: None,
            detail: None,
        })
    }

    pub fn load(
        self,
        budget: Budget,
        cache: &mut Cache,
        cancelled: &dyn Fn() -> bool,
        mut send: impl FnMut(Strip),
    ) -> Result<Raster> {
        if self.count() <= SMALL {
            return self.full(cancelled);
        }
        let key = self.key.clone();
        let target = budget.target(key.size);
        // The temporary original belongs to one open document. Rebuild it
        // alongside the overview on reopen, even if we saw this path before.
        let use_bands = self.needs_bands();
        if !use_bands
            && let Some(i) = cache
                .0
                .iter()
                .position(|(k, r)| k == &key && r.first().is_some_and(|s| s.target == target))
        {
            let entry = cache.0.remove(i).unwrap();
            for s in &entry.1 {
                if cancelled() {
                    anyhow::bail!("Cancelled")
                }
                send(s.clone());
            }
            cache.0.push_front(entry);
            return Ok(self.result(None));
        }
        let mut strips = Vec::new();
        let mut emit = |y: u32, band: RgbaImage| {
            let (w, h) = band.dimensions();
            let pixels =
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], band.as_raw());
            let strip = Strip {
                size: key.size,
                format: key.format,
                target,
                y,
                pixels: Arc::new(pixels),
            };
            send(strip.clone());
            strips.push(strip);
        };
        let cacheable = key.format != Format::Png || (self.rgb8 && !use_bands);
        let image = match key.format {
            Format::Png if self.rows => {
                use png_rows::Storage;
                let mut writer = use_bands.then(|| bands::Writer::new(key.size));
                let storage = if let Some(writer) = &mut writer {
                    Storage::Bands(writer)
                } else if self.rgb8 && !budget.low && self.decoder.total_bytes() <= 160 << 20 {
                    Storage::KeepIfPossible
                } else {
                    Storage::OneRow
                };
                let display =
                    png_rows::decode(&key.path, key.size, target, storage, cancelled, &mut emit)?;
                let mut image = self.result(display.map(|display| Pixels {
                    display,
                    samples: None,
                }));
                if let Some(writer) = writer {
                    match writer.and_then(bands::Writer::finish) {
                        Ok(bands) => image.bands = Some(Arc::new(bands)),
                        Err(error) => {
                            image
                                .metadata
                                .add("高清缓存失败", "Detail cache failed", error)
                        }
                    }
                }
                image
            }
            Format::WebP if self.rows => {
                webp::decode(&key.path, key.size, target, cancelled, &mut emit)?;
                self.result(None)
            }
            _ => {
                let reduced = if key.format == Format::Jpeg {
                    jpeg_preview(
                        &key,
                        self.decoder.dimensions(),
                        self.orientation,
                        target,
                        cancelled,
                    )
                } else {
                    None
                };
                ensure!(!cancelled(), "Cancelled");
                if let Some(img) = reduced {
                    emit(0, img);
                    self.result(None)
                } else {
                    // Interlaced, grayscale, indexed and high-bit-depth PNGs need the
                    // original sample path for accurate masks and palette indices.
                    let raster = self.full(cancelled)?;
                    let pixels = raster.original.as_ref().unwrap();
                    let preview = pixels
                        .display
                        .thumbnail_exact(target.0, target.1)
                        .into_rgba8();
                    emit(0, preview);
                    raster
                }
            }
        };
        ensure!(!cancelled(), "Cancelled");
        if cacheable && !strips.is_empty() {
            cache.remember(key, strips, budget);
        }
        Ok(image)
    }
}

struct Interruptible<'a>(File, &'a dyn Fn() -> bool);
impl Read for Interruptible<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.1)() {
            return Err(std::io::Error::other("Cancelled"));
        }
        self.0.read(buf)
    }
}

fn jpeg_preview(
    key: &Key,
    stored: Size,
    orientation: Orientation,
    target: Size,
    cancelled: &dyn Fn() -> bool,
) -> Option<RgbaImage> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let input = Interruptible(File::open(&key.path).ok()?, cancelled);
    let mut decoder = Decoder::new(BufReader::with_capacity(65536, input));
    decoder.set_max_decoding_buffer_size(64 << 20);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    if (info.width as u32, info.height as u32) != stored {
        return None;
    }
    // Progressive JPEG may require a full coefficient buffer even at reduced scale.
    if info.coding_process != jpeg_decoder::CodingProcess::DctSequential
        && u64::from(stored.0) * u64::from(stored.1) > FULL
    {
        return None;
    }
    let edge = target.0.max(target.1) as u16;
    let (w, h) = decoder.scale(edge, edge).ok()?;
    let (w, h) = (u32::from(w), u32::from(h));
    if u64::from(w) * u64::from(h) > 16 << 20 {
        return None;
    }
    let mut img = match info.pixel_format {
        PixelFormat::RGB24 => {
            DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, decoder.decode().ok()?)?)
        }
        PixelFormat::L8 => {
            DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, decoder.decode().ok()?)?)
        }
        _ => return None,
    };
    img.apply_orientation(orientation);
    Some(
        if img.dimensions() == target {
            img
        } else {
            img.thumbnail_exact(target.0, target.1)
        }
        .into_rgba8(),
    )
}

/// Exercise the same decoder and upload buffers as the window, without a GPU.
pub fn inspect_preview(path: &Path, low: bool) -> Result<()> {
    let start = std::time::Instant::now();
    let source = probe(path)?.context("Unsupported raster")?;
    let budget = Budget {
        low,
        edge: if low { 1280 } else { 1920 },
    };
    let mut first = None;
    let mut target = None;
    let mut rows = 0;
    let mut contiguous = true;
    let image = source.load(budget, &mut Cache::default(), &|| false, |strip| {
        first.get_or_insert(start.elapsed());
        target = Some(strip.target);
        contiguous &= rows == strip.y;
        rows += strip.pixels.size[1] as u32;
    })?;
    let complete = start.elapsed();
    let (w, h) = image.size;
    ensure!(
        u64::from(w) * u64::from(h) <= SMALL || target.is_some(),
        "Missing preview"
    );
    if let Some((_, height)) = target {
        ensure!(contiguous && rows == height, "Incomplete preview");
    }
    let (tw, th) = target.unwrap_or(image.size);
    println!(
        "preview: {tw} × {th} · first rows {} ms · complete {} ms · source {w} × {h} · original {}{}",
        first.unwrap_or(complete).as_millis(),
        complete.as_millis(),
        image.original.is_some() || image.bands.is_some(),
        if image.bands.is_some() {
            " (temporary bands)"
        } else {
            ""
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Language, raster::View, render::Camera, source::Plan};

    #[test]
    fn gif_updates_once_per_deadline_and_reuses_visible_tiles() -> Result<()> {
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.GIF");
        {
            let mut encoder =
                ::gif::Encoder::new(File::create(&path)?, 600, 2, &[255, 0, 0, 0, 0, 0])?;
            for index in [0, 1] {
                encoder.write_frame(&::gif::Frame::from_indexed_pixels(
                    600,
                    2,
                    vec![index; 1200],
                    None,
                ))?;
            }
        }
        let source = probe(&path)?.unwrap();
        let mut player = source.gif_player()?.unwrap();
        let (first, _) = player.next_frame()?.unwrap();
        let mut view = View::new(source.gif_first(first.clone()));
        assert!(view.data.inspect()?.contains("Gif · 600 × 2"));
        assert_eq!(view.pixel(300, 1), egui::Color32::RED);
        let old = Arc::downgrade(view.data.original.as_ref().unwrap());
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(240., 240.));
        let draw = |view: &mut View, camera: &Camera| {
            let mut plan = None;
            let _ = ctx.run_ui(Default::default(), |ui| {
                let response = ui.allocate_rect(rect, egui::Sense::hover());
                plan = view.draw(ui.painter(), &response, camera, rect, Language::English);
            });
            plan
        };
        let mut camera = Camera::default();
        camera.fit(rect, view.size());
        view.gif_frame(&ctx, None, Some(Duration::from_secs(60)));
        assert!(draw(&mut view, &camera).is_none());
        assert_eq!(view.tiles.len(), 2);
        let id = view.tiles[&(0, 0)].id();
        view.gif_deadline = Some(Instant::now());
        assert!(matches!(draw(&mut view, &camera), Some(Plan::GifNext)));
        assert!(draw(&mut view, &camera).is_none());
        camera.actual_size(1., rect, view.size());
        player.next_frame()?.unwrap();
        assert!(!player.has_next()?);
        view.gif_frame(&ctx, Some(player.into_canvas()), None);
        assert!(old.upgrade().is_none());
        assert!(draw(&mut view, &camera).is_none());
        assert_eq!(view.tiles.len(), 1);
        assert_eq!(view.tiles[&(0, 0)].id(), id);
        assert_eq!(view.pixel(300, 1), egui::Color32::BLACK);
        assert!(view.data.inspect()?.contains("File name: test.GIF"));

        // A large logical screen can contain a tiny frame. Decide on the still
        // path from its header, without allocating the animation canvas.
        let mut bytes = std::fs::read(&path)?;
        bytes[6..10].copy_from_slice(&[1, 16, 0, 16]); // 4097 × 4096
        std::fs::write(&path, bytes)?;
        assert!(probe(&path)?.unwrap().gif_player()?.is_none());
        Ok(())
    }

    #[test]
    fn apng_reads_the_default_image_and_preserves_its_samples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("image.apng");
        for separate in [false, true] {
            let mut encoder = png::Encoder::new(File::create(&path)?, 2, 1);
            encoder.set_animated(if separate { 1 } else { 2 }, 0)?;
            encoder.set_sep_def_img(separate)?;
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&[7, 29])?;
            writer.write_image_data(&[50, 90])?;
            writer.finish()?;

            let raster = probe(&path)?.unwrap().full(&|| false)?;
            assert!(raster.inspect()?.contains("APNG: Default image"));
            let pixels = raster.original.unwrap();
            assert_eq!(pixels.samples.as_deref().unwrap(), [7, 29]);
            assert_eq!(pixels.display.get_pixel(1, 0).0, [29, 29, 29, 255]);
            let mut preview = None;
            png_rows::decode(
                &path,
                (2, 1),
                (1, 1),
                png_rows::Storage::OneRow,
                &|| false,
                &mut |_, band| preview = Some(band[(0, 0)].0),
            )?;
            assert_eq!(preview, Some([18, 18, 18, 255]));
        }
        Ok(())
    }

    #[test]
    fn animated_webp_reads_only_the_first_frame_and_avoids_the_still_decoder() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("image.webp");
        // Wrap two lossless 1 × 1 images in an animated WebP container.
        let mut data = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x12".to_vec();
        data.extend([0; 9]);
        data.extend(b"ANIM\x06\0\0\0");
        data.extend([0; 6]);
        for r in [7, 50] {
            let mut frame = std::io::Cursor::new(Vec::new());
            RgbaImage::from_pixel(1, 1, image::Rgba([r, 10, 20, 255]))
                .write_to(&mut frame, image::ImageFormat::WebP)?;
            let payload = &frame.get_ref()[12..];
            data.extend(b"ANMF");
            data.extend((16 + payload.len() as u32).to_le_bytes());
            data.extend([0; 12]);
            data.extend([100, 0, 0, 2]);
            data.extend(payload);
        }
        let len = data.len() as u32 - 8;
        data[4..8].copy_from_slice(&len.to_le_bytes());
        std::fs::write(&path, &data)?;
        let raster = probe(&path)?.unwrap().full(&|| false)?;
        assert!(raster.inspect()?.contains("Animated WebP: First frame"));
        assert_eq!(
            raster.original.unwrap().display.get_pixel(0, 0).0,
            [7, 10, 20, 255]
        );
        // Increase the canvas to 4097 × 4097 without allocating the pixels.
        data[24..30].copy_from_slice(&[0, 16, 0, 0, 16, 0]);
        std::fs::write(&path, data)?;
        let source = probe(&path)?.unwrap();
        assert!(source.count() > SMALL && !source.rows);
        Ok(())
    }

    #[test]
    fn standalone_bmp_and_heif_use_file_contents() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("image");
        image::RgbImage::from_pixel(3, 2, image::Rgb([11, 22, 33]))
            .save_with_format(&path, image::ImageFormat::Bmp)?;
        let bmp = probe(&path)?.unwrap().full(&|| false)?;
        assert_eq!(bmp.format, Format::Bmp);
        assert_eq!(
            bmp.original.unwrap().display.get_pixel(1, 1).0,
            [11, 22, 33, 255]
        );

        let mut bytes = std::fs::read("tests/fixtures/primary.heic")?;
        for (brand, format) in [(b"heic", Format::Heic), (b"mif1", Format::Heif)] {
            bytes[8..12].copy_from_slice(brand);
            std::fs::write(&path, &bytes)?;
            let photo = probe(&path)?.unwrap().full(&|| false)?;
            assert_eq!(photo.format, format);
            assert_eq!(photo.size, (64, 48));
            assert!(photo.original.unwrap().display.get_pixel(32, 24)[0] > 180);
        }
        std::fs::write(&path, &bytes[..32])?;
        assert!(probe(&path).is_err());
        std::fs::write(&path, b"\0\0\0\x18ftypisom")?;
        assert!(probe(&path)?.is_none());
        Ok(())
    }

    #[test]
    fn low_memory_preview_cache_and_actual_size_use_separate_pixels() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("marker.png");
        let (w, h) = (4097u32, 4096u32);
        {
            let mut encoder = png::Encoder::new(File::create(&file)?, w, h);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_compression(png::Compression::Fastest);
            let mut writer = encoder.write_header()?;
            let mut bytes = vec![0; (w * h * 3) as usize];
            let i = ((w * (h / 2) + w / 2) * 3) as usize;
            bytes[i..i + 3].copy_from_slice(&[31, 79, 208]);
            writer.write_image_data(&bytes)?;
            writer.finish()?;
        }
        let ctx = egui::Context::default();
        let budget = Budget {
            low: true,
            edge: 512,
        };
        let mut cache = Cache::default();
        let mut strips = vec![];
        let source = probe(&file)?.unwrap();
        let preview = source.load(budget, &mut cache, &|| false, |s| strips.push(s))?;
        assert!(preview.original.is_none());
        assert!(strips.len() > 1);
        let first = strips[0].pixels.clone();
        let mut view = View::start(&ctx, &strips[0], budget);
        for strip in strips {
            view.receive(strip);
        }
        view.finish(preview);
        assert_eq!(view.size(), [4097., 4096.]);
        let cached = probe(&file)?
            .unwrap()
            .load(budget, &mut cache, &|| false, |s| {
                if s.y == 0 {
                    assert!(Arc::ptr_eq(&s.pixels, &first));
                }
            })?;
        let mut camera = Camera::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(240., 240.));
        let draw = |view: &mut View, camera: &Camera| {
            let mut plan = None;
            let _ = ctx.run_ui(Default::default(), |ui| {
                let response = ui.allocate_rect(rect, egui::Sense::hover());
                plan = view.draw(ui.painter(), &response, camera, rect, Language::English);
            });
            plan
        };
        camera.fit(rect, view.size());
        assert!(draw(&mut view, &camera).is_none());
        camera.actual_size(1., rect, view.size());
        let Some(Plan::RasterDetail(key)) = draw(&mut view, &camera) else {
            panic!("missing original request")
        };
        assert!(draw(&mut view, &camera).is_none());
        view.finish(key.detail(&|| false)?);
        assert_eq!(
            view.pixel(w / 2, h / 2),
            egui::Color32::from_rgb(31, 79, 208)
        );
        for _ in 0..2 {
            let Some(Plan::RasterTiles(request)) = draw(&mut view, &camera) else {
                panic!("expected bounded detail batch")
            };
            view.tiles(&ctx, request.prepare(|| false)?);
        }
        assert!(draw(&mut view, &camera).is_none());
        std::fs::write(&file, b"replaced")?;
        assert!(cached.detail.unwrap().detail(&|| false).is_err());
        Ok(())
    }

    #[test]
    fn cache_and_preview_edges_have_hard_bounds() {
        let budget = Budget {
            low: true,
            edge: 1280,
        };
        assert_eq!(budget.target((1, 200_000)), (1, 1280));
        assert_eq!(budget.target((7680, 5760)), (1280, 960));
        assert_eq!(budget.tile_count(), 32);
        let mut cache = Cache::default();
        let pixels = Arc::new(egui::ColorImage::filled([1024, 1024], egui::Color32::BLACK));
        for i in 0..8 {
            let key = Key {
                path: format!("p{i}").into(),
                bytes: 9,
                modified: Some(SystemTime::UNIX_EPOCH),
                size: (8192, 8192),
                format: Format::Png,
            };
            cache.remember(
                key.clone(),
                vec![Strip {
                    size: key.size,
                    format: key.format,
                    target: (1024, 1024),
                    y: 0,
                    pixels: pixels.clone(),
                }],
                budget,
            );
        }
        assert_eq!(cache.0.len(), 3);
        assert_eq!(cache.0[0].0.path, Path::new("p7"));
    }
}
