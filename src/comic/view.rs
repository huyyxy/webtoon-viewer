use super::{Band, Book, Bookmark, Page, animation, band_height};
use crate::{
    i18n::Language,
    render,
    source::{Plan, Ticket, Worker},
    theme::{self, Palette, ToolbarIcon},
};
use eframe::egui::{self, Align2, Color32, FontId, Rect, TextureHandle, vec2};
use std::collections::{HashMap, HashSet};

const PREFETCH_BYTES: usize = 64 * 1024 * 1024;
const BANDS_PER_REQUEST: usize = 4;

pub struct Reader {
    pub book: Book,
    pub chapter: usize,
    pages: Vec<Page>,
    image_labels: Vec<String>,
    jump: Option<usize>,
    // Cumulative heights in units of the reading width.
    starts: Vec<f64>,
    textures: HashMap<Band, TextureHandle>,
    pending: Vec<Band>,
    playback: animation::Playback,
    anchor: (usize, f32),
    width: f32,
    fixed_width_px: Option<f32>,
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
            textures: HashMap::new(),
            pending: Vec::new(),
            playback: Default::default(),
            anchor: (0, 0.),
            width: 0.,
            fixed_width_px: None,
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
    pub fn change(&mut self, index: usize) -> Plan {
        self.chapter = index;
        self.pages.clear();
        self.image_labels.clear();
        self.jump = None;
        self.canvas = None;
        #[cfg(any(windows, test))]
        {
            self.navigation = Default::default();
        }
        #[cfg(target_os = "macos")]
        {
            self.swipe = None;
        }
        self.textures.clear();
        self.pending.clear();
        self.playback = Default::default();
        self.width = 0.;
        self.anchor = (0, 0.);
        Plan::Chapter(self.book.chapters[index].clone(), None)
    }
    pub fn install(&mut self, pages: Vec<Page>) {
        self.starts = vec![0.];
        for page in &pages {
            self.starts.push(
                self.starts.last().unwrap() + f64::from(page.size[1]) / f64::from(page.size[0]),
            );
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
    }
    pub fn bookmark(&self) -> Option<Bookmark> {
        let page = self.pages.get(self.anchor.0)?;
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
            fraction: self.anchor.1,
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
            Err(err) => self.pages[band.page].error = Some(crate::i18n::Text::image_error(err)),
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
        let mut target = None;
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
    pub fn fit(&mut self) {
        self.fixed_width_px = None;
    }
    pub fn actual_size(&mut self) {
        if let Some(page) = self.pages.get(self.anchor.0) {
            self.fixed_width_px = Some(page.size[0] as f32);
        }
    }
    pub fn zoom(&mut self, factor: f32, pixels_per_point: f32) {
        if self.width > 0. {
            self.fixed_width_px = Some((self.width * pixels_per_point * factor).clamp(1., 262144.));
        }
    }
    pub fn scale(&self, pixels_per_point: f32) -> Option<f32> {
        let page = self.pages.get(self.anchor.0)?;
        Some(self.width * pixels_per_point / page.size[0] as f32)
    }
    pub fn details(&self, ui: &mut egui::Ui, lang: Language, p: Palette) {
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
        }
    }
    fn page_at(&self, y: f64) -> usize {
        self.starts
            .partition_point(|s| *s <= y)
            .saturating_sub(1)
            .min(self.pages.len() - 1)
    }
    // Handle Shift before egui maps Shift + wheel to horizontal scrolling.
    pub fn route_wheel(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some((rect, layer)) = self.canvas else {
            return;
        };
        let mut pointer = ctx.input(|i| i.pointer.hover_pos());
        #[cfg(any(windows, test))]
        self.navigation.route(
            ctx,
            input,
            rect,
            layer,
            self.width <= rect.width(),
            self.book.chapters.len() > 1,
        );
        for event in &mut input.events {
            match event {
                egui::Event::PointerMoved(pos) => pointer = Some(*pos),
                egui::Event::PointerGone => pointer = None,
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if modifiers.shift
                    && *delta != egui::Vec2::ZERO
                    && pointer
                        .is_some_and(|p| rect.contains(p) && ctx.layer_id_at(p) == Some(layer)) =>
                {
                    // Some platforms report Shift + vertical wheel on the x axis.
                    let distance = if delta.y != 0. { delta.y } else { delta.x };
                    let scale = match unit {
                        egui::MouseWheelUnit::Point => 1.,
                        egui::MouseWheelUnit::Line => {
                            ctx.options(|o| o.input_options.line_scroll_speed)
                        }
                        egui::MouseWheelUnit::Page => rect.height(),
                    };
                    *event = egui::Event::Zoom((distance * scale / 140.).clamp(-1.2, 1.2).exp());
                }
                _ => {}
            }
        }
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
        self.canvas = Some((rect, ui.layer_id()));
        let available = rect.width().max(1.);
        let gesture = ui
            .input(|i| {
                let factor = i.zoom_delta();
                i.pointer
                    .hover_pos()
                    .filter(|_| factor != 1.)
                    .map(|p| (p, factor))
            })
            .filter(|_| ui.rect_contains_pointer(rect));
        if let Some((_, factor)) = gesture {
            self.zoom(factor, ui.ctx().pixels_per_point());
        }
        let width = self
            .fixed_width_px
            .map_or(available, |px| px / ui.ctx().pixels_per_point());
        #[cfg(target_os = "macos")]
        if width <= available && self.book.chapters.len() > 1 {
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
        let jump = self.jump.take();
        if let Some(i) = jump {
            self.anchor = (i, 0.);
        }
        // Allow a short final slice to reach the top when explicitly selected.
        let mut extent = total;
        if !self.image_labels.is_empty() {
            extent = extent.max((self.starts[self.anchor.0] * w) as f32 + ui.available_height());
        }
        let bottom = (extent - ui.available_height()).max(0.);
        let mut area = egui::ScrollArea::new([width > available, true])
            .id_salt(("comic", &self.book.root, self.chapter))
            .auto_shrink([false; 2]);
        #[cfg(any(windows, test))]
        if width > available {
            area = area.scroll_source(egui::scroll_area::ScrollSource::ALL);
        }
        if width != self.width || jump.is_some() {
            let (i, f) = self.anchor;
            let y = self.starts[i] + (self.starts[i + 1] - self.starts[i]) * f64::from(f);
            let mut top = (y * w) as f32;
            let mut left = if jump.is_some() {
                self.offset_x
            } else {
                ((width - available) * 0.5).max(0.)
            };
            if let Some((pos, _)) = gesture
                && self.width > 0.
            {
                let focus = pos - rect.min;
                let ratio = width / self.width;
                top += focus.y * (ratio - 1.);
                let old_margin = ((available - self.width) * 0.5).max(0.);
                left = (self.offset_x + focus.x - old_margin) * ratio - focus.x;
            }
            area = area
                .vertical_scroll_offset(top.clamp(0., bottom))
                .horizontal_scroll_offset(left.clamp(0., (width - available).max(0.)));
            self.width = width;
        }
        let out = area.show_viewport(ui, |ui, viewport| {
            let origin = ui.min_rect().min + vec2(((available - width) * 0.5).max(0.), 0.);
            ui.set_min_size(vec2(width, extent));
            let low = (viewport.top() - viewport.height()).max(0.);
            let high = (viewport.bottom() + 2. * viewport.height()).min(total);
            let mut candidates = Vec::new();
            let mut pending_visible = false;
            for i in self.page_at(f64::from(low) / w)..=self.page_at(f64::from(high) / w) {
                let page = &self.pages[i];
                let top = (self.starts[i] * w) as f32;
                let end = (self.starts[i + 1] * w) as f32;
                if let Some(err) = &page.error {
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
                let [pw, ph] = page.size;
                let step = band_height(pw);
                let scale = w / f64::from(pw);
                let band_at = |y: f32| {
                    ((f64::from(y - top).max(0.) / scale) as u32 / step).min((ph - 1) / step)
                };
                for index in band_at(low)..=band_at(high) {
                    let band = Band { page: i, index };
                    let y = index * step;
                    let y2 = y.saturating_add(step).min(ph);
                    let start = top + (f64::from(y) * scale) as f32;
                    let stop = if y2 == ph {
                        end
                    } else {
                        top + (f64::from(y2) * scale) as f32
                    };
                    let visible = start < viewport.bottom() && stop > viewport.top();
                    if visible && let Some(texture) = self.textures.get(&band) {
                        let rect = Rect::from_min_max(
                            origin + vec2(0., start),
                            origin + vec2(width, stop),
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
                    let bytes = pw.min(2048) as usize * (y2 - y) as usize * 4;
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
                if !self.textures.contains_key(&band) && next.len() < BANDS_PER_REQUEST {
                    missing_visible |= !offscreen;
                    next.push(band);
                }
            }
            self.textures.retain(|k, _| keep.contains(k));
            if self.playback.pending {
                return;
            }
            if self.pending.is_empty()
                && (!missing_visible || self.playback.needs_release(&gifs))
                && let Some(request) = self.playback.plan(ui.ctx(), &self.pages, gifs, |b| {
                    self.textures.contains_key(b)
                })
            {
                *ticket = worker.plan(Plan::ComicGif(request));
            } else if !next.is_empty()
                && self
                    .pending
                    .first()
                    .is_none_or(|key| !keep.contains(key) || (missing_visible && !pending_visible))
            {
                *ticket = worker.plan(Plan::Bands(
                    next.iter()
                        .map(|&band| {
                            let page = &self.pages[band.page];
                            (band, page.path.clone(), page.size)
                        })
                        .collect(),
                ));
                self.pending = next;
            }
        });
        self.offset_x = out.state.offset.x;
        let at = f64::from(out.state.offset.y.clamp(0., bottom)) / w;
        // egui stores offsets as f32, so an exact boundary can round down.
        let i = self.page_at(at + 0.5 / w);
        self.anchor = (
            i,
            ((at - self.starts[i]) / (self.starts[i + 1] - self.starts[i])).clamp(0., 1.) as f32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comic::Session;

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
                    reader.actual_size();
                    Some(1.)
                }
                3 => {
                    reader.zoom(1.25, ctx.pixels_per_point());
                    Some(1.25)
                }
                4 => {
                    reader.zoom(0.8, ctx.pixels_per_point());
                    Some(1.)
                }
                5 => {
                    reader.fit();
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
        reader.actual_size();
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

        reader.fit();
        frame(&mut reader, vec![]);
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
