//! A touchscreen as the mouse (R15, docs/desktop.md): Transom's own windows
//! and most Windows programs know only the mouse, so touches become
//! pointer events for every program, as Windows does for programs that
//! aren't touch-aware.
//!
//! - A tap is a click where the finger was.
//! - A finger moved more than a little is a drag (the button held).
//! - A finger held still for 0.6 s is a right-click when it lifts.
//! - Two fingers scroll, the page following them.
//! - Two fingers spreading or closing zoom (R16): Ctrl and the mouse wheel,
//!   as Windows sends a pinch to programs that aren't touch-aware, so
//!   Jalousie, Photos and Windows programs that zoom on Ctrl+wheel follow.
//!   Two fingers are a pinch when the distance between them changes more
//!   than their middle moves, and a scroll otherwise; a gesture stays what
//!   it started as until the fingers lift. A touchpad's pinch (libinput's
//!   gesture) zooms the same way.
//!
//! Not yet: an on-screen keyboard, rotation.

use crate::state::{AnvilState, Backend};
use smithay::backend::input::AxisSource;
use smithay::input::pointer::{AxisFrame, MotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use std::time::Duration;

/// How far a finger moves before it is a drag, in logical pixels.
const SLOP: f64 = 12.0;
const LONG_PRESS: Duration = Duration::from_millis(600);
/// How much two fingers' distance changes before it is a pinch.
const PINCH_SLOP: f64 = 24.0;
/// One zoom step (a wheel notch with Ctrl) per this much change of size.
const ZOOM_STEP: f64 = 1.15;
/// The left Ctrl key, as the keyboard sends it (evdev 29, +8 for xkb).
const KEY_LEFTCTRL: u32 = 29 + 8;
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// One finger down, not moved yet.
    Pending,
    /// One finger moving with the left button held.
    Dragging,
    /// One finger held still long enough: a right-click when it lifts.
    Long,
    /// Two (or more) fingers, not yet a scroll or a pinch.
    Two,
    /// Two (or more) fingers: scrolling.
    Scroll,
    /// Two fingers: zooming.
    Pinch,
}

#[derive(Debug, Default)]
pub struct TouchEmu {
    /// A touchscreen was found (logged once).
    pub seen: bool,
    pub phase: Phase,
    fingers: Vec<(i32, Point<f64, Logical>)>,
    start: Point<f64, Logical>,
    /// The fingers' middle at the last scroll step (and as two landed).
    centre: Point<f64, Logical>,
    /// The first two fingers' distance as they landed, and at the last
    /// zoom step's reckoning.
    spread: f64,
    /// Zoom not yet sent, as a natural log of size (`zoom_steps`).
    zoom_rest: f64,
    /// A touchpad pinch's scale so far.
    pad_scale: f64,
    generation: u64,
}

impl TouchEmu {
    /// The first two fingers' distance.
    fn spread_now(&self) -> f64 {
        match self.fingers.as_slice() {
            [(_, a), (_, b), ..] => (a.x - b.x).hypot(a.y - b.y),
            _ => 0.0,
        }
    }

    fn middle(&self) -> Point<f64, Logical> {
        let n = self.fingers.len().max(1) as f64;
        let (x, y) = self.fingers.iter().fold((0.0, 0.0), |(x, y), (_, p)| (x + p.x, y + p.y));
        (x / n, y / n).into()
    }
}

/// What a finger's move does in a phase: the new phase, and whether the
/// left button goes down first (a drag starting).
pub fn on_move(phase: Phase, start: Point<f64, Logical>, at: Point<f64, Logical>) -> (Phase, bool) {
    match phase {
        Phase::Pending if (at.x - start.x).hypot(at.y - start.y) > SLOP => (Phase::Dragging, true),
        p => (p, false),
    }
}

