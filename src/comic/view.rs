use super::{Band, Book, Bookmark, Page, animation, band_height};
use crate::{
    i18n::Language,
    interaction::{DisplayMode, PAGE_FRACTION, ViewAction, route_zoom},
    render,
    source::{Plan, Ticket, Worker},
    theme::{self, Palette, ToolbarIcon},
};
use eframe::egui::{self, Align2, Color32, FontId, Rect, TextureHandle, vec2};
use std::collections::{HashMap, HashSet};

mod navigation;
#[cfg(test)]
mod sidebar_tests;

const PREFETCH_BYTES: usize = 64 * 1024 * 1024;
const BANDS_PER_REQUEST: usize = 4;

#[derive(Clone, Copy, Default)]
struct Sizing {
    mode: DisplayMode,
    // Actual size and zooms starting there preserve each page's native width.
    native: bool,
    custom_px: f32,
}

impl Sizing {
    fn width(self, aspect: f64, native_width: f32, rect: Rect, dpi: f32) -> f32 {
        let fit_height = (f64::from(rect.height()) / aspect) as f32;
        match self.mode.resolve([1., aspect]) {
            DisplayMode::Width => rect.width(),
            DisplayMode::Fit => {
                rect.width().min(fit_height) * crate::interaction::FIT_FRACTION as f32
            }
            DisplayMode::Height => fit_height,
            DisplayMode::Actual => native_width / dpi,
            DisplayMode::Custom => self.custom_px / dpi,
            DisplayMode::Auto => unreachable!(),
        }
    }
}

#[derive(Clone, Copy)]
struct SavedView {
    sizing: Sizing,
    anchor: (usize, f32),
    offset_x: f32,
    reading_position: Option<(usize, f32)>,
}

pub struct Reader {
    pub book: Book,
    pub chapter: usize,
    pages: Vec<Page>,
    image_labels: Vec<String>,
    jump: Option<usize>,
    // Cumulative heights in units of the reading width.
    starts: Vec<f64>,
    native_width: f32,
    aspect: f64,
    textures: HashMap<Band, TextureHandle>,
    pending: Vec<Band>,
    navigator: navigation::ChapterNavigator,
    playback: animation::Playback,
    anchor: (usize, f32),
    width: f32,
    sizing: Sizing,
    before_actual: Option<SavedView>,
    reading_position: Option<(usize, f32)>,
    actions: Vec<ViewAction>,
    side_step: Option<isize>,
    canvas: Option<(Rect, egui::LayerId)>,
    #[cfg(target_os = "macos")]
    swipe: Option<super::swipe::Monitor>,
    #[cfg(any(windows, test))]
    navigation: super::windows_navigation::Navigation,
    offset_x: f32,
    pub info: bool,
    restore: Option<Bookmark>,
}

impl Reader {
    pub fn new(book: Book, restore: Option<Bookmark>) -> Self {
        let chapter = restore
            .as_ref()
            .and_then(|b| {
                book.chapters
                    .iter()
                    .position(|p| *p == book.root.join(&b.chapter))
            })
            .unwrap_or(0);
        Self {
            book,
            chapter,
            pages: vec![],
            image_labels: vec![],
            jump: None,
            starts: vec![],
            native_width: 0.,
            aspect: 0.,
            textures: HashMap::new(),
            pending: Vec::new(),
            navigator: Default::default(),
            playback: Default::default(),
            anchor: (0, 0.),
            width: 0.,
            sizing: Sizing::default(),
            before_actual: None,
            reading_position: None,
            actions: Vec::new(),
            side_step: None,
            canvas: None,
            #[cfg(target_os = "macos")]
            swipe: None,
            #[cfg(any(windows, test))]
            navigation: Default::default(),
            offset_x: 0.,
            info: false,
            restore,
        }
    }
    fn reset_navigation(&mut self) {
        self.side_step = None;
        #[cfg(any(windows, test))]
        {
            self.navigation = Default::default();
        }
        #[cfg(target_os = "macos")]
        {
            self.swipe = None;
        }
    }
    pub fn change(&mut self, index: usize) -> Plan {
        self.chapter = index;
        self.pages.clear();
        self.image_labels.clear();
        self.jump = None;
        self.canvas = None;
        self.before_actual = None;
        self.reading_position = None;
        self.offset_x = 0.;
        self.actions.clear();
        self.reset_navigation();
        self.textures.clear();
        self.pending.clear();
        self.navigator = Default::default();
        self.playback = Default::default();
        self.width = 0.;
        self.anchor = (0, 0.);
        Plan::Chapter(self.book.chapters[index].clone(), None)
    }
    pub fn install(&mut self, pages: Vec<Page>) {
        self.native_width = pages.iter().map(|p| p.size[0]).max().unwrap_or(1) as f32;
        // Compensated sum keeps the 3:1 boundary stable across many slices.
        self.aspect = 0.;
        let mut error = 0.;
        for page in &pages {
            let ratio = f64::from(page.size[1]) / f64::from(page.size[0]) - error;
            let sum = self.aspect + ratio;
            error = (sum - self.aspect) - ratio;
            self.aspect = sum;
        }
        if let Some(b) = self
            .restore
            .take()
            .filter(|b| self.book.root.join(&b.chapter) == self.book.chapters[self.chapter])
            && let Some(i) = pages
                .iter()
                .position(|p| p.path == self.book.chapters[self.chapter].join(&b.page))
        {
            self.anchor = (i, b.fraction.clamp(0., 1.));
            if matches!(
                self.sizing.mode.resolve([1., self.aspect]),
                DisplayMode::Fit | DisplayMode::Height
            ) {
                self.reading_position = Some(self.anchor);
                self.anchor = (0, 0.);
            }
        }
        if self.book.chapters.len() == 1 {
            let mut seen = HashSet::new();
            let mut duplicates = HashSet::new();
            for page in &pages {
                let name = page.path.file_name().unwrap_or_default();
                if !seen.insert(name) {
                    duplicates.insert(name);
                }
            }
            self.image_labels = pages
                .iter()
                .map(|page| {
                    let name = page.path.file_name().unwrap_or_default();
                    if duplicates.contains(name) {
                        page.path
                            .strip_prefix(&self.book.chapters[0])
                            .unwrap_or(&page.path)
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        name.to_string_lossy().into_owned()
                    }
                })
                .collect();
        }
        self.pages = pages;
        self.rebuild_starts();
    }

    fn rebuild_starts(&mut self) {
        self.starts.clear();
        self.starts.push(0.);
        for page in &self.pages {
            let width = if self.sizing.native {
                self.native_width
            } else {
                page.size[0] as f32
            };
            self.starts
                .push(self.starts.last().unwrap() + f64::from(page.size[1]) / f64::from(width));
        }
    }

