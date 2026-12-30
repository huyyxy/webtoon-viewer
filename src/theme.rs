use crate::i18n::Language;
use eframe::egui::{
    self, Align, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextStyle, Ui,
    WidgetText, pos2, vec2,
};
use std::sync::Arc;

mod picker;
mod presets;
pub use picker::{Picker, PickerAction, paint_band, paint_canvas};
pub use presets::{Appearance, ThemeMode};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub canvas_bg: Color32,
    pub surface_bar: Color32,
    pub surface_panel: Color32,
    pub surface_control: Color32,
    pub surface_popup: Color32,
    pub border_subtle: Color32,
    pub border_control: Color32,
    pub border_hover: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub hover_bg: Color32,
    pub active_bg: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub selected_bg: Color32,
    pub selected_hover_bg: Color32,
    pub selected_border: Color32,
    pub error_text: Color32,
    pub overlay_bg: Color32,
    pub overlay_text: Color32,
    pub overlay_accent: Color32,
}

pub const NIGHT_PALETTE: Palette = Palette {
    dark: true,
    canvas_bg: Color32::from_rgb(23, 22, 20),
    surface_bar: Color32::from_rgb(35, 33, 30),
    surface_panel: Color32::from_rgb(35, 33, 30),
    surface_control: Color32::from_rgb(48, 45, 41),
    surface_popup: Color32::from_rgb(43, 40, 36),
    border_subtle: Color32::from_rgb(56, 52, 47),
    border_control: Color32::from_rgb(74, 69, 62),
    border_hover: Color32::from_rgb(106, 98, 88),
    text_primary: Color32::from_rgb(240, 236, 228),
    text_secondary: Color32::from_rgb(176, 169, 158),
    text_muted: Color32::from_rgb(126, 119, 110),
    hover_bg: Color32::from_rgb(55, 51, 46),
    active_bg: Color32::from_rgb(65, 60, 54),
    accent: Color32::from_rgb(229, 169, 53),
    accent_text: Color32::from_rgb(244, 200, 98),
    selected_bg: Color32::from_rgb(56, 46, 29),
    selected_hover_bg: Color32::from_rgb(68, 56, 34),
    selected_border: Color32::from_rgb(122, 94, 41),
    error_text: Color32::from_rgb(244, 134, 134),
    overlay_bg: Color32::from_rgba_premultiplied(16, 15, 13, 204),
    overlay_text: Color32::from_rgb(244, 240, 234),
    overlay_accent: Color32::from_rgb(246, 204, 108),
};

pub const DAY_PALETTE: Palette = Palette {
    dark: false,
    canvas_bg: Color32::from_rgb(235, 232, 226),
    surface_bar: Color32::from_rgb(247, 245, 240),
    surface_panel: Color32::from_rgb(252, 251, 248),
    surface_control: Color32::from_rgb(241, 238, 232),
    surface_popup: Color32::from_rgb(252, 251, 248),
    border_subtle: Color32::from_rgb(225, 220, 212),
    border_control: Color32::from_rgb(204, 198, 188),
    border_hover: Color32::from_rgb(162, 154, 142),
    text_primary: Color32::from_rgb(36, 32, 27),
    text_secondary: Color32::from_rgb(98, 91, 82),
    text_muted: Color32::from_rgb(148, 140, 129),
    hover_bg: Color32::from_rgb(239, 235, 228),
    active_bg: Color32::from_rgb(229, 224, 215),
    accent: Color32::from_rgb(181, 105, 20),
    accent_text: Color32::from_rgb(138, 78, 12),
    selected_bg: Color32::from_rgb(249, 238, 216),
    selected_hover_bg: Color32::from_rgb(244, 229, 198),
    selected_border: Color32::from_rgb(220, 185, 122),
    error_text: Color32::from_rgb(204, 54, 54),
    overlay_bg: Color32::from_rgba_premultiplied(20, 18, 15, 194),
    overlay_text: Color32::from_rgb(248, 245, 240),
    overlay_accent: Color32::from_rgb(246, 204, 108),
};

