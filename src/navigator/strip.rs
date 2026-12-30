//! A global scrubber plus an undistorted, draggable view of nearby screens.
use super::{Camera, Language, Navigator, Palette};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

const GOLD: Color32 = Color32::from_rgb(255, 203, 53);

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
        // Roughly one screen on either side. At high zoom crop both axes to
        // keep the viewport legible rather than shrinking it to a tiny dot.
        let scale = (f64::from(room[a]) / (3. * self.extent[a]).min(self.size[a]))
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
            let title = lang.ui_text("长图导航", "Long image navigator");
            let width = (ui.available_width() - 68.).max(1.);
            ui.add_sized(
                [width, 22.],
                egui::Label::new(
                    egui::RichText::new(title)
                        .size(12.5)
                        .strong()
                        .color(p.text_primary),
                )
                .halign(egui::Align::Min)
                .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{:.1}%", self.progress() * 100.))
                        .color(p.accent_text)
                        .strong(),
                );
            });
        });
        let vertical = self.axis == 1;
        let width = ui.available_width().max(96.);
        let height = (ui.available_height() - 74.).clamp(218., 400.);
        let height = if vertical {
            height
        } else {
            height.min(width * 0.8)
        };
        let (slot, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut local = slot;
        let mut rail = slot;
        if vertical {
            rail.min.x = slot.right() - 68.;
            local.max.x = rail.left() - 10.;
        } else {
            rail.min.y = slot.bottom() - 44.;
            local.max.y = rail.top() - 8.;
        }

        let response = ui.interact(local, ui.id().with("nearby"), Sense::click_and_drag());
        if !response.dragged() && !response.drag_stopped() {
            nav.frozen = None;
        }
        let map = nav.frozen.unwrap_or_else(|| self.map(local));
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
        ui.painter().rect_filled(local, 3., p.canvas_bg);
        let painter = ui.painter().with_clip_rect(map.rect);
        paint(&painter, map.rect, map.bounds(self.size));
        if frame.is_positive() {
            let (top, below) = map.rect.split_top_bottom_at_y(frame.top());
            let (middle, bottom) = below.split_top_bottom_at_y(frame.bottom());
            let (left, _) = middle.split_left_right_at_x(frame.left());
            let (_, right) = middle.split_left_right_at_x(frame.right());
            for dim in [top, bottom, left, right] {
                if dim.is_positive() {
                    painter.rect_filled(dim, 0., Color32::from_black_alpha(115));
                }
            }
            for (width, color) in [(4., Color32::BLACK), (2.5, GOLD)] {
                painter.rect_stroke(frame, 0., Stroke::new(width, color), StrokeKind::Inside);
            }
        }
        self.rail(ui, rail, camera, lang, p);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
            let prev = lang.ui_text("上一屏", "Previous screen");
            let next = lang.ui_text("下一屏", "Next screen");
            for (label, dir) in [(prev, -1.), (next, 1.)] {
                let enabled = if dir < 0. {
                    self.progress() > 0.
                } else {
                    self.travel() > 0. && self.progress() < 1.
                };
                let button = egui::Button::new(egui::RichText::new(label).size(12.))
                    .min_size(vec2(w, 28.))
                    .truncate();
                if ui
                    .add_enabled(enabled, button)
                    .on_hover_text(label)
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
        let start = rail.min[a] + if vertical { 9. } else { 16. };
        let length = rail.max[a] + rail.min[a] - 2. * start;
        let point = |t: f32| {
            let v = start + t * length;
            if vertical {
                pos2(rail.left() + 15., v)
            } else {
                pos2(v, rail.top() + 12.)
            }
        };
        let active = point(self.progress() as f32);
        let paint = ui.painter();
        paint.line_segment([point(0.), point(1.)], Stroke::new(5., p.border_control));
        paint.line_segment([point(0.), active], Stroke::new(5., p.accent));
        for tick in 0..=4 {
            let v = point(tick as f32 / 4.)[a];
            let (pos, align) = if vertical {
                (pos2(rail.right(), v), Align2::RIGHT_CENTER)
            } else {
                (pos2(v, rail.bottom()), Align2::CENTER_BOTTOM)
            };
            paint.text(
                pos,
                align,
                format!("{}%", tick * 25),
                FontId::proportional(11.),
                p.text_secondary,
            );
        }
        let shape = |x, y| if vertical { vec2(x, y) } else { vec2(y, x) };
        let thumb = Rect::from_center_size(active, shape(26., 15.));
        paint.rect_filled(thumb.expand(1.5), 4., p.surface_panel);
        paint.rect_filled(thumb, 3., GOLD);
        paint.rect_filled(
            Rect::from_center_size(active, shape(11., 2.)),
            1.,
            Color32::from_black_alpha(175),
        );
        let response = ui.interact(
            rail,
            ui.id().with("strip progress"),
            Sense::click_and_drag(),
        );
        if let Some(pos) = response.interact_pointer_pos()
            && (response.clicked() || response.dragged() || response.drag_stopped())
        {
            self.jump(camera, f64::from((pos[a] - start) / length));
        }
        response
            .on_hover_cursor(if vertical {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::ResizeHorizontal
            })
            .on_hover_text(lang.ui_text("点击或拖动跳转", "Click or drag to jump"));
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
}
