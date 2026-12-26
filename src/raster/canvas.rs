//! A resolution-independent preview plus a bounded working set of detail tiles.
use super::{Budget, Mode, Pixels, Raster, Strip, Style};
use crate::{
    render::{Camera, paint_texture},
    source::Plan,
};
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

const SIDE: u32 = 512;
// Source origin and the number of source pixels per texture pixel.
type Tile = (u32, u32, u32);

pub struct TileRequest {
    original: Arc<Pixels>,
    style: Style,
    tiles: Vec<Tile>,
    scan_classes: bool,
}
pub struct TileBatch {
    style: Style,
    items: Vec<(Tile, ColorImage)>,
    classes: Option<Vec<u32>>,
}
impl TileRequest {
    pub fn prepare(self, cancelled: impl Fn() -> bool) -> TileBatch {
        let mut items = Vec::new();
        let img = &self.original.display;
        for (x, y, step) in self.tiles {
            let (w, h) = (
                (SIDE * step).min(img.width() - x),
                (SIDE * step).min(img.height() - y),
            );
            let dims = [w.div_ceil(step) as usize, h.div_ceil(step) as usize];
            let mut colors = Vec::with_capacity(dims[0] * dims[1]);
            for j in (y..y + h).step_by(step as usize) {
                if (j - y) % 32 == 0 && cancelled() {
                    return TileBatch {
                        style: self.style,
                        items: vec![],
                        classes: None,
                    };
                }
                for i in (x..x + w).step_by(step as usize) {
                    if step == 1 || self.style.mode != Mode::Original {
                        colors.push(self.original.pixel(i, j, self.style));
                    } else {
                        // Average premultiplied samples so transparent pixels
                        // cannot leak hidden RGB into the smaller texture.
                        let mut sum = [0u32; 4];
                        let mut n = 0;
                        for sy in j..(j + step).min(y + h) {
                            for sx in i..(i + step).min(x + w) {
                                let pixel = self.original.pixel(sx, sy, self.style).to_array();
                                for c in 0..4 {
                                    sum[c] += u32::from(pixel[c]);
                                }
                                n += 1;
                            }
                        }
                        let [r, g, b, a] = sum.map(|v| ((v + n / 2) / n) as u8);
                        colors.push(Color32::from_rgba_premultiplied(r, g, b, a));
                    }
                }
            }
            items.push(((x, y, step), ColorImage::new(dims, colors)));
        }
        TileBatch {
            style: self.style,
            items,
            classes: self
                .scan_classes
                .then(|| self.original.class_ids(cancelled)),
        }
    }
}

