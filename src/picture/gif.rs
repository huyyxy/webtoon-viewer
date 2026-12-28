//! Stream one indexed scanline at a time into the logical GIF canvas.
//! Loop by rewinding the input instead of retaining previously displayed frames.
use anyhow::{Context, Result, ensure};
use gif::{DecodeOptions, Decoder, DisposalMethod, MemoryLimit, Repeat};
use image::RgbaImage;
use std::{
    io::{BufRead, Seek},
    time::Duration,
};

pub const MAX_PIXELS: u64 = 1 << 24;
const METADATA_LIMIT: usize = 256 << 10;

// Allow for a full-canvas "restore previous" frame, two metadata buffers
// (ICC and XMP, including growth slack), one indexed row and decoder state.
// The caller accounts separately for any memory-backed archive member.
pub fn budget_bytes([w, h]: [u32; 2]) -> usize {
    (w as usize)
        .saturating_mul(h as usize)
        .saturating_mul(8)
        .saturating_add(4 * METADATA_LIMIT + (256 << 10))
}

trait Input: BufRead + Seek + Send {}
impl<T: BufRead + Seek + Send> Input for T {}
type Reader = Decoder<Box<dyn Input>>;

fn open(input: Box<dyn Input>) -> Result<Reader> {
    let mut options = DecodeOptions::new();
    options.check_frame_consistency(true);
    // fill_buffer writes into our own row. This limit applies to metadata
    // gathered by the GIF reader before the first frame.
    options.set_memory_limit(MemoryLimit::Bytes((METADATA_LIMIT as u64).try_into()?));
    Ok(options.read_info(input)?)
}

struct Region {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    dispose: DisposalMethod,
}

impl Region {
    fn row<'a>(&self, canvas: &'a mut RgbaImage, y: usize) -> &'a mut [u8] {
        let offset = ((self.top + y) * canvas.width() as usize + self.left) * 4;
        &mut canvas.as_mut()[offset..offset + self.width * 4]
    }
}

pub struct Player {
    reader: Option<Reader>,
    remaining: Repeat,
    frames: usize,
    pending: bool,
    canvas: RgbaImage,
    previous: Option<Region>,
    saved: Vec<u8>,
    indices: Vec<u8>,
}

/// Still fallback for sources too large to animate. No disposal scratch
/// space is needed because the decoder will never advance past frame one.
pub fn first(input: impl BufRead + Seek + Send + 'static) -> Result<RgbaImage> {
    let mut player = Player::with_limit(input, 1 << 26)?;
    player.next_frame()?.context("Missing GIF frame")?;
    Ok(player.into_canvas())
}

impl Player {
    pub fn new(input: impl BufRead + Seek + Send + 'static) -> Result<Self> {
        Self::with_limit(input, MAX_PIXELS)
    }

    fn with_limit(input: impl BufRead + Seek + Send + 'static, max_pixels: u64) -> Result<Self> {
        let reader = open(Box::new(input))?;
        let w = u32::from(reader.width());
        let h = u32::from(reader.height());
        ensure!(
            (1..=max_pixels).contains(&(u64::from(w) * u64::from(h))),
            "GIF canvas exceeds playback budget"
        );
        Ok(Self {
            remaining: reader.repeat(),
            reader: Some(reader),
            frames: 0,
            pending: false,
            canvas: RgbaImage::new(w, h),
            previous: None,
            saved: Vec::new(),
            indices: vec![0; w as usize],
        })
    }

    pub fn size(&self) -> [u32; 2] {
        [self.canvas.width(), self.canvas.height()]
    }

    pub fn into_canvas(self) -> RgbaImage {
        self.canvas
    }

    pub fn canvas(&self) -> &RgbaImage {
        &self.canvas
    }

