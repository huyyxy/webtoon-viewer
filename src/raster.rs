mod bands;
mod canvas;
mod load;
mod metadata;
mod png_rows;
mod webp;
pub use canvas::{TileBatch, TileRequest};
pub use load::{Budget, Cache, Key, Source, Strip, inspect_preview, probe};

use crate::{
    i18n::{Language, Text},
    picture::Format,
    render::{Camera, paint_texture},
};
use anyhow::{Result, ensure};
use eframe::egui::{self, Color32, Rect};
use image::{DynamicImage, GenericImageView, RgbaImage};
use metadata::Metadata;
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io::BufReader,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub struct Raster {
    format: Format,
    size: (u32, u32),
    metadata: Metadata,
    original: Option<Arc<Pixels>>,
    // Oversized truecolor PNGs retain their rows outside the in-memory
    // original used by masks. Only the worker reads the file during viewing.
    bands: Option<Arc<bands::Bands>>,
    detail: Option<Key>,
}

struct Pixels {
    display: DynamicImage,
    // Exact PNG samples for grayscale and indexed images, including packed depths.
    samples: Option<Vec<u16>>,
}
fn read_samples(
    path: &Path,
    dimensions: (u32, u32),
    metadata: &mut Metadata,
    add_metadata: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Vec<u16>>> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
    ensure!(
        (reader.info().width, reader.info().height) == dimensions,
        "PNG dimensions changed during loading"
    );
    if add_metadata {
        metadata.png(reader.info());
    }
    if !matches!(
        reader.info().color_type,
        png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha | png::ColorType::Indexed
    ) {
        return Ok(None);
    }
    let (w, h) = dimensions;
    let depth = reader.info().bit_depth as usize;
    let stride = reader.info().color_type.samples();
    let mut values = Vec::new();
    values.try_reserve_exact(w as usize * h as usize)?;
    let mut seen = vec![false; 1 << 16];
    let mut unpack = |row: &[u8]| {
        for x in 0..w as usize {
            let offset = x * stride;
            let value = match depth {
                16 => u16::from_be_bytes([row[offset * 2], row[offset * 2 + 1]]),
                8 => row[offset] as u16,
                _ => {
                    ((row[offset * depth / 8] >> (8 - depth - offset * depth % 8))
                        & ((1 << depth) - 1)) as u16
                }
            };
            seen[value as usize] = true;
            values.push(value);
        }
    };
    if reader.info().interlaced {
        let bytes = reader
            .output_buffer_size()
            .ok_or_else(|| anyhow::anyhow!(Text::pair("PNG 缓冲区溢出", "PNG buffer overflow")))?;
        let mut data = Vec::new();
        data.try_reserve_exact(bytes)?;
        data.resize(bytes, 0);
        let info = reader.next_frame(&mut data)?;
        for row in data[..info.buffer_size()].chunks_exact(info.line_size) {
            ensure!(!cancelled(), "Cancelled");
            unpack(row);
        }
    } else {
        for _ in 0..h {
            ensure!(!cancelled(), "Cancelled");
            let row = reader
                .next_row()?
                .ok_or_else(|| anyhow::anyhow!("Truncated PNG"))?;
            unpack(row.data());
        }
        png_rows::finish_default_image(&mut reader)?;
    }
    if let (Some(low), Some(high)) = (seen.iter().position(|&v| v), seen.iter().rposition(|&v| v)) {
        metadata.add("原始值范围", "Sample range", format!("{low} – {high}"));
        metadata.add(
            "不同值数量",
            "Distinct values",
            seen.iter().filter(|&&v| v).count(),
        );
    }
    Ok(Some(values))
}
impl Pixels {
    fn thumbnail(&self, [l, t, r, b]: [u32; 4], style: Style) -> egui::ColorImage {
        let (w, h) = (r - l, b - t);
        let scale = (512.0 / f64::from(w.max(h))).min(1.0);
        let width = (f64::from(w) * scale).round().max(1.0) as u32;
        let height = (f64::from(h) * scale).round().max(1.0) as u32;
        // Sample source pixel centers before applying the same palette as the canvas.
        let sample = |i: u32, src: u32, dst: u32| {
            ((u64::from(2 * i + 1) * u64::from(src)) / (2 * u64::from(dst))) as u32
        };
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            let sy = t + sample(y, h, height);
            for x in 0..width {
                pixels.push(self.pixel(l + sample(x, w, width), sy, style));
            }
        }
        egui::ColorImage::new([width as usize, height as usize], pixels)
    }
    fn class_ids(&self, cancelled: impl Fn() -> bool) -> Vec<u32> {
        let mut ids = BTreeSet::new();
        'scan: for y in 0..self.display.height() {
            if cancelled() {
                return vec![];
            }
            for x in 0..self.display.width() {
                ids.insert(self.id(x, y, false));
                if ids.len() > 256 {
                    break 'scan;
                }
            }
        }
        ids.into_iter().collect()
    }
    fn id(&self, x: u32, y: u32, aura: bool) -> u32 {
        if let Some(samples) = &self.samples {
            return samples[(y * self.display.width() + x) as usize].into();
        }
        let [r, g, b, _] = self.display.get_pixel(x, y).0;
        if aura {
            u16::from_be_bytes([r, g]).into()
        } else {
            u32::from_be_bytes([0, r, g, b])
        }
    }
    fn pixel(&self, x: u32, y: u32, style: Style) -> Color32 {
        if style.mode == Mode::Original {
            let [r, g, b, a] = self.display.get_pixel(x, y).0;
            return Color32::from_rgba_unmultiplied(r, g, b, a);
        }
        let id = self.id(x, y, style.mode == Mode::Instance && style.aura);
        match style.mode {
            Mode::Binary if id != 0 => Color32::from_rgb(64, 220, 160),
            Mode::Instance if style.selected == Some(id) => Color32::YELLOW,
            _ => color(id),
        }
    }
}
impl Raster {
    pub fn inspect(&self) -> Result<String> {
        let (w, h) = self.size;
        let (x, y) = (w / 2, h / 2);
        let rgba = if let Some(bands) = &self.bands {
            bands.read_rect(x, y, 1, 1, &|| false)?.get_pixel(0, 0).0
        } else if let Some(pixels) = &self.original {
            pixels.display.get_pixel(x, y).0
        } else {
            return Ok(format!("{:?} · {w} × {h} · preview only", self.format));
        };
        let mut summary = format!(
            "{:?} · {w} × {h} · center ({x}, {y}) RGBA {rgba:?}",
            self.format
        );
        if let Some(pixels) = &self.original
            && pixels.samples.is_some()
        {
            summary.push_str(&format!(" · value {}", pixels.id(x, y, false)));
        } else if self.format == Format::Png {
            summary.push_str(&format!(
                " · Aura ID {} class {}",
                u16::from_be_bytes([rgba[0], rgba[1]]),
                rgba[2]
            ));
        }
        for (_, key, value) in &self.metadata.0 {
            summary.push_str(&format!("\n{key}: {}", value.get(Language::English)));
        }
        Ok(summary)
    }
}
#[derive(PartialEq, Eq, Copy, Clone)]
enum Mode {
    Original,
    Binary,
    Class,
    Instance,
}
fn color(id: u32) -> Color32 {
    if id == 0 {
        return Color32::from_gray(25);
    }
    let z = id.wrapping_mul(0x9e3779b9);
    let [r, g, b, _] = (z ^ (z >> 16)).wrapping_mul(0x85ebca6b).to_le_bytes();
    Color32::from_rgb(48 + r % 208, 48 + g % 208, 48 + b % 208)
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    mode: Mode,
    aura: bool,
    selected: Option<u32>,
}
pub struct View {
    large: Option<canvas::Canvas>,
    navigator: crate::navigator::Navigator,
    preview: Option<egui::TextureHandle>,
    local_preview: Option<([u32; 4], egui::TextureHandle)>,
    data: Raster,
    mode: Mode,
    aura: bool,
    selected: Option<u32>,
    tiles: HashMap<(u32, u32), egui::TextureHandle>,
    classes: Vec<u32>,
    gif_deadline: Option<Instant>,
    gif_dirty: bool,
}
impl View {
    pub fn new(data: Raster) -> Self {
        Self {
            large: None,
            navigator: Default::default(),
            preview: None,
            local_preview: None,
            aura: data.original.as_ref().is_none_or(|p| p.samples.is_none()),
            data,
            mode: Mode::Original,
            selected: None,
            tiles: HashMap::new(),
            classes: vec![],
            gif_deadline: None,
            gif_dirty: false,
        }
    }
    pub fn size(&self) -> [f64; 2] {
        [self.data.size.0.into(), self.data.size.1.into()]
    }
    pub fn sidebar(
        &mut self,
        ui: &mut egui::Ui,
        camera: &mut Camera,
        l: Language,
        palette: crate::theme::Palette,
    ) {
        ui.heading(format!("{:?}", self.data.format));
        for (zh, en, value) in &self.data.metadata.0 {
            crate::theme::kv_row(ui, palette, l.ui_text(zh, en), l.display(value.get(l)));
        }
        if self.data.format == Format::Png
            && (self.data.original.is_some()
                || self.data.detail.is_some()
                || self.mode != Mode::Original)
        {
            self.mask_controls(ui, l, palette);
        }
        if self.navigator.image_is_clipped(self.size()) {
            crate::theme::section_divider(ui, palette);
            self.show_navigation(ui, camera, l, palette);
        }
        if self.mode == Mode::Class {
            self.legend(ui, l);
        }
    }

