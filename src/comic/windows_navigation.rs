use eframe::egui::{self, Event, PointerButton, Vec2};
use std::time::{Duration, Instant};

// winit delivers Windows touchpad scrolls as wheel deltas without contact
// phases. Wait for the stream (including inertia) to settle before navigating.
const SETTLE: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct Navigation {
    last: Option<Instant>,
    horizontal: f32,
    vertical: f32,
    blocked: bool,
    step: Option<isize>,
}

impl Navigation {
    pub fn take_step(&mut self) -> Option<isize> {
        self.step.take()
    }

    fn wheel(&mut self, now: Instant, delta: Vec2, eligible: bool) {
        self.last = Some(now);
        self.horizontal += delta.x;
        self.vertical += delta.y.abs();
        self.blocked |=
            !eligible || (self.vertical >= 16. && self.vertical >= self.horizontal.abs());
    }

    fn settle(&mut self, now: Instant, eligible: bool, reversed: impl FnOnce() -> bool) {
        if self.last.is_some_and(|t| now.duration_since(t) >= SETTLE) {
            let x = self.horizontal;
            if eligible && !self.blocked && x.abs() >= 64. && x.abs() >= 2. * self.vertical {
                self.step = Some(if (x < 0.) != reversed() { 1 } else { -1 });
            }
            self.last = None;
            self.horizontal = 0.;
            self.vertical = 0.;
            self.blocked = false;
        }
    }

    fn side_button(&mut self, button: PointerButton, pressed: bool) {
        if pressed {
            self.step = match button {
                PointerButton::Extra1 => Some(-1),
                PointerButton::Extra2 => Some(1),
                _ => return,
            };
            self.blocked = self.last.is_some();
        }
    }

    pub fn route(
        &mut self,
        ctx: &egui::Context,
        input: &egui::RawInput,
        rect: egui::Rect,
        layer: egui::LayerId,
        fits: bool,
        multiple: bool,
    ) {
        if !multiple || !input.focused {
            *self = Self::default();
            return;
        }
        let now = Instant::now();
        let on_canvas = |pos: Option<egui::Pos2>| {
            pos.is_some_and(|p| rect.contains(p) && ctx.layer_id_at(p) == Some(layer))
        };
        let mut pos = ctx.input(|i| i.pointer.hover_pos());
        let line = ctx.options(|o| o.input_options.line_scroll_speed);
        for event in &input.events {
            match event {
                Event::PointerMoved(p) => pos = Some(*p),
                Event::PointerGone => pos = None,
                Event::PointerButton {
                    pos: p,
                    button,
                    pressed,
                    ..
                } if on_canvas(Some(*p)) => self.side_button(*button, *pressed),
                Event::MouseWheel {
                    delta,
                    unit,
                    modifiers,
                    ..
                } => {
                    let eligible = fits && on_canvas(pos) && modifiers.is_none();
                    self.settle(now, eligible, reversed_scroll);
                    let scale = match unit {
                        egui::MouseWheelUnit::Line => line,
                        egui::MouseWheelUnit::Page => rect.width(),
                        egui::MouseWheelUnit::Point => 1.,
                    };
                    self.wheel(now, *delta * scale, eligible);
                }
                Event::Zoom(_) | Event::WindowFocused(false) => {
                    *self = Self::default();
                }
                _ => {}
            }
            if self.last.is_some() && (!fits || !on_canvas(pos)) {
                self.blocked = true;
            }
        }
        self.settle(now, fits && on_canvas(pos), reversed_scroll);
        if let Some(last) = self.last {
            ctx.request_repaint_after(SETTLE.saturating_sub(now.duration_since(last)));
        }
    }
}

#[cfg(windows)]
fn reversed_scroll() -> bool {
    use windows_sys::{
        Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        core::w,
    };
    let mut value = 0u32;
    let mut size = std::mem::size_of_val(&value) as u32;
    // Read the user's Precision Touchpad direction only for a completed swipe.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\PrecisionTouchPad"),
            w!("ScrollDirection"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    status == 0 && value != 0
}

#[cfg(all(test, not(windows)))]
fn reversed_scroll() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_finishes_one_swipe_in_either_direction() {
        for (x, reversed, expected) in [(-34., false, 1), (34., false, -1), (34., true, 1)] {
            let mut input = Navigation::default();
            let mut now = Instant::now();
            for dx in [x, x, x / 4.] {
                input.wheel(now, egui::vec2(dx, 1.), true);
                now += Duration::from_millis(45);
                input.settle(now, true, || reversed);
                assert_eq!(input.take_step(), None);
            }
            input.settle(now + SETTLE, true, || reversed);
            assert_eq!(input.take_step(), Some(expected));
            input.settle(now + SETTLE * 2, true, || reversed);
            assert_eq!(input.take_step(), None);
        }
    }

    #[test]
    fn vertical_reading_and_panning_never_switch_chapters() {
        for (delta, eligible) in [(egui::vec2(1., -30.), true), (egui::vec2(80., 0.), false)] {
            let mut input = Navigation::default();
            let now = Instant::now();
            input.wheel(now, delta, eligible);
            input.wheel(now, egui::vec2(100., 0.), true);
            input.settle(now + SETTLE, true, || false);
            assert_eq!(input.take_step(), None);
        }
    }

    #[test]
    fn side_buttons_step_once_per_press() {
        let mut input = Navigation::default();
        for (button, step) in [(PointerButton::Extra1, -1), (PointerButton::Extra2, 1)] {
            input.side_button(button, true);
            assert_eq!(input.take_step(), Some(step));
            input.side_button(button, false);
            assert_eq!(input.take_step(), None);
        }
    }
}
