//! The UI owns the clock. The source worker owns the seekable decoders.
//! A single request updates all visible bands of one page together.
use super::{Band, Decoder, Page, band_height};
use crate::picture::gif;
use anyhow::{Context, Result, ensure};
use eframe::egui;
use image::{GenericImageView, RgbaImage, imageops};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) const INPUT_LIMIT: usize = 256 << 10;
const PLAYER_BUDGET: usize = 144 << 20;
const MAX_PLAYERS: usize = 8;

#[derive(Default)]
pub(super) struct Visible {
    pages: Vec<usize>,
    bands: Vec<Band>,
    bytes: usize,
}

impl Visible {
    // Called in page order, before deciding which static bands to prefetch.
    pub fn admit(&mut self, band: Band, size: [u32; 2]) -> bool {
        if self.pages.last() != Some(&band.page) {
            let cost = gif::budget_bytes(size) + INPUT_LIMIT;
            if self.pages.len() >= MAX_PLAYERS
                || cost > PLAYER_BUDGET - self.bytes
                || u64::from(size[0]) * u64::from(size[1]) > gif::MAX_PIXELS
            {
                return false;
            }
            self.bytes += cost;
            self.pages.push(band.page);
        }
        self.bands.push(band);
        true
    }
}

pub struct GifRequest {
    active: Vec<usize>,
    frame: Option<Request>,
}

struct Request {
    page: usize,
    path: PathBuf,
    size: [u32; 2],
    bands: Vec<Band>,
    advance: bool,
}

pub struct GifUpdate(pub(super) Option<(usize, Result<Frame>)>);

pub(super) struct Frame {
    pub bands: Vec<(Band, RgbaImage)>,
    // Repainting a newly exposed band does not restart the current delay.
    pub advanced: bool,
    pub delay: Option<Duration>,
    pub still: bool,
}

#[derive(Default)]
pub(super) struct Playback {
    pub pending: bool,
    // A None deadline means a finite animation is holding its final frame.
    deadlines: HashMap<usize, Option<Instant>>,
    active: Vec<usize>,
}

impl Playback {
    pub fn needs_release(&self, visible: &Visible) -> bool {
        self.active.iter().any(|p| !visible.pages.contains(p))
    }

    pub fn plan(
        &mut self,
        ctx: &egui::Context,
        pages: &[Page],
        visible: Visible,
        loaded: impl Fn(&Band) -> bool,
    ) -> Option<GifRequest> {
        if self.pending {
            return None;
        }
        let now = Instant::now();
        let changed = self.active != visible.pages;
        if changed {
            self.deadlines
                .retain(|page, _| visible.pages.contains(page));
            self.active.clone_from(&visible.pages);
        }
        // Show new pages first, then the oldest overdue animation. Only one
        // frame can be waiting for upload across the whole chapter.
        let mut next = None;
        for &page in &visible.pages {
            let deadline = self.deadlines.get(&page);
            let missing = visible.bands.iter().any(|b| b.page == page && !loaded(b));
            let due = deadline.is_none() || matches!(deadline, Some(Some(at)) if *at <= now);
            if due || missing {
                let score = if missing {
                    None
                } else {
                    deadline.copied().flatten()
                };
                if next.is_none_or(|(prev, _, _)| score < prev) {
                    next = Some((score, page, due));
                }
            } else if let Some(Some(at)) = deadline {
                ctx.request_repaint_after(*at - now);
            }
        }
        if next.is_none() && !changed {
            return None;
        }
        self.pending = true;
        Some(GifRequest {
            active: visible.pages,
            frame: next.map(|(_, page, advance)| Request {
                page,
                path: pages[page].path.clone(),
                size: pages[page].size,
                bands: visible
                    .bands
                    .into_iter()
                    .filter(|b| b.page == page)
                    .collect(),
                advance,
            }),
        })
    }

    pub fn displayed(&mut self, page: usize, frame: &Frame) {
        if frame.advanced {
            self.deadlines
                .insert(page, frame.delay.map(|delay| Instant::now() + delay));
        }
    }
}

impl Decoder {
    pub fn gif_update(&mut self, request: GifRequest) -> GifUpdate {
        self.players.retain(|page, _| request.active.contains(page));
        GifUpdate(request.frame.map(|frame| {
            let page = frame.page;
            let result = self.gif_frame(frame);
            if matches!(&result, Err(_) | Ok(Frame { still: true, .. })) {
                self.players.remove(&page);
            }
            (page, result)
        }))
    }