/// What two fingers are once they move: a pinch when their distance has
/// changed more than their middle moved, a scroll when the middle moved
/// past the slop; None while neither.
pub fn two_fingers(spread0: f64, middle0: Point<f64, Logical>, spread: f64, middle: Point<f64, Logical>) -> Option<Phase> {
    let change = (spread - spread0).abs();
    let moved = (middle.x - middle0.x).hypot(middle.y - middle0.y);
    if change > PINCH_SLOP && change > moved {
        Some(Phase::Pinch)
    } else if moved > SLOP {
        Some(Phase::Scroll)
    } else {
        None
    }
}

/// Whole zoom steps in a change of size by `ratio` (above 1 spreading: in),
/// the rest kept in `rest` for the next change.
pub fn zoom_steps(rest: &mut f64, ratio: f64) -> i32 {
    if !(ratio.is_finite() && ratio > 0.0) {
        return 0;
    }
    *rest += ratio.ln();
    let n = (*rest / ZOOM_STEP.ln()).trunc();
    *rest -= n * ZOOM_STEP.ln();
    n as i32
}

/// What lifting the last finger does: (button, press and release) or the
/// left button's release after a drag.
pub fn on_lift(phase: Phase) -> Option<(u32, bool)> {
    match phase {
        Phase::Pending => Some((BTN_LEFT, true)),
        Phase::Long => Some((BTN_RIGHT, true)),
        Phase::Dragging => Some((BTN_LEFT, false)),
        Phase::Idle | Phase::Two | Phase::Scroll | Phase::Pinch => None,
    }
}