pub fn install_fonts(ctx: &Context, language: Language) {
    let mut fonts = FontDefinitions::default();
    let cjk = "BitPath Sans SC";
    fonts.font_data.insert(
        cjk.to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/BitPathSansSC.otf"
        ))),
    );
    // Use BitPath Sans SC (Noto Sans CJK SC) as the primary proportional font
    // so Chinese, Latin, and numeric glyphs share a consistent weight and baseline.
    if let Some(proportional) = fonts.families.get_mut(&FontFamily::Proportional) {
        proportional.insert(0, cjk.to_owned());
    }
    if let Some(monospace) = fonts.families.get_mut(&FontFamily::Monospace) {
        monospace.push(cjk.to_owned());
    }
    // Keep the script-specific faces ahead of partial system fallbacks so a
    // shaping cluster stays together, including stacked Tibetan consonants.
    for (name, bytes) in [
        (
            "Tibetan",
            include_bytes!("../assets/fonts/Tibetan.ttf").as_slice(),
        ),
        (
            "Arabic",
            include_bytes!("../assets/fonts/Arabic.ttf").as_slice(),
        ),
        (
            "Korean",
            include_bytes!("../assets/fonts/Korean.ttf").as_slice(),
        ),
        (
            "Thai",
            include_bytes!("../assets/fonts/Thai.ttf").as_slice(),
        ),
        (
            "Myanmar",
            include_bytes!("../assets/fonts/Myanmar.ttf").as_slice(),
        ),
        (
            "Khmer",
            include_bytes!("../assets/fonts/Khmer.ttf").as_slice(),
        ),
        ("Lao", include_bytes!("../assets/fonts/Lao.ttf").as_slice()),
        ("Yi", include_bytes!("../assets/fonts/Yi.ttf").as_slice()),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    }
    for (locale, name, bytes) in [
        (
            Language::Vietnamese,
            "Noto Sans Vietnamese",
            include_bytes!("../assets/fonts/Vietnamese.ttf").as_slice(),
        ),
        (
            Language::Japanese,
            "Noto Sans CJK JP",
            include_bytes!("../assets/fonts/Japanese.otf").as_slice(),
        ),
        (
            Language::TraditionalChinese,
            "Noto Sans CJK TC",
            include_bytes!("../assets/fonts/TraditionalChinese.otf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let faces = fonts.families.entry(family).or_default();
            if language == locale {
                faces.insert(0, name.into());
            } else {
                faces.push(name.into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &Context, mode: ThemeMode) {
    let p = mode.palette();
    ctx.set_theme(if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });

    let mut style = egui::Style::default();
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = p.surface_panel;
    visuals.window_fill = p.surface_popup;
    visuals.faint_bg_color = p.surface_control;
    visuals.extreme_bg_color = p.surface_control;
    visuals.code_bg_color = p.surface_control;
    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent_text;
    visuals.warn_fg_color = p.error_text;
    visuals.error_fg_color = p.error_text;

    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.window_shadow = if p.dark {
        Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(96),
        }
    } else {
        Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(24),
        }
    };
    visuals.popup_shadow = visuals.window_shadow;

    visuals.selection.bg_fill = p.selected_bg;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    let radius = CornerRadius::same(6);

    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = radius;
    visuals.widgets.noninteractive.expansion = 0.0;

    visuals.widgets.inactive.bg_fill = p.surface_control;
    visuals.widgets.inactive.weak_bg_fill = p.surface_control;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_control);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = radius;
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = p.hover_bg;
    visuals.widgets.hovered.weak_bg_fill = p.hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_hover);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = radius;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = p.active_bg;
    visuals.widgets.active.weak_bg_fill = p.active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = radius;
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = p.selected_bg;
    visuals.widgets.open.weak_bg_fill = p.selected_bg;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.selected_border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.accent_text);
    visuals.widgets.open.corner_radius = radius;
    visuals.widgets.open.expansion = 0.0;

    visuals.striped = false;
    visuals.button_frame = true;
    visuals.collapsing_header_frame = false;

    style.visuals = visuals;

    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(14.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();

    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.interact_size = vec2(32.0, 26.0);
    style.spacing.combo_height = 240.0;
    style.spacing.indent = 14.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.tooltip_delay = 0.35;

    ctx.set_style_of(ctx.theme(), style);
}

pub fn toolbar_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.surface_bar)
        .inner_margin(Margin::symmetric(12, 0))
        .stroke(Stroke::NONE)
}

pub fn status_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.surface_bar)
        .inner_margin(Margin::symmetric(12, 0))
        .stroke(Stroke::NONE)
}

fn optical_text_y(rect: Rect, galley: &egui::Galley) -> f32 {
    let bounds = galley.mesh_bounds;
    if bounds.is_positive() {
        (rect.center().y - bounds.center().y).round()
    } else {
        (rect.center().y - galley.size().y * 0.5).round()
    }
}