    fn gif_frame(&mut self, request: Request) -> Result<Frame> {
        let page = request.page;
        let first = !self.players.contains_key(&page);
        if first {
            // A GIF previously displayed as a still may now fit the budget.
            self.cached = None;
            let player = gif::Player::new(self.input(&request.path, true)?)?;
            ensure!(player.size() == request.size, "GIF dimensions changed");
            self.players.insert(page, player);
        }
        let player = self.players.get_mut(&page).unwrap();
        let advanced = first || request.advance;
        let delay = if advanced {
            let (_, delay) = player.next_frame()?.context("Missing GIF frame")?;
            player.has_next()?.then_some(delay)
        } else {
            None
        };
        let canvas = player.canvas();
        let [w, h] = request.size;
        let step = band_height(w);
        let mut bands = Vec::new();
        for band in request.bands {
            let y = band.index * step;
            let region = imageops::crop_imm(canvas, 0, y, w, step.min(h - y));
            let image = if w > 2048 {
                let height = ((u64::from(region.height()) * 2048 + u64::from(w) / 2) / u64::from(w))
                    .max(1) as u32;
                imageops::resize(&*region, 2048, height, imageops::FilterType::Triangle)
            } else {
                region.to_image()
            };
            bands.push((band, image));
        }
        Ok(Frame {
            bands,
            delay,
            advanced,
            still: first && delay.is_none(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    #[test]
    fn visible_players_share_a_fixed_budget() {
        let mut visible = Visible::default();
        let band = |page| Band { page, index: 0 };
        assert!(!visible.admit(band(0), [4097, 4096]));
        assert!(visible.admit(band(1), [4096, 4096]));
        assert!(visible.admit(Band { page: 1, index: 1 }, [4096, 4096]));
        assert!(!visible.admit(band(2), [4096, 4096]));
        let mut small = Visible::default();
        for page in 0..MAX_PLAYERS {
            assert!(small.admit(band(page), [16, 16]));
        }
        assert!(!small.admit(band(MAX_PLAYERS), [16, 16]));
    }

    #[test]
    fn visible_bands_stay_in_sync_and_offscreen_players_are_released() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let chapter = tmp.path().join("chapter");
        fs::create_dir(&chapter)?;
        let mut bytes = Vec::new();
        {
            let mut encoder = ::gif::Encoder::new(&mut bytes, 2, 6, &[255, 0, 0, 0, 0, 255])?;
            for index in [0, 1] {
                let mut frame = ::gif::Frame::from_indexed_pixels(2, 6, vec![index; 12], None);
                frame.delay = 500;
                encoder.write_frame(&frame)?;
            }
        }
        // Exercise the spill-to-disk path with a large archive member.
        bytes.resize(INPUT_LIMIT + 1, 0);
        let cbz = tmp.path().join("chapter.cbz");
        let cbt = tmp.path().join("chapter.cbt");
        let mut zip = zip::ZipWriter::new(fs::File::create(&cbz)?);
        let mut tar = tar::Builder::new(fs::File::create(&cbt)?);
        for name in ["1.GIF", "2.gif"] {
            let path = chapter.join(name);
            fs::write(&path, &bytes)?;
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(&bytes)?;
            tar.append_path_with_name(path, name)?;
        }
        zip.finish()?;
        tar.finish()?;
        let ctx = egui::Context::default();
        for root in [chapter, cbz, cbt] {
            let mut decoder = Decoder::default();
            let pages = decoder.pages(&root, || false)?;
            assert!(pages.iter().all(|p| p.gif && p.size == [2, 6]));
            let mut playback = Playback::default();
            let visible = |bands: &[usize]| {
                let mut visible = Visible::default();
                for (page, &count) in bands.iter().enumerate() {
                    for index in 0..count {
                        assert!(visible.admit(
                            Band {
                                page,
                                index: index as u32
                            },
                            pages[page].size
                        ));
                    }
                }
                visible
            };
            for (page, counts, color, advance) in [
                (0, vec![1, 1], 0, true),
                (1, vec![1, 1], 0, true),
                (0, vec![2, 1], 0, false),
                (0, vec![2, 1], 2, true),
                (0, vec![3, 1], 2, false),
            ] {
                if color == 2 && advance {
                    playback.deadlines.insert(page, Some(Instant::now()));
                }
                let request = playback
                    .plan(&ctx, &pages, visible(&counts), |b| {
                        advance || b.page != page || (b.index as usize + 1) != counts[page]
                    })
                    .unwrap();
                assert!(
                    playback
                        .plan(&ctx, &pages, visible(&counts), |_| false)
                        .is_none()
                );
                let (updated, frame) = decoder.gif_update(request).0.unwrap();
                let frame = frame?;
                playback.pending = false;
                playback.displayed(updated, &frame);
                assert_eq!(page, updated);
                assert_eq!(frame.advanced, advance);
                assert_eq!(frame.bands.len(), counts[page]);
                for (_, image) in frame.bands {
                    assert!(image.pixels().all(|p| p[color] == 255));
                }
            }
            assert_eq!(decoder.players.len(), 2);
            let cleanup = playback
                .plan(&ctx, &pages, Visible::default(), |_| true)
                .unwrap();
            assert!(decoder.gif_update(cleanup).0.is_none());
            assert!(decoder.players.is_empty());
        }
        Ok(())
    }
}
