//! Shared format detection for individual images and loose or archived comic pages.
use image::{ImageFormat, ImageReader};
use std::{
    io::{self, BufRead, Seek},
    sync::Once,
};

pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "heic", "heif"];
pub const LABEL: &str = "JPEG / PNG / WebP / BMP / HEIC / HEIF";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    WebP,
    Bmp,
    Heic,
    Heif,
}

pub fn reader<R: BufRead + Seek>(mut input: R) -> io::Result<Option<(Format, ImageReader<R>)>> {
    let header = input.fill_buf()?;
    if let Ok(builtin) = image::guess_format(header) {
        let format = match builtin {
            ImageFormat::Jpeg => Format::Jpeg,
            ImageFormat::Png => Format::Png,
            ImageFormat::WebP => Format::WebP,
            ImageFormat::Bmp => Format::Bmp,
            _ => return Ok(None),
        };
        return Ok(Some((format, ImageReader::with_format(input, builtin))));
    }

    // ImageReader::format only reports built-in formats. Keep the container
    // brand for the sidebar and leave unrelated files for the DICOM reader.
    let format = match header.get(4..12) {
        Some(b"ftypheic" | b"ftypheix" | b"ftypheim" | b"ftypheis" | b"ftyphevc" | b"ftyphevx") => {
            Format::Heic
        }
        Some(b"ftypmif1" | b"ftypmif2" | b"ftypmsf1") => Format::Heif,
        Some(b"ftypmif3") if header.get(12..16) == Some(b"heic") => Format::Heif,
        _ => return Ok(None),
    };
    // The seekable hook probes just the primary still item during chapter
    // layout. It applies container transforms and never opens a frame iterator.
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        heifer::image_crate::register_image_decoder_hooks_with_options(
            heifer::Options::new().with_max_pixels(1 << 26),
        );
    });
    Ok(Some((
        format,
        ImageReader::new(input).with_guessed_format()?,
    )))
}
