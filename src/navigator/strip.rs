//! A global scrubber plus an undistorted, draggable view of nearby screens.
use super::{Camera, Language, Navigator, Palette};
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    pos2, vec2,
};

pub(super) struct View {
    // 0 = horizontal, 1 = vertical, in source pixel coordinates.
    axis: usize,
    size: [f64; 2],
    center: [f64; 2],
    extent: [f64; 2],
}

// Kept fixed until a local drag ends, so its target doesn't move under the mouse.
#[derive(Clone, Copy)]
pub(super) struct Map {
    rect: Rect,
    origin: [f64; 2],
    scale: f64,
}

impl Map {
    fn world(self, point: Pos2) -> [f64; 2] {
        std::array::from_fn(|i| {
            self.origin[i] + f64::from(point[i] - self.rect.min[i]) / self.scale
        })
    }

    fn bounds(self, size: [f64; 2]) -> [f64; 4] {
        let [x, y] = self.world(self.rect.max);
        [
            self.origin[0],
            self.origin[1],
            x.min(size[0]),
            y.min(size[1]),
        ]
    }
}

impl View {
    pub(super) fn new(size: [f64; 2], visible: [f64; 4]) -> Self {
        Self {
            axis: usize::from(size[1] >= size[0]),
            size,
            center: std::array::from_fn(|i| (visible[i] + visible[i + 2]) / 2.),
            extent: std::array::from_fn(|i| (visible[i + 2] - visible[i]).min(size[i])),
        }
    }

    fn travel(&self) -> f64 {
        self.size[self.axis] - self.extent[self.axis]
    }

    // Measure the scrollable distance, so the first and last screens reach 0% and 100%.
    fn progress(&self) -> f64 {
        if self.travel() == 0. {
            return 0.;
        }
        ((self.center[self.axis] - self.extent[self.axis] / 2.) / self.travel()).clamp(0., 1.)
    }

    fn pan(&self, camera: &mut Camera, point: [f64; 2]) {
        let center = std::array::from_fn(|i| {
            let half = self.extent[i] / 2.;
            point[i].clamp(half, self.size[i] - half)
        });
        camera.center_on(center, self.size);
    }

    fn jump(&self, camera: &mut Camera, fraction: f64) {
        let mut point = self.center;
        point[self.axis] = self.extent[self.axis] / 2. + fraction.clamp(0., 1.) * self.travel();
        self.pan(camera, point);
    }

    fn map(&self, slot: Rect) -> Map {
        let a = self.axis;
        let b = 1 - a;
        let room = slot.size();
        // Roughly 0.75 screen on either side. At high zoom crop both axes to
        // keep the viewport legible rather than shrinking it to a tiny dot.
        let scale = (f64::from(room[a]) / (2.5 * self.extent[a]).min(self.size[a]))
            .min(f64::from(room[b]) / (1.5 * self.extent[b]).min(self.size[b]));
        let span = [0, 1].map(|i| self.size[i].min(f64::from(room[i]) / scale));
        let origin = std::array::from_fn(|i| {
            (self.center[i] - span[i] / 2.).clamp(0., self.size[i] - span[i])
        });
        Map {
            rect: Rect::from_center_size(
                slot.center(),
                vec2((span[0] * scale) as f32, (span[1] * scale) as f32),
            ),
            origin,
            scale,
        }
    }

    fn frame(&self, map: Map) -> Rect {
        let corner = |sign: f64| {
            let [x, y] = [0, 1].map(|i| {
                ((self.center[i] + sign * self.extent[i] / 2. - map.origin[i]) * map.scale) as f32
            });
            map.rect.min + vec2(x, y)
        };
        Rect::from_min_max(corner(-1.), corner(1.)).intersect(map.rect)
    }

