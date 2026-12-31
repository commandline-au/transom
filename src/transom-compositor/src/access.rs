//! Accessibility in the compositor (R14; docs/accessibility.md): the
//! Magnifier, sticky keys, filter keys (bounce and slow), mouse keys and
//! the Windows accessibility shortcuts. Every real key passes `access_key`
//! first, before the sign-in screen, the secure prompt or a program sees
//! it, so all of this works everywhere, the sign-in screen included. Keys,
//! pointer motion and clicks this module makes itself (a held-back
//! modifier let go, a slow key accepted, the number pad moving the pointer)
//! go through the compositor's usual input path as events of `AccessInput`,
//! a small input backend of its own.
//!
//! The settings are the person's (`~/Settings/accessibility.ini`,
//! transom_config::access), read again when the file changes.

use crate::state::AnvilState;
use crate::udev::UdevData;
use smithay::backend::input::{
    ButtonState, Device, DeviceCapability, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, Keycode, PointerButtonEvent, PointerMotionEvent, UnusedEvent,
};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};

// Keys by their xkb key code (the Linux key code plus 8), so the shortcuts
// are the same physical keys whatever the keyboard layout.
const SHIFT_L: u32 = 50;
const SHIFT_R: u32 = 62;
const CTRL_L: u32 = 37;
const CTRL_R: u32 = 105;
const ALT_L: u32 = 64;
const ALT_R: u32 = 108;
const SUPER_L: u32 = 133;
const SUPER_R: u32 = 134;
const ESC: u32 = 9;
const EQUAL: u32 = 21;
const MINUS: u32 = 20;
const RETURN: u32 = 36;
const KEY_U: u32 = 30;
const PRINT: u32 = 107;
const NUM_LOCK: u32 = 77;
const KP_ADD: u32 = 86;
const KP_SUBTRACT: u32 = 82;
const KP_MULTIPLY: u32 = 63;
const KP_DIVIDE: u32 = 106;
const KP_0: u32 = 90;
const KP_DOT: u32 = 91;
const KP_5: u32 = 84;
/// The number pad's direction keys and where each moves the pointer.
const KP_DIRS: &[(u32, (f64, f64))] = &[(79, (-1.0, -1.0)), (80, (0.0, -1.0)), (81, (1.0, -1.0)), (83, (-1.0, 0.0)), (85, (1.0, 0.0)), (87, (-1.0, 1.0)), (88, (0.0, 1.0)), (89, (1.0, 1.0))];

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

/// The Magnifier's largest zoom (Windows': 1600%).
pub const MAX_ZOOM: f64 = 16.0;

fn is_modifier(code: u32) -> bool {
    matches!(code, SHIFT_L | SHIFT_R | CTRL_L | CTRL_R | ALT_L | ALT_R | SUPER_L | SUPER_R)
}

fn now_us() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1000
}

#[derive(Debug, Default)]
pub struct AccessState {
    pub settings: transom_config::access::Accessibility,
    settings_at: Option<SystemTime>,
    checked: Option<Instant>,
    /// The Magnifier's zoom: 1.0 is off.
    pub zoom: f64,
    /// Sticky keys: modifiers held down now (and whether another key came
    /// while they were), modifiers held for the next key (locked: until
    /// pressed again), and locked ones being let go.
    mods_down: HashMap<u32, bool>,
    latched: Vec<(u32, bool)>,
    unlocking: HashSet<u32>,
    /// Shift taps in a row (for Shift five times), and the last one's time.
    shift_taps: u32,
    shift_last: Option<Instant>,
    /// A Shift is down and no other key was pressed since.
    shift_alone: bool,
    /// Bounce keys: each key's last release, and presses ignored.
    released_at: HashMap<u32, Instant>,
    bounced: HashSet<u32>,
    /// Slow keys: presses waiting to be held long enough, and accepted ones.
    slow_waiting: HashMap<u32, Instant>,
    slow_accepted: HashSet<u32>,
    /// Mouse keys: direction keys held, since when, the timer's turn, the
    /// button chosen, and keys swallowed until their release.
    mk_dirs: HashSet<u32>,
    mk_since: Option<Instant>,
    mk_running: bool,
    mk_button: u32,
    swallow: HashSet<u32>,
    /// Set while this module's own events go through the input path.
    injecting: bool,
    /// The sign-in screen's sound was started (for the screen reader).
    greeter_sound: bool,
}