impl<B: Backend + 'static> AnvilState<B> {
    fn touch_pointer_to(&mut self, at: Point<f64, Logical>, time: u32) {
        let pointer = self.pointer.clone();
        let under = self.surface_under(at);
        pointer.motion(self, under, &MotionEvent { location: at, serial: SERIAL_COUNTER.next_serial(), time });
        pointer.frame(self);
    }

    /// Zoom steps as Ctrl and the wheel, to the window under `at` (which
    /// gets the keyboard, as a touch on Windows activates it): positive in.
    fn send_zoom(&mut self, steps: i32, at: Point<f64, Logical>, time: u32) {
        use smithay::backend::input::{Axis, KeyState};
        use smithay::input::keyboard::FilterResult;
        if steps == 0 {
            return;
        }
        self.touch_pointer_to(at, time);
        let serial = SERIAL_COUNTER.next_serial();
        self.update_keyboard_focus(at, serial);
        let keyboard = self.seat.get_keyboard().unwrap();
        // A Ctrl already held (the person's own) is left as it is.
        let held = keyboard.modifier_state().ctrl;
        if !held {
            keyboard.input(self, KEY_LEFTCTRL.into(), KeyState::Pressed, SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward::<()>);
        }
        // The wheel turned away from the person (negative) zooms in.
        let frame = AxisFrame::new(time).source(AxisSource::Wheel).value(Axis::Vertical, -15.0 * steps as f64).v120(Axis::Vertical, -120 * steps);
        let pointer = self.pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
        if !held {
            keyboard.input(self, KEY_LEFTCTRL.into(), KeyState::Released, SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward::<()>);
        }
        tracing::info!("touch: zoom {steps:+} (Ctrl+wheel) at {:.0},{:.0}", at.x, at.y);
    }

    /// A touchpad's pinch (libinput's gesture): the same zoom steps, at
    /// the pointer, instead of the gesture itself (few programs take it).
    pub fn pad_pinch(&mut self, begin: bool, scale: f64, time: u32) {
        let t = &mut self.touch_emu;
        if begin {
            t.pad_scale = 1.0;
            t.zoom_rest = 0.0;
            return;
        }
        let ratio = scale / t.pad_scale.max(0.01);
        t.pad_scale = scale;
        let steps = zoom_steps(&mut t.zoom_rest, ratio);
        let at = self.pointer.current_location();
        self.send_zoom(steps, at, time);
    }

    fn touch_click(&mut self, button: u32, time: u32) {
        use smithay::reexports::wayland_server::protocol::wl_pointer;
        self.pointer_button(button, wl_pointer::ButtonState::Pressed, time);
        self.pointer_button(button, wl_pointer::ButtonState::Released, time);
    }

    pub fn touch_down(&mut self, slot: i32, at: Point<f64, Logical>, time: u32) {
        let t = &mut self.touch_emu;
        t.fingers.retain(|(s, _)| *s != slot);
        t.fingers.push((slot, at));
        if t.fingers.len() == 1 {
            t.phase = Phase::Pending;
            t.start = at;
            t.generation += 1;
            let generation = t.generation;
            self.touch_pointer_to(at, time);
            let _ = self.handle.insert_source(Timer::from_duration(LONG_PRESS), move |_, _, state| {
                if state.touch_emu.generation == generation && state.touch_emu.phase == Phase::Pending {
                    state.touch_emu.phase = Phase::Long;
                }
                TimeoutAction::Drop
            });
            return;
        }
        // A second finger: a scroll or a pinch from here (a drag lets go
        // first); a third joins what the two are doing.
        if matches!(t.phase, Phase::Scroll | Phase::Pinch | Phase::Two) {
            t.centre = t.middle();
            return;
        }
        if t.phase == Phase::Dragging {
            use smithay::reexports::wayland_server::protocol::wl_pointer;
            self.pointer_button(BTN_LEFT, wl_pointer::ButtonState::Released, time);
        }
        let t = &mut self.touch_emu;
        t.phase = Phase::Two;
        t.centre = t.middle();
        t.spread = t.spread_now();
        t.zoom_rest = 0.0;
    }

    pub fn touch_motion(&mut self, slot: i32, at: Point<f64, Logical>, time: u32) {
        let t = &mut self.touch_emu;
        let Some(f) = t.fingers.iter_mut().find(|(s, _)| *s == slot) else { return };
        f.1 = at;
        if t.phase == Phase::Two {
            match two_fingers(t.spread, t.centre, t.spread_now(), t.middle()) {
                Some(p) => t.phase = p,
                None => return,
            }
        }
        if t.phase == Phase::Pinch {
            let now = t.spread_now();
            if now <= 0.0 || t.spread <= 0.0 {
                return;
            }
            let steps = zoom_steps(&mut t.zoom_rest, now / t.spread);
            t.spread = now;
            let m = t.middle();
            self.send_zoom(steps, m, time);
            return;
        }
        if t.phase == Phase::Scroll {
            let m = t.middle();
            let (dx, dy) = (m.x - t.centre.x, m.y - t.centre.y);
            t.centre = m;
            if dx.abs() + dy.abs() < 0.5 {
                return;
            }
            // The page follows the fingers: fingers up scroll down.
            let mut frame = AxisFrame::new(time).source(AxisSource::Finger);
            if dy != 0.0 {
                frame = frame.value(smithay::backend::input::Axis::Vertical, -dy);
            }
            if dx != 0.0 {
                frame = frame.value(smithay::backend::input::Axis::Horizontal, -dx);
            }
            let pointer = self.pointer.clone();
            pointer.axis(self, frame);
            pointer.frame(self);
            return;
        }
        let (phase, press) = on_move(t.phase, t.start, at);
        t.phase = phase;
        if press {
            use smithay::reexports::wayland_server::protocol::wl_pointer;
            self.pointer_button(BTN_LEFT, wl_pointer::ButtonState::Pressed, time);
        }
        if matches!(phase, Phase::Dragging) {
            self.touch_pointer_to(at, time);
        }
    }

    pub fn touch_up(&mut self, slot: i32, time: u32) {
        let t = &mut self.touch_emu;
        t.fingers.retain(|(s, _)| *s != slot);
        if matches!(t.phase, Phase::Two | Phase::Pinch) {
            if t.fingers.is_empty() {
                t.phase = Phase::Idle;
            } else {
                t.centre = t.middle();
                t.spread = t.spread_now();
            }
            return;
        }
        if t.phase == Phase::Scroll {
            if t.fingers.is_empty() {
                t.phase = Phase::Idle;
                let pointer = self.pointer.clone();
                let frame = AxisFrame::new(time).source(AxisSource::Finger).stop(smithay::backend::input::Axis::Vertical).stop(smithay::backend::input::Axis::Horizontal);
                pointer.axis(self, frame);
                pointer.frame(self);
            } else {
                t.centre = t.middle();
            }
            return;
        }
        if !t.fingers.is_empty() {
            return;
        }
        let phase = std::mem::take(&mut t.phase);
        t.generation += 1;
        match on_lift(phase) {
            Some((button, true)) => self.touch_click(button, time),
            Some((button, false)) => {
                use smithay::reexports::wayland_server::protocol::wl_pointer;
                self.pointer_button(button, wl_pointer::ButtonState::Released, time);
            }
            None => {}
        }
    }

    pub fn touch_cancel(&mut self) {
        let t = &mut self.touch_emu;
        let was = std::mem::take(&mut t.phase);
        t.fingers.clear();
        t.generation += 1;
        if was == Phase::Dragging {
            use smithay::reexports::wayland_server::protocol::wl_pointer;
            self.pointer_button(BTN_LEFT, wl_pointer::ButtonState::Released, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_finger_taps_and_a_moved_one_drags() {
        let start: Point<f64, Logical> = (100.0, 100.0).into();
        assert_eq!(on_move(Phase::Pending, start, (105.0, 104.0).into()), (Phase::Pending, false));
        assert_eq!(on_move(Phase::Pending, start, (130.0, 100.0).into()), (Phase::Dragging, true));
        assert_eq!(on_move(Phase::Dragging, start, (200.0, 100.0).into()), (Phase::Dragging, false));
        // Held long, then moved: still the right-click.
        assert_eq!(on_move(Phase::Long, start, (200.0, 100.0).into()), (Phase::Long, false));
        assert_eq!(on_lift(Phase::Pending), Some((BTN_LEFT, true)));
        assert_eq!(on_lift(Phase::Long), Some((BTN_RIGHT, true)));
        assert_eq!(on_lift(Phase::Dragging), Some((BTN_LEFT, false)));
        assert_eq!(on_lift(Phase::Scroll), None);
        assert_eq!(on_lift(Phase::Pinch), None);
    }

    #[test]
    fn two_fingers_pinch_or_scroll() {
        let m: Point<f64, Logical> = (200.0, 200.0).into();
        // Still: nothing yet.
        assert_eq!(two_fingers(100.0, m, 105.0, (202.0, 201.0).into()), None);
        // Spreading with the middle still: a pinch.
        assert_eq!(two_fingers(100.0, m, 140.0, (203.0, 200.0).into()), Some(Phase::Pinch));
        assert_eq!(two_fingers(100.0, m, 60.0, m), Some(Phase::Pinch));
        // Moving together: a scroll, though the distance wavers a little.
        assert_eq!(two_fingers(100.0, m, 110.0, (200.0, 240.0).into()), Some(Phase::Scroll));
        // Both: whichever is more.
        assert_eq!(two_fingers(100.0, m, 160.0, (200.0, 230.0).into()), Some(Phase::Pinch));
    }

    #[test]
    fn zoom_steps_keep_the_rest() {
        let mut rest = 0.0;
        // Twice the size: five steps of 1.15 (1.15^5 = 2.01).
        assert_eq!(zoom_steps(&mut rest, 1.9), 4);
        assert_eq!(zoom_steps(&mut rest, 2.0 / 1.9), 0);
        assert_eq!(zoom_steps(&mut rest, 1.02), 1);
        // Back to the start: in all, nothing.
        assert_eq!(zoom_steps(&mut rest, 1.0 / 2.04), -5);
        assert!(rest.abs() < 0.15);
        assert_eq!(zoom_steps(&mut rest, 0.0), 0);
        assert_eq!(zoom_steps(&mut rest, f64::NAN), 0);
    }
}