pub fn sidebar_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.surface_panel)
        .inner_margin(Margin::symmetric(14, 12))
        .stroke(Stroke::NONE)
}

pub fn toolbar_divider(ui: &mut Ui, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.center().x, rect.top() + 1.0),
            pos2(rect.center().x, rect.bottom() - 1.0),
        ],
        Stroke::new(1.0_f32, p.border_subtle),
    );
}

pub fn section_divider(ui: &mut Ui, p: Palette) {
    ui.add_space(6.0);
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.center().y),
            pos2(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0_f32, p.border_subtle),
    );
    ui.add_space(6.0);
}

pub fn section_title(ui: &mut Ui, p: Palette, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title)
            .font(FontId::proportional(12.5))
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(2.0);
}

pub fn toolbar_button(
    ui: &mut Ui,
    p: Palette,
    label: &str,
    selected: bool,
    enabled: bool,
) -> Response {
    let painter = ui.painter().clone();
    ui.add_enabled(enabled, |ui: &mut Ui| {
        let enabled = ui.is_enabled();
        let font = FontId::proportional(14.0);
        let text_color = if !enabled {
            p.text_secondary
        } else if selected {
            p.accent_text
        } else {
            p.text_primary
        };
        let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
        let min_width = if label.chars().count() == 1 {
            28.0
        } else {
            0.0
        };
        let desired = vec2((galley.size().x + 20.0).max(min_width), 28.0);
        let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        if ui.is_rect_visible(rect) {
            let hovered = enabled && response.hovered();
            let active = enabled && response.is_pointer_button_down_on();
            let (fill, stroke) = if !enabled {
                (Color32::TRANSPARENT, Stroke::NONE)
            } else if selected {
                let bg = if active || hovered {
                    p.selected_hover_bg
                } else {
                    p.selected_bg
                };
                (bg, Stroke::new(1.0_f32, p.selected_border))
            } else if active {
                (p.active_bg, Stroke::NONE)
            } else if hovered {
                (p.hover_bg, Stroke::NONE)
            } else {
                (Color32::TRANSPARENT, Stroke::NONE)
            };

            if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
                painter.rect(
                    rect,
                    CornerRadius::same(6),
                    fill,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            let text_pos = pos2(
                (rect.center().x - galley.size().x * 0.5).round(),
                rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(text_pos, galley, text_color);
        }

        if enabled {
            response.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            response
        }
    })
}

pub fn single_line(ui: &Ui, label: &str, width: f32, color: Color32) -> Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(label.into(), FontId::proportional(13.), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

pub fn dropdown_button(ui: &mut Ui, p: Palette, label: &str, fixed_width: Option<f32>) -> Response {
    let enabled = ui.is_enabled();
    let max_label_width = fixed_width.map_or(f32::INFINITY, |w| (w - 32.).max(1.));
    let measure = single_line(ui, label, max_label_width, p.text_primary);
    let width = fixed_width.unwrap_or(measure.size().x + 32.);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, enabled, label));
    if ui.is_rect_visible(rect) {
        let open = enabled
            && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let hovered = enabled && (response.hovered() || response.has_focus());
        let active = enabled && response.is_pointer_button_down_on();
        let (fill, border, text_color, chevron_color) = if !enabled {
            (
                p.surface_control,
                p.border_subtle,
                p.text_muted,
                p.text_muted,
            )
        } else if open {
            (
                p.selected_bg,
                p.selected_border,
                p.accent_text,
                p.accent_text,
            )
        } else if active {
            (p.active_bg, p.border_hover, p.text_primary, p.text_primary)
        } else if hovered {
            (p.hover_bg, p.border_hover, p.text_primary, p.text_primary)
        } else {
            (
                p.surface_control,
                p.border_subtle,
                p.text_primary,
                p.text_secondary,
            )
        };
        let galley = single_line(ui, label, (rect.width() - 32.).max(1.), text_color);
        ui.painter()
            .rect(rect, 6., fill, Stroke::new(1., border), StrokeKind::Inside);
        ui.painter().galley(
            pos2(rect.left() + 9., optical_text_y(rect, &galley)),
            galley,
            text_color,
        );
        let c = pos2(rect.right() - 11., rect.center().y);
        let dir = if open { -1. } else { 1. };
        ui.painter().add(egui::Shape::line(
            vec![
                c + vec2(-3.5, -1.5 * dir),
                c + vec2(0., 2. * dir),
                c + vec2(3.5, -1.5 * dir),
            ],
            Stroke::new(1.4, chevron_color),
        ));
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn menu_divider(ui: &mut Ui, p: Palette) {
    ui.add_space(3.0);
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left() + 6.0, rect.center().y),
            pos2(rect.right() - 6.0, rect.center().y),
        ],
        Stroke::new(1.0_f32, p.border_subtle),
    );
    ui.add_space(3.0);
}