    // Only look ahead as far as the next frame header. The displayed canvas
    // stays intact until next_frame, including when the last frame is held.
    pub fn has_next(&mut self) -> Result<bool> {
        if self.pending {
            return Ok(true);
        }
        let Some(mut reader) = self.reader.take() else {
            return Ok(false);
        };
        if reader.next_frame_info()?.is_none() {
            if self.frames < 2 || self.remaining == Repeat::Finite(0) {
                return Ok(false);
            }
            if let Repeat::Finite(count) = &mut self.remaining {
                *count -= 1;
            }
            let mut input = reader.into_inner().into_inner();
            input.rewind()?;
            reader = open(input)?;
            ensure!(
                self.size() == [u32::from(reader.width()), u32::from(reader.height())],
                "GIF dimensions changed during playback"
            );
            ensure!(reader.next_frame_info()?.is_some(), "Missing GIF frame");
            self.frames = 0;
        }
        self.reader = Some(reader);
        self.pending = true;
        Ok(true)
    }

    fn dispose(&mut self) {
        let Some(rect) = self.previous.take() else {
            return;
        };
        if self.frames == 0 {
            self.canvas.as_mut().fill(0);
        } else {
            match rect.dispose {
                DisposalMethod::Any | DisposalMethod::Keep => {}
                DisposalMethod::Background => {
                    for y in 0..rect.height {
                        rect.row(&mut self.canvas, y).fill(0);
                    }
                }
                DisposalMethod::Previous => {
                    for (y, row) in self.saved.chunks_exact(rect.width * 4).enumerate() {
                        rect.row(&mut self.canvas, y).copy_from_slice(row);
                    }
                }
            }
        }
        self.saved.clear();
    }

