use super::{
    ThemeMode,
    presets::{Group, rgb},
};
use crate::i18n::Language;
use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Painter, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2,
};

const PAPER: Color32 = rgb(0xfbf8f2);
const INK: Color32 = rgb(0x26201a);
const ACCENT: Color32 = rgb(0x9e580e);
const LINE: Color32 = rgb(0xded8ce);

/// A single seamless relief map is shared by the swatches and the native reader.
/// Light/dark grains blend with the preset's own surface color.
fn sand(painter: &Painter, rect: Rect, corners: CornerRadius, band: bool) {
    let ctx = painter.ctx();
    let id = Id::new("sand relief tile");
    let cached = ctx.data(|d| d.get_temp::<TextureHandle>(id));
    let texture = cached.unwrap_or_else(|| {
        let relief = image::load_from_memory(include_bytes!("../../assets/sand-relief.png"))
            .expect("embedded sand relief")
            .into_luma8();
        let size = [relief.width() as usize, relief.height() as usize];
        let pixels = relief
            .as_raw()
            .iter()
            .map(|&value| {
                let delta = i16::from(value) - 128;
                let alpha = delta.unsigned_abs().min(100) as u8;
                if delta < 0 {
                    Color32::from_black_alpha(alpha)
                } else {
                    Color32::from_white_alpha(alpha)
                }
            })
            .collect();
        let texture = ctx.load_texture(
            "sand relief",
            egui::ColorImage::new(size, pixels),
            egui::TextureOptions::LINEAR_REPEAT,
        );
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let (period, opacity) = if band { (150., 255) } else { (85., 25) };
    let uv = Rect::from_min_size(Pos2::ZERO, rect.size() / period);
    painter.add(
        egui::epaint::RectShape::filled(rect, corners, Color32::from_white_alpha(opacity))
            .with_texture(texture.id(), uv),
    );
}

pub fn paint_band(ui: &Ui, theme: ThemeMode, rect: Rect) {
    if theme.group() == Group::Tibetan {
        sand(ui.painter(), rect, CornerRadius::ZERO, true);
    }
}
pub fn paint_canvas(ui: &Ui, theme: ThemeMode) {
    if theme.group() == Group::Tibetan {
        sand(ui.painter(), ui.max_rect(), CornerRadius::ZERO, false);
    }
}

pub struct Picker {
    group: Group,
    draft: ThemeMode,
}
#[derive(Debug, PartialEq)]
pub enum PickerAction {
    Open,
    Cancel,
    Apply(ThemeMode),
}

impl Picker {
    pub fn new(applied: ThemeMode) -> Self {
        Self {
            group: applied.group(),
            draft: applied,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> PickerAction {
        let screen = ctx.content_rect().size();
        let width = (screen.x * 0.84).min(1020.).min((screen.x - 50.).max(1.));
        let frame = Frame::window(&ctx.style_of(ctx.theme()))
            .fill(PAPER)
            .corner_radius(14)
            .stroke(Stroke::new(1., LINE))
            .inner_margin(Margin::same(18));
        let mut action = PickerAction::Open;
        let modal = egui::Modal::new(Id::new("appearance picker"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(138))
            .show(ctx, |ui| {
                ui.visuals_mut().override_text_color = Some(INK);
                ui.set_width(width);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(lang.ui_text("外观主题", "Appearance themes"))
                            .size(23.)
                            .strong()
                            .color(INK),
                    );
                    ui.add_space(8.);
                    for group in [Group::Basic, Group::Dopamine, Group::Tibetan] {
                        if ui
                            .add(picker_button(group.label(lang), self.group == group))
                            .clicked()
                        {
                            self.group = group;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(picker_button("×", false))
                            .on_hover_text(lang.ui_text("关闭", "Close"))
                            .clicked()
                        {
                            action = PickerAction::Cancel;
                        }
                    });
                });
                ui.add_space(14.);
                let spacing = 12.;
                const COLUMNS: usize = 3;
                const ROWS: usize = 2;
                let card_width = (width - 2. * spacing) / COLUMNS as f32;
                let card_height = (card_width * 0.74)
                    .min((screen.y - 177. - spacing) / ROWS as f32)
                    .clamp(96., 240.);
                let size = vec2(card_width, card_height);
                let themes = self.group.themes();
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing = vec2(spacing, spacing);
                    for row in 0..ROWS {
                        ui.horizontal(|ui| {
                            for column in 0..COLUMNS {
                                if let Some(&mode) = themes.get(row * COLUMNS + column) {
                                    if card(ui, mode, lang, self.draft == mode, size).clicked() {
                                        self.draft = mode;
                                    }
                                } else {
                                    ui.allocate_space(size);
                                }
                            }
                        });
                    }
                });
                ui.add_space(12.);
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1., LINE),
                );
                ui.add_space(10.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            self.draft.group() == self.group,
                            picker_button(lang.ui_text("应用主题", "Apply theme"), true),
                        )
                        .clicked()
                    {
                        action = PickerAction::Apply(self.draft);
                    }
                    if ui
                        .add(picker_button(lang.ui_text("取消", "Cancel"), false))
                        .clicked()
                    {
                        action = PickerAction::Cancel;
                    }
                });
            });
        if modal.should_close() {
            PickerAction::Cancel
        } else {
            action
        }
    }
}