    pub(super) fn show(
        &self,
        ui: &mut egui::Ui,
        nav: &mut Navigator,
        camera: &mut Camera,
        lang: Language,
        p: Palette,
        paint: impl FnOnce(&egui::Painter, Rect, [f64; 4]),
    ) {
        ui.horizontal(|ui| {
            ui.set_height(20.);
            let title = lang.ui_text("长图导航", "Long image navigator");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{:.1}%", self.progress() * 100.))
                        .size(12.5)
                        .color(p.accent_text)
                        .strong(),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(title)
                                .size(12.5)
                                .strong()
                                .color(p.text_primary),
                        )
                        .truncate(),
                    );
                });
            });
        });
        ui.add_space(2.);
        let vertical = self.axis == 1;
        let width = ui.available_width().max(96.);
        let height = (ui.available_height() - 44.).clamp(220., 420.);
        let height = if vertical {
            height
        } else {
            height.min(width * 0.8)
        };
        let (slot, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut local = slot;
        let mut rail = slot;
        if vertical {
            rail.min.x = slot.right() - 48.;
            local.max.x = rail.left() - 8.;
        } else {
            rail.min.y = slot.bottom() - 36.;
            local.max.y = rail.top() - 8.;
        }

        let response = ui.interact(local, ui.id().with("nearby"), Sense::click_and_drag());
        if !response.dragged() && !response.drag_stopped() {
            nav.frozen = None;
        }
        let inner = local.shrink(4.);
        let map = nav.frozen.unwrap_or_else(|| self.map(inner));
        let frame = self.frame(map);
        if response.drag_started() {
            nav.frozen = Some(map);
            nav.grab = [0.; 2];
            if let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .filter(|pos| frame.contains(*pos))
            {
                let start = map.world(origin);
                nav.grab = std::array::from_fn(|i| self.center[i] - start[i]);
            }
        }
        if let Some(pos) = response.interact_pointer_pos() {
            let mut point = map.world(pos);
            if response.dragged() || response.drag_stopped() {
                let bounds = map.bounds(self.size);
                for i in 0..2 {
                    let half = self.extent[i] / 2.;
                    let lo = bounds[i] + half;
                    let hi = bounds[i + 2] - half;
                    point[i] = (point[i] + nav.grab[i]).clamp(lo, hi.max(lo));
                }
                self.pan(camera, point);
            } else if response.clicked() {
                self.pan(camera, point);
            }
        }
        if response.drag_stopped() {
            nav.frozen = None;
            ui.ctx().request_repaint();
        }
        response
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text(lang.ui_text(
                "点击定位，拖动视野框平移",
                "Click to center or drag the viewport to pan",
            ));
        ui.painter().rect(
            local,
            CornerRadius::same(6),
            p.canvas_bg,
            Stroke::new(1., p.border_subtle),
            StrokeKind::Inside,
        );
        let painter = ui.painter().with_clip_rect(map.rect);
        paint(&painter, map.rect, map.bounds(self.size));
        if frame.is_positive() {
            let (top, below) = map.rect.split_top_bottom_at_y(frame.top());
            let (middle, bottom) = below.split_top_bottom_at_y(frame.bottom());
            let (left, _) = middle.split_left_right_at_x(frame.left());
            let (_, right) = middle.split_left_right_at_x(frame.right());
            for dim in [top, bottom, left, right] {
                if dim.is_positive() {
                    painter.rect_filled(dim, 0., Color32::from_black_alpha(110));
                }
            }
            for (width, color) in [
                (2.5, Color32::from_black_alpha(205)),
                (1.5, p.overlay_accent),
            ] {
                painter.rect_stroke(frame, 0., Stroke::new(width, color), StrokeKind::Inside);
            }
        }
        ui.painter().rect_stroke(
            map.rect,
            0.,
            Stroke::new(1., Color32::from_black_alpha(48)),
            StrokeKind::Outside,
        );
        self.rail(ui, rail, camera, lang, p);
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let w = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.).max(1.);
            let prev = lang.ui_text("上一屏", "Previous screen");
            let next = lang.ui_text("下一屏", "Next screen");
            for (label, hint, dir) in [
                (prev, "Shift+Space / PageUp", -1.),
                (next, "Space / PageDown", 1.),
            ] {
                let enabled = if dir < 0. {
                    self.progress() > 0.
                } else {
                    self.travel() > 0. && self.progress() < 1.
                };
                if step_button(ui, p, label, w, enabled)
                    .on_hover_text(format!("{label}  ·  {hint}"))
                    .clicked()
                {
                    self.jump(
                        camera,
                        self.progress()
                            + dir
                                * f64::from(crate::interaction::PAGE_FRACTION)
                                * self.extent[self.axis]
                                / self.travel(),
                    );
                }
            }
        });
    }

    fn rail(&self, ui: &mut egui::Ui, rail: Rect, camera: &mut Camera, lang: Language, p: Palette) {
        let a = self.axis;
        let vertical = a == 1;
        let start = rail.min[a] + if vertical { 9. } else { 14. };
        let length = (rail.max[a] + rail.min[a] - 2. * start).max(1.);
        let response = ui.interact(
            rail,
            ui.id().with("strip progress"),
            Sense::click_and_drag(),
        );
        let hovered = response.hovered();
        let dragged = response.dragged() || response.is_pointer_button_down_on();
        let point = |t: f32| {
            let v = start + t * length;
            if vertical {
                pos2(rail.left() + 10., v)
            } else {
                pos2(v, rail.top() + 10.)
            }
        };
        let progress = self.progress() as f32;
        let active = point(progress);
        let paint = ui.painter();
        let track_color = if hovered || dragged {
            p.border_hover
        } else {
            p.border_control
        };
        let track_rect = |from: Pos2, to: Pos2| {
            if vertical {
                Rect::from_min_max(pos2(from.x - 2., from.y), pos2(to.x + 2., to.y))
            } else {
                Rect::from_min_max(pos2(from.x, from.y - 2.), pos2(to.x, to.y + 2.))
            }
        };
        paint.rect_filled(
            track_rect(point(0.), point(1.)),
            CornerRadius::same(2),
            track_color,
        );
        if progress > 0. {
            paint.rect_filled(
                track_rect(point(0.), active),
                CornerRadius::same(2),
                p.accent,
            );
        }
        let label_color = if hovered || dragged {
            p.text_secondary
        } else {
            p.text_muted
        };
        for tick in 0..=4 {
            let t = tick as f32 / 4.;
            let pt = point(t);
            let tick_color = if t <= progress { p.accent } else { track_color };
            if vertical {
                paint.line_segment(
                    [pos2(pt.x + 4.5, pt.y), pos2(pt.x + 8., pt.y)],
                    Stroke::new(1., tick_color),
                );
            } else {
                paint.line_segment(
                    [pos2(pt.x, pt.y + 4.5), pos2(pt.x, pt.y + 8.)],
                    Stroke::new(1., tick_color),
                );
            }
            if tick % 2 == 0 {
                let (pos, align) = if vertical {
                    (pos2(rail.right(), pt.y), Align2::RIGHT_CENTER)
                } else {
                    (pos2(pt.x, rail.bottom()), Align2::CENTER_BOTTOM)
                };
                paint.text(
                    pos,
                    align,
                    format!("{}%", tick * 25),
                    FontId::proportional(10.5),
                    label_color,
                );
            }
        }
        let shape = |x, y| if vertical { vec2(x, y) } else { vec2(y, x) };
        let fg = theme::on_accent(p.accent);
        let thumb_fill = if dragged {
            p.accent.lerp_to_gamma(fg, 0.16)
        } else if hovered {
            p.accent.lerp_to_gamma(fg, 0.08)
        } else {
            p.accent
        };
        let expand = if hovered || dragged { 1. } else { 0. };
        let thumb = Rect::from_center_size(active, shape(18. + expand * 2., 10. + expand));
        paint.rect_filled(thumb.expand(1.5), CornerRadius::same(6), p.surface_panel);
        paint.rect_filled(thumb, CornerRadius::same(5), thumb_fill);
        paint.rect_filled(
            Rect::from_center_size(active, shape(8., 1.5)),
            CornerRadius::same(1),
            fg.gamma_multiply(0.72),
        );
        if let Some(pos) = response.interact_pointer_pos()
            && (response.clicked() || response.dragged() || response.drag_stopped())
        {
            self.jump(camera, f64::from((pos[a] - start) / length));
        }
        let tip = if let Some(pos) = response.hover_pos() {
            let pct = ((pos[a] - start) / length).clamp(0., 1.) * 100.;
            format!(
                "{}  ·  {pct:.0}%",
                lang.ui_text("点击或拖动跳转", "Click or drag to jump")
            )
        } else {
            lang.ui_text("点击或拖动跳转", "Click or drag to jump")
                .to_owned()
        };
        response
            .on_hover_cursor(if vertical {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::ResizeHorizontal
            })
            .on_hover_text(tip);
    }
}

