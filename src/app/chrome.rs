use super::*;
use crate::{interaction::DISPLAY_MODES, theme::ToolbarIcon};
use std::path::Path;

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn mode_label(lang: Language, mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Auto => lang.ui_text("自动", "Auto"),
        DisplayMode::Fit => lang.ui_text("适应窗口", "Fit to Window"),
        DisplayMode::Width => lang.ui_text("适应宽度", "Fit to Width"),
        DisplayMode::Height => lang.ui_text("适应高度", "Fit to Height"),
        DisplayMode::Actual => lang.ui_text("原始大小", "Actual Size"),
        DisplayMode::Custom => lang.ui_text("自定义", "Custom"),
    }
}

fn display_controls(
    ui: &mut egui::Ui,
    p: Palette,
    lang: Language,
    current: DisplayMode,
) -> Option<DisplayMode> {
    let mut action = None;
    let width = (ui.available_width() - 300.).clamp(92., 160.);
    let label = mode_label(lang, current);
    let menu = theme::dropdown_button(ui, p, label, Some(width)).on_hover_text(format!(
        "{}  ·  {label}",
        lang.ui_text("显示模式", "Display mode")
    ));
    egui::Popup::menu(&menu).show(|ui| {
        ui.set_min_width(210.);
        for (mode, key) in DISPLAY_MODES {
            let name = mode_label(lang, mode);
            let label = if mode == DisplayMode::Actual {
                format!("{name} (1:1)")
            } else {
                name.to_owned()
            };
            let button = egui::Button::selectable(current == mode, label).shortcut_text(key.name());
            if ui.add(button).clicked() {
                action = Some(mode);
                ui.close();
            }
        }
    });
    action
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
                    "CBZ / ZIP / CB7 / 7Z / CBR / RAR / CBT / TAR · {} / DICOM / {}",
                    crate::picture::LABEL,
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

    fn settings_menu(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.set_min_width(190.);
        let mut record = self.session.record_history;
        if ui
            .checkbox(
                &mut record,
                lang.ui_text("记录阅读历史", "Record reading history"),
            )
            .changed()
            && self.session.set_record_history(record)
        {
            self.save_after = Some(Instant::now());
            self.flush_session();
        }
        ui.separator();
        if ui
            .add_enabled(
                self.session.has_history(),
                egui::Button::new(lang.ui_text("清除阅读历史", "Clear reading history")),
            )
            .clicked()
        {
            ui.close();
            if self.session.clear() {
                self.save_after = Some(Instant::now());
                self.flush_session();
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
                        let settings = theme::icon_button(
                            ui,
                            ToolbarIcon::Settings,
                            lang.ui_text("设置", "Settings"),
                            p,
                            false,
                        );
                        egui::Popup::menu(&settings).show(|ui| self.settings_menu(ui));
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

    fn zoom_controls(&mut self, ui: &mut egui::Ui, p: Palette) {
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
            self.view_action(ViewAction::Zoom(1.25));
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
            self.view_action(ViewAction::Zoom(0.8));
        }
        theme::toolbar_divider(ui, p);
        if let Some(mode) = ui
            .add_enabled_ui(scale.is_some(), |ui| {
                display_controls(ui, p, lang, self.display_mode())
            })
            .inner
        {
            self.view_action(ViewAction::Mode(mode));
        }
    }

    pub(super) fn status(&mut self, root: &mut egui::Ui) {
        let p = self.theme.bar_palette();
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
                        self.zoom_controls(ui, p);
                    }
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.shrink_clip_rect(ui.max_rect());
                        if let Content::Comic(reader) = &mut self.content
                            && let Some(index) = reader.controls(ui, self.language, p)
                        {
                            self.ticket = self.worker.plan(reader.change(index));
                            if self.session.record(comic::Bookmark {
                                chapter: reader.book.chapters[index]
                                    .strip_prefix(&reader.book.root)
                                    .unwrap()
                                    .to_owned(),
                                root: reader.book.root.clone(),
                                ..Default::default()
                            }) {
                                self.save_after = Some(Instant::now());
                            }
                            self.loading = true;
                            self.error = None;
                        }
                        self.status_details(ui, p);
                    });
                });
            });
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui, p: Palette) {
        let rect = ui.available_rect_before_wrap();
        let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
        let lang = self.language;
        let idle = !dragging && !self.loading;
        let recent_count = if idle && self.session.record_history {
            self.session.recent_books().take(3).count()
        } else {
            0
        };
        let height = 36.
            + if self.loading { 38. } else { 0. }
            + if idle { 56. } else { 0. }
            + if recent_count > 0 {
                52. + 36. * recent_count as f32
            } else {
                0.
            };
        let center = pos2(
            rect.center().x,
            (rect.center().y - 10.).max(rect.top() + height * 0.5),
        );
        let column =
            Rect::from_center_size(center, vec2((rect.width() - 40.).clamp(1., 380.), height));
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
                if self.loading {
                    let (mark, _) = ui.allocate_exact_size(vec2(28., 28.), Sense::hover());
                    egui::Spinner::new()
                        .color(p.accent_text)
                        .size(26.)
                        .paint_at(ui, mark);
                    ui.add_space(10.);
                }
                let title = if dragging {
                    lang.ui_text("松开以打开", "Release to open")
                } else if self.loading {
                    lang.ui_text("正在打开影像", "Opening image…")
                } else if self.error.is_some() {
                    lang.ui_text("无法打开影像", "Couldn’t open image")
                } else {
                    lang.ui_text("将漫画或图片拖到这里", "Drop a comic or image here")
                };
                ui.label(
                    RichText::new(title)
                        .size(22.)
                        .strong()
                        .color(p.text_primary),
                );
                if !idle {
                    return;
                }
                ui.add_space(20.);
                ui.horizontal(|ui| {
                    let gap = 10.;
                    let width = ((ui.available_width() - gap) * 0.5).max(1.);
                    ui.spacing_mut().item_spacing.x = gap;
                    for (folder, label) in [
                        (true, lang.ui_text("打开文件夹", "Open Folder")),
                        (false, lang.ui_text("打开文件", "Open File")),
                    ] {
                        if welcome_action_button(ui, p, label, folder, width).clicked() {
                            self.open_dialog(folder);
                        }
                    }
                });
            });
            if recent_count > 0 {
                ui.add_space(28.);
                ui.horizontal(|ui| {
                    ui.add_space(10.);
                    ui.label(
                        RichText::new(lang.ui_text("继续阅读", "Continue reading"))
                            .size(12.)
                            .color(p.text_muted),
                    );
                });
                ui.add_space(4.);
                ui.spacing_mut().item_spacing.y = 2.;
                let mut open = None;
                for book in self.session.recent_books().take(recent_count) {
                    let name = file_name(&book.root);
                    let chapter = if book.chapter.as_os_str().is_empty() {
                        None
                    } else {
                        Some(file_name(&book.chapter))
                    };
                    if welcome_recent_row(
                        ui,
                        p,
                        &name,
                        chapter.as_deref(),
                        &book.root.display().to_string(),
                    )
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

fn welcome_action_button(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    primary: bool,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 36.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let active = response.is_pointer_button_down_on();
        let (fill, text_color) = if primary {
            let fg = theme::on_accent(p.accent);
            let bg = if active {
                p.accent.lerp_to_gamma(fg, 0.18)
            } else if hovered {
                p.accent.lerp_to_gamma(fg, 0.10)
            } else {
                p.accent
            };
            (bg, fg)
        } else {
            let bg = if active {
                p.active_bg
            } else if hovered {
                p.hover_bg
            } else {
                p.surface_popup
            };
            (bg, p.text_primary)
        };
        ui.painter().rect_filled(rect, 8., fill);
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_owned(),
            egui::FontId::proportional(13.5),
            text_color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((width - 20.).max(1.));
        let galley = ui.painter().layout_job(job);
        let pos = pos2(
            (rect.center().x - galley.size().x * 0.5).round(),
            (rect.center().y - galley.size().y * 0.5).round(),
        );
        ui.painter().galley(pos, galley, text_color);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

fn welcome_recent_row(
    ui: &mut egui::Ui,
    p: Palette,
    name: &str,
    chapter: Option<&str>,
    tooltip: &str,
) -> egui::Response {
    let width = ui.available_width().max(40.);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let active = response.is_pointer_button_down_on();
        if active {
            ui.painter().rect_filled(rect, 8., p.active_bg);
        } else if hovered {
            ui.painter().rect_filled(rect, 8., p.hover_bg);
        }
        let mut job = egui::text::LayoutJob::default();
        job.append(
            name,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(13.5),
                color: p.text_primary,
                ..Default::default()
            },
        );
        if let Some(chapter) = chapter {
            job.append(
                &format!("  ·  {chapter}"),
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::proportional(12.5),
                    color: if hovered {
                        p.text_secondary
                    } else {
                        p.text_muted
                    },
                    ..Default::default()
                },
            );
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width((width - 34.).max(1.));
        let galley = ui.painter().layout_job(job);
        let pos = pos2(
            rect.left() + 10.,
            (rect.center().y - galley.size().y * 0.5).round(),
        );
        ui.painter().galley(pos, galley, p.text_primary);

        let chevron_color = if hovered { p.accent_text } else { p.text_muted };
        let c = pos2(rect.right() - 12., rect.center().y);
        ui.painter().add(egui::Shape::line(
            vec![c + vec2(-2., -3.5), c + vec2(1.5, 0.), c + vec2(-2., 3.5)],
            Stroke::new(1.3, chevron_color),
        ));
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_menu_preserves_shortcuts_without_duplicate_buttons() {
        let click = |pos| {
            [true, false].map(|pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            })
        };
        let find = |output: &egui::FullOutput, text: &str| {
            output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        for width in [480., 720.] {
            let ctx = Context::default();
            let p = theme::NIGHT_PALETTE;
            let render = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 500.))),
                    events,
                    ..Default::default()
                };
                let mut selected = None;
                let output = ctx.run_ui(input, |root| {
                    egui::Panel::bottom("status")
                        .exact_size(38.)
                        .frame(theme::status_frame(p))
                        .show(root, |ui| {
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.;
                                ui.add_space(148.); // Zoom out, percentage and zoom in.
                                selected =
                                    display_controls(ui, p, Language::English, DisplayMode::Custom);
                                assert!(ui.available_width() >= 200., "chapter controls");
                            });
                        });
                });
                (output, selected)
            };
            for (mode, key) in DISPLAY_MODES {
                let (bar, _) = render(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]);
                assert_eq!(
                    ctx.input(crate::interaction::shortcut),
                    Some(ViewAction::Mode(mode))
                );
                assert!(find(&bar, "1:1").is_none());
                render(click(find(&bar, "Custom").unwrap()).into());
                let (menu, _) = render(vec![]);
                let item = find(&menu, key.name()).expect("menu shortcut");
                assert_eq!(render(click(item).into()).1, Some(mode));
            }
        }
    }
}
