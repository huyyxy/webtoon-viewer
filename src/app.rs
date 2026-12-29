mod chrome;

#[cfg(not(target_os = "macos"))]
use crate::source::WSI_EXTENSIONS;
use crate::{
    dicom::{Catalog, GrayFrame, VoiFunction, Window},
    i18n::{Language, LanguagePreference, Text},
    render::{self, Camera, GrayGpu, GrayTexture, SlideCanvas},
    source::{Event, Plan, Selection, Ticket, Worker},
    theme::{self, Palette},
    wsi,
};
use eframe::egui::{
    self, Align, Align2, Context, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, pos2,
    vec2,
};
use std::{path::PathBuf, sync::Arc};

use crate::{comic, navigator, source::FolderMode};
use std::time::{Duration, Instant};

struct SlideView {
    navigator: navigator::Navigator,
    info: wsi::Info,
    canvas: SlideCanvas,
    requested: Vec<wsi::Tile>,
    associated_name: Option<String>,
    associated: Option<(egui::TextureHandle, [u32; 2])>,
}

struct ExamView {
    catalog: Arc<Catalog>,
    selection: Selection,
    index: usize,
    displayed_index: Option<usize>,
    frame: Option<Arc<GrayFrame>>,
    texture: Option<GrayTexture>,
    window: Option<Window>,
    inverted: bool,
    scroll: f32,
}

enum Content {
    Comic(Box<comic::Reader>),
    Raster(Box<crate::raster::View>),
    Empty,
    Slide(Box<SlideView>),
    Exam(Box<ExamView>),
}

#[derive(Default)]
struct Unlock {
    input: String,
    retry: bool,
}
pub struct Viewer {
    unlock: Option<Unlock>,
    worker: Worker,
    session: comic::Session,
    session_path: Option<PathBuf>,
    save_after: Option<Instant>,
    comic_open: bool,
    gpu: GrayGpu,
    ticket: Ticket,
    content: Content,
    camera: Camera,
    path: Option<PathBuf>,
    error: Option<anyhow::Error>,
    loading: bool,
    info: bool,
    theme: theme::ThemeMode,
    picker: Option<theme::Picker>,
    language: Language,
}

