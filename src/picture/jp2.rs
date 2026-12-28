//! JPEG 2000 (JP2 container or raw codestream), using the same OpenJPEG
//! backend as KFB. Only parse the header while laying out a chapter.
use image::{
    ColorType, ImageDecoder, ImageError, ImageResult,
    error::{DecodingError, ImageFormatHint, LimitError, LimitErrorKind},
    hooks,
};
use jpeg2k::{
    ColorSpace, DecodeParameters, DumpImage,
    format::{J2K_CODESTREAM_MAGIC, JP2_RFC3745_MAGIC},
};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::Once,
};

pub(super) fn matches(header: &[u8]) -> bool {
    header.starts_with(JP2_RFC3745_MAGIC) || header.starts_with(J2K_CODESTREAM_MAGIC)
}

pub(super) fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        hooks::register_decoding_hook(
            "jp2".into(),
            Box::new(|input| Ok(Box::new(Decoder::new(input)?))),
        );
        for signature in [JP2_RFC3745_MAGIC, J2K_CODESTREAM_MAGIC] {
            hooks::register_format_detection_hook("jp2".into(), signature, None);
        }
    });
}

fn invalid(err: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ImageError {
    ImageError::Decoding(DecodingError::new(
        ImageFormatHint::Name("JPEG 2000".into()),
        err,
    ))
}

fn budget() -> ImageError {
    ImageError::Limits(LimitError::from_kind(LimitErrorKind::InsufficientMemory))
}

#[derive(PartialEq)]
struct Layout {
    size: (u32, u32),
    color: ColorType,
}

fn layout(image: &jpeg2k::Image) -> ImageResult<Layout> {
    let size = (image.orig_width(), image.orig_height());
    let pixels = u64::from(size.0) * u64::from(size.1);
    if !(1..=1 << 26).contains(&pixels) {
        return Err(budget());
    }
    let components = image.components();
    if !matches!(
        image.color_space(),
        ColorSpace::Gray | ColorSpace::SRGB | ColorSpace::Unknown | ColorSpace::Unspecified
    ) || components
        .iter()
        .any(|c| (c.width(), c.height()) != size || !(1..=16).contains(&c.precision()))
    {
        return Err(invalid(
            "Unsupported JPEG 2000 color space, sampling or precision",
        ));
    }
    let wide = components.iter().any(|c| c.precision() > 8);
    let color = match (components.len(), wide) {
        (1, false) => ColorType::L8,
        (2, false) => ColorType::La8,
        (3, false) => ColorType::Rgb8,
        (4, false) => ColorType::Rgba8,
        (1, true) => ColorType::L16,
        (2, true) => ColorType::La16,
        (3, true) => ColorType::Rgb16,
        (4, true) => ColorType::Rgba16,
        _ => return Err(invalid("Unsupported JPEG 2000 component count")),
    };
    if pixels * u64::from(color.bytes_per_pixel()) > 256 << 20 {
        return Err(budget());
    }
    Ok(Layout { size, color })
}

struct Decoder {
    bytes: Vec<u8>,
    layout: Layout,
}

impl Decoder {
    fn new(mut input: impl Read + Seek) -> ImageResult<Self> {
        let len = input.seek(SeekFrom::End(0))?;
        if len > 256 << 20 {
            return Err(budget());
        }
        input.rewind()?;
        let mut bytes = vec![0; len as usize];
        input.read_exact(&mut bytes)?;
        // DumpImage borrows the compressed slice. Keep only the layout until
        // the viewer requests pixels, avoiding a self-referential decoder.
        let layout = layout(&DumpImage::from_bytes(&bytes).map_err(invalid)?.img)?;
        Ok(Self { bytes, layout })
    }
}

impl ImageDecoder for Decoder {
    fn dimensions(&self) -> (u32, u32) {
        self.layout.size
    }

    fn color_type(&self) -> ColorType {
        self.layout.color
    }

    fn read_image(self, buf: &mut [u8]) -> ImageResult<()> {
        let decoded =
            jpeg2k::Image::from_bytes_with(&self.bytes, DecodeParameters::new().strict(true))
                .map_err(invalid)?;
        // JP2 mappings can change the channels during decoding. Validate again
        // before interleaving planes directly into the supplied pixel buffer.
        if layout(&decoded)? != self.layout || buf.len() as u64 != self.total_bytes() {
            return Err(invalid("Unexpected JPEG 2000 output layout"));
        }
        let channels = decoded.components();
        let stride = usize::from(self.color_type().bytes_per_pixel());
        for (index, channel) in channels.iter().enumerate() {
            let pixels = buf.chunks_exact_mut(stride);
            if stride == channels.len() {
                for (pixel, value) in pixels.zip(channel.data_u8()) {
                    pixel[index] = value;
                }
            } else {
                for (pixel, value) in pixels.zip(channel.data_u16()) {
                    pixel[index * 2..index * 2 + 2].copy_from_slice(&value.to_ne_bytes());
                }
            }
        }
        Ok(())
    }

    fn read_image_boxed(self: Box<Self>, buf: &mut [u8]) -> ImageResult<()> {
        (*self).read_image(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const JP2: &[u8] = include_bytes!("../../tests/fixtures/red.jp2");

    fn codestream() -> &'static [u8] {
        let offset = JP2
            .windows(4)
            .position(|s| s == J2K_CODESTREAM_MAGIC)
            .unwrap();
        &JP2[offset..]
    }

    #[test]
    fn detect_and_decode_container_and_raw_stream() -> ImageResult<()> {
        register();
        for bytes in [JP2, codestream()] {
            assert!(matches(bytes));
            let image = image::ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()?
                .decode()?
                .into_rgb8();
            assert_eq!(image.dimensions(), (16, 16));
            assert!(image.pixels().all(|p| p.0 == [255, 0, 0]));
        }
        Ok(())
    }

    #[test]
    fn reject_truncated_and_oversized_headers() {
        assert!(Decoder::new(Cursor::new(JP2_RFC3745_MAGIC)).is_err());
        let mut raw = codestream().to_vec();
        // SIZ marker: set both the image and tile extents to 9000 x 9000.
        for start in [8, 12, 24, 28] {
            raw[start..start + 4].copy_from_slice(&9000_u32.to_be_bytes());
        }
        assert!(matches!(
            Decoder::new(Cursor::new(raw)),
            Err(ImageError::Limits(_))
        ));
    }
}