fn step_button(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    width: f32,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let focused = enabled && response.has_focus();
        let active = enabled && response.is_pointer_button_down_on();
        let (fill, stroke_width, stroke, text_color) = if !enabled {
            (Color32::TRANSPARENT, 1., p.border_subtle, p.text_muted)
        } else if active {
            (
                p.active_bg,
                if focused { 1.5 } else { 1. },
                if focused { p.accent } else { p.border_hover },
                p.text_primary,
            )
        } else if hovered || focused {
            (
                p.hover_bg,
                if focused { 1.5 } else { 1. },
                if focused { p.accent } else { p.border_hover },
                p.text_primary,
            )
        } else {
            (p.surface_control, 1., p.border_control, p.text_primary)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            fill,
            Stroke::new(stroke_width, stroke),
            StrokeKind::Inside,
        );
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_owned(),
            FontId::proportional(12.),
            text_color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((width - 14.).max(1.));
        let galley = ui.painter().layout_job(job);
        let bounds = galley.mesh_bounds;
        let y = if bounds.is_positive() {
            (rect.center().y - bounds.center().y).round()
        } else {
            (rect.center().y - galley.size().y * 0.5).round()
        };
        ui.painter().galley(
            pos2((rect.center().x - galley.size().x * 0.5).round(), y),
            galley,
            text_color,
        );
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigator::is_long;
    use egui::{Event, PointerButton};

    #[test]
    fn switching_and_jumping_respect_both_axes() {
        assert!(!is_long([800., 2399.]));
        assert!(is_long([800., 2400.]));
        assert!(is_long([2400., 800.]));
        for a in 0..2 {
            let mut size = [1200.; 2];
            size[a] = 91980.;
            let mut cam = Camera::default();
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
            cam.center_on([690., 440.], size);
            let v = View::new(size, cam.visible(rect));
            assert_eq!(v.axis, a);
            for t in [0., 0.5, 1.] {
                v.jump(&mut cam, t);
                let bounds = cam.visible(rect);
                let next = View::new(size, bounds);
                assert_eq!(next.progress(), t);
                assert_eq!(next.center[1 - a], v.center[1 - a]);
                assert!(bounds[a] >= 0. && bounds[2 + a] <= size[a]);
                let map = next.map(Rect::from_min_size(Pos2::ZERO, vec2(160., 320.)));
                let frame = next.frame(map);
                assert!(frame.width().min(frame.height()) > 24.);
                let [x, y, r, b] = map.bounds(size);
                assert!(x >= 0. && y >= 0. && r <= size[0] && b <= size[1]);
                if t == 0. {
                    assert!((frame.min[a] - map.rect.min[a]).abs() < 0.01);
                } else if t == 1. {
                    assert!((frame.max[a] - map.rect.max[a]).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn track_click_and_drag_reach_both_ends_without_moving_across_the_strip() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(5., 10.), vec2(68., 318.));
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(600., 900.));
        let size = [1200., 91980.];
        let mut cam = Camera::default();
        cam.center_on([700., 450.], size);
        let mut render = |events| {
            let view = View::new(size, cam.visible(canvas));
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    view.rail(
                        ui,
                        rect,
                        &mut cam,
                        Language::English,
                        crate::theme::NIGHT_PALETTE,
                    );
                },
            );
            let view = View::new(size, cam.visible(canvas));
            assert_eq!(view.center[0], 700.);
            view.progress()
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mid = rect.center();
        assert_eq!(render(vec![]), 0.);
        assert_eq!(
            render(vec![
                Event::PointerMoved(mid),
                button(mid, true),
                button(mid, false)
            ]),
            0.5
        );
        render(vec![button(mid, true)]);
        assert_eq!(render(vec![Event::PointerMoved(rect.center_bottom())]), 1.);
        assert_eq!(
            render(vec![
                Event::PointerMoved(rect.center_top()),
                button(rect.center_top(), false)
            ]),
            0.
        );
    }

    #[test]
    fn local_drag_freezes_thumbnail_and_preserves_grab_offset() {
        let ctx = egui::Context::default();
        let mut nav = Navigator::default();
        let size = [1200., 91980.];
        let mut cam = Camera::default();
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(1200., 900.));
        cam.center_on([600., 45000.], size);
        let mut render = |events| {
            let visible = cam.visible(canvas);
            let view = View::new(size, visible);
            let mut map = None;
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(248.);
                    view.show(
                        ui,
                        &mut nav,
                        &mut cam,
                        Language::English,
                        crate::theme::NIGHT_PALETTE,
                        |_, rect, bounds| map = Some((rect, bounds)),
                    );
                },
            );
            (map.unwrap(), cam.visible(canvas))
        };
        let ((rect, bounds), before) = render(vec![]);
        let press = rect.center() + vec2(5., 15.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        render(vec![Event::PointerMoved(press), button(press, true)]);
        let dest = press + vec2(0., 30.);
        let (_, during) = render(vec![Event::PointerMoved(dest)]);
        let expected = before[1] + 30. * (bounds[3] - bounds[1]) / f64::from(rect.height());
        assert!((during[1] - expected).abs() < 0.01);
        let ((_, frozen), after) = render(vec![button(dest, false)]);
        assert_eq!(bounds, frozen);
        assert_eq!(during, after);
        let ((_, following), _) = render(vec![]);
        assert!(following[1] > bounds[1]);
    }

    #[test]
    fn navigator_header_stays_left_aligned() {
        let ctx = egui::Context::default();
        let mut nav = Navigator::default();
        let size = [1200., 91980.];
        let mut cam = Camera::default();
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(1200., 900.));
        cam.center_on([600., 450.], size);
        let view = View::new(size, cam.visible(canvas));
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(260., 420.))),
                ..Default::default()
            },
            |ui| {
                ui.set_width(248.);
                view.show(
                    ui,
                    &mut nav,
                    &mut cam,
                    Language::English,
                    crate::theme::NIGHT_PALETTE,
                    |_, _, _| {},
                );
            },
        );
        let title_left = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Long image navigator" => {
                    Some(t.visual_bounding_rect().left())
                }
                _ => None,
            })
            .expect("navigator title");
        assert!(
            title_left < 20.,
            "title should be left-aligned, got x={title_left}"
        );
    }
}