    pub fn next_frame(&mut self) -> Result<Option<(&RgbaImage, Duration)>> {
        if !self.has_next()? {
            return Ok(None);
        }
        self.pending = false;
        self.dispose();
        let reader = self.reader.as_mut().context("Missing GIF reader")?;
        let frame = reader.current_frame_info().context("Missing GIF frame")?;
        let rect = Region {
            top: frame.top.into(),
            left: frame.left.into(),
            width: frame.width.into(),
            height: frame.height.into(),
            // Before frame one every pixel is transparent, so restoration
            // needs no backup even for a full-canvas Previous frame.
            dispose: match frame.dispose {
                DisposalMethod::Previous if self.frames == 0 => DisposalMethod::Background,
                other => other,
            },
        };
        ensure!(rect.width > 0 && rect.height > 0, "Empty GIF frame");
        let transparent = frame.transparent;
        // Browser-compatible fallback for missing or sub-20ms delays.
        let delay = match frame.delay {
            0 | 1 => 100,
            n => u64::from(n) * 10,
        };
        if rect.dispose == DisposalMethod::Previous {
            let bytes = rect.width * rect.height * 4;
            if bytes > self.saved.capacity() {
                // Drop the obsolete patch before allocating a larger one.
                self.saved = Vec::new();
                self.saved.try_reserve_exact(bytes)?;
            }
            for y in 0..rect.height {
                self.saved.extend_from_slice(rect.row(&mut self.canvas, y));
            }
        }
        // fill_buffer yields rows in stream order. Interlaced images use four
        // passes; write each row at its final offset without a second frame.
        let passes: &[(usize, usize)] = if frame.interlaced {
            &[(0, 8), (4, 8), (2, 4), (1, 2)]
        } else {
            &[(0, 1)]
        };
        let indices = &mut self.indices[..rect.width];
        for &(first, step) in passes {
            for y in (first..rect.height).step_by(step) {
                ensure!(reader.fill_buffer(indices)?, "Truncated GIF frame");
                let palette = reader.palette()?.as_chunks::<3>().0;
                let pixels = rect.row(&mut self.canvas, y).as_chunks_mut::<4>().0;
                for (pixel, &idx) in pixels.iter_mut().zip(indices.iter()) {
                    if Some(idx) != transparent {
                        let &[r, g, b] = palette
                            .get(usize::from(idx))
                            .context("Invalid GIF palette index")?;
                        *pixel = [r, g, b, 255];
                    }
                }
            }
        }
        self.previous = Some(rect);
        self.frames += 1;
        Ok(Some((&self.canvas, Duration::from_millis(delay))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gif::{Encoder, Frame};
    use std::io::Cursor;

    const CLEAR: [u8; 4] = [0; 4];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn gif(w: u16, h: u16, repeat: Repeat, frames: &[Frame<'_>]) -> Cursor<Vec<u8>> {
        let mut data = Vec::new();
        {
            let palette = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
            let mut encoder = Encoder::new(&mut data, w, h, &palette).unwrap();
            encoder.set_repeat(repeat).unwrap();
            for frame in frames {
                encoder.write_frame(frame).unwrap();
            }
        }
        Cursor::new(data)
    }

    fn row(left: u16, pixels: &[u8], dispose: DisposalMethod, delay: u16) -> Frame<'_> {
        Frame {
            left,
            width: pixels.len() as u16,
            height: 1,
            buffer: pixels.into(),
            transparent: Some(0),
            dispose,
            delay,
            ..Default::default()
        }
    }

    #[test]
    fn transparent_subframes_disposal_and_finite_repeat() -> Result<()> {
        let frames = [
            row(0, &[1, 1], DisposalMethod::Keep, 3),
            row(0, &[0, 2], DisposalMethod::Previous, 12),
            row(1, &[0, 3], DisposalMethod::Background, 1),
            row(2, &[2], DisposalMethod::Keep, 0),
        ];
        let mut player = Player::new(gif(3, 1, Repeat::Finite(1), &frames))?;
        for _ in 0..2 {
            for (pixels, millis) in [
                ([RED, RED, CLEAR], 30),
                ([RED, GREEN, CLEAR], 120),
                ([RED, RED, BLUE], 100),
                ([RED, CLEAR, GREEN], 100),
            ] {
                assert!(player.has_next()? && player.has_next()?);
                let (canvas, delay) = player.next_frame()?.unwrap();
                assert_eq!(canvas.as_raw(), pixels.as_flattened());
                assert_eq!(delay, Duration::from_millis(millis));
            }
        }
        assert!(!player.has_next()?);
        assert!(player.next_frame()?.is_none());
        assert_eq!(player.canvas().get_pixel(2, 0).0, GREEN);
        Ok(())
    }

    #[test]
    fn interlaced_local_palette_and_still_with_loop_flag() -> Result<()> {
        let frame = Frame {
            height: 5,
            interlaced: true,
            palette: Some(vec![0, 0, 0, 0, 0, 255, 255, 0, 0, 0, 255, 0]),
            buffer: (&[1_u8, 2, 3, 0, 2][..]).into(), // rows 0, 4, 2, 1, 3
            ..row(0, &[0], DisposalMethod::Previous, 2)
        };
        let input = gif(1, 5, Repeat::Infinite, &[frame]);
        let still = first(input.clone())?;
        assert_eq!(
            still.as_raw(),
            [BLUE, CLEAR, GREEN, RED, RED].as_flattened()
        );
        let mut player = Player::new(input)?;
        player.next_frame()?;
        assert_eq!(player.saved.capacity(), 0);
        assert!(!player.has_next()?);
        assert_eq!(player.into_canvas(), still);
        Ok(())
    }

    #[test]
    fn many_loops_reuse_canvas_and_only_save_the_affected_region() -> Result<()> {
        let frames = [
            row(3, &[1], DisposalMethod::Keep, 2),
            row(1, &[2], DisposalMethod::Previous, 2),
        ];
        let mut player = Player::new(gif(512, 16, Repeat::Infinite, &frames))?;
        let original = player.canvas().as_ptr();
        for _ in 0..100 {
            let (canvas, _) = player.next_frame()?.unwrap();
            assert_eq!(canvas.as_ptr(), original);
            assert!(player.saved.len() <= 4);
        }
        assert_eq!(player.indices.len(), 512);
        assert!(
            budget_bytes(player.size())
                >= player.canvas().len() + player.indices.len() + player.saved.capacity()
        );
        Ok(())
    }

    #[test]
    fn reject_out_of_bounds_frames_and_oversized_canvases() -> Result<()> {
        let frames = [row(2, &[1], DisposalMethod::Keep, 2)];
        let mut player = Player::new(gif(2, 1, Repeat::Finite(0), &frames))?;
        assert!(player.next_frame().is_err());
        let huge = gif(u16::MAX, u16::MAX, Repeat::Infinite, &frames);
        assert!(Player::new(huge.clone()).is_err());
        assert!(first(huge).is_err());
        Ok(())
    }
}
