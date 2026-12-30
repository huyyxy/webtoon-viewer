use super::*;
use crate::{
    dicom::{VoiFunction, Window},
    render::Camera,
};
use egui::{Modifiers, PointerButton, Pos2, Rect, pos2};

fn wheel(unit: MouseWheelUnit, x: f32, y: f32, modifiers: Modifiers) -> Event {
    Event::MouseWheel {
        unit,
        delta: vec2(x, y),
        phase: TouchPhase::Move,
        modifiers,
    }
}

const CURSOR: Pos2 = pos2(160., 120.);
fn button(button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos: CURSOR,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

// Exercise the raw input hook, egui smoothing and hit testing together.
struct Canvas {
    camera: Camera,
    ctx: egui::Context,
    rect: Rect,
    size: [f64; 2],
    time: f64,
    stack: bool,
    wheel: f32,
    window: Window,
}

impl Canvas {
    fn new(size: [f64; 2], stack: bool) -> Self {
        let mut canvas = Self {
            camera: Camera::default(),
            ctx: egui::Context::default(),
            rect: Rect::from_min_size(Pos2::ZERO, vec2(400., 300.)),
            size,
            time: 0.,
            stack,
            wheel: 0.,
            window: Window {
                center: 40.,
                width: 400.,
                function: VoiFunction::Linear,
            },
        };
        canvas.frame(vec![Event::PointerMoved(CURSOR)]);
        canvas
    }
    fn frame(&mut self, events: Vec<Event>) -> i32 {
        self.time += 0.05;
        let mut input = egui::RawInput {
            screen_rect: Some(self.rect),
            events,
            time: Some(self.time),
            ..Default::default()
        };
        route_zoom(
            &self.ctx,
            &mut input,
            self.rect,
            egui::LayerId::background(),
        );
        let mut step = 0;
        let _ = self.ctx.run_ui(input, |root| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(root, |ui| {
                    let response = ui.allocate_rect(self.rect, egui::Sense::click_and_drag());
                    self.camera
                        .interact(&response, self.size, !self.stack, self.stack);
                    if self.stack {
                        if response.hovered() {
                            step = slice_step(&self.ctx, &mut self.wheel, self.rect.height());
                        }
                        let default = self.window;
                        adjust_window(&response, &mut self.window, default);
                    }
                });
        });
        step
    }
    fn visible(&self) -> [f64; 4] {
        self.camera.visible(self.rect)
    }
}

#[test]
fn wheel_and_precision_scroll_pan_without_zooming_or_moving_a_fitted_image() {
    for (unit, dy) in [
        (MouseWheelUnit::Point, -3.),
        (MouseWheelUnit::Line, -1.),
        (MouseWheelUnit::Line, -0.25),
    ] {
        let mut canvas = Canvas::new([1200., 5291.], false);
        let scale = canvas.camera.pixel_scale();
        assert_eq!(canvas.visible()[1], 0.);
        canvas.frame(vec![wheel(unit, 0., dy, Modifiers::NONE)]);
        assert!(canvas.visible()[1] > 0.);
        assert_eq!(canvas.camera.pixel_scale(), scale);
        assert_eq!(canvas.camera.mode(), DisplayMode::Auto);
        let mut small = Canvas::new([1200., 900.], false);
        let original = small.visible();
        small.frame(vec![wheel(unit, -2., dy, Modifiers::NONE)]);
        assert_eq!(small.visible(), original);
    }
}

