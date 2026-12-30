use crate::{i18n::Language, theme::Palette};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, vec2};

mod strip;

pub(crate) fn is_long([w, h]: [f64; 2]) -> bool {
    w.max(h) >= 3.0 * w.min(h)
}

#[derive(Default)]
pub(crate) struct Navigator {
    // World coordinates of the main canvas edges, including its margins.
    visible: Option<[f64; 4]>,
    grab: [f64; 2],
    frozen: Option<strip::Map>,
}
impl Navigator {
    pub(crate) fn update(&mut self, visible: [f64; 4]) -> bool {
        self.visible.replace(visible) != Some(visible)
    }

    pub(crate) fn image_is_clipped(&self, [w, h]: [f64; 2]) -> bool {
        self.visible.is_some_and(|[left, top, right, bottom]| {
            left > 0. || top > 0. || right < w || bottom < h
        })
    }

    /// Paint a region of the content into the given rectangle and return the
    /// requested viewport center in the same coordinates as `size` and `visible`.
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        size: [f64; 2],
        lang: Language,
        p: Palette,
        paint: impl FnOnce(&egui::Painter, Rect, [f64; 4]),
    ) -> Option<[f64; 2]> {
        if is_long(size)
            && let Some(visible) = self.visible
        {
            strip::View::new(size, visible).show(ui, self, lang, p, paint)
        } else {
            crate::theme::section_title(ui, p, lang.ui_text("全景导航", "Image navigator"));
            self.show_overview(ui, size, lang, p, paint)
        }
    }

    // Whole-slide images always use the full overview, even for long slides.
    pub(crate) fn show_overview(
        &mut self,
        ui: &mut egui::Ui,
        size: [f64; 2],
        lang: Language,
        p: Palette,
        paint: impl FnOnce(&egui::Painter, Rect, [f64; 4]),
    ) -> Option<[f64; 2]> {
        let width = ui.available_width();
        let (slot, _) = ui.allocate_exact_size(vec2(width, 158.), Sense::hover());
        let scale = (width / size[0] as f32).min(slot.height() / size[1] as f32);
        let map = Rect::from_center_size(
            slot.center(),
            vec2(size[0] as f32 * scale, size[1] as f32 * scale),
        );
        let response = ui.interact(
            map,
            ui.id().with("image navigator"),
            Sense::click_and_drag(),
        );
        let painter = ui.painter();
        painter.rect(
            slot,
            egui::CornerRadius::same(6),
            p.canvas_bg,
            Stroke::new(1., p.border_subtle),
            StrokeKind::Inside,
        );
        let painter = painter.with_clip_rect(map);
        paint(&painter, map, [0., 0., size[0], size[1]]);
        let [x0, y0, x1, y1] = self.visible?;
        let to_map = |x: f64, y: f64| {
            map.min
                + vec2(
                    (x / size[0]) as f32 * map.width(),
                    (y / size[1]) as f32 * map.height(),
                )
        };
        let to_world = |pos: Pos2| {
            [
                f64::from((pos.x - map.left()) / map.width()) * size[0],
                f64::from((pos.y - map.top()) / map.height()) * size[1],
            ]
        };
        let frame = Rect::from_min_max(to_map(x0, y0), to_map(x1, y1)).intersect(map);
        if frame.is_positive() {
            painter.rect_stroke(
                frame,
                0.,
                Stroke::new(2.5_f32, Color32::from_black_alpha(205)),
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                frame,
                0.,
                Stroke::new(1.5_f32, p.overlay_accent),
                StrokeKind::Inside,
            );
            if frame.width().min(frame.height()) < 5. {
                painter.circle_stroke(frame.center(), 4., Stroke::new(1.5_f32, p.overlay_accent));
            }
        }
        if response.drag_started() {
            self.grab = [0.; 2];
            if let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .filter(|pt| frame.contains(*pt))
            {
                let [x, y] = to_world(origin);
                self.grab = [(x0 + x1) * 0.5 - x, (y0 + y1) * 0.5 - y];
            }
        }
        let mut target = None;
        if let Some(pos) = response.interact_pointer_pos() {
            let [x, y] = to_world(pos);
            if response.clicked() {
                target = Some([x, y]);
            } else if response.dragged() || response.drag_stopped() {
                target = Some([x + self.grab[0], y + self.grab[1]]);
            }
        }
        response
            .on_hover_cursor(egui::CursorIcon::Crosshair)
            .on_hover_text(lang.ui_text(
                "点击定位，拖动视野框平移",
                "Click to center or drag the viewport to pan",
            ));
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Camera;

    #[test]
    fn long_content_uses_nearby_bounds_unless_overview_is_forced() {
        let ctx = egui::Context::default();
        let size = [1200., 49065.];
        let mut nav = Navigator::default();
        nav.update([0., 20658., 1200., 21570.]);
        let mut nearby = None;
        let mut overview = None;
        let _ = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(248.);
            let lang = Language::English;
            let p = crate::theme::NIGHT_PALETTE;
            let target = nav.show(ui, size, lang, p, |_, _, bounds| nearby = Some(bounds));
            assert!(target.is_none());
            let target =
                nav.show_overview(ui, size, lang, p, |_, _, bounds| overview = Some(bounds));
            assert!(target.is_none());
        });
        let [_, top, _, bottom] = nearby.unwrap();
        assert!(top > 0. && top < 20658. && bottom > 21570. && bottom < size[1]);
        assert_eq!(overview, Some([0., 0., size[0], size[1]]));
    }

    #[test]
    fn click_centers_and_off_center_drag_preserves_grab_point() {
        let ctx = egui::Context::default();
        let size = [1580.; 2];
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(400., 400.));
        let mut camera = Camera::default();
        camera.center_on([790., 790.], [1580.; 2]);
        let mut nav = Navigator::default();
        let mut render = |events| {
            nav.update(camera.visible(canvas));
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 300.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(center) = nav.show(
                            ui,
                            size,
                            Language::English,
                            crate::theme::NIGHT_PALETTE,
                            |p, rect, bounds| {
                                assert_eq!(bounds, [0., 0., 1580., 1580.]);
                                p.rect_filled(rect, 0., Color32::WHITE);
                            },
                        ) {
                            camera.center_on(center, size);
                        }
                    });
                },
            );
            let map = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == Color32::WHITE => Some(r.rect),
                    _ => None,
                })
                .unwrap();
            (map, camera.visible(canvas))
        };
        let (map, _) = render(vec![]);
        let click = map.center() + vec2(30., -20.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, bounds) = render(vec![button(click, true), button(click, false)]);
        assert!((bounds[0] - 890.).abs() < 0.01 && (bounds[1] - 390.).abs() < 0.01);
        let grab = click + vec2(10., 5.);
        render(vec![button(grab, true)]);
        let dest = grab + vec2(-24., 12.);
        render(vec![egui::Event::PointerMoved(dest)]);
        let (_, bounds) = render(vec![button(dest, false)]);
        assert!((bounds[0] - 650.).abs() < 0.01 && (bounds[1] - 510.).abs() < 0.01);
        assert!((bounds[2] - bounds[0] - 400.).abs() < 0.01);
    }
}