impl AccessState {
    pub fn new() -> AccessState {
        AccessState { zoom: 1.0, mk_button: BTN_LEFT, ..Default::default() }
    }

    /// Reads the settings again if their file changed (at most twice a second).
    pub fn refresh(&mut self) {
        if self.checked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.checked = Some(Instant::now());
        let at = transom_config::access::changed_at();
        if at != self.settings_at || self.settings_at.is_none() {
            self.settings_at = at;
            self.settings = transom_config::access::load();
        }
    }
}

// ---- The input backend for this module's own events -------------------------

#[derive(Debug)]
pub struct AccessInput;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessDevice;

impl Device for AccessDevice {
    fn id(&self) -> String {
        "transom-access".into()
    }
    fn name(&self) -> String {
        "Transom accessibility keys".into()
    }
    fn has_capability(&self, c: DeviceCapability) -> bool {
        matches!(c, DeviceCapability::Keyboard | DeviceCapability::Pointer)
    }
    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }
    fn syspath(&self) -> Option<std::path::PathBuf> {
        None
    }
}

pub struct SynthKey {
    code: Keycode,
    state: KeyState,
    time: u64,
}

impl Event<AccessInput> for SynthKey {
    fn time(&self) -> u64 {
        self.time
    }
    fn device(&self) -> AccessDevice {
        AccessDevice
    }
}

impl KeyboardKeyEvent<AccessInput> for SynthKey {
    fn key_code(&self) -> Keycode {
        self.code
    }
    fn state(&self) -> KeyState {
        self.state
    }
    fn count(&self) -> u32 {
        1
    }
}

pub struct SynthMotion {
    dx: f64,
    dy: f64,
    time: u64,
}

impl Event<AccessInput> for SynthMotion {
    fn time(&self) -> u64 {
        self.time
    }
    fn device(&self) -> AccessDevice {
        AccessDevice
    }
}

impl PointerMotionEvent<AccessInput> for SynthMotion {
    fn delta_x(&self) -> f64 {
        self.dx
    }
    fn delta_y(&self) -> f64 {
        self.dy
    }
    fn delta_x_unaccel(&self) -> f64 {
        self.dx
    }
    fn delta_y_unaccel(&self) -> f64 {
        self.dy
    }
}

pub struct SynthButton {
    button: u32,
    state: ButtonState,
    time: u64,
}

impl Event<AccessInput> for SynthButton {
    fn time(&self) -> u64 {
        self.time
    }
    fn device(&self) -> AccessDevice {
        AccessDevice
    }
}

impl PointerButtonEvent<AccessInput> for SynthButton {
    fn button_code(&self) -> u32 {
        self.button
    }
    fn state(&self) -> ButtonState {
        self.state
    }
}

impl InputBackend for AccessInput {
    type Device = AccessDevice;
    type KeyboardKeyEvent = SynthKey;
    type PointerAxisEvent = UnusedEvent;
    type PointerButtonEvent = SynthButton;
    type PointerMotionEvent = SynthMotion;
    type PointerMotionAbsoluteEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
}

// ---- The filter --------------------------------------------------------------------

impl AnvilState<UdevData> {
    fn inject(&mut self, event: InputEvent<AccessInput>) {
        let dh = self.display_handle.clone();
        self.access.injecting = true;
        self.process_input_event::<AccessInput>(&dh, event);
        self.access.injecting = false;
    }

    fn inject_key(&mut self, code: u32, state: KeyState) {
        self.inject(InputEvent::Keyboard { event: SynthKey { code: code.into(), state, time: now_us() } });
    }

    fn inject_motion(&mut self, dx: f64, dy: f64) {
        self.inject(InputEvent::PointerMotion { event: SynthMotion { dx, dy, time: now_us() } });
    }

    fn inject_button(&mut self, button: u32, state: ButtonState) {
        self.inject(InputEvent::PointerButton { event: SynthButton { button, state, time: now_us() } });
    }

    /// The screen reader on (or toggled). The sign-in screen has no sound
    /// until then: its PipeWire starts first.
    pub fn screen_reader_toggle(&mut self, on: bool) {
        if self.greeter && !self.access.greeter_sound {
            self.access.greeter_sound = true;
            self.start_sound();
        }
        self.launch("transom-screen-reader", &[if on { "on" } else { "toggle" }]);
    }