    fn page_width(&self, i: usize) -> f32 {
        if self.sizing.native {
            self.width * (self.pages[i].size[0] as f32 / self.native_width)
        } else {
            self.width
        }
    }
    pub fn bookmark(&self) -> Option<Bookmark> {
        let (i, fraction) = self.reading_position.unwrap_or(self.anchor);
        let page = self.pages.get(i)?;
        Some(Bookmark {
            root: self.book.root.clone(),
            chapter: self.book.chapters[self.chapter]
                .strip_prefix(&self.book.root)
                .ok()?
                .into(),
            page: page
                .path
                .strip_prefix(&self.book.chapters[self.chapter])
                .ok()?
                .to_owned(),
            fraction,
        })
    }
    pub fn receive(
        &mut self,
        ctx: &egui::Context,
        band: Band,
        result: anyhow::Result<image::RgbaImage>,
    ) {
        self.pending.retain(|key| *key != band);
        match result {
            Ok(img) => {
                self.textures
                    .insert(band, render::texture(ctx, "comic page band", &img));
            }
            Err(_) if self.navigator.pending => {
                // A background preview failure must not disable the page in the reader.
                self.navigator.failed.insert(band);
            }
            Err(err) => self.pages[band.page].error = Some(crate::i18n::Text::image_error(err)),
        }
        if self.pending.is_empty() {
            self.navigator.pending = false;
        }
    }
    pub fn receive_gif(&mut self, ctx: &egui::Context, update: super::GifUpdate) {
        self.playback.pending = false;
        let Some((page, frame)) = update.0 else {
            return;
        };
        match frame {
            Ok(frame) => {
                self.playback.displayed(page, &frame);
                if frame.still {
                    self.pages[page].gif = false;
                }
                for (band, img) in frame.bands {
                    if let Some(texture) = self.textures.get_mut(&band)
                        && texture.size() == [img.width() as usize, img.height() as usize]
                    {
                        let pixels =
                            egui::ColorImage::from_rgba_unmultiplied(texture.size(), img.as_raw());
                        texture.set_partial([0, 0], pixels, egui::TextureOptions::LINEAR);
                    } else {
                        self.textures
                            .insert(band, render::texture(ctx, "comic GIF band", &img));
                    }
                }
            }
            Err(error) => self.pages[page].error = Some(crate::i18n::Text::image_error(error)),
        }
    }
    // Image jumps stay in this reader. Only chapter changes need the worker.
    pub fn controls(&mut self, ui: &mut egui::Ui, lang: Language, p: Palette) -> Option<usize> {
        let images = !self.image_labels.is_empty();
        let (current, count, prev, next) = if images {
            (
                self.anchor.0,
                self.image_labels.len(),
                lang.ui_text("上一张", "Previous image"),
                lang.ui_text("下一张", "Next image"),
            )
        } else {
            (
                self.chapter,
                self.book.chapters.len(),
                lang.ui_text("上一话", "Previous"),
                lang.ui_text("下一话", "Next"),
            )
        };
        let label = |i: usize| {
            if images {
                std::borrow::Cow::Borrowed(self.image_labels[i].as_str())
            } else {
                self.book.chapters[i]
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            }
        };
        let mut target = self
            .side_step
            .take()
            .and_then(|step| current.checked_add_signed(step))
            .filter(|&i| i < count);
        #[cfg(target_os = "macos")]
        if let Some(step) = self.swipe.as_ref().and_then(|s| s.take_step()) {
            target = current.checked_add_signed(step).filter(|&i| i < count);
        }
        #[cfg(any(windows, test))]
        if let Some(step) = self.navigation.take_step() {
            target = current.checked_add_signed(step).filter(|&i| i < count);
        }
        ui.colored_label(p.text_secondary, format!("{} / {}", current + 1, count));
        if ui
            .add_enabled_ui(current > 0, |ui| {
                theme::icon_button(ui, ToolbarIcon::Previous, prev, p, false)
            })
            .inner
            .clicked()
        {
            target = current.checked_sub(1);
        }
        let width = (ui.available_width() - 52.).clamp(50., 192.);
        let selected = label(current);
        let menu =
            theme::dropdown_button(ui, p, &selected, Some(width)).on_hover_text(selected.as_ref());
        egui::Popup::menu(&menu).width(280.).show(|ui| {
            ui.set_width(264.);
            egui::ScrollArea::vertical()
                .max_height(240.)
                .show_rows(ui, 26., count, |ui, rows| {
                    for i in rows {
                        let name = label(i);
                        let button =
                            egui::Button::selectable(i == current, name.as_ref()).truncate();
                        if ui
                            .add_sized([ui.available_width(), 26.], button)
                            .on_hover_text(name.as_ref())
                            .clicked()
                        {
                            target = Some(i);
                            ui.close();
                        }
                    }
                });
        });
        if ui
            .add_enabled_ui(current + 1 < count, |ui| {
                theme::icon_button(ui, ToolbarIcon::Next, next, p, false)
            })
            .inner
            .clicked()
        {
            target = Some(current + 1);
        }
        if images {
            if target.is_some() {
                self.jump = target;
            }
            None
        } else {
            target.filter(|&i| i != current)
        }
    }
    pub fn display_mode(&self) -> DisplayMode {
        self.sizing.mode
    }
    pub fn auto_resolved_mode(&self) -> Option<DisplayMode> {
        (!self.pages.is_empty()).then(|| DisplayMode::Auto.resolve([1., self.aspect]))
    }
    pub fn action(&mut self, action: ViewAction) {
        if !self.pages.is_empty() {
            self.actions.push(action);
        }
    }
    pub fn scale(&self, pixels_per_point: f32) -> Option<f32> {
        let page = self.pages.get(self.anchor.0)?;
        Some(self.page_width(self.anchor.0) * pixels_per_point / page.size[0] as f32)
    }
    pub fn details(&mut self, ui: &mut egui::Ui, lang: Language, p: Palette) {
        if let Some(page) = self.pages.get(self.anchor.0) {
            theme::section_title(ui, p, lang.ui_text("当前图片", "Current page"));
            ui.label(
                egui::RichText::new(format!("{} / {}", self.anchor.0 + 1, self.pages.len()))
                    .size(20.)
                    .color(p.text_primary),
            );
            theme::section_divider(ui, p);
            theme::kv_wrapped(
                ui,
                p,
                lang.ui_text("文件名", "File name"),
                &page.path.file_name().unwrap_or_default().to_string_lossy(),
            );
            theme::kv_row(
                ui,
                p,
                lang.ui_text("图像尺寸", "Dimensions"),
                format!("{} × {} px", page.size[0], page.size[1]),
            );
            self.show_navigation(ui, lang, p);
        }
    }
    fn page_at(&self, y: f64) -> usize {
        self.starts
            .partition_point(|s| *s <= y)
            .saturating_sub(1)
            .min(self.pages.len() - 1)
    }