impl Viewer {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        let preference = LanguagePreference::load();
        let language = preference.as_ref().map(|p| p.language).unwrap_or_default();
        theme::install_fonts(ctx, language);
        let state = crate::state::path("session.toml")
            .and_then(|path| Ok((comic::Session::load(&path)?, path)));
        let (session, session_path, state_error) = match state {
            Ok((session, path)) => (session, Some(path), None),
            Err(e) => (
                comic::Session::default(),
                crate::state::path("session.toml").ok(),
                Some(e),
            ),
        };
        let appearance = theme::Appearance::load();
        let theme = appearance.as_ref().map(|a| a.theme).unwrap_or_default();
        theme::apply_theme(ctx, theme);
        let mut app = Self {
            session,
            session_path,
            save_after: None,
            comic_open: false,
            worker: Worker::new(ctx.clone()),
            gpu: GrayGpu::new(
                cc.wgpu_render_state
                    .clone()
                    .expect("wgpu renderer required"),
            ),
            ticket: Ticket::default(),
            content: Content::Empty,
            camera: Camera::default(),
            path: None,
            error: None,
            loading: false,
            unlock: None,
            info: true,
            theme,
            picker: None,
            language,
        };
        if let Some(path) = start {
            app.set_source(Some(path));
        } else if app.session.record_history
            && let Some(path) = app.session.active.clone()
        {
            app.open_source(Some(path), FolderMode::Comic);
        }
        if let Err(error) = preference {
            app.error = Some(error.context(Text::pair("语言 / Language", "Language / 语言")));
        }
        if let Err(error) = appearance {
            app.error = Some(error.context(Text::pair("外观主题", "Appearance themes")));
        }
        if let Some(error) = state_error {
            app.error = Some(error.context(Text::pair(
                "阅读进度读取失败",
                "Could not load reading progress",
            )));
        }
        app
    }

    fn set_source(&mut self, path: Option<PathBuf>) {
        self.open_source(path, FolderMode::Auto);
    }

    fn flush_session(&mut self) {
        if self.save_after.is_none() {
            return;
        }
        match self
            .session_path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(Text::pair("缺少进度文件路径", "Missing session path")))
            .and_then(|p| self.session.save(p))
        {
            Ok(()) => self.save_after = None,
            Err(e) => {
                self.error = Some(e.context(Text::pair(
                    "阅读进度保存失败",
                    "Could not save reading progress",
                )));
                self.save_after = Some(Instant::now() + Duration::from_secs(5));
            }
        }
    }

    fn open_source(&mut self, path: Option<PathBuf>, mode: FolderMode) {
        self.unlock = None;
        self.error = None;
        self.flush_session();
        self.comic_open = mode == FolderMode::Comic;
        self.ticket = self.worker.open(path.clone(), mode);
        self.content = Content::Empty;
        self.camera = Camera::default();
        self.loading = path.is_some();
        self.path = path;
    }

    fn open_dialog(&mut self, folder: bool) {
        let lang = self.language;
        let mut dialog = rfd::FileDialog::new();
        if let Some(path) = &self.path {
            dialog = dialog.set_directory(if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            });
        }
        let path = if folder {
            dialog
                .set_title(lang.text("打开文件夹", "Open Folder"))
                .pick_folder()
        } else {
            // Cocoa merges filters and has no unrestricted filter choice.
            // Use a descriptive title there so extensionless datasets stay selectable.
            #[cfg(target_os = "macos")]
            let path = {
                let examples = [
                    "png", "jpg", "gif", "webp", "heic", "tiff", "jp2", "cbz", "zip", "svs", "dcm",
                ];
                dialog
                    .set_title(lang.format(
                        "打开影像（{0} 等）",
                        "Open Image ({0}, and more)",
                        &[format!(".{}", examples.join(", ."))],
                    ))
                    .pick_file()
            };
            #[cfg(not(target_os = "macos"))]
            let path = {
                let mut supported = [
                    WSI_EXTENSIONS,
                    crate::picture::EXTENSIONS,
                    &["dcm", "dicom", "ima"],
                    comic::ARCHIVES,
                ]
                .concat();
                supported.sort_unstable();
                supported.dedup();
                dialog
                    .set_title(lang.text("打开影像", "Open Image"))
                    .add_filter(lang.text("影像文件", "Image Files"), &supported)
                    .add_filter(lang.text("全片切片", "Whole Slide Images"), WSI_EXTENSIONS)
                    .add_filter(crate::picture::LABEL, crate::picture::EXTENSIONS)
                    .add_filter(
                        "CBZ / ZIP / CB7 / 7Z / CBR / RAR / CBT / TAR",
                        comic::ARCHIVES,
                    )
                    .add_filter("DICOM", &["dcm", "dicom", "ima"])
                    .add_filter(lang.text("所有文件", "All Files"), &["*"])
                    .pick_file()
            };
            path
        };
        if let Some(path) = path {
            self.set_source(Some(path));
        }
    }

    fn poll(&mut self, ctx: &Context) {
        while let Ok((ticket, event)) = self.worker.events.try_recv() {
            if ticket.source != self.ticket.source {
                continue;
            }
            match event {
                Event::Comic(book) => {
                    self.path = Some(book.root.clone());
                    let restored = self
                        .session
                        .record_history
                        .then(|| self.session.bookmark(&book.root).cloned())
                        .flatten();
                    let mut reader = comic::Reader::new(book, restored);
                    self.ticket = self.worker.plan(reader.change(reader.chapter));
                    self.comic_open = true;
                    self.content = Content::Comic(Box::new(reader));
                }
                Event::Pages(pages) if ticket == self.ticket => {
                    if let Content::Comic(reader) = &mut self.content {
                        reader.install(pages);
                    }
                    self.loading = false;
                }
                Event::GifFrame(image, delay) if ticket == self.ticket => {
                    if let Content::Raster(view) = &mut self.content {
                        view.gif_frame(ctx, image, delay);
                    }
                }
                Event::ComicGif(update) if ticket == self.ticket => {
                    if let Content::Comic(reader) = &mut self.content {
                        reader.receive_gif(ctx, update);
                    }
                }
                Event::Band(key, image) if ticket == self.ticket => {
                    if let Content::Comic(reader) = &mut self.content {
                        reader.receive(ctx, key, image);
                    }
                }
                Event::RasterRows(strip, budget) => {
                    if !matches!(self.content, Content::Raster(_)) {
                        self.content = Content::Raster(Box::new(crate::raster::View::start(
                            ctx, &strip, budget,
                        )));
                    }
                    if let Content::Raster(view) = &mut self.content {
                        view.receive(strip);
                    }
                }
                Event::RasterTiles(batch) if ticket == self.ticket => {
                    if let Content::Raster(view) = &mut self.content {
                        match batch {
                            Ok(batch) => view.tiles(ctx, batch),
                            Err(error) => view.bands_failed(error),
                        }
                    }
                }
                Event::Raster(image) if ticket == self.ticket => {
                    if let Content::Raster(view) = &mut self.content {
                        view.finish(image);
                    } else {
                        self.content = Content::Raster(Box::new(crate::raster::View::new(image)));
                    }
                    self.loading = false;
                }
                Event::Slide(info) => {
                    self.content = Content::Slide(Box::new(SlideView {
                        navigator: Default::default(),
                        info,
                        canvas: SlideCanvas::default(),
                        requested: Vec::new(),
                        associated_name: None,
                        associated: None,
                    }));
                }
                Event::Exam(catalog) => {
                    let selection = Selection::default();
                    self.content = Content::Exam(Box::new(ExamView {
                        catalog,
                        selection,
                        index: 0,
                        displayed_index: None,
                        frame: None,
                        texture: None,
                        window: None,
                        inverted: false,
                        scroll: 0.0,
                    }));
                    self.request_frame(selection, 0, true);
                }
                Event::Preview(result) => {
                    self.loading = false;
                    if let Content::Slide(slide) = &mut self.content {
                        match result {
                            Ok(image) => {
                                slide.canvas.preview =
                                    Some(render::texture(ctx, "wsi overview", &image))
                            }
                            Err(error) => {
                                self.error =
                                    Some(error.context(Text::pair(
                                        "全片预览",
                                        "Couldn’t load slide preview",
                                    )))
                            }
                        }
                    }
                }
                Event::Tile(tile, result) if ticket == self.ticket => {
                    if let Content::Slide(slide) = &mut self.content {
                        match result {
                            Ok(image) => slide.canvas.insert(ctx, tile, &image),
                            Err(error) => {
                                slide.canvas.fail(tile);
                                self.error = Some(error.context(Text::pair(
                                    "图块读取失败",
                                    "Couldn’t load image tile",
                                )));
                            }
                        }
                    }
                }
                Event::Frame { index, data } if ticket == self.ticket => {
                    self.loading = false;
                    if let Content::Exam(exam) = &mut self.content {
                        match self.gpu.upload(&data) {
                            Ok(texture) => {
                                exam.index = index;
                                exam.displayed_index = Some(index);
                                let old_default =
                                    exam.frame.as_ref().map(|frame| frame.default_window);
                                if exam.window.is_none()
                                    || exam.window == old_default
                                    || (exam
                                        .window
                                        .is_some_and(|w| w.function == VoiFunction::Lookup)
                                        && data.voi.is_none())
                                {
                                    exam.window = Some(data.default_window);
                                }
                                exam.frame = Some(data);
                                exam.texture = Some(texture);
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                }
                Event::Associated(name, image) if ticket == self.ticket => {
                    self.loading = false;
                    if let Content::Slide(slide) = &mut self.content {
                        let dimensions = [image.width(), image.height()];
                        let thumbnail;
                        let displayed = if image.width().max(image.height()) > 4096 {
                            thumbnail = image::DynamicImage::ImageRgba8(image)
                                .thumbnail(4096, 4096)
                                .into_rgba8();
                            &thumbnail
                        } else {
                            &image
                        };
                        slide.associated =
                            Some((render::texture(ctx, &name, displayed), dimensions));
                        slide.associated_name = Some(name);
                        self.camera.auto_fit = true;
                    }
                }
                Event::Failure(error) if ticket == self.ticket => {
                    if ticket.view == 0 && matches!(self.content, Content::Raster(_)) {
                        self.content = Content::Empty;
                    }
                    if let Some(need) = error.downcast_ref::<comic::PasswordNeeded>() {
                        self.loading = false;
                        self.unlock = Some(Unlock {
                            retry: need.0,
                            ..Default::default()
                        });
                        continue;
                    }
                    let error = if error.is::<Text>() {
                        error
                    } else {
                        error.context(Text::pair(
                            "影像文件无法读取",
                            "Couldn’t read the image file",
                        ))
                    };
                    self.loading = false;
                    self.error = Some(error);
                }
                _ => {}
            }
        }
    }

    fn request_frame(&mut self, selection: Selection, index: usize, reset: bool) {
        let Content::Exam(exam) = &mut self.content else {
            return;
        };
        if reset {
            exam.frame = None;
            exam.texture = None;
            exam.window = None;
            exam.displayed_index = None;
            exam.inverted = false;
            exam.scroll = 0.0;
            self.camera.auto_fit = true;
        }
        exam.selection = selection;
        exam.index = index;
        self.ticket = self.worker.plan(Plan::Frame {
            selection,
            index,
            first_available: reset,
        });
        self.error = None;
        self.loading = true;
    }

    fn step(&mut self, delta: i32) {
        if let Content::Exam(exam) = &self.content {
            let last = exam.selection.stack(&exam.catalog).frames.len() - 1;
            let index = exam.index.saturating_add_signed(delta as isize).min(last);
            if index != exam.index {
                self.request_frame(exam.selection, index, false);
            }
        }
    }

    fn show_associated(&mut self, name: Option<String>) {
        let Content::Slide(slide) = &mut self.content else {
            return;
        };
        if slide.associated_name == name && !self.loading {
            return;
        }
        self.error = None;
        self.loading = name.is_some();
        slide.associated = None;
        slide.associated_name = name.clone();
        slide.requested.clear();
        slide.navigator = Default::default();
        self.camera.auto_fit = true;
        self.ticket = self.worker.plan(name.map_or(Plan::Idle, Plan::Associated));
    }

    fn show_info(&self) -> bool {
        match &self.content {
            Content::Comic(r) => r.info,
            _ => self.info,
        }
    }
    fn fit_view(&mut self) {
        if let Content::Comic(r) = &mut self.content {
            r.fit();
        } else {
            self.camera.auto_fit = true;
        }
    }
    fn zoom_view(&mut self, ctx: &Context, factor: f64) {
        if let Content::Comic(r) = &mut self.content {
            r.zoom(factor as f32, ctx.pixels_per_point());
        } else {
            self.camera
                .scale_for_toolbar(factor, ctx.input(|i| i.content_rect()));
        }
    }
    fn status_details(&self, ui: &mut egui::Ui, p: Palette) {
        let lang = self.language;
        let status_font = FontId::proportional(12.0);
        if self.loading {
            ui.spinner();
            ui.label(
                RichText::new(lang.ui_text("正在读取影像…", "Loading image…"))
                    .font(status_font.clone())
                    .color(p.text_secondary),
            );
        } else if matches!(&self.content,Content::Raster(view) if view.preview_only()) {
            ui.label(lang.ui_text("预览", "Preview"));
        } else if let Content::Exam(exam) = &self.content {
            ui.label(
                RichText::new({
                    let n = exam.index + 1;
                    let total = exam.selection.stack(&exam.catalog).frames.len();
                    lang.format_ui(
                        "第 {0} / {1} 帧",
                        "Frame {0} of {1}",
                        &[n.to_string(), total.to_string()],
                    )
                })
                .font(status_font.clone())
                .color(p.text_secondary),
            );
            if let Some(shown) = exam.displayed_index.filter(|i| *i != exam.index) {
                ui.label(
                    RichText::new(lang.format_ui(
                        "画布仍显示第 {0} 帧",
                        "Showing frame {0}",
                        &[(shown + 1).to_string()],
                    ))
                    .font(status_font.clone())
                    .color(p.text_muted),
                );
            }
        }
        if !self.loading && self.error.is_none() && matches!(self.content, Content::Empty) {
            ui.label(
                RichText::new(lang.ui_text("本地 · 只读", "Local files · Read-only"))
                    .font(status_font.clone())
                    .color(p.text_muted),
            );
        }
        if let Some(error) = &self.error {
            let error = lang.display(&lang.diagnostic(error)).into_owned();
            ui.add_space(4.0);
            theme::toolbar_divider(ui, p);
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(&error).font(status_font).color(p.error_text))
                    .truncate(),
            )
            .on_hover_text(error);
        }
    }

    fn sidebar(&mut self, root: &mut egui::Ui) {
        let lang = self.language;
        if !self.show_info() || matches!(self.content, Content::Empty) {
            return;
        }
        let p = self.theme.palette();
        let mut selected = None;
        let mut image = None;
        egui::Panel::right("info")
            .frame(theme::sidebar_frame(p))
            .default_size(276.0)
            .size_range(228.0..=360.0)
            .show(root, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| match &mut self.content {
                        Content::Raster(view) => view.sidebar(ui, &mut self.camera, lang, p),
                        Content::Slide(slide) => {
                            let base = slide.info.levels[0];
                            theme::section_title(
                                ui,
                                p,
                                lang.ui_text("全片切片", "Whole Slide Image"),
                            );
                            ui.label(
                                RichText::new(&slide.info.format)
                                    .font(FontId::proportional(12.5))
                                    .color(p.accent_text),
                            );
                            ui.add_space(4.0);
                            theme::kv_row(
                                ui,
                                p,
                                lang.ui_text("图像尺寸", "Dimensions"),
                                RichText::new(format!("{} × {} px", base.width, base.height))
                                    .font(FontId::proportional(12.5))
                                    .color(p.text_primary),
                            );
                            theme::kv_row(
                                ui,
                                p,
                                lang.ui_text("原始层级", "Pyramid levels"),
                                RichText::new(slide.info.levels.len().to_string())
                                    .font(FontId::proportional(12.5))
                                    .color(p.text_primary),
                            );
                            if let Some([x, y]) = slide.info.mpp {
                                theme::kv_row(
                                    ui,
                                    p,
                                    lang.ui_text("像素间距", "Pixel spacing"),
                                    RichText::new(format!("{x:.4} × {y:.4} μm"))
                                        .font(FontId::proportional(12.5))
                                        .color(p.text_primary),
                                );
                            }
                            if slide.info.has_icc {
                                theme::kv_row(
                                    ui,
                                    p,
                                    lang.ui_text("色彩空间", "Color space"),
                                    RichText::new("ICC → sRGB")
                                        .font(FontId::proportional(12.5))
                                        .color(p.text_secondary),
                                );
                            }
                            if !slide.info.associated.is_empty() {
                                theme::section_divider(ui, p);
                                theme::section_title(ui, p, lang.ui_text("图像", "Images"));
                                if theme::selectable_row(
                                    ui,
                                    p,
                                    slide.associated_name.is_none(),
                                    lang.ui_text("全片", "Whole slide"),
                                )
                                .clicked()
                                {
                                    image = Some(None);
                                }
                                for name in &slide.info.associated {
                                    let label = match name.as_str() {
                                        "label" => lang.ui_text("标签", "Slide label"),
                                        "macro" => lang.ui_text("宏观图", "Overview"),
                                        "preview" | "thumbnail" => {
                                            lang.ui_text("缩略图", "Thumbnail")
                                        }
                                        _ => name,
                                    };
                                    if theme::selectable_row(
                                        ui,
                                        p,
                                        slide.associated_name.as_ref() == Some(name),
                                        label,
                                    )
                                    .clicked()
                                    {
                                        image = Some(Some(name.clone()));
                                    }
                                }
                            }
                            if slide.associated_name.is_none() {
                                theme::section_divider(ui, p);
                                theme::section_title(
                                    ui,
                                    p,
                                    lang.ui_text("全景导航", "Slide navigator"),
                                );
                                slide.navigator.show(
                                    ui,
                                    &mut self.camera,
                                    [base.width.into(), base.height.into()],
                                    slide.canvas.preview.as_ref(),
                                    lang,
                                    p,
                                );
                                if let Some(target) = slide.requested.first().map(|tile| tile.level)
                                {
                                    let level = slide.canvas.displayed_level;
                                    let label = match level {
                                        Some(i) if i == target => format!("L{i}"),
                                        Some(i) => format!("L{i} → L{target}"),
                                        None => {
                                            format!(
                                                "{} → L{target}",
                                                lang.ui_text("预览", "Preview")
                                            )
                                        }
                                    };
                                    theme::kv_row(
                                        ui,
                                        p,
                                        lang.ui_text("当前层级", "Current level"),
                                        label,
                                    );
                                    if let Some(i) = level {
                                        let l = slide.info.levels[i];
                                        theme::kv_row(
                                            ui,
                                            p,
                                            lang.ui_text("层级尺寸", "Level dimensions"),
                                            format!("{} × {} px", l.width, l.height),
                                        );
                                    }
                                }
                            }
                        }
                        Content::Exam(exam) => {
                            theme::section_title(ui, p, lang.ui_text("DICOM 检查", "DICOM Study"));
                            let active = exam.selection;
                            for (si, study) in exam.catalog.studies.iter().enumerate() {
                                egui::CollapsingHeader::new(
                                    RichText::new(lang.display(study.label.get(lang)))
                                        .font(FontId::proportional(12.5))
                                        .color(p.text_secondary),
                                )
                                .id_salt(&study.uid)
                                .default_open(si == active.study)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for (se, series) in study.series.iter().enumerate() {
                                        let label = format!(
                                            "{} · {}",
                                            series.modality,
                                            series.label.get(lang)
                                        );
                                        let choice = Selection {
                                            study: si,
                                            series: se,
                                            stack: 0,
                                        };
                                        let same_series = active.study == si && active.series == se;
                                        if theme::selectable_row(
                                            ui,
                                            p,
                                            same_series,
                                            &lang.display(&label),
                                        )
                                        .on_hover_text(&series.uid)
                                        .clicked()
                                            && !same_series
                                        {
                                            selected = Some(choice);
                                        }
                                        if same_series && series.stacks.len() > 1 {
                                            ui.indent(&series.uid, |ui| {
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                for (st, stack) in series.stacks.iter().enumerate()
                                                {
                                                    let stack_label = format!(
                                                        "{} ({})",
                                                        stack.label.get(lang),
                                                        stack.frames.len()
                                                    );
                                                    if theme::selectable_row(
                                                        ui,
                                                        p,
                                                        active.stack == st,
                                                        &lang.display(&stack_label),
                                                    )
                                                    .clicked()
                                                        && active.stack != st
                                                    {
                                                        selected = Some(Selection {
                                                            stack: st,
                                                            ..choice
                                                        });
                                                    }
                                                }
                                            });
                                        }
                                    }
                                });
                            }
                            let series = &exam.catalog.studies[active.study].series[active.series];
                            let stack = active.stack(&exam.catalog);
                            theme::section_divider(ui, p);
                            theme::kv_wrapped(
                                ui,
                                p,
                                lang.ui_text("层序", "Slice order"),
                                &lang.display(stack.sort.get(lang)),
                            );
                            ui.add_space(2.0);
                            egui::CollapsingHeader::new(
                                RichText::new(lang.ui_text("传输语法 UID", "Transfer Syntax UID"))
                                    .font(FontId::proportional(12.5))
                                    .color(p.text_secondary),
                            )
                            .show(ui, |ui| {
                                for syntax in &series.syntaxes {
                                    ui.label(
                                        RichText::new(syntax.as_ref())
                                            .font(FontId::monospace(11.5))
                                            .color(p.text_secondary),
                                    );
                                }
                            });
                            if exam.catalog.skipped > 0 {
                                egui::CollapsingHeader::new(
                                    RichText::new(lang.format_ui(
                                        "跳过 {0} 个目录项",
                                        "Skipped items ({0})",
                                        &[exam.catalog.skipped.to_string()],
                                    ))
                                    .font(FontId::proportional(12.5))
                                    .color(p.text_secondary),
                                )
                                .show(ui, |ui| {
                                    for warning in &exam.catalog.warnings {
                                        ui.label(
                                            RichText::new(lang.display(warning.get(lang)))
                                                .font(FontId::proportional(12.0))
                                                .color(p.text_muted),
                                        );
                                    }
                                });
                            }
                            if let (Some(frame), Some(window)) = (&exam.frame, &mut exam.window) {
                                theme::section_divider(ui, p);
                                theme::section_title(ui, p, lang.ui_text("灰阶显示", "Windowing"));
                                let window_label = frame
                                    .windows
                                    .iter()
                                    .find(|(_, w)| w == window)
                                    .map_or(lang.text("自定义", "Custom"), |(name, _)| {
                                        name.get(lang)
                                    });
                                egui::ComboBox::from_id_salt("dicom window")
                                    .width(ui.available_width())
                                    .selected_text(lang.display(window_label))
                                    .show_ui(ui, |ui| {
                                        for (label, preset) in &frame.windows {
                                            if theme::selectable_row(
                                                ui,
                                                p,
                                                *window == *preset,
                                                &lang.display(label.get(lang)),
                                            )
                                            .clicked()
                                            {
                                                *window = *preset;
                                            }
                                        }
                                        theme::section_divider(ui, p);
                                        if theme::selectable_row(
                                            ui,
                                            p,
                                            false,
                                            lang.ui_text("重置显示", "Reset to default"),
                                        )
                                        .clicked()
                                        {
                                            *window = frame.default_window;
                                            exam.inverted = false;
                                        }
                                    });
                                ui.add_space(4.0);
                                let step = (window.width * 0.005).clamp(0.05, 1000.0);
                                ui.add_enabled_ui(window.function != VoiFunction::Lookup, |ui| {
                                    theme::control_row(
                                        ui,
                                        p,
                                        lang.ui_text("窗位", "Window level"),
                                        |ui| {
                                            ui.add_sized(
                                                [108.0, 26.0],
                                                egui::DragValue::new(&mut window.center)
                                                    .speed(step)
                                                    .max_decimals(3),
                                            );
                                        },
                                    );
                                    theme::control_row(
                                        ui,
                                        p,
                                        lang.ui_text("窗宽", "Window width"),
                                        |ui| {
                                            let min = if window.function == VoiFunction::Linear {
                                                1.0
                                            } else {
                                                0.001
                                            };
                                            ui.add_sized(
                                                [108.0, 26.0],
                                                egui::DragValue::new(&mut window.width)
                                                    .speed(step)
                                                    .range(min..=f32::MAX)
                                                    .max_decimals(3),
                                            );
                                        },
                                    );
                                });
                                if let Some(units) = &frame.units {
                                    theme::kv_row(
                                        ui,
                                        p,
                                        lang.ui_text("单位", "Units"),
                                        RichText::new(units)
                                            .font(FontId::proportional(12.5))
                                            .color(p.text_primary),
                                    );
                                }
                                ui.add_space(2.0);
                                theme::toggle_switch(
                                    ui,
                                    p,
                                    &mut exam.inverted,
                                    lang.ui_text("反相", "Invert grayscale"),
                                );
                                theme::section_divider(ui, p);
                                theme::kv_row(
                                    ui,
                                    p,
                                    lang.ui_text("图像尺寸", "Dimensions"),
                                    RichText::new(format!("{} × {} px", frame.width, frame.height))
                                        .font(FontId::proportional(12.5))
                                        .color(p.text_primary),
                                );
                                theme::kv_row(
                                    ui,
                                    p,
                                    lang.ui_text("存储位深", "Stored bit depth"),
                                    RichText::new(format!(
                                        "{} bit · {}",
                                        frame.bits,
                                        if frame.signed {
                                            lang.ui_text("有符号", "signed")
                                        } else {
                                            lang.ui_text("无符号", "unsigned")
                                        }
                                    ))
                                    .font(FontId::proportional(12.5))
                                    .color(p.text_primary),
                                );
                            }
                        }
                        Content::Comic(r) => r.details(ui, lang, p),
                        Content::Empty => {}
                    });
            });
        if let Some(selection) = selected {
            self.request_frame(selection, 0, true);
        }
        if let Some(name) = image {
            self.show_associated(name);
        }
    }

    fn canvas(&mut self, root: &mut egui::Ui, actual_size: bool) {
        let ctx = &root.ctx().clone();
        let lang = self.language;
        let p = self.theme.palette();
        if let Content::Comic(reader) = &mut self.content {
            if actual_size {
                reader.actual_size();
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(p.canvas_bg))
                .show(root, |ui| {
                    theme::paint_canvas(ui, self.theme);
                    reader.show(ui, self.language, &self.worker, &mut self.ticket);
                });
            if let Some(b) = reader.bookmark()
                && self.session.record(b)
            {
                self.save_after = Some(Instant::now() + Duration::from_millis(400));
            }
            return;
        }
        let mut step = 0;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.canvas_bg))
            .show(root, |ui| {
                theme::paint_canvas(ui, self.theme);
                if matches!(self.content, Content::Empty) {
                    self.welcome(ui, p);
                    return;
                }
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                if !rect.is_positive() {
                    return;
                }
                let painter = ui.painter_at(rect);
                let mut draw_scale = None;
                let size = match &self.content {
                    Content::Raster(view) => Some(view.size()),
                    Content::Slide(slide) => {
                        if let Some((_, [w, h])) = slide.associated.as_ref() {
                            Some([f64::from(*w), f64::from(*h)])
                        } else if slide.associated_name.is_some() {
                            None
                        } else {
                            let base = slide.info.levels[0];
                            draw_scale = slide.info.mpp.map(|m| m[0]);
                            Some([base.width.into(), base.height.into()])
                        }
                    }
                    Content::Exam(exam) => exam.frame.as_ref().map(|frame| {
                        let factor = exam
                            .displayed_index
                            .and_then(|i| exam.selection.stack(&exam.catalog).frames[i].spacing)
                            .map_or(1.0, |[row, col]| (row / col).clamp(0.01, 100.0));
                        [frame.width.into(), f64::from(frame.height) * factor]
                    }),
                    Content::Comic(_) | Content::Empty => None,
                };
                let long_png = matches!(&self.content, Content::Raster(view) if view.long_png());
                let line_scroll_speed = ctx.options(|o| o.input_options.line_scroll_speed);
                let (scroll, pinch, modifiers) = ctx.input(|i| {
                    (
                        i.raw
                            .events
                            .iter()
                            .filter_map(|event| {
                                let egui::Event::MouseWheel {
                                    unit,
                                    delta,
                                    modifiers,
                                    phase: egui::TouchPhase::Move,
                                    ..
                                } = event
                                else {
                                    return None;
                                };
                                let scale = match unit {
                                    egui::MouseWheelUnit::Point => 1.0,
                                    egui::MouseWheelUnit::Line => line_scroll_speed,
                                    egui::MouseWheelUnit::Page => i.content_rect().height(),
                                };
                                let dy = if long_png && modifiers.shift && delta.y == 0. {
                                    delta.x
                                } else {
                                    delta.y
                                };
                                Some(dy * scale)
                            })
                            .sum::<f32>(),
                        i.zoom_delta(),
                        i.modifiers,
                    )
                });
                let on_canvas = response.hovered();
                let zoom_scroll = (!long_png && !matches!(&self.content, Content::Exam(_)))
                    || modifiers.shift
                    || modifiers.command;
                if let Some(size) = size {
                    // Only the initial view uses reading width. Preserve a
                    // user zoom during loading and keep F as the full overview.
                    if let Content::Raster(view) = &mut self.content
                        && view.take_open_at_top()
                        && self.camera.auto_fit
                    {
                        self.camera.fit_width_at_top(rect, size);
                    } else if self.camera.auto_fit {
                        self.camera.fit(rect, size);
                    }
                    if actual_size {
                        self.camera.actual_size(ctx.pixels_per_point(), rect, size);
                    }
                    if response.double_clicked() {
                        self.camera.fit(rect, size);
                    }
                    if response.dragged_by(egui::PointerButton::Primary)
                        || response.dragged_by(egui::PointerButton::Middle)
                    {
                        self.camera.translate(response.drag_delta(), size, rect);
                    }
                    if long_png && on_canvas && !zoom_scroll && pinch == 1.0 && scroll != 0.0 {
                        self.camera.scroll_vertical(scroll, rect, size[1]);
                    }
                    if on_canvas && (pinch != 1.0 || (scroll != 0.0 && zoom_scroll)) {
                        let anchor = response.hover_pos().unwrap_or(rect.center());
                        let factor = if pinch != 1.0 {
                            f64::from(pinch)
                        } else {
                            (f64::from(scroll) / 140.0).clamp(-1.2, 1.2).exp()
                        };
                        self.camera.zoom(factor, anchor, rect, size);
                    }
                }
                match &mut self.content {
                    Content::Raster(view) => {
                        if let Some(plan) = view.draw(&painter, &response, &self.camera, rect, lang)
                        {
                            if matches!(plan, Plan::RasterDetail(_)) {
                                self.loading = true;
                            }
                            self.ticket = self.worker.plan(plan);
                        }
                    }
                    Content::Slide(slide) => {
                        if let (Some((image, _)), Some([w, h])) = (&slide.associated, size) {
                            render::paint_texture(
                                &painter,
                                image,
                                self.camera.project(rect, [0.0, 0.0, w, h]),
                            );
                        } else if slide.associated_name.is_none() {
                            let old_level = slide.canvas.displayed_level;
                            let wanted = slide.canvas.draw(
                                &painter,
                                &self.camera,
                                rect,
                                &slide.info,
                                ctx.pixels_per_point(),
                            );
                            let geometry_changed =
                                slide.navigator.update(self.camera.visible(rect));
                            if self.info
                                && (geometry_changed
                                    || old_level != slide.canvas.displayed_level
                                    || wanted.first().map(|t| t.level)
                                        != slide.requested.first().map(|t| t.level))
                            {
                                ctx.request_repaint();
                            }
                            if wanted != slide.requested {
                                let tiles = wanted
                                    .iter()
                                    .copied()
                                    .filter(|tile| slide.canvas.missing(tile))
                                    .collect();
                                self.ticket = self.worker.plan(Plan::Tiles(tiles));
                                slide.requested = wanted;
                            }
                        }
                        if let Some(mpp) = draw_scale {
                            scale_bar(&painter, rect, mpp / self.camera.pixel_scale(), p);
                        }
                    }
                    Content::Exam(exam) => {
                        if on_canvas && !zoom_scroll && pinch == 1.0 && scroll != 0.0 {
                            if exam.scroll * scroll < 0.0 {
                                exam.scroll = 0.0;
                            }
                            exam.scroll += scroll;
                            if exam.scroll.abs() >= 18.0 {
                                step = -(exam.scroll / 35.0).abs().clamp(1.0, 6.0).floor() as i32
                                    * exam.scroll.signum() as i32;
                                exam.scroll = 0.0;
                            }
                        }
                        if let (Some([w, h]), Some(frame), Some(texture), Some(window)) =
                            (size, &exam.frame, &exam.texture, &mut exam.window)
                        {
                            if response.dragged_by(egui::PointerButton::Secondary) {
                                if window.function == VoiFunction::Lookup {
                                    *window = frame.default_window;
                                    window.function = VoiFunction::LinearExact;
                                }
                                let delta = response.drag_delta();
                                let rate = (window.width * 0.005).clamp(0.05, 1000.0);
                                window.width = (window.width + delta.x * rate).clamp(1.0, f32::MAX);
                                window.center =
                                    (window.center - delta.y * rate).clamp(-f32::MAX, f32::MAX);
                            }
                            let image = self.camera.project(rect, [0.0, 0.0, w, h]);
                            self.gpu.paint(
                                &painter,
                                rect,
                                image,
                                texture,
                                *window,
                                frame.invert ^ exam.inverted,
                            );
                            if let Some(labels) = exam.displayed_index.and_then(|i| {
                                exam.selection.stack(&exam.catalog).frames[i]
                                    .orientation
                                    .as_ref()
                            }) {
                                orientation(&painter, rect, labels, p);
                            }
                        }
                    }
                    Content::Comic(_) | Content::Empty => {}
                }
            });
        if step != 0 {
            self.step(step);
        }
    }
}