pub fn menu_item(
    ui: &mut Ui,
    p: Palette,
    selected: bool,
    label: &str,
    hint: Option<&str>,
    shortcut: Option<&str>,
) -> Response {
    let width = ui.available_width().max(120.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let focused = response.has_focus();
        let active = response.is_pointer_button_down_on();
        let (fill, stroke) = if selected {
            let bg = if hovered || active || focused {
                p.selected_hover_bg
            } else {
                p.selected_bg
            };
            let stroke = if focused {
                Stroke::new(1.5_f32, p.accent)
            } else {
                Stroke::new(1.0_f32, p.selected_border)
            };
            (bg, stroke)
        } else if active {
            (
                p.active_bg,
                if focused {
                    Stroke::new(1.5_f32, p.accent)
                } else {
                    Stroke::NONE
                },
            )
        } else if hovered || focused {
            (
                p.hover_bg,
                if focused {
                    Stroke::new(1.5_f32, p.accent)
                } else {
                    Stroke::NONE
                },
            )
        } else {
            (Color32::TRANSPARENT, Stroke::NONE)
        };
        if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }

        if selected {
            let c = pos2(rect.left() + 13.5, rect.center().y + 0.5);
            ui.painter().add(egui::Shape::line(
                vec![
                    c + vec2(-3.5, -0.5),
                    c + vec2(-1.0, 2.5),
                    c + vec2(4.0, -3.5),
                ],
                Stroke::new(1.6, p.accent_text),
            ));
        }

        let mut text_right = rect.right() - 10.0;
        if let Some(key) = shortcut {
            let key_color = if selected {
                p.accent_text
            } else if hovered || focused {
                p.text_primary
            } else {
                p.text_secondary
            };
            let key_galley =
                ui.painter()
                    .layout_no_wrap(key.to_owned(), FontId::monospace(11.0), key_color);
            let badge_w = (key_galley.size().x + 10.0).max(20.0);
            let badge_rect = Rect::from_center_size(
                pos2(rect.right() - 8.0 - badge_w * 0.5, rect.center().y),
                vec2(badge_w, 18.0),
            );
            let (badge_fill, badge_stroke) = if selected {
                (
                    p.surface_popup.lerp_to_gamma(p.accent, 0.16),
                    p.selected_border,
                )
            } else {
                (p.surface_control, p.border_control)
            };
            ui.painter().rect(
                badge_rect,
                CornerRadius::same(4),
                badge_fill,
                Stroke::new(1.0, badge_stroke),
                StrokeKind::Inside,
            );
            ui.painter().galley(
                pos2(
                    (badge_rect.center().x - key_galley.size().x * 0.5).round(),
                    optical_text_y(badge_rect, &key_galley),
                ),
                key_galley,
                key_color,
            );
            text_right = badge_rect.left() - 10.0;
        }

        let label_left = rect.left() + 26.0;
        let max_text_width = (text_right - label_left).max(1.0);
        let text_color = if selected {
            p.accent_text
        } else {
            p.text_primary
        };
        let mut job = egui::text::LayoutJob::default();
        job.append(
            label,
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: text_color,
                ..Default::default()
            },
        );
        if let Some(hint) = hint {
            job.append(
                &format!("  ·  {hint}"),
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(11.5),
                    color: if selected {
                        p.text_secondary
                    } else {
                        p.text_muted
                    },
                    ..Default::default()
                },
            );
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_text_width);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(label_left, optical_text_y(rect, &galley)),
            galley,
            text_color,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy)]
pub enum ToolbarIcon {
    Panel,
    Previous,
    Next,
    Globe,
    Palette,
    Settings,
}

pub fn on_accent(color: Color32) -> Color32 {
    let luma = u32::from(color.r()) * 299 + u32::from(color.g()) * 587 + u32::from(color.b()) * 114;
    if luma >= 150_000 {
        Color32::from_rgb(28, 24, 20)
    } else {
        Color32::from_rgb(252, 250, 246)
    }
}