fn picker_button(label: &str, active: bool) -> Button<'static> {
    Button::new(
        RichText::new(label.to_owned())
            .color(if active { Color32::WHITE } else { INK })
            .size(14.),
    )
    .min_size(vec2(30., 30.))
    .fill(if active { ACCENT } else { PAPER })
    .stroke(Stroke::new(1., if active { ACCENT } else { LINE }))
    .corner_radius(6)
}

fn card(ui: &mut Ui, mode: ThemeMode, lang: Language, selected: bool, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = mode.label(lang);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let p = mode.palette();
    let bar = mode.bar_palette();
    let painter = ui.painter();
    let material = mode.group() == Group::Tibetan;
    let inner = rect.shrink(4.);
    let top = Rect::from_min_size(
        inner.min,
        vec2(inner.width(), (size.y * 0.22).clamp(24., 44.)),
    );
    let bottom = Rect::from_min_max(
        pos2(
            inner.left(),
            inner.bottom() - (size.y * 0.19).clamp(30., 42.),
        ),
        inner.max,
    );
    let center = Rect::from_min_max(top.left_bottom(), bottom.right_top());
    let upper = CornerRadius {
        nw: 7,
        ne: 7,
        sw: 0,
        se: 0,
    };
    let lower = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 7,
        se: 7,
    };
    painter.rect_filled(rect, 9, PAPER);
    painter.rect_filled(top, upper, p.surface_bar);
    painter.rect_filled(center, 0, p.canvas_bg);
    painter.rect_filled(bottom, lower, if material { p.surface_bar } else { PAPER });
    if material {
        sand(painter, top, upper, true);
        sand(painter, center, CornerRadius::ZERO, false);
        sand(painter, bottom, lower, true);
    }
    for (i, color) in [0xed665f, 0xe9b445, 0x65af69].into_iter().enumerate() {
        painter.circle_filled(top.min + vec2(9. + 8. * i as f32, 7.), 2.8, rgb(color));
    }
    let y = top.bottom() - 7.;
    for i in 0..4 {
        let mark = Rect::from_min_size(
            pos2(top.left() + 8. + i as f32 * 20., y - 2.),
            vec2(14., 4.),
        );
        painter.rect_filled(mark, 2, bar.accent);
    }
    super::draw_icon(
        painter,
        super::ToolbarIcon::Globe,
        pos2(top.right() - 30., y),
        0.70,
        bar.text_primary,
    );
    super::draw_icon(
        painter,
        super::ToolbarIcon::Palette,
        pos2(top.right() - 12., y),
        0.70,
        bar.text_primary,
    );
    let dots = if material && p.dark {
        [p.surface_bar, mode.swatches()[2], p.accent]
    } else {
        mode.swatches()
    };
    let dot_start = bottom.right() - 47.;
    for (i, color) in dots.into_iter().enumerate() {
        let pos = pos2(dot_start + i as f32 * 16., bottom.center().y);
        painter.circle(pos, 6., color, Stroke::new(0.7, rgb(0xb7afa2)));
    }
    let text_color = if material { bar.text_primary } else { INK };
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional((size.x * 0.057).clamp(14., 18.)),
        text_color,
    );
    job.wrap.max_width = (dot_start - bottom.left() - 16.).max(1.);
    job.wrap.max_rows = 1;
    let galley = painter.layout_job(job);
    painter.galley(
        pos2(bottom.left() + 8., bottom.center().y - galley.size().y / 2.),
        galley,
        text_color,
    );
    let focused = response.hovered() || response.has_focus();
    painter.rect_stroke(
        rect.shrink(0.7),
        9,
        Stroke::new(
            if selected || focused { 2. } else { 1. },
            if selected || focused { ACCENT } else { LINE },
        ),
        StrokeKind::Inside,
    );
    if selected {
        let pos = rect.right_top() + vec2(-12., 12.);
        painter.circle_filled(pos, 9., ACCENT);
        let tick = Stroke::new(1.8, Color32::WHITE);
        painter.line_segment([pos + vec2(-4., 0.), pos + vec2(-1., 3.)], tick);
        painter.line_segment([pos + vec2(-1., 3.), pos + vec2(4., -3.)], tick);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_dialog_selects_drafts_and_only_commits_on_apply() {
        let ctx = egui::Context::default();
        super::super::install_fonts(&ctx, Language::English);
        let mut picker = Picker::new(ThemeMode::Night);
        let mut frame = |events| {
            let mut action = PickerAction::Open;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720., 500.))),
                    events,
                    ..Default::default()
                },
                |ui| action = picker.show(ui.ctx(), Language::English),
            );
            (action, output)
        };
        fn label(output: &egui::FullOutput, name: &str) -> Pos2 {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == name => {
                        let pos = t.visual_bounding_rect().center();
                        assert!(s.clip_rect.contains(pos), "{name} is clipped");
                        Some(pos)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {name}"))
        }
        let click = |pos| {
            [true, false]
                .map(|pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec()
        };
        frame(vec![]);
        let (_, mut out) = frame(vec![]);
        let label_origin = |out: &egui::FullOutput, name: &str| {
            out.shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        let day = label_origin(&out, "Daylight");
        let night = label_origin(&out, "Night");
        let apply_position = label(&out, "Apply theme");
        for (tab, card) in [
            ("Dopamine", "Midnight blue"),
            ("Tibetan palette", "Night lapis"),
        ] {
            let (action, _) = frame(click(label(&out, tab)));
            assert_eq!(action, PickerAction::Open);
            (_, out) = frame(vec![]);
            let themes = if tab == "Dopamine" {
                Group::Dopamine
            } else {
                Group::Tibetan
            }
            .themes();
            let slots: Vec<_> = themes
                .iter()
                .map(|theme| label_origin(&out, theme.label(Language::English)))
                .collect();
            assert_eq!(slots[..2], [day, night]);
            assert_eq!(slots[0].y, slots[2].y);
            assert_eq!(slots[0].x, slots[3].x);
            assert_eq!(label(&out, "Apply theme"), apply_position);
            let (action, _) = frame(click(label(&out, card)));
            assert_eq!(action, PickerAction::Open);
            (_, out) = frame(vec![]);
        }
        assert_eq!(
            frame(click(label(&out, "Apply theme"))).0,
            PickerAction::Apply(ThemeMode::Lapis)
        );
        assert_eq!(frame(click(label(&out, "Cancel"))).0, PickerAction::Cancel);
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(frame(vec![escape]).0, PickerAction::Cancel);
    }

    #[test]
    fn theme_round_trip_preserves_legacy_bookmarks() -> anyhow::Result<()> {
        let old = "active = '/comic'\n[[books]]\nroot = '/comic'\nchapter = 'one'\npage = '1.png'\nfraction = 0.42\n";
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("session.toml");
        std::fs::write(&file, old)?;
        let preferences = dir.path().join("appearance.toml");
        assert_eq!(
            crate::state::read::<super::super::Appearance>(&preferences)?.theme,
            ThemeMode::Night
        );
        for (key, theme) in [
            ("grape", ThemeMode::Mango),
            ("mulberry", ThemeMode::MidnightBlue),
        ] {
            std::fs::write(&preferences, format!("theme = '{key}'"))?;
            assert_eq!(
                crate::state::read::<super::super::Appearance>(&preferences)?.theme,
                theme
            );
        }
        for group in [Group::Basic, Group::Dopamine, Group::Tibetan] {
            for &theme in group.themes() {
                assert!(theme.group() == group);
                crate::state::write(&preferences, &super::super::Appearance { theme })?;
                let restored: super::super::Appearance = crate::state::read(&preferences)?;
                assert_eq!(restored.theme, theme);
            }
        }
        assert_eq!(std::fs::read_to_string(&file)?, old);
        let session = crate::comic::Session::load(&file)?;
        assert_eq!(
            session
                .bookmark(session.active.as_ref().unwrap())
                .unwrap()
                .fraction,
            0.42
        );
        Ok(())
    }
}
