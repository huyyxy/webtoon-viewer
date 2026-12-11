use super::*;
use crate::theme::ToolbarIcon;
use std::path::Path;

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

impl Viewer {
    pub(super) fn toggle_info(&mut self) {
        match &mut self.content {
            Content::Comic(reader) => reader.info = !reader.info,
            Content::Empty => {}
            _ => self.info = !self.info,
        }
    }

    fn open_menu(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.set_min_width(210.);
        for (folder, label, key) in [
            (
                false,
                lang.ui_text("打开文件", "Open File"),
                egui::Modifiers::COMMAND,
            ),
            (
                true,
                lang.ui_text("打开文件夹", "Open Folder"),
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            ),
        ] {
            let shortcut = ui
                .ctx()
                .format_shortcut(&egui::KeyboardShortcut::new(key, Key::O));
            let item = ui.add(egui::Button::new(label).shortcut_text(shortcut));
            let item = if folder {
                item.on_hover_text(lang.ui_text(
                    "打开 DICOM 检查、漫画或单话目录",
                    "Open a DICOM study, comic or chapter folder",
                ))
            } else {
                item.on_hover_text(format!(
                    "CBZ / ZIP / CB7 / 7Z / CBR / RAR / CBT / TAR · JPEG / PNG / WebP / DICOM / {}",
                    crate::source::WSI_EXTENSIONS.join(" / ")
                ))
            };
            if item.clicked() {
                ui.close();
                self.open_dialog(folder);
            }
        }
        if self.path.is_some() {
            ui.separator();
            if ui.button(lang.ui_text("关闭", "Close")).clicked() {
                ui.close();
                if self.comic_open && self.path.as_deref().is_some_and(|p| self.session.close(p)) {
                    self.save_after = Some(Instant::now());
                }
                self.set_source(None);
            }
        }
    }