impl eframe::App for Viewer {
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        if self.picker.is_none()
            && self.unlock.is_none()
            && let Content::Comic(reader) = &mut self.content
        {
            reader.route_wheel(ctx, input);
        }
    }
    fn on_exit(&mut self) {
        self.flush_session();
    }
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        self.poll(ctx);
        let path = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        });
        if self.picker.is_none()
            && let Some(path) = path
        {
            self.set_source(Some(path));
        }
        if let (Some(dialog), Content::Comic(reader)) = (&mut self.unlock, &self.content) {
            let lang = self.language;
            let path = &reader.book.chapters[reader.chapter];
            let modal = egui::Modal::new("archive_password".into()).show(ctx, |ui| {
                ui.set_width(320.);
                ui.heading(lang.text("输入压缩包密码", "Enter archive password"));
                ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                if dialog.retry {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        lang.text(
                            "密码错误或文件损坏，请重试。",
                            "Wrong password or damaged archive. Try again.",
                        ),
                    );
                }
                let field = ui.add(
                    egui::TextEdit::singleline(&mut dialog.input)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                if field.gained_focus() || !ui.memory(|m| m.focused().is_some()) {
                    field.request_focus();
                }
                ui.horizontal(|ui| {
                    let cancel = ui.button(lang.text("取消", "Cancel")).clicked();
                    let submit = ui
                        .add_enabled(
                            !dialog.input.is_empty(),
                            egui::Button::new(lang.text("打开", "Open")),
                        )
                        .clicked()
                        || (!dialog.input.is_empty() && ui.input(|i| i.key_pressed(Key::Enter)));
                    (cancel, submit)
                })
                .inner
            });
            if modal.should_close() || modal.inner.0 {
                self.unlock = None;
                self.open_source(None, FolderMode::Auto);
            } else if modal.inner.1 {
                self.ticket = self.worker.plan(Plan::Chapter(
                    path.clone(),
                    Some(std::mem::take(&mut dialog.input)),
                ));
                self.loading = true;
                self.unlock = None;
            }
            return;
        }
        if self.picker.is_none() && !ctx.egui_wants_keyboard_input() {
            let (open, folder, fit, next, previous) = ctx.input(|i| {
                (
                    i.key_pressed(Key::O) && i.modifiers.command,
                    i.modifiers.shift,
                    i.key_pressed(Key::F),
                    i.key_pressed(Key::PageDown) || i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::PageUp) || i.key_pressed(Key::ArrowUp),
                )
            });
            if open {
                self.open_dialog(folder);
            }
            if ctx.input(|i| i.key_pressed(Key::I) && i.modifiers.is_none()) {
                self.toggle_info();
            }
            if fit {
                self.fit_view();
            }
            if next {
                self.step(1);
            }
            if previous {
                self.step(-1);
            }
        }
        self.toolbar(root);
        let actual_size = self.status(root);
        self.sidebar(root);
        self.canvas(root, actual_size);
        if let Some(picker) = &mut self.picker {
            match picker.show(ctx, self.language) {
                theme::PickerAction::Open => {}
                theme::PickerAction::Cancel => self.picker = None,
                theme::PickerAction::Apply(mode) => {
                    self.picker = None;
                    if self.theme != mode {
                        match (theme::Appearance { theme: mode }).save() {
                            Ok(()) => {
                                self.theme = mode;
                                theme::apply_theme(ctx, mode);
                            }
                            Err(error) => {
                                self.error =
                                    Some(error.context(Text::pair("外观主题", "Appearance themes")))
                            }
                        }
                    }
                }
            }
        }
        if let Some(at) = self.save_after {
            if at <= Instant::now() {
                self.flush_session();
            }
            if let Some(at) = self.save_after {
                ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
    }
}