    fn show_navigation(
        &mut self,
        ui: &mut egui::Ui,
        camera: &mut Camera,
        l: Language,
        palette: crate::theme::Palette,
    ) {
        let size = self.size();
        if self.preview.is_none()
            && self.data.original.is_some()
            && (self.large.is_none() || self.mode != Mode::Original)
        {
            self.preview = Some(ui.ctx().load_texture(
                "raster overview",
                self.overview_pixels(),
                self.texture_options(),
            ));
        }
        let Some(preview) = self
            .preview
            .as_ref()
            .or_else(|| self.large.as_ref().map(|c| &c.texture))
            .map(egui::TextureHandle::id)
        else {
            crate::theme::section_title(ui, palette, l.ui_text("全景导航", "Image navigator"));
            ui.label(l.ui_text("全景预览尚未就绪", "Overview unavailable"));
            return;
        };
        let style = self.style();
        let options = self.texture_options();
        let target = self
            .navigator
            .show(ui, size, l, palette, |p, rect, bounds| {
                let uv = |i| {
                    egui::pos2(
                        (bounds[i] / size[0]) as f32,
                        (bounds[i + 1] / size[1]) as f32,
                    )
                };
                p.rect_filled(rect, 0., Color32::WHITE);
                p.image(
                    preview,
                    rect,
                    Rect::from_min_max(uv(0), uv(2)),
                    Color32::WHITE,
                );
                if !crate::navigator::is_long(size) {
                    return;
                }
                if let Some(large) = &mut self.large {
                    large.navigator(p, rect, bounds, self.data.size);
                } else if let Some(original) = &self.data.original
                    && p.is_visible()
                    && p.clip_rect().intersects(rect)
                {
                    // Small rasters already live in memory. Keep one cropped
                    // thumbnail and discard it on pan, palette or GIF change.
                    let (w, h) = self.data.size;
                    let [l, t, r, b] = bounds;
                    let region = [
                        l as u32,
                        t as u32,
                        (r.ceil() as u32).min(w),
                        (b.ceil() as u32).min(h),
                    ];
                    if region[0] >= region[2] || region[1] >= region[3] {
                        return;
                    }
                    if self
                        .local_preview
                        .as_ref()
                        .is_none_or(|(key, _)| *key != region)
                    {
                        let image = original.thumbnail(region, style);
                        self.local_preview = Some((
                            region,
                            p.ctx().load_texture("nearby raster", image, options),
                        ));
                    }
                    p.rect_filled(rect, 0., Color32::WHITE);
                    paint_texture(p, &self.local_preview.as_ref().unwrap().1, rect);
                }
            });
        if let Some(center) = target {
            camera.center_on(center, size);
        }
    }