    fn tell(&mut self, summary: &str, body: &str) {
        self.launch("transom-notify", &["--app", "Accessibility", summary, body]);
    }

    /// A setting its shortcut would turn on is asked about first, as Windows
    /// asks ("Do you want to turn on Mouse Keys?"): the shortcut is easily
    /// pressed by mistake (mouse keys came on unnoticed on the M4700,
    /// 2026-12-29). Yes (or Enter) turns it on; No, Esc or closing the
    /// question leaves it off. Turning one off isn't asked about, nor is
    /// anything on the sign-in screen, where no program runs. The question
    /// is transom-pick's; the setting is written once it says yes, and read
    /// again here as any change to it is (`refresh`).
    fn ask_to_turn_on(&mut self, key: &'static str, question: &str, why: &str, summary_on: &str, body: &str) {
        use std::sync::atomic::{AtomicBool, Ordering};
        // One question at a time.
        static ASKING: AtomicBool = AtomicBool::new(false);
        if ASKING.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut ask = self.command("transom-pick", &["ask", "--title", question, "--body", why, "--grant", "Yes", "--deny", "No", "--enter-grants"]);
        let mut told = self.command("transom-notify", &["--app", "Accessibility", summary_on, body]);
        let mut child = match ask.spawn() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("can't ask about {key}: {e}");
                ASKING.store(false, Ordering::SeqCst);
                return;
            }
        };
        std::thread::spawn(move || {
            let yes = child.wait().is_ok_and(|s| s.success());
            ASKING.store(false, Ordering::SeqCst);
            if yes && transom_config::access::set(key, "yes").is_ok() {
                if let Ok(mut n) = told.spawn() {
                    let _ = n.wait();
                }
            }
        });
    }

    fn toggle_setting(&mut self, key: &str, on: bool, summary_on: &str, summary_off: &str, body: &str) {
        if transom_config::access::set(key, if on { "yes" } else { "no" }).is_ok() {
            self.access.settings_at = None;
            self.access.checked = None;
            self.access.refresh();
        }
        self.tell(if on { summary_on } else { summary_off }, body);
    }

    /// The Magnifier's zoom changed by `steps` (0: off).
    pub fn magnify(&mut self, steps: i32) {
        // The first time (R14, Tips): how to zoom out and leave.
        if steps > 0 && self.access.zoom <= 1.0 && !self.greeter && transom_config::tips::should_show("magnifier") {
            transom_config::tips::dismiss("magnifier");
            self.tell("Tip: the Magnifier", "Windows+Plus zooms in around the pointer, Windows+Minus zooms out, Windows+Esc turns it off. Move the pointer to see other parts of the screen.");
        }
        let step = self.access.settings.magnifier_step as f64 / 100.0;
        self.access.zoom = if steps == 0 { 1.0 } else { (self.access.zoom + step * steps as f64).clamp(1.0, MAX_ZOOM) };
        self.needs_redraw = true;
    }

    /// A real key, before anything else sees it: true if it was taken here
    /// (or held back, to be sent later).
    pub fn access_key(&mut self, code: Keycode, state: KeyState) -> bool {
        if self.access.injecting {
            return false;
        }
        self.access.refresh();
        let c = code.raw();
        let pressed = state == KeyState::Pressed;
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();

        // A key pressed for a shortcut here: its release is swallowed too.
        if !pressed && self.access.swallow.remove(&c) {
            return true;
        }

        // The Windows accessibility shortcuts.
        if pressed {
            let shortcut = if mods.logo && !mods.ctrl && !mods.alt && matches!(c, EQUAL | KP_ADD) {
                self.magnify(1);
                true
            } else if mods.logo && !mods.ctrl && !mods.alt && matches!(c, MINUS | KP_SUBTRACT) {
                self.magnify(-1);
                true
            } else if mods.logo && c == ESC && self.access.zoom > 1.0 {
                self.magnify(0);
                true
            } else if mods.logo && mods.ctrl && c == RETURN {
                // Windows+Ctrl+Enter: the screen reader (Narrator's keys).
                self.screen_reader_toggle(false);
                true
            } else if mods.logo && !mods.ctrl && !mods.alt && c == KEY_U {
                self.launch("transom-settings", &["accessibility"]);
                true
            } else if mods.alt && mods.shift && c == PRINT {
                let on = !self.access.settings.high_contrast;
                let body = "Left Alt+Left Shift+Print Screen turns it on and off.";
                if on && !self.greeter {
                    self.ask_to_turn_on("high_contrast", "Turn on high contrast?", "Left Alt+Left Shift+Print Screen was pressed: it turns on high contrast, bold colours that are easier to tell apart. Pressed again, it turns it off.", "High contrast is on", body);
                } else {
                    self.toggle_setting("high_contrast", on, "High contrast is on", "High contrast is off", body);
                }
                true
            } else if mods.alt && mods.shift && c == NUM_LOCK {
                let on = !self.access.settings.mouse_keys;
                let body = "With Num Lock on, the number pad moves the pointer: 5 clicks, + double-clicks, 0 holds the button down and . lets it go.";
                if on && !self.greeter {
                    self.ask_to_turn_on("mouse_keys", "Turn on mouse keys?", "Left Alt+Left Shift+Num Lock was pressed: it turns on mouse keys, so that with Num Lock on the number pad moves the pointer. Pressed again, it turns them off.", "Mouse keys are on", body);
                } else {
                    self.toggle_setting("mouse_keys", on, "Mouse keys are on", "Mouse keys are off", body);
                }
                true
            } else {
                false
            };
            if shortcut {
                self.access.swallow.insert(c);
                // The Windows key let go after this isn't Start.
                self.super_alone = false;
                return true;
            }
        }

        // Bounce keys: a key pressed again too soon after its release.
        let bounce = self.access.settings.bounce_ms;
        if bounce > 0 {
            if pressed {
                if self.access.released_at.get(&c).is_some_and(|t| t.elapsed() < Duration::from_millis(bounce as u64)) {
                    self.access.bounced.insert(c);
                    return true;
                }
            } else if self.access.bounced.remove(&c) {
                return true;
            } else {
                self.access.released_at.insert(c, Instant::now());
            }
        }

        // Slow keys: a key counts once held long enough.
        let slow = self.access.settings.slow_ms;
        if slow > 0 {
            if pressed && !self.access.slow_accepted.contains(&c) {
                let at = Instant::now();
                self.access.slow_waiting.insert(c, at);
                let _ = self.handle.insert_source(Timer::from_duration(Duration::from_millis(slow as u64)), move |_, _, state| {
                    if state.access.slow_waiting.get(&c) == Some(&at) {
                        state.access.slow_waiting.remove(&c);
                        state.access.slow_accepted.insert(c);
                        state.after_slow_accept(c);
                    }
                    TimeoutAction::Drop
                });
                return true;
            }
            if !pressed {
                if self.access.slow_waiting.remove(&c).is_some() {
                    return true;
                }
                self.access.slow_accepted.remove(&c);
            }
        }

        self.sticky_and_mouse(c, pressed, mods.num_lock)
    }

    /// A slow key held long enough: its press goes on (through sticky
    /// keys and mouse keys as a real one would).
    fn after_slow_accept(&mut self, c: u32) {
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        if !self.sticky_and_mouse(c, true, mods.num_lock) {
            self.inject_key(c, KeyState::Pressed);
        }
    }

    fn sticky_and_mouse(&mut self, c: u32, pressed: bool, num_lock: bool) -> bool {
        // Mouse keys: the number pad, while Num Lock is on.
        if self.access.settings.mouse_keys && num_lock {
            if let Some(&(_, _)) = KP_DIRS.iter().find(|d| d.0 == c) {
                if pressed {
                    self.access.mk_dirs.insert(c);
                    self.mouse_keys_start();
                } else {
                    self.access.mk_dirs.remove(&c);
                }
                return true;
            }
            if matches!(c, KP_5 | KP_ADD | KP_0 | KP_DOT | KP_DIVIDE | KP_MULTIPLY | KP_SUBTRACT) {
                if pressed {
                    let b = self.access.mk_button;
                    match c {
                        KP_5 => {
                            self.inject_button(b, ButtonState::Pressed);
                            self.inject_button(b, ButtonState::Released);
                        }
                        KP_ADD => {
                            for _ in 0..2 {
                                self.inject_button(b, ButtonState::Pressed);
                                self.inject_button(b, ButtonState::Released);
                            }
                        }
                        KP_0 => self.inject_button(b, ButtonState::Pressed),
                        KP_DOT => self.inject_button(b, ButtonState::Released),
                        KP_DIVIDE => self.access.mk_button = BTN_LEFT,
                        KP_MULTIPLY => self.access.mk_button = BTN_MIDDLE,
                        _ => self.access.mk_button = BTN_RIGHT,
                    }
                }
                return true;
            }
        }

        // Sticky keys (and Shift five times, which turns them on or off).
        let sticky = self.access.settings.sticky_keys;
        if is_modifier(c) {
            // Shift five times, counted before sticky keys sees the key: with
            // them on, Shift is latched, locked and let go in turn, and none
            // of that may stop the count (R14: they couldn't be turned off).
            let shift = matches!(c, SHIFT_L | SHIFT_R);
            if pressed {
                self.access.shift_alone = shift;
                if !shift {
                    self.access.shift_taps = 0;
                }
            } else if shift && std::mem::take(&mut self.access.shift_alone) {
                let recent = self.access.shift_last.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
                self.access.shift_taps = if recent { self.access.shift_taps + 1 } else { 1 };
                self.access.shift_last = Some(Instant::now());
                if self.access.shift_taps >= 5 && self.access.settings.sticky_shortcut {
                    self.access.shift_taps = 0;
                    let on = !sticky;
                    self.toggle_setting("sticky_keys", on, "Sticky keys are on", "Sticky keys are off", "Shift, Ctrl, Alt or the Windows key pressed alone is held for the next key; pressed twice, until pressed again. Shift five times turns them off.");
                    self.access.mods_down.remove(&c);
                    if !on {
                        // Everything held goes; this Shift by its own release,
                        // which goes on (its press went on before, held or not).
                        self.access.latched.retain(|l| l.0 != c);
                        self.access.unlocking.clear();
                        self.release_latched(true);
                    }
                    return false;
                }
            }
            if pressed {
                if let Some(i) = self.access.latched.iter().position(|l| l.0 == c) {
                    if self.access.latched[i].1 {
                        // Locked: this press lets it go (at its release).
                        self.access.latched.remove(i);
                        self.access.unlocking.insert(c);
                    } else {
                        // Pressed again while held: locked until pressed again.
                        self.access.latched[i].1 = true;
                    }
                    return true;
                }
                self.access.mods_down.insert(c, false);
                return false;
            }
            if self.access.unlocking.remove(&c) {
                return false;
            }
            let tapped = self.access.mods_down.remove(&c) == Some(false);
            if sticky && tapped {
                // Held for the next key: its release kept back.
                self.access.latched.push((c, false));
                return true;
            }
            return false;
        }
        // Another key: modifiers held now aren't taps; held ones go after it.
        if pressed {
            for v in self.access.mods_down.values_mut() {
                *v = true;
            }
            self.access.shift_taps = 0;
            self.access.shift_alone = false;
        } else if self.access.latched.iter().any(|l| !l.1) {
            let _ = self.handle.insert_idle(|state| state.release_latched(false));
        }
        false
    }

    /// Lets go the modifiers sticky keys held (all of them, or the ones not locked).
    fn release_latched(&mut self, all: bool) {
        let go: Vec<u32> = self.access.latched.iter().filter(|l| all || !l.1).map(|l| l.0).collect();
        self.access.latched.retain(|l| !all && l.1);
        for c in go {
            self.inject_key(c, KeyState::Released);
        }
    }

    /// Mouse keys: the pointer moves while direction keys are held, faster
    /// the longer they are (as Windows' with its default speeds).
    fn mouse_keys_start(&mut self) {
        if self.access.mk_running {
            return;
        }
        self.access.mk_running = true;
        self.access.mk_since = Some(Instant::now());
        let _ = self.handle.insert_source(Timer::immediate(), |_, _, state| {
            if state.access.mk_dirs.is_empty() || !state.access.settings.mouse_keys {
                state.access.mk_running = false;
                return TimeoutAction::Drop;
            }
            let (mut dx, mut dy) = (0.0, 0.0);
            for c in &state.access.mk_dirs {
                if let Some(&(_, (x, y))) = KP_DIRS.iter().find(|d| d.0 == *c) {
                    dx += x;
                    dy += y;
                }
            }
            let held = state.access.mk_since.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
            let speed = (1.0 + held * 12.0).min(16.0);
            state.inject_motion(dx.clamp(-1.0, 1.0) * speed, dy.clamp(-1.0, 1.0) * speed);
            TimeoutAction::ToDuration(Duration::from_millis(16))
        });
    }
}