pub fn icon_button(
    ui: &mut Ui,
    icon: ToolbarIcon,
    label: &str,
    p: Palette,
    selected: bool,
) -> Response {
    let response = ui.add(
        egui::Button::new("")
            .min_size(vec2(30.0, 28.0))
            .fill(if selected {
                p.selected_bg
            } else {
                p.surface_control
            })
            .stroke(Stroke::new(
                1.0_f32,
                if selected {
                    p.selected_border
                } else {
                    p.border_subtle
                },
            ))
            .corner_radius(6),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let c = response.rect.center();
    let painter = ui.painter();
    let color = if !ui.is_enabled() {
        p.text_muted
    } else if selected || response.hovered() || response.has_focus() {
        p.accent_text
    } else {
        p.text_primary
    };
    draw_icon(painter, icon, c, 1.0, color);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub fn draw_icon(
    painter: &egui::Painter,
    icon: ToolbarIcon,
    c: egui::Pos2,
    scale: f32,
    color: Color32,
) {
    let stroke = Stroke::new(1.4 * scale, color);
    match icon {
        ToolbarIcon::Panel => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(15., 12.) * scale),
                2.,
                stroke,
                StrokeKind::Middle,
            );
            painter.line_segment(
                [c + vec2(2., -6.) * scale, c + vec2(2., 6.) * scale],
                stroke,
            );
        }
        ToolbarIcon::Previous | ToolbarIcon::Next => {
            let sign = if matches!(icon, ToolbarIcon::Next) {
                1.
            } else {
                -1.
            };
            painter.add(egui::Shape::line(
                vec![
                    c + vec2(-2. * sign, -4.) * scale,
                    c + vec2(2. * sign, 0.) * scale,
                    c + vec2(-2. * sign, 4.) * scale,
                ],
                stroke,
            ));
        }
        ToolbarIcon::Globe => {
            painter.circle_stroke(c, 7.0 * scale, stroke);
            painter.add(egui::epaint::EllipseShape::stroke(
                c,
                vec2(3.3, 7.0) * scale,
                stroke,
            ));
            painter.line_segment(
                [c - vec2(7.0, 0.0) * scale, c + vec2(7.0, 0.0) * scale],
                stroke,
            );
        }
        ToolbarIcon::Palette => {
            painter.circle_stroke(c, 7.6 * scale, stroke);
            for offset in [vec2(-3.8, -1.0), vec2(-1.4, -4.0), vec2(2.4, -3.5)] {
                painter.circle_filled(c + offset * scale, 1.15 * scale, color);
            }
            painter.circle_stroke(c + vec2(3.1, 2.5) * scale, 1.65 * scale, stroke);
        }
        ToolbarIcon::Settings => {
            painter.circle_stroke(c, 2.5 * scale, stroke);
            painter.circle_stroke(c, 5.2 * scale, stroke);
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = vec2(angle.cos(), angle.sin());
                painter.line_segment([c + dir * (5.2 * scale), c + dir * (7.5 * scale)], stroke);
            }
        }
    }
}