    // Both canvases project these same band edges. Coordinates are in reading
    // widths, with native-width pages centered in the chapter.
    fn page_bands(
        &self,
        i: usize,
        low: f64,
        high: f64,
    ) -> impl Iterator<Item = (Band, [f64; 4], usize)> {
        let [pw, ph] = self.pages[i].size;
        let step = band_height(pw);
        let width = f64::from(self.page_width(i)) / f64::from(self.width);
        let left = (1. - width) * 0.5;
        let scale = width / f64::from(pw);
        let top = self.starts[i];
        let end = self.starts[i + 1];
        let band_at = |y: f64| (((y - top) / scale) as u32 / step).min((ph - 1) / step);
        (band_at(low)..=band_at(high)).map(move |index| {
            let y = index * step;
            let y2 = y.saturating_add(step).min(ph);
            let start = top + f64::from(y) * scale;
            let stop = if y2 == ph {
                end
            } else {
                top + f64::from(y2) * scale
            };
            let bytes = pw.min(2048) as usize * (y2 - y) as usize * 4;
            (
                Band { page: i, index },
                [left, start, left + width, stop],
                bytes,
            )
        })
    }
    pub fn route_wheel(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some((rect, layer)) = self.canvas else {
            return;
        };
        route_zoom(ctx, input, rect, layer);
        // Pinches and modified wheels cancel even a partially completed swipe.
        if !input.focused
            || input
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Zoom(_)))
        {
            self.reset_navigation();
            return;
        }
        let multiple = self.book.chapters.len() > 1;
        if multiple {
            for event in &input.events {
                if let egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } = event
                    && rect.contains(*pos)
                    && ctx.layer_id_at(*pos) == Some(layer)
                {
                    match button {
                        egui::PointerButton::Extra1 => self.side_step = Some(-1),
                        egui::PointerButton::Extra2 => self.side_step = Some(1),
                        _ => {}
                    }
                }
            }
        }
        #[cfg(any(windows, test))]
        self.navigation.route(
            ctx,
            input,
            rect,
            layer,
            self.width <= rect.width(),
            multiple && self.side_step.is_none(),
        );
    }

    fn prepare_view(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
    ) -> (egui::ScrollArea, egui::Vec2, f32) {
        let dpi = ui.ctx().pixels_per_point();
        let previous = self
            .canvas
            .replace((rect, ui.layer_id()))
            .map_or(rect, |c| c.0);
        let jump = self.jump.take();
        let target = self.navigator.target.take().filter(|_| jump.is_none());
        if let Some(i) = jump {
            // A page jump needs a scrollable strip when the whole chapter fits.
            if matches!(
                self.sizing.mode.resolve([1., self.aspect]),
                DisplayMode::Fit | DisplayMode::Height
            ) {
                self.actions.push(ViewAction::Mode(DisplayMode::Width));
            }
            self.reading_position = None;
            self.anchor = (i, 0.);
            self.before_actual = None;
        }
        let double_click = ui
            .ctx()
            .read_response(ui.id().with("comic canvas"))
            .filter(|r| r.double_clicked())
            .and_then(|r| r.interact_pointer_pos());
        let mut focus = None;
        let mut movement = egui::Vec2::ZERO;
        let mut center_x = self.width == 0.;
        let mut seek = None;
        let mut page_step = 0.;
        let mut reposition = jump.is_some()
            || target.is_some()
            || !self.actions.is_empty()
            || previous.size() != rect.size();
        let native = self.sizing.native;
        let old_margin = (previous.size()
            - vec2(
                self.width,
                (*self.starts.last().unwrap() * f64::from(self.width)) as f32,
            ))
        .max(egui::Vec2::ZERO)
            * 0.5;
        let mut clicked = None;
        if let Some(point) = double_click
            && self.width > 0.
        {
            reposition = true;
            if self.sizing.mode == DisplayMode::Actual {
                if let Some(saved) = self.before_actual.take() {
                    self.sizing = saved.sizing;
                    self.anchor = saved.anchor;
                    self.offset_x = saved.offset_x;
                    self.reading_position = saved.reading_position;
                } else {
                    self.sizing = Sizing::default();
                }
            } else {
                let local = point - rect.min;
                let (page, fraction) = self.anchor;
                let top = self.starts[page]
                    + (self.starts[page + 1] - self.starts[page]) * f64::from(fraction);
                let y = top + f64::from((local.y - old_margin.y) / self.width);
                let i = self.page_at(y);
                let fraction = (y - self.starts[i]) / (self.starts[i + 1] - self.starts[i]);
                let x = (self.offset_x + local.x - old_margin.x - self.width * 0.5)
                    / self.page_width(i);
                clicked = Some((i, fraction, x));
                focus = Some(local);
                self.actions.push(ViewAction::Mode(DisplayMode::Actual));
            }
        } else if ui.rect_contains_pointer(rect)
            && let Some((point, factor)) = ui.input(|i| {
                let factor = i.zoom_delta();
                i.pointer
                    .hover_pos()
                    .filter(|_| factor != 1.)
                    .map(|p| (p, factor))
            })
        {
            focus = Some(point - rect.min);
            self.actions.push(ViewAction::Zoom(factor));
        }
        for action in self.actions.drain(..) {
            match action {
                ViewAction::Mode(mode) => {
                    if mode == DisplayMode::Custom {
                        continue;
                    }
                    if mode == DisplayMode::Actual && self.sizing.mode != mode {
                        self.before_actual = Some(SavedView {
                            sizing: self.sizing,
                            anchor: self.anchor,
                            offset_x: self.offset_x,
                            reading_position: self.reading_position,
                        });
                    } else if mode != DisplayMode::Actual {
                        self.before_actual = None;
                    }
                    self.sizing.mode = mode;
                    self.sizing.native = mode == DisplayMode::Actual;
                    // Looking at the entire chapter should not overwrite the bookmark.
                    if matches!(
                        mode.resolve([1., self.aspect]),
                        DisplayMode::Fit | DisplayMode::Height
                    ) {
                        self.reading_position.get_or_insert(self.anchor);
                        self.anchor = (0, 0.);
                    } else if let Some(position) = self.reading_position.take()
                        && clicked.is_none()
                    {
                        self.anchor = position;
                    }
                    center_x = true;
                }
                ViewAction::Zoom(factor) => {
                    let width = self.sizing.width(self.aspect, self.native_width, rect, dpi);
                    self.reading_position = None;
                    self.sizing.mode = DisplayMode::Custom;
                    self.sizing.custom_px = (width * dpi * factor).clamp(1., 262144.);
                    self.before_actual = None;
                    center_x = true;
                }
                ViewAction::Pan(delta) => movement -= delta,
                ViewAction::Page(direction) => page_step += direction * PAGE_FRACTION,
                ViewAction::Home => seek = Some(0.),
                ViewAction::End => seek = Some(1.),
            }
        }
        let width = self.sizing.width(self.aspect, self.native_width, rect, dpi);
        if self.sizing.native != native {
            self.rebuild_starts();
        }
        let height = (*self.starts.last().unwrap() * f64::from(width)) as f32;
        let resolved = self.sizing.mode.resolve([1., self.aspect]);
        let overview = matches!(resolved, DisplayMode::Fit | DisplayMode::Height);
        // Keep an explicitly selected short final image at the top. End always
        // goes to the true bottom of the chapter, without a trailing blank strip.
        let (i, fraction) = self.anchor;
        let w = f64::from(width);
        let mut extent = if overview {
            height.min(rect.height())
        } else {
            height
        };
        if !overview && !self.image_labels.is_empty() && i > 0 && seek.is_none() && target.is_none()
        {
            extent = extent.max((self.starts[i] * w) as f32 + rect.height());
        }
        let size = vec2(width, extent);
        let margin = (rect.size() - size).max(egui::Vec2::ZERO) * 0.5;
        let max_offset = (size - rect.size()).max(egui::Vec2::ZERO);
        let axis = usize::from(max_offset.x == 0. || (max_offset.y > 0.01 && height >= width));
        movement[axis] += page_step * rect.size()[axis];
        let mut source = egui::scroll_area::ScrollSource::ALL;
        if ui.input(|i| {
            use egui::PointerButton::{Extra1, Extra2, Secondary};
            [Secondary, Extra1, Extra2]
                .into_iter()
                .any(|b| i.pointer.button_down(b) || i.pointer.button_released(b))
        }) {
            source.drag = egui::scroll_area::DragScroll::Never;
        }
        let mut area = egui::ScrollArea::new([width > rect.width(), true])
            .id_salt(("comic", &self.book.root, self.chapter))
            .auto_shrink([false; 2])
            .scroll_source(source);
        if reposition || width != self.width {
            let top = self.starts[i] + (self.starts[i + 1] - self.starts[i]) * f64::from(fraction);
            let mut offset = vec2(self.offset_x, (top * w) as f32);
            if let Some(local) = focus
                && self.width > 0.
            {
                if let Some((page, fraction, x)) = clicked {
                    let y =
                        self.starts[page] + fraction * (self.starts[page + 1] - self.starts[page]);
                    offset = vec2(
                        width * 0.5 + x * self.pages[page].size[0] as f32 / dpi,
                        (y * w) as f32,
                    ) + margin
                        - local;
                } else {
                    let ratio = width / self.width;
                    offset.x *= ratio;
                    offset += (local - old_margin) * ratio - local + margin;
                }
            } else if self.sizing.mode == DisplayMode::Auto
                && resolved == DisplayMode::Height
                && center_x
            {
                offset.x = 0.;
            } else if center_x {
                offset.x = max_offset.x * 0.5;
            }
            if let Some([x, y]) = target {
                // The navigator uses units of reading width, just like starts.
                offset = vec2((x * w) as f32, (y * w) as f32) + margin - rect.size() * 0.5;
            }
            if let Some(edge) = seek {
                offset[axis] = max_offset[axis] * edge;
            }
            area = area.scroll_offset((offset + movement).clamp(egui::Vec2::ZERO, max_offset));
        }
        self.width = width;
        (area, margin, extent)
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        worker: &Worker,
        ticket: &mut Ticket,
    ) {
        if self.pages.is_empty() {
            return;
        }
        ui.spacing_mut().scroll.floating = true;
        let rect = ui.available_rect_before_wrap();
        if !rect.is_positive() {
            return;
        }
        let old_view = (self.width, self.sizing.mode, self.anchor.0);
        let (area, margin, extent) = self.prepare_view(ui, rect);
        let width = self.width;
        #[cfg(target_os = "macos")]
        if width <= rect.width()
            && self.book.chapters.len() > 1
            && ui.input(|i| i.zoom_delta() == 1.)
        {
            let canvas = (rect, ui.layer_id());
            if let Some(swipe) = &self.swipe {
                swipe.set_canvas(canvas);
            } else {
                self.swipe = super::swipe::Monitor::new(ui.ctx(), canvas);
            }
        } else {
            self.swipe = None;
        }
        let w = f64::from(width);
        let total = (self.starts.last().unwrap() * w) as f32;
        // A full chapter may expose hundreds of bands at once. Request small
        // textures from the worker and upgrade them as the reader zooms in.
        let limit = ((width * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(16., 2048.) as u32)
            .next_power_of_two();
        let bottom = (extent - rect.height()).max(0.);
        let canvas_id = ui.id().with("comic canvas");
        let out = area.show_viewport(ui, |ui, viewport| {
            // A click target above the drag surface but below both scrollbars.
            ui.interact(rect, canvas_id, egui::Sense::click());
            let origin = ui.min_rect().min + margin;
            let viewport = viewport.translate(-margin);
            ui.set_min_size(vec2(width, extent));
            let low = f64::from((viewport.top() - viewport.height()).max(0.)) / w;
            let high = f64::from((viewport.bottom() + 2. * viewport.height()).min(total)) / w;
            let mut candidates = Vec::new();
            let mut pending_visible = false;
            for i in self.page_at(low)..=self.page_at(high) {
                let page = &self.pages[i];
                if let Some(err) = &page.error {
                    let top = (self.starts[i] * w) as f32;
                    let end = (self.starts[i + 1] * w) as f32;
                    let y = top.max(viewport.top());
                    if y < end.min(viewport.bottom()) {
                        ui.painter().text(
                            origin + vec2(8., y + 4.),
                            Align2::LEFT_TOP,
                            format!(
                                "{} · {}",
                                page.path.file_name().unwrap_or_default().to_string_lossy(),
                                lang.display(err.get(lang))
                            ),
                            FontId::proportional(14.),
                            Color32::GRAY,
                        );
                    }
                    continue;
                }
                for (band, [left, start, right, stop], bytes) in self.page_bands(i, low, high) {
                    let start = (start * w) as f32;
                    let stop = (stop * w) as f32;
                    let visible = start < viewport.bottom() && stop > viewport.top();
                    if visible && let Some(texture) = self.textures.get(&band) {
                        let rect = Rect::from_min_max(
                            origin + vec2((left * w) as f32, start),
                            origin + vec2((right * w) as f32, stop),
                        );
                        render::paint_texture(ui.painter(), texture, rect);
                    }
                    pending_visible |= visible && self.pending.first() == Some(&band);
                    // Give downward reading more lookahead while keeping nearby bands above.
                    let distance = if visible {
                        start - viewport.top()
                    } else {
                        (start - viewport.bottom()).max(2. * (viewport.top() - stop))
                    };
                    candidates.push((!visible, distance, band, bytes));
                }
            }
            candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let mut keep = HashSet::new();
            let mut next = Vec::new();
            let mut budget = PREFETCH_BYTES;
            let mut missing_visible = false;
            let mut gifs = animation::Visible::default();
            for (offscreen, _, band, bytes) in candidates {
                if self.pages[band.page].gif {
                    // Never prefetch animation canvases. Keep just the bands
                    // currently on screen, or use a still if over budget.
                    if offscreen {
                        continue;
                    }
                    if gifs.admit(band, self.pages[band.page].size) {
                        keep.insert(band);
                        continue;
                    }
                }
                if offscreen {
                    if bytes > budget {
                        continue;
                    }
                    budget -= bytes;
                }
                keep.insert(band);
                let page = &self.pages[band.page];
                // This includes GIFs shown as stills when the player budget is full.
                let needs_texture = self
                    .textures
                    .get(&band)
                    .is_none_or(|texture| texture.size()[0] < page.size[0].min(limit) as usize);
                if needs_texture && next.len() < BANDS_PER_REQUEST {
                    missing_visible |= !offscreen;
                    next.push(band);
                }
            }
            let (preview, preview_limit) = self.preview_bands(&mut keep);
            self.textures.retain(|k, _| keep.contains(k));
            if self.playback.pending {
                return;
            }
            // Preview work shares the reader's cancellable worker. Never leave
            // a frame, a visible band or ordinary prefetch behind it.
            if (self.pending.is_empty() || self.navigator.pending)
                && (!missing_visible || self.playback.needs_release(&gifs))
                && let Some(request) = self.playback.plan(ui.ctx(), &self.pages, gifs, |b| {
                    self.textures.get(b).is_some_and(|t| {
                        t.size()[0] >= self.pages[b.page].size[0].min(2048) as usize
                    })
                })
            {
                self.pending.clear();
                self.navigator.pending = false;
                *ticket = worker.plan(Plan::ComicGif(request));
                return;
            }
            let (next, limit, preview_only) = if !next.is_empty() {
                (next, limit, false)
            } else {
                (preview, preview_limit, true)
            };
            if next.is_empty() && self.navigator.pending {
                // The preview was hidden or scrolled out while decoding.
                *ticket = worker.plan(Plan::Idle);
                self.pending.clear();
                self.navigator.pending = false;
            }
            if !next.is_empty()
                && self.pending.first().is_none_or(|key| {
                    !keep.contains(key)
                        || (missing_visible && !pending_visible)
                        || (self.navigator.pending && !preview_only)
                })
            {
                *ticket = worker.plan(Plan::Bands(
                    next.iter()
                        .map(|&band| {
                            let page = &self.pages[band.page];
                            (band, page.path.clone(), page.size)
                        })
                        .collect(),
                    limit,
                ));
                self.pending = next;
                self.navigator.pending = preview_only;
            }
        });
        self.update_navigation(ui.ctx(), out.state.offset, margin, rect.size());
        self.offset_x = out.state.offset.x;
        let at = f64::from(out.state.offset.y.clamp(0., bottom)) / w;
        // egui stores offsets as f32, so an exact boundary can round down.
        let i = self.page_at(if at == 0. { 0. } else { at + 0.5 / w });
        self.anchor = (
            i,
            ((at - self.starts[i]) / (self.starts[i + 1] - self.starts[i])).clamp(0., 1.) as f32,
        );
        if old_view != (self.width, self.sizing.mode, self.anchor.0) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comic::Session;

    fn strip(
        sizes: &[[u32; 2]],
    ) -> (
        Reader,
        impl FnMut(&mut Reader, Vec<egui::Event>) -> egui::FullOutput,
    ) {
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        let mut reader = Reader::new(
            Book {
                root: "chapter".into(),
                chapters: vec!["chapter".into()],
            },
            None,
        );
        reader.install(
            sizes
                .iter()
                .enumerate()
                .map(|(i, &size)| Page {
                    path: format!("chapter/{i}.png").into(),
                    size,
                    gif: false,
                    error: None,
                })
                .collect(),
        );
        let mut time = 0.;
        let mut frame = move |reader: &mut Reader, events| {
            time += 0.1;
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 400.))),
                time: Some(time),
                events,
                ..Default::default()
            };
            reader.route_wheel(&ctx, &mut input);
            ctx.run_ui(input, |root| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(root, |ui| {
                        reader.show(ui, Language::English, &worker, &mut ticket)
                    });
            })
        };
        frame(&mut reader, vec![]);
        (reader, frame)
    }

    #[test]
    fn chapter_matches_unsplit_image_in_all_five_modes() -> anyhow::Result<()> {
        use std::io::{Cursor, Write};
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("split");
        std::fs::create_dir(&folder)?;
        let archive = temp.path().join("split.cbz");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
        for (i, h) in [30, 100, 70, 160].into_iter().enumerate() {
            let mut buf = Cursor::new(Vec::new());
            image::RgbImage::new(120, h).write_to(&mut buf, image::ImageFormat::Png)?;
            let name = format!("{i}.png");
            std::fs::write(folder.join(&name), buf.get_ref())?;
            writer.start_file(name, zip::write::SimpleFileOptions::default())?;
            writer.write_all(buf.get_ref())?;
        }
        writer.finish()?;
        for path in [folder, archive] {
            let pages = crate::comic::Decoder::default().pages(&path, || false)?;
            assert_eq!(pages.len(), 4);
            let sizes = pages.iter().map(|p| p.size).collect::<Vec<_>>();
            let (mut reader, mut frame) = strip(&sizes);
            let mut camera = crate::render::Camera::default();
            for (mode, _) in crate::interaction::DISPLAY_MODES {
                let action = ViewAction::Mode(mode);
                reader.action(action);
                frame(&mut reader, vec![]);
                camera.action(action);
                camera.layout(reader.canvas.unwrap().0, [120., 360.], 1., true);
                assert!(
                    (reader.width - camera.pixel_scale() as f32 * 120.).abs() < 0.001,
                    "{mode:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn auto_uses_combined_aspect_and_opens_wide_chapters_at_left() {
        for (sizes, expected) in [
            (vec![[600, 200], [600, 400]], 384.),
            (vec![[600, 100], [600, 100]], 1200.),
            (vec![[600, 600]; 3], 400.),
            (vec![[600, 60]; 30], 400.),
        ] {
            let (reader, _) = strip(&sizes);
            assert!((reader.width - expected).abs() < 0.001);
            assert_eq!(reader.offset_x, 0.);
        }
    }

    #[test]
    fn overview_double_click_targets_native_pixels_of_mixed_width_page() {
        let (mut reader, mut frame) = strip(&[[1200, 1200], [600, 1200], [300, 300]]);
        reader.action(ViewAction::Mode(DisplayMode::Height));
        let pos = egui::pos2(220., 200.);
        frame(&mut reader, vec![egui::Event::PointerMoved(pos)]);
        let double =
            |reader: &mut Reader,
             frame: &mut dyn FnMut(&mut Reader, Vec<egui::Event>) -> egui::FullOutput| {
                for _ in 0..2 {
                    frame(
                        reader,
                        [true, false]
                            .map(|pressed| egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            })
                            .into(),
                    );
                }
            };
        double(&mut reader, &mut frame);
        assert_eq!(reader.anchor.0, 1);
        assert!((reader.anchor.1 - 1. / 3.).abs() < 0.001);
        assert!((reader.offset_x - 500.).abs() < 0.01);
        for _ in 0..5 {
            frame(&mut reader, vec![]);
        }
        double(&mut reader, &mut frame);
        assert_eq!(reader.display_mode(), DisplayMode::Height);
        assert_eq!(reader.width, 100.);
        assert_eq!(reader.anchor, (0, 0.));
    }

    #[test]
    fn overview_keeps_bookmark_and_page_jump_resumes_reading() {
        let (mut reader, mut frame) = strip(&[[1200, 3476]; 18]);
        reader.jump = Some(4);
        frame(&mut reader, vec![]);
        let saved = reader.bookmark().unwrap();
        for mode in [DisplayMode::Height, DisplayMode::Fit, DisplayMode::Width] {
            reader.action(ViewAction::Mode(mode));
            frame(&mut reader, vec![]);
            assert_eq!(reader.bookmark().unwrap().page, saved.page);
        }
        assert_eq!(reader.anchor.0, 4);
        reader.action(ViewAction::Mode(DisplayMode::Height));
        frame(&mut reader, vec![]);
        assert!((reader.width * 3476. / 1200. * 18. - 400.).abs() < 0.001);
        reader.jump = Some(9);
        frame(&mut reader, vec![]);
        assert_eq!(reader.sizing.mode, DisplayMode::Width);
        assert_eq!(reader.anchor.0, 9);
    }

    #[test]
    fn page_modes_and_keyboard_navigation_use_reading_viewport() {
        let (mut reader, mut frame) = strip(&[[100, 300], [600, 300], [120, 960]]);
        let mut apply = |reader: &mut Reader, action| {
            reader.action(action);
            frame(reader, vec![]);
        };
        assert_eq!(reader.display_mode(), DisplayMode::Auto);
        assert_eq!(reader.width, 400.);
        apply(&mut reader, ViewAction::Page(1.));
        assert!((reader.anchor.1 - 0.3).abs() < 1e-5);
        apply(&mut reader, ViewAction::Pan(vec2(0., -940.)));
        assert_eq!(reader.anchor.0, 1);
        for (mode, fraction) in [(DisplayMode::Fit, 0.96), (DisplayMode::Height, 1.)] {
            apply(&mut reader, ViewAction::Mode(mode));
            assert!((reader.width * 11.5 - 400. * fraction).abs() < 0.001);
            assert_eq!(reader.anchor, (0, 0.));
            apply(&mut reader, ViewAction::Page(1.));
            assert_eq!(reader.anchor, (0, 0.));
        }
        apply(&mut reader, ViewAction::Mode(DisplayMode::Actual));
        assert_eq!(reader.width, 600.);
        assert_eq!(reader.offset_x, 100.);
        assert_eq!(reader.page_width(0), 100.);
        assert_eq!(reader.page_width(2), 120.);
        assert_eq!(reader.scale(1.), Some(1.));
        apply(&mut reader, ViewAction::Mode(DisplayMode::Width));
        assert_eq!(reader.width, 400.);
        apply(&mut reader, ViewAction::End);
        assert_eq!(reader.anchor, (2, 0.875));
        apply(&mut reader, ViewAction::Page(1.));
        assert_eq!(reader.anchor, (2, 0.875));
        apply(&mut reader, ViewAction::Home);
        apply(&mut reader, ViewAction::Page(-1.));
        assert_eq!(reader.anchor, (0, 0.));
    }

    #[test]
    fn double_click_toggles_actual_pixels_and_restores_custom_position() {
        let (mut reader, mut frame) = strip(&[[1200, 3600]]);
        let p = egui::pos2(120., 200.);
        let click = || {
            [true, false]
                .map(|pressed| egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec()
        };
        reader.action(ViewAction::Zoom(1.5));
        reader.action(ViewAction::Pan(vec2(-50., -300.)));
        frame(&mut reader, vec![egui::Event::PointerMoved(p)]);
        let before = (reader.anchor, reader.offset_x);
        frame(&mut reader, click());
        frame(&mut reader, click());
        assert_eq!(reader.display_mode(), DisplayMode::Actual);
        assert_eq!(reader.width, 1200.);
        assert!((reader.offset_x - 420.).abs() < 0.01);
        assert!((reader.anchor.1 * 3600. - 800.).abs() < 0.01);
        reader.action(ViewAction::Page(1.));
        for _ in 0..5 {
            frame(&mut reader, vec![]);
        }
        frame(&mut reader, click());
        frame(&mut reader, click());
        assert_eq!(reader.display_mode(), DisplayMode::Custom);
        assert_eq!(reader.width, 600.);
        assert_eq!((reader.anchor, reader.offset_x), before);
    }

    #[test]
    fn comic_drags_with_primary_and_middle_buttons() {
        use egui::PointerButton::{Middle, Primary, Secondary};
        for button in [Primary, Middle, Secondary] {
            let (mut reader, mut frame) = strip(&[[800, 2400]]);
            let pos = egui::pos2(180., 180.);
            reader.action(ViewAction::Mode(DisplayMode::Actual));
            frame(&mut reader, vec![egui::Event::PointerMoved(pos)]);
            frame(
                &mut reader,
                vec![egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                &mut reader,
                vec![egui::Event::PointerMoved(pos - vec2(40., 60.))],
            );
            let (x, y) = if button == Secondary {
                (200., 0.)
            } else {
                (240., 60.)
            };
            assert!((reader.offset_x - x).abs() < 0.01, "{button:?}");
            assert!((reader.anchor.1 * 2400. - y).abs() < 0.01, "{button:?}");
        }
    }

    #[test]
    fn double_clicking_a_scrollbar_does_not_zoom() {
        let (mut reader, mut frame) = strip(&[[800, 2400]]);
        let pos = egui::pos2(396., 80.);
        for _ in 0..4 {
            frame(&mut reader, vec![egui::Event::PointerMoved(pos)]);
        }
        for _ in 0..2 {
            frame(
                &mut reader,
                [true, false]
                    .map(|pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec(),
            );
        }
        assert_eq!(reader.display_mode(), DisplayMode::Auto);
    }

    #[test]
    fn mixed_archive_chapters_restore_nested_long_page() -> anyhow::Result<()> {
        use std::{
            fs,
            io::{Cursor, Write},
        };
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let folder = root.join("第1话");
        fs::create_dir(&folder)?;
        let img = image::RgbImage::new(8, 2048);
        img.save(folder.join("1.png"))?;
        let mut bytes = Cursor::new(Vec::new());
        img.write_to(&mut bytes, image::ImageFormat::Png)?;
        let chapter = root.join("第2话.CBZ");
        let mut writer = zip::ZipWriter::new(fs::File::create(&chapter)?);
        for name in ["part10/1.png", "part2/1.png", "__MACOSX/1.png"] {
            writer.start_file(name, zip::write::SimpleFileOptions::default())?;
            writer.write_all(bytes.get_ref())?;
        }
        writer.finish()?;
        let last = root.join("第10话.zip");
        fs::copy(&chapter, &last)?;
        let mixed = Book::scan(&root, &|| false)?.unwrap();
        assert_eq!(mixed.chapters, [folder, chapter.clone(), last]);
        let standalone = Book {
            root: chapter.clone(),
            chapters: vec![chapter.clone()],
        };
        for book in [mixed, standalone] {
            let mut decoder = crate::comic::Decoder::default();
            let pages = decoder.pages(&chapter, || false)?;
            assert_eq!(pages.len(), 2);
            assert_eq!(pages[0].path, chapter.join("part2/1.png"));
            assert_eq!(
                decoder.band(&pages[1].path, pages[1].size, 4)?.dimensions(),
                (8, 8)
            );
            let mut reader = Reader::new(book, None);
            reader.chapter = reader
                .book
                .chapters
                .iter()
                .position(|p| p == &chapter)
                .unwrap();
            reader.install(pages);
            if reader.book.chapters.len() == 1 {
                assert_eq!(
                    reader.image_labels,
                    [chapter.join("part2/1.png"), chapter.join("part10/1.png")].map(|p| p
                        .strip_prefix(&chapter)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned())
                );
            } else {
                assert!(reader.image_labels.is_empty());
            }
            reader.anchor = (1, 0.625);
            let bookmark = reader.bookmark().unwrap();
            assert_eq!(bookmark.page, std::path::Path::new("part10/1.png"));
            let mut session = Session::default();
            let file = root.join("session.toml");
            session.record(bookmark);
            session.save(&file)?;
            let restored = Session::load(&file)?.bookmark(&reader.book.root).cloned();
            let mut reopened = Reader::new(reader.book, restored);
            reopened.install(decoder.pages(&chapter, || false)?);
            assert_eq!(reopened.anchor, (1, 0.625));
        }
        Ok(())
    }

    #[test]
    fn resume_after_relaunch_and_resize_and_keep_manual_bookmark() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("漫画");
        let chapter = root.join("第2话");
        std::fs::create_dir_all(&chapter)?;
        let first = root.join("第1话");
        std::fs::create_dir_all(&first)?;
        image::RgbImage::new(2, 2).save(first.join("cover.png"))?;
        let sample = image::RgbImage::new(16, 10000);
        for file in ["1.png", "2.png"] {
            sample.save(chapter.join(file))?;
        }
        let book = Book::scan(&root, &|| false)?.unwrap();
        let bookmark = Bookmark {
            root: book.root.clone(),
            chapter: "第2话".into(),
            page: "2.png".into(),
            fraction: 0.37,
        };
        let file = tmp.path().join("state/session.toml");
        let mut session = Session::default();
        session.record(bookmark.clone());
        session.save(&file)?;
        let mut session = Session::load(&file)?;
        let root = session.active.as_ref().unwrap();
        let book = Book::scan(root, &|| false)?.unwrap();
        let mut reader = Reader::new(book, session.bookmark(root).cloned());
        assert_eq!(reader.chapter, 1);
        sample.save(chapter.join("0.png"))?;
        reader.install(crate::comic::Decoder::default().pages(&chapter, || false)?);
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        for (step, width) in [400., 650., 650., 650., 650., 650.].into_iter().enumerate() {
            let expected = match step {
                2 => {
                    reader.action(ViewAction::Mode(DisplayMode::Actual));
                    Some(1.)
                }
                3 => {
                    reader.action(ViewAction::Zoom(1.25));
                    Some(1.25)
                }
                4 => {
                    reader.action(ViewAction::Zoom(0.8));
                    Some(1.)
                }
                5 => {
                    reader.action(ViewAction::Mode(DisplayMode::Width));
                    None
                }
                _ => None,
            };
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 600.))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    reader.show(ui, Language::English, &worker, &mut ticket)
                });
            });
            if let Some(expected) = expected {
                assert_eq!(reader.scale(ctx.pixels_per_point()), Some(expected));
            } else {
                assert!(reader.width > width - 32.);
            }
            let current = reader.bookmark().unwrap();
            assert_eq!(current.page, bookmark.page);
            assert!((current.fraction - bookmark.fraction).abs() < 0.0001);
        }
        assert!(!session.close(&tmp.path().join("unrelated")));
        assert!(session.close(&bookmark.root));
        session.save(&file)?;
        let closed = Session::load(&file)?;
        assert!(closed.active.is_none());
        assert_eq!(closed.bookmark(&bookmark.root), Some(&bookmark));
        Ok(())
    }

    #[test]
    fn windows_canvas_routes_side_buttons_and_pans_to_edge() {
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        let mut reader = Reader::new(
            Book {
                root: "comic".into(),
                chapters: vec!["a".into(), "b".into(), "c".into()],
            },
            None,
        );
        reader.chapter = 1;
        reader.install(vec![Page {
            path: "page".into(),
            size: [900, 1200],
            gif: false,
            error: None,
        }]);
        reader.action(ViewAction::Mode(DisplayMode::Actual));
        let pos = egui::pos2(160., 160.);
        let mut frame = |reader: &mut Reader, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 400.))),
                events,
                ..Default::default()
            };
            reader.route_wheel(&ctx, &mut input);
            let mut target = None;
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    target = reader.controls(ui, Language::English, theme::NIGHT_PALETTE);
                    reader.show(ui, Language::English, &worker, &mut ticket);
                });
            });
            target
        };
        frame(&mut reader, vec![egui::Event::PointerMoved(pos)]);
        for (button, expected) in [
            (egui::PointerButton::Extra2, 2),
            (egui::PointerButton::Extra1, 0),
        ] {
            for pressed in [true, false] {
                let event = egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                assert_eq!(frame(&mut reader, vec![event]), pressed.then_some(expected));
            }
        }
        let start = reader.offset_x;
        let pan = || egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(-10., 0.),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..12 {
            assert_eq!(frame(&mut reader, vec![pan()]), None);
        }
        assert!(reader.offset_x > start);
        assert!((reader.offset_x - (reader.width - reader.canvas.unwrap().0.width())).abs() < 1.);
        std::thread::sleep(std::time::Duration::from_millis(180));
        assert_eq!(frame(&mut reader, vec![]), None);

        reader.action(ViewAction::Mode(DisplayMode::Width));
        frame(&mut reader, vec![]);
        // Interrupt a pending swipe with a pinch. The trailing horizontal deltas
        // in the same frame must not switch chapters either.
        assert_eq!(frame(&mut reader, vec![pan()]), None);
        assert_eq!(
            frame(&mut reader, vec![egui::Event::Zoom(0.9), pan()]),
            None
        );
        std::thread::sleep(std::time::Duration::from_millis(180));
        assert_eq!(frame(&mut reader, vec![]), None);
        assert_eq!(frame(&mut reader, vec![pan()]), None);
        std::thread::sleep(std::time::Duration::from_millis(180));
        // The Windows user may have reversed their touchpad direction.
        assert!(matches!(frame(&mut reader, vec![]), Some(0 | 2)));
        assert_eq!(frame(&mut reader, vec![]), None);
    }

    #[test]
    fn wheel_scrolls_and_shift_wheel_zooms_at_pointer() {
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        let mut reader = Reader::new(
            Book {
                root: "comic".into(),
                chapters: vec!["chapter".into()],
            },
            None,
        );
        reader.install(vec![Page {
            path: "page.png".into(),
            size: [100, 2000],
            gif: false,
            error: None,
        }]);
        let pos = egui::pos2(142., 150.);
        let frame = |reader: &mut Reader, events: Vec<egui::Event>, ticket: &mut Ticket| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 400.))),
                events,
                ..Default::default()
            };
            reader.route_wheel(&ctx, &mut input);
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    reader.show(ui, Language::English, &worker, ticket)
                });
            });
        };
        let wheel = |unit, dy, modifiers| egui::Event::MouseWheel {
            phase: egui::TouchPhase::Move,
            unit,
            delta: vec2(0., dy),
            modifiers,
        };
        let none = egui::Modifiers::NONE;
        frame(
            &mut reader,
            vec![egui::Event::PointerMoved(pos)],
            &mut ticket,
        );
        let width = reader.width;
        let focus = pos - reader.canvas.unwrap().0.min;
        frame(
            &mut reader,
            vec![wheel(
                egui::MouseWheelUnit::Line,
                1.,
                egui::Modifiers::SHIFT,
            )],
            &mut ticket,
        );
        assert!(reader.width > width);
        let ratio = reader.width / width;
        assert!((reader.offset_x - focus.x * (ratio - 1.)).abs() < 1.);
        assert!((reader.anchor.1 * 20. * reader.width - focus.y * (ratio - 1.)).abs() < 1.);
        frame(
            &mut reader,
            vec![wheel(
                egui::MouseWheelUnit::Line,
                -1.,
                egui::Modifiers::SHIFT,
            )],
            &mut ticket,
        );
        assert!((reader.width - width).abs() < 0.01);
        for (unit, mods) in [
            (egui::MouseWheelUnit::Point, none),
            (egui::MouseWheelUnit::Line, none),
        ] {
            let before = reader.anchor.1;
            frame(&mut reader, vec![wheel(unit, -3., mods)], &mut ticket);
            assert!((reader.width - width).abs() < 0.01);
            assert!(reader.anchor.1 > before);
        }
    }

    #[test]
    fn adjacent_pages_paint_to_shared_edge_at_same_width() {
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        let dir = std::path::PathBuf::from("chapter");
        let mut reader = Reader::new(
            Book {
                root: dir.clone(),
                chapters: vec![dir.clone()],
            },
            None,
        );
        reader.install(
            [[15, 5], [30, 12]]
                .map(|size| Page {
                    path: dir.join("page"),
                    size,
                    gif: false,
                    error: None,
                })
                .into(),
        );
        let mut ids = Vec::new();
        for page in 0..2 {
            let key = Band { page, index: 0 };
            reader.receive(&ctx, key, Ok(image::RgbaImage::new(2, 2)));
            ids.push(reader.textures[&key].id());
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 600.))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                reader.show(ui, Language::English, &worker, &mut ticket)
            });
        });
        let rects: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Mesh(m) = &s.shape
                    && ids.contains(&m.texture_id)
                {
                    Some(m.calc_bounds())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].bottom(), rects[1].top());
        assert_eq!(rects[0].x_range(), rects[1].x_range());
        let center = (rects[0].top() + rects[1].bottom()) * 0.5;
        assert!((center - reader.canvas.unwrap().0.center().y).abs() < 1.);
    }

    #[test]
    fn gif_worker_advances_visible_texture_and_stops_on_final_frame() -> anyhow::Result<()> {
        use crate::source::Event;
        use std::time::Duration;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        {
            let file = std::fs::File::create(root.join("1.gif"))?;
            let mut encoder = ::gif::Encoder::new(file, 2, 2, &[255, 0, 0, 0, 0, 255])?;
            for index in [0, 1] {
                let mut frame = ::gif::Frame::from_indexed_pixels(2, 2, vec![index; 4], None);
                frame.delay = 2;
                encoder.write_frame(&frame)?;
            }
        }
        let mut reader = Reader::new(
            Book {
                root: root.clone(),
                chapters: vec![root.clone()],
            },
            None,
        );
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = worker.plan(Plan::Chapter(root, None));
        let timeout = Duration::from_secs(3);
        let (_, Event::Pages(pages)) = worker.events.recv_timeout(timeout)? else {
            panic!("expected GIF chapter");
        };
        reader.install(pages);
        let draw = |reader: &mut Reader, ticket: &mut Ticket| {
            let _ = ctx.run_ui(Default::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    reader.show(ui, Language::English, &worker, ticket);
                });
            });
        };
        let key = Band { page: 0, index: 0 };
        let mut ids = Vec::new();
        for channel in [0, 2] {
            draw(&mut reader, &mut ticket);
            assert!(reader.playback.pending);
            let (received, Event::ComicGif(update)) = worker.events.recv_timeout(timeout)? else {
                panic!("expected an animation update");
            };
            assert_eq!(ticket, received);
            let (_, Ok(frame)) = update.0.as_ref().unwrap() else {
                panic!("GIF frame failed");
            };
            assert_eq!(frame.bands[0].1.get_pixel(0, 0)[channel], 255);
            reader.receive_gif(&ctx, update);
            ids.push(reader.textures[&key].id());
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(ids[0], ids[1]);
        draw(&mut reader, &mut ticket);
        assert!(!reader.playback.pending);
        assert!(matches!(reader.change(0), Plan::Chapter(_, _)));
        assert!(reader.textures.is_empty());
        Ok(())
    }

    #[test]
    fn next_page_texture_is_ready_before_it_scrolls_into_view() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().to_owned();
        for (name, height) in [("1.png", 200), ("2.png", 120)] {
            image::RgbImage::new(100, height).save(root.join(name))?;
        }
        let mut reader = Reader::new(
            Book {
                root: root.clone(),
                chapters: vec![root.clone()],
            },
            None,
        );
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = worker.plan(Plan::Chapter(root, None));
        let timeout = std::time::Duration::from_secs(5);
        let (received, event) = worker.events.recv_timeout(timeout)?;
        assert_eq!(received, ticket);
        let crate::source::Event::Pages(pages) = event else {
            panic!("expected chapter pages");
        };
        reader.install(pages);
        let frame = |reader: &mut Reader, ticket: &mut Ticket| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 400.))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    reader.show(ui, Language::English, &worker, ticket);
                });
            })
        };
        frame(&mut reader, &mut ticket);
        let next_page = Band { page: 1, index: 0 };
        assert_eq!(reader.pending[0], Band { page: 0, index: 0 });
        assert!(reader.pending.contains(&next_page));
        while !reader.pending.is_empty() {
            let (received, event) = worker.events.recv_timeout(timeout)?;
            assert_eq!(received, ticket);
            let crate::source::Event::Band(key, result) = event else {
                panic!("expected page band");
            };
            reader.receive(&ctx, key, result);
        }
        let texture = reader.textures[&next_page].id();
        let paints_next = |output: egui::FullOutput| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture)
            })
        };
        assert!(!paints_next(frame(&mut reader, &mut ticket)));
        reader.jump = Some(1);
        assert!(paints_next(frame(&mut reader, &mut ticket)));
        Ok(())
    }

    #[test]
    fn single_source_navigation() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().canonicalize()?;
        for (name, height) in [("01.png", 1200), ("02.png", 800), ("03.png", 8)] {
            image::RgbImage::new(100, height).save(dir.join(name))?;
        }
        check_navigation(dir, 3, 1, "png")
    }

    fn check_navigation(
        root: std::path::PathBuf,
        count: usize,
        first: usize,
        ext: &str,
    ) -> anyhow::Result<()> {
        let book = || Book {
            root: root.clone(),
            chapters: vec![root.clone()],
        };
        let mut decoder = crate::comic::Decoder::default();
        let mut reader = Reader::new(book(), None);
        reader.install(decoder.pages(&root, || false)?);
        assert_eq!(reader.image_labels.len(), count);
        let ctx = egui::Context::default();
        let worker = Worker::new(ctx.clone());
        let mut ticket = Ticket::default();
        let mut frame = |reader: &mut Reader, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(555., 400.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        assert_eq!(
                            reader.controls(ui, Language::English, theme::NIGHT_PALETTE),
                            None
                        )
                    });
                    reader.show(ui, Language::English, &worker, &mut ticket);
                });
            });
        };
        frame(&mut reader, vec![]);
        let width = reader.width;
        for i in (0..count).rev() {
            assert_eq!(reader.image_labels[i], format!("{:02}.{ext}", i + first));
            reader.jump = Some(i);
            frame(&mut reader, vec![]);
            frame(&mut reader, vec![]);
            assert_eq!(reader.anchor.0, i);
            assert_eq!(reader.width, width);
            let bookmark = reader.bookmark().unwrap();
            let mut restored = Reader::new(book(), Some(bookmark));
            restored.install(decoder.pages(&root, || false)?);
            assert_eq!(restored.anchor, reader.anchor);
        }
        reader.jump = Some(1);
        frame(&mut reader, vec![]);
        frame(
            &mut reader,
            vec![
                egui::Event::PointerMoved(egui::pos2(170., 170.)),
                egui::Event::MouseWheel {
                    phase: egui::TouchPhase::Move,
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0., 12.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(reader.anchor.0, 0);
        Ok(())
    }
}