fn orientation(
    painter: &egui::Painter,
    rect: Rect,
    [left, right, top, bottom]: &[String; 4],
    p: Palette,
) {
    for (pos, alignment, label) in [
        (
            pos2(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            left,
        ),
        (
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            right,
        ),
        (
            pos2(rect.center().x, rect.top() + 12.0),
            Align2::CENTER_TOP,
            top,
        ),
        (
            pos2(rect.center().x, rect.bottom() - 12.0),
            Align2::CENTER_BOTTOM,
            bottom,
        ),
    ] {
        let font = FontId::monospace(13.0);
        let layout = painter.layout_no_wrap(label.clone(), font.clone(), p.overlay_accent);
        let label_rect = alignment.anchor_size(pos, layout.size());
        painter.rect_filled(
            label_rect.expand2(vec2(6.0, 3.0)),
            CornerRadius::same(4),
            p.overlay_bg,
        );
        painter.text(pos, alignment, label, font, p.overlay_accent);
    }
}

fn scale_bar(painter: &egui::Painter, rect: Rect, units_per_point: f64, p: Palette) {
    let desired = 105.0 * units_per_point;
    let order = 10.0_f64.powf(desired.log10().floor());
    let value = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|n| n * order)
        .take_while(|n| *n <= desired)
        .last()
        .unwrap_or(order);
    let width = (value / units_per_point) as f32;
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let text = if value >= 1000.0 {
        format!("{} mm", value / 1000.0)
    } else {
        format!("{value} μm")
    };
    let start = rect.left_bottom() + vec2(16.0, -22.0);
    let end = start + vec2(width, 0.0);
    painter.rect_filled(
        Rect::from_min_max(start - vec2(8.0, 23.0), end + vec2(24.0, 9.0)),
        CornerRadius::same(5),
        p.overlay_bg,
    );
    let stroke = Stroke::new(1.5_f32, p.overlay_text);
    painter.line_segment([start, end], stroke);
    for tick in [start, end] {
        painter.line_segment([tick - vec2(0.0, 3.0), tick + vec2(0.0, 3.0)], stroke);
    }
    painter.text(
        start - vec2(0.0, 6.0),
        Align2::LEFT_BOTTOM,
        text,
        FontId::proportional(12.0),
        p.overlay_text,
    );
}