    pub(super) fn toolbar(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let p = self.theme.bar_palette();
        let lang = self.language;
        let mac = cfg!(target_os = "macos");
        let title_bar = mac && !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        egui::Panel::top("toolbar")
            .exact_size(if mac { 34. } else { 42. })
            .frame(theme::toolbar_frame(p))
            .show(root, |ui| {
                let bar = ui.max_rect();
                theme::paint_band(ui, self.theme, bar.expand2(vec2(12., 0.)));
                if title_bar {
                    let drag =
                        ui.interact(bar, ui.id().with("title drag"), Sense::click_and_drag());
                    if drag.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag.double_clicked() {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    if title_bar {
                        ui.add_space(72.);
                    }
                    let label = lang.ui_text("打开", "Open");
                    let open = theme::dropdown_button(ui, p, label, None);
                    egui::Popup::menu(&open).show(|ui| self.open_menu(ui));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if theme::toolbar_preferences(ui, &mut self.language, p) {
                            self.picker = Some(theme::Picker::new(self.theme));
                        }
                        if !matches!(self.content, Content::Empty) {
                            theme::toolbar_divider(ui, p);
                            let tip = format!("{}  ·  I", lang.ui_text("信息", "Info"));
                            if theme::icon_button(ui, ToolbarIcon::Panel, &tip, p, self.show_info())
                                .clicked()
                            {
                                self.toggle_info();
                            }
                        }
                        let space = ui.available_rect_before_wrap().shrink2(vec2(8., 0.));
                        if space.width() > 40. {
                            let name = self
                                .path
                                .as_deref()
                                .map(file_name)
                                .unwrap_or("Webtoon Viewer".into());
                            let galley =
                                theme::single_line(ui, &name, space.width(), p.text_primary);
                            let width = galley.size().x.min(space.width());
                            let x = (bar.center().x - width * 0.5)
                                .clamp(space.left(), (space.right() - width).max(space.left()));
                            let pos = pos2(x, bar.center().y - galley.size().y * 0.5);
                            let rect = Rect::from_min_size(pos, galley.size());
                            ui.painter().galley(pos, galley, p.text_primary);
                            if let Some(path) = &self.path {
                                ui.interact(rect, ui.id().with("document title"), Sense::hover())
                                    .on_hover_text(path.display().to_string());
                            }
                        }
                    });
                });
            });
        if lang != self.language {
            theme::install_fonts(&ctx, self.language);
            if let Err(error) = (LanguagePreference {
                language: self.language,
            })
            .save()
            {
                self.error = Some(error.context(Text::pair("语言 / Language", "Language / 语言")));
            }
        }
    }

    fn zoom_controls(&mut self, ui: &mut egui::Ui, p: Palette) -> bool {
        let lang = self.language;
        let dpi = ui.ctx().pixels_per_point();
        let scale = match &self.content {
            Content::Comic(r) => r.scale(dpi).map(f64::from),
            Content::Raster(_) => Some(self.camera.pixel_scale() * f64::from(dpi)),
            Content::Slide(s) if s.associated_name.is_none() || s.associated.is_some() => {
                Some(self.camera.pixel_scale() * f64::from(dpi))
            }
            Content::Exam(e) if e.frame.is_some() => {
                Some(self.camera.pixel_scale() * f64::from(dpi))
            }
            _ => None,
        };
        // The enclosing row runs from right to left.
        if theme::toolbar_button(ui, p, "+", false, scale.is_some())
            .on_hover_text(lang.ui_text("放大", "Zoom in"))
            .clicked()
        {
            self.zoom_view(ui.ctx(), 1.25);
        }
        let value = scale.map_or_else(|| "—".into(), |s| format!("{:.1}%", s * 100.));
        ui.add_sized(
            [64., 24.],
            egui::Label::new(RichText::new(value).size(12.).color(p.text_primary)),
        );
        if theme::toolbar_button(ui, p, "−", false, scale.is_some())
            .on_hover_text(lang.ui_text("缩小", "Zoom out"))
            .clicked()
        {
            self.zoom_view(ui.ctx(), 0.8);
        }
        theme::toolbar_divider(ui, p);
        let actual = theme::toolbar_button(ui, p, "1:1", false, scale.is_some())
            .on_hover_text(lang.ui_text("原始大小", "Actual Size"))
            .clicked();
        if theme::icon_button(
            ui,
            ToolbarIcon::Fit,
            lang.ui_text("适应窗口", "Fit to Window"),
            p,
            false,
        )
        .on_hover_text("F")
        .clicked()
        {
            self.fit_view();
        }
        actual
    }

    pub(super) fn status(&mut self, root: &mut egui::Ui) -> bool {
        let p = self.theme.bar_palette();
        let mut actual = false;
        egui::Panel::bottom("status")
            .exact_size(if matches!(self.content, Content::Empty) {
                28.
            } else {
                38.
            })
            .frame(theme::status_frame(p))
            .show(root, |ui| {
                theme::paint_band(ui, self.theme, ui.max_rect().expand2(vec2(12., 0.)));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    if matches!(self.content, Content::Empty) {
                        ui.label(
                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                .size(12.)
                                .color(p.text_muted),
                        );
                    } else {
                        actual = self.zoom_controls(ui, p);
                    }
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        if let Content::Comic(reader) = &mut self.content
                            && let Some(index) = reader.controls(ui, self.language, p)
                        {
                            self.ticket = self.worker.plan(reader.change(index));
                            self.session.record(comic::Bookmark {
                                chapter: reader.book.chapters[index]
                                    .strip_prefix(&reader.book.root)
                                    .unwrap()
                                    .to_owned(),
                                root: reader.book.root.clone(),
                                ..Default::default()
                            });
                            self.save_after = Some(Instant::now());
                            self.loading = true;
                            self.error = None;
                        }
                        self.status_details(ui, p);
                    });
                });
            });
        actual
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui, p: Palette) {
        let rect = ui.available_rect_before_wrap();
        let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
        let lang = self.language;
        let idle = !dragging && !self.loading;
        let recent_count = if idle {
            self.session.recent_books().take(3).count()
        } else {
            0
        };
        let height = 104.
            + if idle { 54. } else { 0. }
            + if recent_count > 0 {
                40. + 32. * recent_count as f32
            } else {
                0.
            };
        let column = Rect::from_center_size(
            rect.center(),
            vec2((rect.width() - 40.).clamp(1., 380.), height),
        );
        if dragging {
            ui.painter().rect(
                rect.shrink(12.),
                12.,
                p.selected_bg,
                Stroke::new(2., p.selected_border),
                egui::StrokeKind::Inside,
            );
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
            ui.vertical_centered(|ui| {
                let (mark, _) = ui.allocate_exact_size(vec2(54., 54.), Sense::hover());
                ui.painter().rect_filled(mark, 14., p.surface_popup);
                if self.loading {
                    egui::Spinner::new()
                        .color(p.accent_text)
                        .size(24.)
                        .paint_at(ui, mark.shrink(15.));
                } else {
                    theme::draw_icon(
                        ui.painter(),
                        ToolbarIcon::Book,
                        mark.center(),
                        2.,
                        p.accent_text,
                    );
                }
                ui.add_space(6.);
                let title = if dragging {
                    lang.ui_text("松开以打开", "Release to open")
                } else if self.loading {
                    lang.ui_text("正在打开影像", "Opening image…")
                } else if self.error.is_some() {
                    lang.ui_text("无法打开影像", "Couldn’t open image")
                } else {
                    lang.ui_text("将漫画或图片拖到这里", "Drop a comic or image here")
                };
                ui.label(RichText::new(title).size(20.).color(p.text_primary));
                if !idle {
                    return;
                }
                ui.add_space(8.);
                ui.columns(2, |columns| {
                    for (column, (folder, label)) in columns.iter_mut().zip([
                        (true, lang.ui_text("打开文件夹", "Open Folder")),
                        (false, lang.ui_text("打开文件", "Open File")),
                    ]) {
                        let button = egui::Button::new(RichText::new(label).color(if folder {
                            p.accent_text
                        } else {
                            p.text_primary
                        }))
                        .truncate()
                        .fill(if folder {
                            p.selected_bg
                        } else {
                            p.surface_control
                        })
                        .stroke(Stroke::new(
                            1.,
                            if folder {
                                p.selected_border
                            } else {
                                p.border_control
                            },
                        ));
                        if column
                            .add_sized([column.available_width(), 34.], button)
                            .on_hover_text(label)
                            .clicked()
                        {
                            self.open_dialog(folder);
                        }
                    }
                });
            });
            if recent_count > 0 {
                ui.add_space(16.);
                theme::section_title(ui, p, lang.ui_text("继续阅读", "Continue reading"));
                let mut open = None;
                for book in self.session.recent_books().take(recent_count) {
                    let name = file_name(&book.root);
                    let caption = if book.chapter.as_os_str().is_empty() {
                        name.into_owned()
                    } else {
                        format!("{name}   ·   {}", file_name(&book.chapter))
                    };
                    let row = egui::Button::new(caption).truncate().right_text("");
                    if ui
                        .add_sized([ui.available_width(), 28.], row)
                        .on_hover_text(book.root.display().to_string())
                        .clicked()
                    {
                        open = Some(book.root.clone());
                    }
                }
                if open.is_some() {
                    self.open_source(open, FolderMode::Comic);
                }
            }
        });
    }
}
