//! Shared format detection for individual images and loose or archived comic pages.
pub mod gif;
mod jp2;

use byteorder::{BigEndian, LittleEndian, ReadBytesExt};
use image::{DynamicImage, ImageFormat, ImageReader, Rgb, RgbImage};
use std::{
    io::{self, BufRead, Seek, SeekFrom},
    path::Path,
    sync::Once,
};

pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "jpe", "png", "apng", "gif", "webp", "bmp", "heic", "heif", "tif",
    "tiff", "jp2", "j2k", "j2c", "jpc", "ico", "tga", "pnm", "pbm", "pgm", "ppm", "pam", "ff",
    "hdr", "dds",
];
pub const LABEL: &str = "JPEG / PNG / APNG / GIF / WebP / BMP / HEIC / HEIF / TIFF / JPEG 2000 / ICO / TGA / PNM / PAM / Farbfeld / HDR / DDS";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    Gif,
    WebP,
    Bmp,
    Heic,
    Heif,
    Tiff,
    Jpeg2000,
    Ico,
    Tga,
    Pnm,
    Farbfeld,
    Hdr,
    Dds,
}

pub fn reader<R: BufRead + Seek>(
    mut input: R,
    path: &Path,
) -> io::Result<Option<(Format, ImageReader<R>)>> {
    let header = input.fill_buf()?;
    // DICOM Part 10 files can have an image signature in their preamble.
    if header.get(128..132) == Some(b"DICM") {
        return Ok(None);
    }
    let builtin = match header.get(..4) {
        Some(b"II+\0" | b"MM\0+") => Some(ImageFormat::Tiff), // BigTIFF
        _ => image::guess_format(header).ok(),
    };
    if let Some(builtin) = builtin {
        let format = match builtin {
            ImageFormat::Jpeg => Format::Jpeg,
            ImageFormat::Png => Format::Png,
            ImageFormat::Gif => Format::Gif,
            ImageFormat::WebP => Format::WebP,
            ImageFormat::Bmp => Format::Bmp,
            ImageFormat::Ico => Format::Ico,
            ImageFormat::Pnm => Format::Pnm,
            ImageFormat::Farbfeld => Format::Farbfeld,
            ImageFormat::Hdr => Format::Hdr,
            ImageFormat::Dds => Format::Dds,
            ImageFormat::Tiff => Format::Tiff,
            _ => return Ok(None),
        };
        let codec = if format == Format::Ico {
            icon_codec(&mut input)?
        } else {
            builtin
        };
        return Ok(Some((format, ImageReader::with_format(input, codec))));
    }

    if jp2::matches(header) {
        jp2::register();
        return Ok(Some((
            Format::Jpeg2000,
            ImageReader::new(input).with_guessed_format()?,
        )));
    }

    // ImageReader::format only reports built-in formats. Keep the container
    // brand for the sidebar and leave unrelated files for the DICOM reader.
    let format = match header.get(4..12) {
        Some(b"ftypheic" | b"ftypheix" | b"ftypheim" | b"ftypheis" | b"ftyphevc" | b"ftyphevx") => {
            Format::Heic
        }
        Some(b"ftypmif1" | b"ftypmif2" | b"ftypmsf1") => Format::Heif,
        Some(b"ftypmif3") if header.get(12..16) == Some(b"heic") => Format::Heif,
        _ => {
            // TGA has no reliable magic bytes. Only try it as a last resort.
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tga"))
            {
                return Ok(Some((
                    Format::Tga,
                    ImageReader::with_format(input, ImageFormat::Tga),
                )));
            }
            return Ok(None);
        }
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

// The ICO decoder rejects embedded PNGs without an alpha channel, including
// RGB icons written by Pillow. Mirror its depth/area selection, then pass a
// matching PNG directly to the PNG decoder. BMP icons still need the AND mask.
fn icon_codec(input: &mut (impl BufRead + Seek)) -> io::Result<ImageFormat> {
    input.seek(SeekFrom::Start(4))?;
    let count = input.read_u16::<LittleEndian>()?;
    let mut best_rank = (0, 0);
    let mut best = None;
    for _ in 0..count {
        let dim = |v: u8| if v == 0 { 256 } else { u32::from(v) };
        let width = dim(input.read_u8()?);
        let height = dim(input.read_u8()?);
        input.read_u32::<LittleEndian>()?; // palette, reserved, planes
        let depth = input.read_u16::<LittleEndian>()?;
        let len = input.read_u32::<LittleEndian>()?;
        let offset = input.read_u32::<LittleEndian>()?;
        let rank = (depth, width * height);
        if rank >= best_rank {
            best_rank = rank;
            best = Some((width, height, len, offset));
        }
    }
    if let Some((width, height, len, offset)) = best
        && offset >= 6 + 16 * u32::from(count)
        && len >= 33
        && u64::from(offset) + u64::from(len) <= input.seek(SeekFrom::End(0))?
    {
        let start = SeekFrom::Start(u64::from(offset));
        input.seek(start)?;
        let mut header = [0; 16];
        input.read_exact(&mut header)?;
        if &header == b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
            && input.read_u32::<BigEndian>()?.min(256) == width
            && input.read_u32::<BigEndian>()?.min(256) == height
        {
            input.seek(start)?;
            return Ok(ImageFormat::Png);
        }
    }
    input.rewind()?;
    Ok(ImageFormat::Ico)
}

// Radiance stores linear light. Both views use an SDR sRGB surface.
pub fn display_image(image: DynamicImage) -> DynamicImage {
    let DynamicImage::ImageRgb32F(rgb) = image else {
        return image;
    };
    let srgb = |v: f32| {
        let encoded = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    };
    RgbImage::from_fn(rgb.width(), rgb.height(), |x, y| {
        Rgb(rgb.get_pixel(x, y).0.map(srgb))
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn tga_is_a_suffix_fallback_and_dicom_preambles_are_preserved() -> io::Result<()> {
        let path = Path::new("1.TGA");
        let mut data = [0; 132];
        assert!(reader(Cursor::new(data), Path::new("unknown"))?.is_none());
        assert_eq!(reader(Cursor::new(data), path)?.unwrap().0, Format::Tga);
        data[..4].copy_from_slice(b"II*\0");
        assert_eq!(reader(Cursor::new(data), path)?.unwrap().0, Format::Tiff);
        data[128..].copy_from_slice(b"DICM");
        assert!(reader(Cursor::new(data), path)?.is_none());
        Ok(())
    }
}