pub fn toolbar_preferences(ui: &mut Ui, language: &mut Language, p: Palette) -> bool {
    let open_picker = icon_button(
        ui,
        ToolbarIcon::Palette,
        language.ui_text("外观主题", "Appearance themes"),
        p,
        false,
    )
    .clicked();
    let globe = icon_button(
        ui,
        ToolbarIcon::Globe,
        language.ui_text("语言 / Language", "Language / 语言"),
        p,
        false,
    );
    egui::Popup::menu(&globe).show(|ui| {
        ui.horizontal_top(|ui| {
            for column in Language::MENU.chunks(Language::MENU.len().div_ceil(2)) {
                ui.vertical(|ui| {
                    for &(value, label) in column {
                        if ui.selectable_value(language, value, label).clicked() {
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    open_picker
}

pub fn selectable_row(ui: &mut Ui, p: Palette, selected: bool, label: &str) -> Response {
    let width = ui.available_width().max(40.0);
    let desired = vec2(width, 28.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let active = response.is_pointer_button_down_on();
        let (fill, stroke) = if selected {
            let bg = if hovered || active {
                p.selected_hover_bg
            } else {
                p.selected_bg
            };
            (bg, Stroke::new(1.0_f32, p.selected_border))
        } else if active {
            (p.active_bg, Stroke::NONE)
        } else if hovered {
            (p.hover_bg, Stroke::NONE)
        } else {
            (Color32::TRANSPARENT, Stroke::NONE)
        };

        if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }

        if selected {
            let bar = Rect::from_min_max(
                pos2(rect.left() + 3.0, rect.top() + 6.0),
                pos2(rect.left() + 5.5, rect.bottom() - 6.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), p.accent);
        }

        let text_color = if selected {
            p.accent_text
        } else if hovered {
            p.text_primary
        } else {
            p.text_secondary
        };
        let font = FontId::proportional(12.8);
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, text_color);
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 12.0, rect.top()),
            pos2(rect.right() - 8.0, rect.bottom()),
        );
        let text_pos = pos2(text_rect.left(), optical_text_y(rect, &galley));
        ui.painter()
            .with_clip_rect(text_rect)
            .galley(text_pos, galley, text_color);
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn toggle_switch(ui: &mut Ui, p: Palette, value: &mut bool, label: &str) -> Response {
    let width = ui.available_width().max(60.0);
    let desired = vec2(width, 28.0);
    let (rect, mut response) = ui.allocate_exact_size(desired, Sense::click());

    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), p.hover_bg);
        }

        let font = FontId::proportional(13.0);
        let text_color = if *value {
            p.text_primary
        } else {
            p.text_secondary
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, text_color);
        let text_pos = pos2(rect.left() + 4.0, optical_text_y(rect, &galley));
        ui.painter().galley(text_pos, galley, text_color);

        let track_size = vec2(32.0, 18.0);
        let track_rect = Rect::from_min_size(
            pos2(
                rect.right() - track_size.x - 4.0,
                rect.center().y - track_size.y * 0.5,
            ),
            track_size,
        );
        let anim = ui.ctx().animate_bool_responsive(response.id, *value);
        let track_fill = if *value { p.accent } else { p.border_control };
        ui.painter()
            .rect_filled(track_rect, CornerRadius::same(9), track_fill);

        let knob_radius = 6.5;
        let knob_x = egui::lerp((track_rect.left() + 9.0)..=(track_rect.right() - 9.0), anim);
        let knob_color = if *value || !p.dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(203, 213, 225)
        };
        ui.painter()
            .circle_filled(pos2(knob_x, track_rect.center().y), knob_radius, knob_color);
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn kv_row(ui: &mut Ui, p: Palette, key: &str, value: impl Into<WidgetText>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .font(FontId::proportional(12.5))
                .color(p.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(value.into()).wrap_mode(egui::TextWrapMode::Truncate));
        });
    });
}

pub fn kv_wrapped(ui: &mut Ui, p: Palette, key: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            RichText::new(key)
                .font(FontId::proportional(12.0))
                .color(p.text_muted),
        );
        ui.label(
            RichText::new(value)
                .font(FontId::proportional(12.5))
                .color(p.text_secondary),
        );
    });
}

pub fn control_row(ui: &mut Ui, p: Palette, label: &str, add_control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(FontId::proportional(12.5))
                .color(p.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            add_control(ui);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_icons_stay_right_aligned_and_switch_independently() {
        for (width, (target, label)) in [720.0, 1260.0].into_iter().flat_map(|width| {
            Language::MENU
                .into_iter()
                .skip(1)
                .map(move |entry| (width, entry))
        }) {
            let ctx = Context::default();
            install_fonts(&ctx, Language::default());
            let mut opened = false;
            let mut language = Language::Chinese;
            let mut render = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 500.0))),
                    events,
                    ..Default::default()
                };
                let mut right = 0.0;
                let output = ctx.run_ui(input, |ctx| {
                    let palette = NIGHT_PALETTE;
                    egui::Panel::top("toolbar").show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label("File");
                            right = ui.available_rect_before_wrap().right();
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                opened = toolbar_preferences(ui, &mut language, palette);
                            });
                        });
                    });
                });
                (right, output, language, opened)
            };

            let (right, output, _, _) = render(vec![]);
            let icons: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == NIGHT_PALETTE.surface_control => Some(r.rect),
                    _ => None,
                })
                .collect();
            let [theme, globe] = icons[..] else {
                panic!("expected two icon buttons")
            };
            assert!((theme.right() - right).abs() <= 1.0);
            assert!(globe.right() <= theme.left() && right - globe.left() < 80.0);
            let click = |pos| {
                [true, false].map(|pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                })
            };
            let (_, _, lang, opened) = render(click(theme.center()).into());
            assert_eq!((lang, opened), (Language::Chinese, true));
            {
                render(click(globe.center()).into());
                let (_, menu, _, _) = render(vec![]);
                let entry = menu
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing menu item {label}"));
                let (_, _, lang, opened) = render(click(entry).into());
                assert_eq!((lang, opened), (target, false));
            }
        }
    }
}
