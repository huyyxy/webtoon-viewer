// AppKit distinguishes finger movement from momentum and reports whether the
// system reversed the deltas. winit's wheel events discard both details.
use block2::RcBlock;
use eframe::egui::{self, LayerId, Rect, Vec2, vec2};
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags as Flags, NSEventPhase as Phase};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

type Canvas = (Rect, LayerId);

#[derive(Default)]
struct Gesture {
    travel: Option<Vec2>,
    vertical_travel: f32,
}

impl Gesture {
    fn update(&mut self, phase: Phase, delta: Vec2) -> Option<isize> {
        if phase == Phase::Began {
            self.travel = Some(Vec2::ZERO);
            self.vertical_travel = 0.;
        }
        if phase == Phase::Cancelled {
            self.travel = None;
        }
        let travel = self.travel.as_mut()?;
        *travel += delta;
        self.vertical_travel += delta.y.abs();
        if self.vertical_travel >= 16. && self.vertical_travel >= travel.x.abs() {
            self.travel = None;
        } else if phase == Phase::Ended {
            let x = self.travel.take()?.x;
            if x.abs() >= 64. && x.abs() >= 2. * self.vertical_travel {
                return Some(if x < 0. { 1 } else { -1 });
            }
        }
        None
    }
}

pub(super) struct Monitor {
    token: Retained<AnyObject>,
    canvas: Rc<Cell<Canvas>>,
    step: Rc<Cell<Option<isize>>>,
}

impl Monitor {
    pub fn new(ctx: &egui::Context, canvas: Canvas) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let ctx = ctx.clone();
        let canvas = Rc::new(Cell::new(canvas));
        let step = Rc::new(Cell::new(None));
        let bounds = canvas.clone();
        let action = step.clone();
        let gesture = std::cell::RefCell::new(Gesture::default());
        let handler = RcBlock::new(move |ptr: NonNull<NSEvent>| {
            // AppKit lends the event for the duration of this callback.
            let event = unsafe { ptr.as_ref() };
            if event.hasPreciseScrollingDeltas() && event.momentumPhase().is_empty() {
                let mut gesture = gesture.borrow_mut();
                let phase = event.phase();
                if phase == Phase::Began || gesture.travel.is_some() {
                    let on_canvas = event
                        .window(main)
                        .filter(|w| w.isKeyWindow())
                        .and_then(|w| w.contentView())
                        .is_some_and(|view| {
                            let p = view.convertPoint_fromView(event.locationInWindow(), None);
                            let y = if view.isFlipped() {
                                p.y
                            } else {
                                view.bounds().size.height - p.y
                            };
                            let pos = egui::pos2(p.x as f32, y as f32) / ctx.zoom_factor();
                            let (rect, layer) = bounds.get();
                            rect.contains(pos) && ctx.layer_id_at(pos) == Some(layer)
                        });
                    if on_canvas
                        && !event.modifierFlags().intersects(
                            Flags::Shift | Flags::Command | Flags::Control | Flags::Option,
                        )
                    {
                        let sign = if event.isDirectionInvertedFromDevice() {
                            1.
                        } else {
                            -1.
                        };
                        let delta = vec2(
                            sign * event.scrollingDeltaX() as f32,
                            event.scrollingDeltaY() as f32,
                        );
                        if let Some(direction) = gesture.update(phase, delta) {
                            action.set(Some(direction));
                            ctx.request_repaint();
                        }
                    } else {
                        gesture.travel = None;
                    }
                }
            }
            ptr.as_ptr()
        });
        // Return the original event to AppKit so scrolling and zoom keep working.
        let token = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::ScrollWheel,
                &handler,
            )
        }?;
        Some(Self {
            token,
            canvas,
            step,
        })
    }

    pub fn set_canvas(&self, canvas: Canvas) {
        self.canvas.set(canvas);
    }
    pub fn take_step(&self) -> Option<isize> {
        self.step.take()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // This token came from addLocalMonitor and is removed exactly once.
        unsafe { NSEvent::removeMonitor(&self.token) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deliberate_horizontal_swipe_changes_one_chapter() {
        for (x, step) in [(-24., 1), (24., -1)] {
            let mut gesture = Gesture::default();
            assert_eq!(gesture.update(Phase::Began, Vec2::ZERO), None);
            for _ in 0..4 {
                assert_eq!(gesture.update(Phase::Changed, vec2(x, 2.)), None);
            }
            assert_eq!(gesture.update(Phase::Ended, Vec2::ZERO), Some(step));
            assert_eq!(gesture.update(Phase::Changed, vec2(x * 8., 0.)), None);
            assert_eq!(gesture.update(Phase::Ended, Vec2::ZERO), None);
        }
    }

    #[test]
    fn ordinary_reading_and_cancelled_swipes_do_not_navigate() {
        for (first, last, phase) in [
            (vec2(3., -30.), vec2(-90., 0.), Phase::Ended),
            (vec2(80., 60.), Vec2::ZERO, Phase::Ended),
            (vec2(30., 1.), Vec2::ZERO, Phase::Ended),
            (vec2(-100., 2.), Vec2::ZERO, Phase::Cancelled),
        ] {
            let mut gesture = Gesture::default();
            gesture.update(Phase::Began, first);
            assert_eq!(gesture.update(phase, last), None);
        }
    }
}