pub(super) struct Canvas {
    pub texture: TextureHandle,
    budget: Budget,
    pending: bool,
    classes_ready: bool,
    tiles: HashMap<Tile, (TextureHandle, u64)>,
    clock: u64,
    hover_since: Option<Instant>,
}
impl Canvas {
    pub fn new(ctx: &egui::Context, first: &Strip, budget: Budget) -> Self {
        let (w, h) = first.target;
        let image = if first.pixels.size[1] == h as usize {
            first.pixels.clone()
        } else {
            Arc::new(ColorImage::filled(
                [w as usize, h as usize],
                Color32::TRANSPARENT,
            ))
        };
        let texture = ctx.load_texture("raster preview", image, TextureOptions::LINEAR);
        Self {
            texture,
            budget,
            pending: false,
            classes_ready: false,
            tiles: HashMap::new(),
            clock: 0,
            hover_since: None,
        }
    }
    pub fn receive(&mut self, strip: Strip) {
        if strip.pixels.size != self.texture.size() {
            self.texture
                .set_partial([0, strip.y as usize], strip.pixels, TextureOptions::LINEAR);
        }
    }
    pub fn invalidate(&mut self) {
        self.tiles.clear();
    }
    pub fn install(
        &mut self,
        ctx: &egui::Context,
        batch: TileBatch,
        style: Style,
    ) -> Option<Vec<u32>> {
        self.pending = false;
        if batch.style != style {
            return None;
        }
        let options = if style.mode == Mode::Original {
            TextureOptions::LINEAR
        } else {
            TextureOptions::NEAREST
        };
        for (key, image) in batch.items {
            while self.tiles.len() >= self.budget.tile_count() {
                let oldest = *self
                    .tiles
                    .iter()
                    .min_by_key(|(_, (_, time))| time)
                    .unwrap()
                    .0;
                self.tiles.remove(&oldest);
            }
            self.tiles.insert(
                key,
                (
                    ctx.load_texture("raster detail", image, options),
                    self.clock,
                ),
            );
        }
        self.classes_ready |= batch.classes.is_some();
        batch.classes
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        p: &egui::Painter,
        rect: Rect,
        camera: &Camera,
        data: &mut Raster,
        style: Style,
        mask: Option<&TextureHandle>,
        hover: Option<Pos2>,
    ) -> Option<Plan> {
        let (w, h) = data.size;
        let area = camera.project(rect, [0., 0., w.into(), h.into()]);
        let texture = mask.unwrap_or(&self.texture);
        let scale = camera.pixel_scale() * f64::from(p.ctx().pixels_per_point());
        let preview_scale = texture.size().into_iter().max().unwrap() as f64 / f64::from(w.max(h));
        let zoomed = !(camera.auto_fit && self.budget.low)
            && scale > preview_scale * (if camera.auto_fit { 1.15 } else { 1.02 });
        let want_tiles = zoomed || style.mode != Mode::Original;
        if data.original.is_none() {
            paint_texture(p, texture, area);
            // Don't start another decode just because the cursor was sitting
            // over the window when a file was opened.
            let ctx = p.ctx();
            if hover.is_none() {
                self.hover_since = None;
            } else if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                self.hover_since = Some(Instant::now());
                ctx.request_repaint_after(Duration::from_millis(400));
            }
            let inspect = self
                .hover_since
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(380));
            if (want_tiles || inspect)
                && let Some(key) = data.detail.take()
            {
                return Some(Plan::RasterDetail(key));
            }
            return None;
        }
        if !want_tiles || !area.intersects(rect) {
            paint_texture(p, texture, area);
            return None;
        }

        self.clock += 1;
        let [l, t, r, b] = camera.visible(rect);
        // At intermediate zoom use a smaller detail level to cover the
        // viewport within budget. Actual Size always uses exact source pixels.
        let step = if scale <= 0.25 {
            4
        } else if scale <= 0.5 {
            2
        } else {
            1
        };
        let span = SIDE * step;
        let start = |v: f64| (v.max(0.) as u32 / span) * span;
        let mut visible = Vec::new();
        for y in (start(t)..(b.ceil() as u32).min(h)).step_by(span as usize) {
            for x in (start(l)..(r.ceil() as u32).min(w)).step_by(span as usize) {
                visible.push((x, y));
            }
        }
        // Keep the most useful tiles resident even if the zoom level exposes
        // more source pixels than the entire texture budget.
        let center = hover.unwrap_or_else(|| rect.center());
        let src_x = ((center.x - area.left()) / area.width()) * w as f32;
        let src_y = ((center.y - area.top()) / area.height()) * h as f32;
        visible.sort_unstable_by_key(|&(x, y)| {
            let dx = x as f32 + span as f32 / 2. - src_x;
            let dy = y as f32 + span as f32 / 2. - src_y;
            (dx * dx + dy * dy) as u64
        });
        let mut missing = Vec::new();
        for (i, &(x, y)) in visible.iter().enumerate() {
            let x1 = (x + span).min(w);
            let y1 = (y + span).min(h);
            let dst = camera.project(rect, [x.into(), y.into(), x1.into(), y1.into()]);
            let priority = i < self.budget.tile_count();
            if let Some((tile, used)) = self.tiles.get_mut(&(x, y, step)) {
                if priority {
                    *used = self.clock;
                }
                paint_texture(p, tile, dst);
            } else {
                // Use disjoint regions, so transparent detail never blends with
                // its own lower-resolution preview underneath.
                let uv = |i, j| pos2(i as f32 / w as f32, j as f32 / h as f32);
                p.image(
                    texture.id(),
                    dst,
                    Rect::from_min_max(uv(x, y), uv(x1, y1)),
                    Color32::WHITE,
                );
                if priority {
                    missing.push((x, y, step));
                }
            }
        }
        if self.pending || missing.is_empty() {
            return None;
        }
        missing.truncate(if self.budget.low || step > 1 { 2 } else { 4 });
        self.pending = true;
        Some(Plan::RasterTiles(TileRequest {
            original: data.original.as_ref().unwrap().clone(),
            style,
            tiles: missing,
            scan_classes: style.mode == Mode::Class && !self.classes_ready,
        }))
    }
}