    fn mask_controls(&mut self, ui: &mut egui::Ui, l: Language, palette: crate::theme::Palette) {
        crate::theme::section_divider(ui, palette);
        crate::theme::section_title(ui, palette, l.ui_text("显示为", "Display as"));
        let old = (self.mode, self.aura);
        for (mode, zh, en) in [
            (Mode::Original, "原图", "Original"),
            (Mode::Binary, "二值 mask", "Binary mask"),
            (Mode::Class, "类别 mask", "Class mask"),
            (Mode::Instance, "实例 mask", "Instance mask"),
        ] {
            ui.radio_value(&mut self.mode, mode, l.ui_text(zh, en));
        }
        if self.mode == Mode::Instance {
            if self
                .data
                .original
                .as_ref()
                .is_some_and(|p| p.samples.is_none())
            {
                ui.checkbox(
                    &mut self.aura,
                    format!("Aura RGB (RG = ID, B = {})", l.ui_text("类别", "class")),
                );
            } else {
                ui.label(l.ui_text("单通道 ID", "Single-channel ID"));
            }
            ui.label(l.ui_text(
                "点击实例高亮，再次点击取消",
                "Click an instance to toggle highlight",
            ));
        }
        if old != (self.mode, self.aura) {
            self.invalidate_colors();
            self.selected = None;
        }
        if self.large.is_none()
            && self.mode == Mode::Class
            && self.classes.is_empty()
            && let Some(pixels) = &self.data.original
        {
            self.classes = pixels.class_ids(|| false);
        }
    }
    fn legend(&self, ui: &mut egui::Ui, l: Language) {
        for id in self.classes.iter().take(256) {
            ui.horizontal(|ui| {
                ui.colored_label(color(*id), "■");
                ui.label(id.to_string());
            });
        }
        if self.classes.len() > 256 {
            ui.label(l.ui_text("仅显示 256 个类别", "Showing 256 classes"));
        }
    }
    fn invalidate_colors(&mut self) {
        self.tiles.clear();
        if let Some(large) = &mut self.large {
            large.invalidate();
        }
        self.preview = None;
        self.local_preview = None;
    }

