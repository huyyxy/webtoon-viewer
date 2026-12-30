//! Bridge between the sidebar's chapter coordinates and the scrolling canvas.
use super::*;
use crate::navigator::Navigator;

// Only charge textures outside the reader's working set to this allowance.
const PREVIEW_BYTES: usize = 8 << 20;
const PREVIEW_WIDTH: u32 = 256;

#[derive(Default)]
pub(super) struct ChapterNavigator {
    widget: Navigator,
    pub(super) target: Option<[f64; 2]>,
    bands: Vec<Band>,
    pub(super) pending: bool,
    pub(super) failed: HashSet<Band>,
}

impl Reader {
    fn chapter_size(&self) -> [f64; 2] {
        // Use the same compensated aspect as Auto at the 3:1 boundary.
        let height = if self.sizing.native {
            *self.starts.last().unwrap()
        } else {
            self.aspect
        };
        [1., height]
    }

    pub(super) fn update_navigation(
        &mut self,
        ctx: &egui::Context,
        offset: egui::Vec2,
        margin: egui::Vec2,
        viewport: egui::Vec2,
    ) {
        if !self.info {
            self.navigator.widget = Navigator::default();
            return;
        }
        let w = f64::from(self.width);
        let size = self.chapter_size();
        let start = offset - margin;
        let mut visible = [0.; 4];
        for axis in 0..2 {
            // Add the viewport in f64 so it doesn't disappear at high zoom.
            visible[axis] = f64::from(start[axis]) / w;
            visible[axis + 2] = visible[axis] + f64::from(viewport[axis]) / w;
            // Account for the layout's f32 rounding at fit and at the last
            // screen, without shifting a short final page pinned to the top.
            let travel = (size[axis] * w) as f32 - viewport[axis];
            if travel <= 0.01 && offset[axis] == 0. {
                visible[axis + 2] = visible[axis + 2].max(size[axis]);
            } else if offset[axis] == travel {
                visible[axis + 2] = size[axis];
            }
        }
        // The sidebar runs before the canvas, including during same-page panning.
        if self.navigator.widget.update(visible) {
            ctx.request_repaint();
        }
    }

    pub(super) fn show_navigation(&mut self, ui: &mut egui::Ui, lang: Language, p: Palette) {
        let size = self.chapter_size();
        if !self.navigator.widget.image_is_clipped(size) {
            return;
        }
        theme::section_divider(ui, p);
        let mut nav = std::mem::take(&mut self.navigator);
        nav.bands.clear();
        nav.target = nav.widget.show(ui, size, lang, p, |painter, rect, bounds| {
            if !painter.is_visible() || !painter.clip_rect().intersects(rect) {
                return;
            }
            let [x0, y0, x1, y1] = bounds;
            let project = |x, y| {
                rect.min
                    + vec2(
                        ((x - x0) / (x1 - x0)) as f32 * rect.width(),
                        ((y - y0) / (y1 - y0)) as f32 * rect.height(),
                    )
            };
            for i in self.page_at(y0)..=self.page_at(y1) {
                if self.pages[i].error.is_some() {
                    continue;
                }
                for (band, [l, t, r, b], _) in self.page_bands(i, y0, y1) {
                    if t >= y1 || b <= y0 || l >= x1 || r <= x0 {
                        continue;
                    }
                    nav.bands.push(band);
                    if let Some(texture) = self.textures.get(&band) {
                        let area = Rect::from_min_max(project(l, t), project(r, b));
                        render::paint_texture(painter, texture, area);
                    }
                }
            }
        });
        self.navigator = nav;
    }

    // The last screen needs more look-behind than normal prefetch provides.
    // At high zoom a full overview can also span otherwise uncached pages.
    pub(super) fn preview_bands(&mut self, keep: &mut HashSet<Band>) -> (Vec<Band>, u32) {
        let nav = &mut self.navigator;
        nav.bands
            .retain(|band| !keep.contains(band) && !nav.failed.contains(band));
        let count = nav.bands.len();
        if count == 0 {
            return (Vec::new(), PREVIEW_WIDTH);
        }
        // Each band is at most square. Reserve space for all missing thumbnails
        // before deciding which full-size textures can stay after scrolling.
        let limit = (((PREVIEW_BYTES / 4 / count) as f64).sqrt() as u32).clamp(1, PREVIEW_WIDTH);
        let cost = limit as usize * limit as usize * 4;
        let mut spare = PREVIEW_BYTES.saturating_sub(count * cost);
        let mut next = Vec::new();
        for band in nav.bands.drain(..) {
            keep.insert(band);
            if let Some(texture) = self.textures.get(&band) {
                let extra = texture.byte_size().saturating_sub(cost);
                if extra <= spare {
                    spare -= extra;
                    continue;
                }
                self.textures.remove(&band);
            }
            if next.len() < BANDS_PER_REQUEST {
                next.push(band);
            }
        }
        (next, limit)
    }
}