#[test]
fn modified_wheel_and_pinch_zoom_at_cursor_and_diagonal_scroll_pans() {
    for event in [
        wheel(MouseWheelUnit::Line, 1., 0., Modifiers::SHIFT),
        wheel(MouseWheelUnit::Line, 0., 1., Modifiers::COMMAND),
        wheel(MouseWheelUnit::Point, 0., 40., Modifiers::SHIFT),
        Event::Zoom(1.5),
    ] {
        let mut c = Canvas::new([1200., 900.], false);
        let old = c.camera.pixel_scale();
        let pixel = [
            c.visible()[0] + f64::from(CURSOR.x) / old,
            c.visible()[1] + f64::from(CURSOR.y) / old,
        ];
        c.frame(vec![event]);
        assert!(c.camera.pixel_scale() > old);
        assert_eq!(c.camera.mode(), DisplayMode::Custom);
        let proj = c
            .camera
            .project(c.rect, [pixel[0], pixel[1], pixel[0], pixel[1]]);
        assert!(proj.min.distance(CURSOR) < 0.001);
        let before = c.visible();
        c.frame(vec![wheel(
            MouseWheelUnit::Point,
            -2.,
            -3.,
            Modifiers::NONE,
        )]);
        assert!(c.visible()[0] > before[0] && c.visible()[1] > before[1]);
    }
}

#[test]
fn double_click_restores_the_previous_zoom_and_scroll_after_panning() {
    let mut c = Canvas::new([1200., 5291.], false);
    c.frame(vec![Event::Zoom(1.4)]);
    c.frame(vec![wheel(
        MouseWheelUnit::Point,
        -2.,
        -3.,
        Modifiers::NONE,
    )]);
    let before = c.visible();
    let double = |canvas: &mut Canvas| {
        for _ in 0..2 {
            canvas.frame(vec![button(PointerButton::Primary, true)]);
            canvas.frame(vec![button(PointerButton::Primary, false)]);
        }
    };
    double(&mut c);
    assert_eq!(c.camera.mode(), DisplayMode::Actual);
    assert_eq!(c.camera.pixel_scale(), 1.);
    c.camera.action(ViewAction::Page(1.));
    c.time += 0.5;
    c.frame(vec![]);
    double(&mut c);
    assert_eq!(c.camera.mode(), DisplayMode::Custom);
    assert_eq!(before, c.visible());
}

#[test]
fn stack_scroll_steps_once_and_right_drag_only_changes_window_level() {
    let mut c = Canvas::new([1200., 900.], true);
    c.frame(vec![Event::Zoom(2.)]);
    let before = c.visible();
    assert_eq!(
        c.frame(vec![wheel(MouseWheelUnit::Line, 0., -1., Modifiers::NONE)]),
        1
    );
    for _ in 0..8 {
        assert_eq!(c.frame(vec![]), 0);
    }
    assert_eq!(
        c.frame(vec![wheel(MouseWheelUnit::Point, 0., 10., Modifiers::NONE)]),
        0
    );
    assert_eq!(
        c.frame(vec![wheel(MouseWheelUnit::Point, 0., 10., Modifiers::NONE)]),
        -1
    );
    c.frame(vec![button(PointerButton::Secondary, true)]);
    c.frame(vec![Event::PointerMoved(CURSOR + vec2(20., 10.))]);
    assert_eq!((c.window.width, c.window.center), (440., 20.));
    assert_eq!(before, c.visible());
    c.frame(vec![button(PointerButton::Secondary, false)]);
    assert_eq!(
        c.frame(vec![wheel(
            MouseWheelUnit::Line,
            0.,
            1.,
            Modifiers::COMMAND
        )]),
        0
    );
    assert_ne!(before, c.visible());
}

#[test]
fn keyboard_navigation_respects_modifiers_and_slice_overrides() {
    let ctx = egui::Context::default();
    let press = |key, modifiers| {
        let _ = ctx.run_ui(
            egui::RawInput {
                modifiers,
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |_| {},
        );
        ctx.input(shortcut)
    };
    assert_eq!(press(Key::W, Modifiers::COMMAND), None);
    assert_eq!(
        press(Key::Space, Modifiers::SHIFT),
        Some(ViewAction::Page(-1.))
    );
    assert_eq!(
        press(Key::Equals, Modifiers::SHIFT),
        Some(ViewAction::Zoom(1.25))
    );
    for (key, expected) in [
        (Key::ArrowUp, Some(-1)),
        (Key::PageDown, Some(1)),
        (Key::ArrowLeft, None),
        (Key::F, None),
    ] {
        assert_eq!(
            press(key, Modifiers::NONE).and_then(slice_key_step),
            expected
        );
    }
}