    fn texture_options(&self) -> egui::TextureOptions {
        if self.mode == Mode::Original {
            egui::TextureOptions::LINEAR
        } else {
            egui::TextureOptions::NEAREST
        }
    }

    fn overview_pixels(&self) -> egui::ColorImage {
        let (w, h) = self.data.size;
        self.data
            .original
            .as_ref()
            .unwrap()
            .thumbnail([0, 0, w, h], self.style())
    }

    fn aura(&self) -> bool {
        self.mode == Mode::Instance && self.aura
    }
    fn style(&self) -> Style {
        Style {
            mode: self.mode,
            aura: self.aura,
            selected: self.selected,
        }
    }
    fn pixel(&self, x: u32, y: u32) -> Color32 {
        self.data
            .original
            .as_ref()
            .unwrap()
            .pixel(x, y, self.style())
    }
    pub fn start(ctx: &egui::Context, strip: &Strip, budget: Budget) -> Self {
        let mut view = Self::new(Raster {
            format: strip.format,
            size: strip.size,
            metadata: Metadata::default(),
            original: None,
            bands: None,
            detail: None,
        });
        view.large = Some(canvas::Canvas::new(ctx, strip, budget));
        view
    }
    pub fn receive(&mut self, strip: Strip) {
        if let Some(canvas) = &mut self.large {
            canvas.receive(strip);
        }
    }
    pub fn finish(&mut self, image: Raster) {
        if image.original.as_ref().is_some_and(|p| p.samples.is_some()) {
            self.aura = false;
        }
        self.data = image;
    }
    pub fn gif_frame(
        &mut self,
        ctx: &egui::Context,
        image: Option<RgbaImage>,
        delay: Option<Duration>,
    ) {
        if let Some(image) = image {
            self.data.original = Some(Arc::new(Pixels {
                display: image.into(),
                samples: None,
            }));
            self.preview = None;
            self.local_preview = None;
            self.gif_dirty = true;
        }
        self.gif_deadline = delay.map(|delay| {
            ctx.request_repaint_after(delay);
            Instant::now() + delay
        });
    }
    pub fn tiles(&mut self, ctx: &egui::Context, batch: TileBatch) {
        let style = self.style();
        if let Some(canvas) = &mut self.large
            && let Some(ids) = canvas.install(ctx, batch, style)
        {
            self.classes = ids;
        }
    }
    pub fn preview_only(&self) -> bool {
        self.data.original.is_none() && self.data.bands.is_none() && self.data.detail.is_none()
    }
    pub fn bands_failed(&mut self, error: anyhow::Error) {
        self.data.bands = None;
        self.data
            .metadata
            .add("高清缓存失败", "Detail cache failed", error);
        self.invalidate_colors();
    }
    pub fn draw(
        &mut self,
        p: &egui::Painter,
        response: &egui::Response,
        camera: &Camera,
        rect: Rect,
        l: Language,
    ) -> Option<crate::source::Plan> {
        let (w, h) = self.data.size;
        if self.navigator.update(camera.visible(rect)) {
            p.ctx().request_repaint();
        }
        let area = camera.project(rect, [0., 0., w.into(), h.into()]);
        let hover = response.hover_pos().filter(|p| area.contains(*p));
        let point = hover.map(|pos| {
            (
                (((pos.x - area.left()) / area.width() * w as f32) as u32).min(w - 1),
                (((pos.y - area.top()) / area.height() * h as f32) as u32).min(h - 1),
            )
        });
        if let (Some((x, y)), Some(pixels)) = (point, &self.data.original) {
            let id = pixels.id(x, y, self.aura());
            let value = if self.mode == Mode::Original && pixels.samples.is_none() {
                format!("RGBA {:?}", pixels.display.get_pixel(x, y).0)
            } else if self.aura() {
                format!(
                    "ID {id} · {} {}",
                    l.ui_text("类别", "class"),
                    pixels.display.get_pixel(x, y)[2]
                )
            } else {
                format!("{} {id}", l.ui_text("值", "Value"))
            };
            response
                .clone()
                .on_hover_text_at_pointer(format!("({x}, {y}) · {value}"));
            if response.clicked() && self.mode == Mode::Instance {
                self.selected = (id != 0 && self.selected != Some(id)).then_some(id);
                self.invalidate_colors();
                p.ctx().request_repaint();
            }
        } else if let Some((x, y)) = point
            && let Some(rgba) = self.large.as_ref().and_then(|canvas| canvas.sample((x, y)))
        {
            response
                .clone()
                .on_hover_text_at_pointer(format!("({x}, {y}) · RGBA {rgba:?}"));
        }
        let style = self.style();
        if self.large.is_some()
            && self.mode != Mode::Original
            && self.data.original.is_some()
            && self.preview.is_none()
        {
            self.preview = Some(p.ctx().load_texture(
                "mask overview",
                self.overview_pixels(),
                egui::TextureOptions::NEAREST,
            ));
        }
        if let Some(large) = &mut self.large {
            return large.draw(
                p,
                rect,
                camera,
                &mut self.data,
                style,
                self.preview.as_ref(),
                point,
            );
        }
        const TILE: u32 = 512;
        let refresh = std::mem::take(&mut self.gif_dirty);
        for y in (0..h).step_by(TILE as usize) {
            for x in (0..w).step_by(TILE as usize) {
                let (tw, th) = (TILE.min(w - x), TILE.min(h - y));
                let bounds =
                    camera.project(rect, [x.into(), y.into(), (x + tw).into(), (y + th).into()]);
                if !bounds.intersects(rect) {
                    // Offscreen GIF tiles are stale as soon as the frame changes.
                    if refresh {
                        self.tiles.remove(&(x, y));
                    }
                    continue;
                }
                if refresh || !self.tiles.contains_key(&(x, y)) {
                    let mut pixels = Vec::with_capacity((tw * th) as usize);
                    for j in y..y + th {
                        for i in x..x + tw {
                            pixels.push(self.pixel(i, j));
                        }
                    }
                    let image = egui::ColorImage::new([tw as usize, th as usize], pixels);
                    let options = self.texture_options();
                    if let Some(tile) = self.tiles.get_mut(&(x, y)) {
                        tile.set_partial([0, 0], image, options);
                    } else {
                        let tex = p.ctx().load_texture("raster tile", image, options);
                        self.tiles.insert((x, y), tex);
                    }
                }
                paint_texture(p, &self.tiles[&(x, y)], bounds);
            }
        }
        // Consume the timer before submitting work. Until the worker returns a
        // new deadline, extra paints (hover, pan, zoom) cannot queue more frames.
        if let Some(deadline) = self.gif_deadline
            && area.intersects(rect)
        {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.gif_deadline = None;
                return Some(crate::source::Plan::GifNext);
            }
            p.ctx().request_repaint_after(remaining);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_sidebar_shows_overview_only_while_image_is_clipped() {
        for format in [
            Format::Jpeg,
            Format::Png,
            Format::WebP,
            Format::Bmp,
            Format::Heic,
            Format::Heif,
        ] {
            let ctx = egui::Context::default();
            let mut view = View::new(Raster {
                format,
                metadata: Metadata::default(),
                size: (800, 400),
                bands: None,
                detail: None,
                original: Some(Arc::new(Pixels {
                    display: image::RgbaImage::new(800, 400).into(),
                    samples: None,
                })),
            });
            let mut camera = Camera::default();
            let mut draw = |visible| {
                view.navigator.update(visible);
                let output = ctx.run_ui(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        view.sidebar(
                            ui,
                            &mut camera,
                            Language::English,
                            crate::theme::NIGHT_PALETTE,
                        )
                    });
                });
                output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()=="Image navigator"))
            };
            assert!(!draw([-100., -100., 900., 500.]));
            assert!(draw([10., -100., 1010., 500.])); // panned, even though viewport is larger
            assert!(draw([200., 100., 600., 300.])); // zoomed in
            assert!(!draw([0., 0., 800., 400.]));
        }
    }

    #[test]
    fn switching_modes_preserves_ids_and_highlights_only_the_selected_instance() {
        let mut view = View::new(Raster {
            size: (4, 1),
            bands: None,
            detail: None,
            format: Format::Png,
            metadata: Metadata::default(),
            original: Some(Arc::new(Pixels {
                display: image::RgbaImage::from_pixel(4, 1, image::Rgba([1, 2, 3, 128])).into(),
                samples: Some(vec![0, 1, 256, 65535]),
            })),
        });
        assert_eq!(
            view.pixel(1, 0),
            Color32::from_rgba_unmultiplied(1, 2, 3, 128)
        );
        view.mode = Mode::Binary;
        assert_ne!(view.pixel(0, 0), view.pixel(1, 0));
        assert_eq!(view.pixel(1, 0), view.pixel(3, 0));
        view.mode = Mode::Class;
        assert_ne!(view.pixel(1, 0), view.pixel(2, 0));
        view.mode = Mode::Instance;
        view.selected = Some(65535);
        assert_eq!(view.pixel(3, 0), Color32::YELLOW);
        assert_eq!(view.pixel(2, 0), color(256));
        assert_eq!(view.data.original.as_ref().unwrap().id(3, 0, false), 65535);
        for mode in [Mode::Original, Mode::Binary, Mode::Class, Mode::Instance] {
            view.mode = mode;
            let preview = view.overview_pixels();
            assert_eq!(preview.size, [4, 1]);
            assert_eq!(
                preview.pixels,
                (0..4).map(|x| view.pixel(x, 0)).collect::<Vec<_>>()
            );
        }
    }
}
