//! Input shared by the continuous reader and the single-image canvas.
use eframe::egui::{self, Event, Key, MouseWheelUnit, TouchPhase, Vec2, vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DisplayMode {
    #[default]
    Auto,
    Fit,
    Width,
    Height,
    Actual,
    Custom,
}

pub(crate) const FIT_FRACTION: f64 = 0.96;

impl DisplayMode {
    pub(crate) fn resolve(self, size: [f64; 2]) -> Self {
        if self != Self::Auto {
            return self;
        }
        if !crate::navigator::is_long(size) {
            Self::Fit
        } else if size[1] > size[0] {
            Self::Width
        } else {
            Self::Height
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewAction {
    Mode(DisplayMode),
    Zoom(f32),
    /// Screen points, in the direction the content moves.
    Pan(Vec2),
    /// A positive step reads forward, leaving part of the last screen visible.
    Page(f32),
    Home,
    End,
}

pub(crate) const PAGE_FRACTION: f32 = 0.9;

pub(crate) const DISPLAY_MODES: [(DisplayMode, Key); 5] = [
    (DisplayMode::Auto, Key::Num0),
    (DisplayMode::Fit, Key::F),
    (DisplayMode::Width, Key::W),
    (DisplayMode::Height, Key::H),
    (DisplayMode::Actual, Key::Num1),
];

pub(crate) fn shortcut(input: &egui::InputState) -> Option<ViewAction> {
    use ViewAction::*;
    // Use the modifiers of each keystroke. A rapid key-up in the same frame
    // must not turn Cmd+W or Ctrl+W into a plain W.
    input.events.iter().find_map(|event| {
        let Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } = event
        else {
            return None;
        };
        if m.command || m.ctrl || m.mac_cmd || m.alt {
            return None;
        }
        let line = 40.;
        match key {
            Key::Space => Some(Page(if m.shift { -1. } else { 1. })),
            Key::Plus | Key::Equals => Some(Zoom(1.25)),
            _ if m.shift => None,
            Key::Minus => Some(Zoom(0.8)),
            Key::ArrowDown => Some(Pan(vec2(0., -line))),
            Key::ArrowUp => Some(Pan(vec2(0., line))),
            Key::ArrowLeft => Some(Pan(vec2(line, 0.))),
            Key::ArrowRight => Some(Pan(vec2(-line, 0.))),
            Key::PageDown => Some(Page(1.)),
            Key::PageUp => Some(Page(-1.)),
            Key::Home => Some(Home),
            Key::End => Some(End),
            _ => DISPLAY_MODES
                .into_iter()
                .find_map(|(mode, k)| (k == *key).then_some(Mode(mode))),
        }
    })
}

pub(crate) fn wheel_points(unit: MouseWheelUnit, line: f32, page: f32) -> f32 {
    match unit {
        MouseWheelUnit::Point => 1.,
        MouseWheelUnit::Line => line,
        MouseWheelUnit::Page => page,
    }
}

// Convert modified wheel input once, before egui turns Shift into horizontal
// movement or smooths a Cmd/Ctrl scroll. Leave other panels and popups alone.
pub(crate) fn route_zoom(
    ctx: &egui::Context,
    input: &mut egui::RawInput,
    rect: egui::Rect,
    layer: egui::LayerId,
) {
    let mut pointer = ctx.input(|i| i.pointer.hover_pos());
    let line = ctx.options(|o| o.input_options.line_scroll_speed);
    for event in &mut input.events {
        match event {
            Event::PointerMoved(p) => pointer = Some(*p),
            Event::PointerGone => pointer = None,
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                phase: TouchPhase::Move,
            } if (modifiers.shift || modifiers.command)
                && *delta != Vec2::ZERO
                && pointer
                    .is_some_and(|p| rect.contains(p) && ctx.layer_id_at(p) == Some(layer)) =>
            {
                // Shift + vertical wheel may already arrive on the horizontal axis.
                let amount = if delta.y != 0. { delta.y } else { delta.x };
                let points = amount * wheel_points(*unit, line, rect.height());
                *event = Event::Zoom((points / 140.).clamp(-1.2, 1.2).exp());
            }
            _ => {}
        }
    }
}

// DICOM wheel steps use the original deltas. A smoothed wheel tail must never
// request extra frames after the physical wheel has stopped.
pub(crate) fn slice_step(ctx: &egui::Context, accumulator: &mut f32, height: f32) -> i32 {
    let line = ctx.options(|o| o.input_options.line_scroll_speed);
    let scroll = ctx.input(|input| {
        if input.zoom_delta() != 1. {
            return 0.;
        }
        input
            .raw
            .events
            .iter()
            .filter_map(|event| match event {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    phase: TouchPhase::Move,
                } if !modifiers.shift && !modifiers.command => {
                    Some(delta.y * wheel_points(*unit, line, height))
                }
                _ => None,
            })
            .sum::<f32>()
    });
    if *accumulator * scroll < 0. {
        *accumulator = 0.;
    }
    *accumulator += scroll;
    if accumulator.abs() < 18. {
        return 0;
    }
    let step =
        -(*accumulator / 35.).abs().clamp(1., 6.).floor() as i32 * accumulator.signum() as i32;
    *accumulator = 0.;
    step
}

pub(crate) fn slice_key_step(action: ViewAction) -> Option<i32> {
    match action {
        ViewAction::Page(direction) => Some(direction.signum() as i32),
        ViewAction::Pan(delta) if delta.y != 0. => Some(-delta.y.signum() as i32),
        _ => None,
    }
}

pub(crate) fn adjust_window(
    response: &egui::Response,
    window: &mut crate::dicom::Window,
    default: crate::dicom::Window,
) {
    use crate::dicom::VoiFunction;
    if response.dragged_by(egui::PointerButton::Secondary) {
        if window.function == VoiFunction::Lookup {
            *window = default;
            window.function = VoiFunction::LinearExact;
        }
        let delta = response.drag_delta();
        let rate = (window.width * 0.005).clamp(0.05, 1000.0);
        window.width = (window.width + delta.x * rate).clamp(1.0, f32::MAX);
        window.center = (window.center - delta.y * rate).clamp(-f32::MAX, f32::MAX);
    }
}

#[cfg(test)]
mod tests;
