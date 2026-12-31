use std::{convert::TryInto, process::Command, sync::atomic::Ordering};

use crate::{focus::PointerFocusTarget, AnvilState};

#[cfg(feature = "udev")]
use crate::udev::UdevData;
#[cfg(feature = "udev")]
use smithay::backend::renderer::DebugFlags;

use smithay::{
    backend::input::{
        self, Axis, AxisSource, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
        PointerAxisEvent, PointerButtonEvent,
    },
    desktop::{layer_map_for_output, WindowSurfaceType},
    input::{
        keyboard::{keysyms as xkb, FilterResult, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    output::Scale,
    reexports::{
        wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1,
        wayland_server::protocol::wl_pointer,
    },
    utils::{Logical, Point, Serial, Transform, SERIAL_COUNTER as SCOUNTER},
    wayland::{
        compositor::with_states,
        input_method::InputMethodSeat,
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat,
        shell::wlr_layer::{KeyboardInteractivity, Layer as WlrLayer, LayerSurfaceCachedState},
    },
};

#[cfg(any(feature = "winit", feature = "x11", feature = "udev"))]
use smithay::backend::input::AbsolutePositionEvent;

use smithay::output::Output;
use tracing::{debug, error, info};

/// Motion while the pointer is locked, since the last lock began or its
/// last position hint (R14 diagnostics: Euro Truck Simulator 2's clicks
/// landed away from the pointer; logged with the hint).
#[derive(Default)]
pub struct LockedMotion {
    pub count: u32,
    pub accel: Point<f64, Logical>,
    pub raw: Point<f64, Logical>,
}
pub static LOCKED_MOTION: std::sync::Mutex<LockedMotion> = std::sync::Mutex::new(LockedMotion { count: 0, accel: Point::new(0.0, 0.0), raw: Point::new(0.0, 0.0) });

use crate::state::Backend;
#[cfg(feature = "udev")]
use smithay::{
    backend::{
        input::{
            Device, DeviceCapability, GestureBeginEvent, GestureEndEvent, GesturePinchUpdateEvent as _,
            GestureSwipeUpdateEvent as _, PointerMotionEvent, ProximityState, TabletToolButtonEvent,
            TabletToolEvent, TabletToolProximityEvent, TabletToolTipEvent, TabletToolTipState, TouchEvent,
        },
        session::Session,
    },
    input::{
        pointer::{
            GestureHoldBeginEvent, GestureHoldEndEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
            RelativeMotionEvent,
        },
    },
    reexports::wayland_server::DisplayHandle,
    wayland::{
        pointer_constraints::{with_pointer_constraint, PointerConstraint},
        seat::WaylandFocus,
        tablet_manager::{TabletDescriptor, TabletSeatTrait},
    },
};

impl<BackendData: Backend> AnvilState<BackendData> {
    fn process_common_key_action(&mut self, action: KeyAction) {
        match action {
            KeyAction::None => (),

            KeyAction::Quit => {
                info!("Quitting.");
                self.running.store(false, Ordering::SeqCst);
            }

            KeyAction::Run(cmd) => {
                info!(cmd, "Starting program");

                if let Err(e) = Command::new(&cmd)
                    .envs(
                        self.socket_name
                            .clone()
                            .map(|v| ("WAYLAND_DISPLAY", v))
                            .into_iter()
                            .chain(
                                #[cfg(feature = "xwayland")]
                                self.xdisplay.map(|v| ("DISPLAY", format!(":{}", v))),
                                #[cfg(not(feature = "xwayland"))]
                                None,
                            ),
                    )
                    .spawn()
                {
                    error!(cmd, err = %e, "Failed to start program");
                }
            }

            KeyAction::TogglePreview => {
                self.show_window_preview = !self.show_window_preview;
            }

            KeyAction::Desktop(a) => self.desktop_action(a),

            KeyAction::ToggleDecorations => {
                for element in self.space.elements() {
                    #[allow(irrefutable_let_patterns)]
                    if let Some(toplevel) = element.0.toplevel() {
                        let mode_changed = toplevel.with_pending_state(|state| {
                            if let Some(current_mode) = state.decoration_mode {
                                let new_mode =
                                    if current_mode == zxdg_toplevel_decoration_v1::Mode::ClientSide {
                                        zxdg_toplevel_decoration_v1::Mode::ServerSide
                                    } else {
                                        zxdg_toplevel_decoration_v1::Mode::ClientSide
                                    };
                                state.decoration_mode = Some(new_mode);
                                true
                            } else {
                                false
                            }
                        });

                        if mode_changed && toplevel.is_initial_configure_sent() {
                            toplevel.send_pending_configure();
                        }
                    }
                }
            }

            _ => unreachable!(
                "Common key action handler encountered backend specific action {:?}",
                action
            ),
        }
    }

    fn keyboard_key_to_action<B: InputBackend>(&mut self, evt: B::KeyboardKeyEvent) -> KeyAction {
        let keycode = evt.key_code();
        let state = evt.state();
        debug!(?keycode, ?state, "key");
        // Diagnosis (a key's release arriving late): with /run/transom-keylog
        // present, each key event and when it came, in that file: the clock
        // time, the kernel's time stamp of the key (event time, the
        // monotonic clock in ms) and the monotonic clock when the compositor
        // handled it ("handled"), so a release the compositor got late (the
        // two monotonic times far apart) shows apart from one the keyboard
        // sent late (event times far apart). docs/testing.md, Diagnosing keys.
        if std::path::Path::new("/run/transom-keylog").exists() {
            use std::io::Write;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
            let mono = ts.tv_sec as i64 * 1000 + ts.tv_nsec as i64 / 1_000_000;
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/run/transom-keylog") {
                let _ = writeln!(f, "{now} compositor key {:?} {:?} (event time {}, handled {mono})", keycode, state, Event::time_msec(&evt));
            }
        }
        let serial = SCOUNTER.next_serial();
        let time = Event::time_msec(&evt);
        let mut suppressed_keys = self.suppressed_keys.clone();
        let keyboard = self.seat.get_keyboard().unwrap();

        for layer in self.layer_shell_state.layer_surfaces().rev() {
            let data = with_states(layer.wl_surface(), |states| {
                *states.cached_state.get::<LayerSurfaceCachedState>().current()
            });
            if data.keyboard_interactivity == KeyboardInteractivity::Exclusive
                && (data.layer == WlrLayer::Top || data.layer == WlrLayer::Overlay)
            {
                let surface = self.space.outputs().find_map(|o| {
                    let map = layer_map_for_output(o);
                    let cloned = map.layers().find(|l| l.layer_surface() == &layer).cloned();
                    cloned
                });
                if let Some(surface) = surface {
                    tracing::debug!("keyboard: to the shell's exclusive layer at a key");
                    keyboard.set_focus(self, Some(surface.into()), serial);
                    // A shortcut's own key let go here (Windows+R's R, once
                    // the Run box has the keyboard) is still swallowed and
                    // taken off the list: left on it, every later release of
                    // that key would be swallowed, and programs would repeat
                    // the key until another came.
                    keyboard.input::<(), _>(self, keycode, state, serial, time, |data, _, _| {
                        if state == KeyState::Released && data.suppressed_keys.contains(&keycode) {
                            data.suppressed_keys.retain(|k| *k != keycode);
                            return FilterResult::Intercept(());
                        }
                        FilterResult::Forward
                    });
                    return KeyAction::None;
                };
            }
        }

        let inhibited = self
            .space
            .element_under(self.pointer.current_location())
            .and_then(|(window, _)| {
                let surface = window.wl_surface()?;
                self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface)
            })
            .map(|inhibitor| inhibitor.is_active())
            .unwrap_or(false);

        let action = keyboard
            .input(self, keycode, state, serial, time, |data, modifiers, handle| {
                let keysym = handle.modified_sym();

                debug!(
                    ?state,
                    mods = ?modifiers,
                    keysym = ::xkbcommon::xkb::keysym_get_name(keysym),
                    "keysym"
                );

                // If the key is pressed and triggered a action
                // we will not forward the key to the client.
                // Additionally add the key to the suppressed keys
                // so that we can decide on a release if the key
                // should be forwarded to the client or not.
                // The Windows key pressed and released on its own opens Start.
                let is_super = matches!(keysym, Keysym::Super_L | Keysym::Super_R);
                if is_super {
                    if let KeyState::Pressed = state {
                        data.super_alone = true;
                    } else if std::mem::take(&mut data.super_alone) && !inhibited {
                        return FilterResult::Intercept(KeyAction::Desktop(DesktopAction::Shell("start")));
                    }
                } else if let KeyState::Pressed = state {
                    data.super_alone = false;
                }

                if let KeyState::Pressed = state {
                    if !inhibited {
                        let action = process_keyboard_shortcut(*modifiers, keysym);

                        if action.is_some() {
                            // By key, not symbol: its release must match even
                            // if Shift changed in between.
                            suppressed_keys.push(keycode);
                        }

                        action
                            .map(FilterResult::Intercept)
                            .unwrap_or(FilterResult::Forward)
                    } else {
                        FilterResult::Forward
                    }
                } else {
                    let suppressed = suppressed_keys.contains(&keycode);
                    if suppressed {
                        suppressed_keys.retain(|k| *k != keycode);
                        FilterResult::Intercept(KeyAction::None)
                    } else {
                        FilterResult::Forward
                    }
                }
            })
            .unwrap_or(KeyAction::None);

        self.suppressed_keys = suppressed_keys;
        action
    }

    /// Whether a surface is one of XWayland's (an X11 program's).
    fn is_xwayland_surface(&self, s: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface) -> bool {
        use smithay::reexports::wayland_server::Resource as _;
        s.client().is_some_and(|c| self.xwayland_client.as_ref() == Some(&c))
    }

    /// Whether XWayland holds a pointer lock, active or not: it asks for one
    /// as soon as an X11 program warps a hidden pointer, and from then on
    /// moves its own pointer by the relative motion (on_pointer_move).
    fn xwayland_lock_held(&self) -> bool {
        use smithay::reexports::wayland_server::Resource as _;
        let pointer = self.pointer.clone();
        self.constrained.as_ref().is_some_and(|s| {
            s.is_alive()
                && self.is_xwayland_surface(s)
                && with_pointer_constraint(s, &pointer, |c| matches!(c.as_deref(), Some(PointerConstraint::Locked(_))))
        })
    }

    fn on_pointer_button<B: InputBackend>(&mut self, evt: B::PointerButtonEvent) {
        self.pointer_button(evt.button_code(), wl_pointer::ButtonState::from(evt.state()), evt.time_msec());
    }

    /// A button pressed or let go where the pointer is (a mouse's, or a
    /// touchscreen's tap: touch.rs).
    pub(crate) fn pointer_button(&mut self, button: u32, state: wl_pointer::ButtonState, time: u32) {
        let pointer = self.pointer.clone();
        if wl_pointer::ButtonState::Pressed == state {
            // What is under the pointer now: its focus follows motion only,
            // so after a window opened, closed or moved under a still pointer
            // the press went to what was there before, or nowhere (clicks
            // with a mouse "didn't take", on the Dell M4700).
            // Not while XWayland holds a pointer lock and the pointer is
            // still on the same window: XWayland puts its pointer where the
            // desktop's is at such a motion, and under a lock the two part
            // (the program warps XWayland's, the desktop's stays). Euro
            // Truck Simulator 2 puts the pointer back in the middle of the
            // screen after each move and reads how far it went from there:
            // at each click it read the jump to the desktop's pointer as a
            // move, and the click landed far off (R14 patch 5, M4700:
            // 1036,563 to 258,894 at a press).
            if !pointer.is_grabbed() {
                let location = pointer.current_location();
                let under = self.surface_under(location);
                let same = match (&under, pointer.current_focus()) {
                    (Some((target, _)), Some(focus)) => *target == focus,
                    _ => false,
                };
                if !(same && self.xwayland_lock_held()) {
                    pointer.motion(self, under, &MotionEvent { location, serial: SCOUNTER.next_serial(), time });
                    pointer.frame(self);
                }
            }
        }
        // (After that motion's: a program checks a click's serial is its latest.)
        let serial = SCOUNTER.next_serial();
        if wl_pointer::ButtonState::Pressed == state {
            self.update_keyboard_focus(self.pointer.current_location(), serial);
            self.tell_shell_about_click(self.pointer.current_location());
        };
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state: state.try_into().unwrap(),
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    pub(crate) fn update_keyboard_focus(&mut self, location: Point<f64, Logical>, serial: Serial) {
        let keyboard = self.seat.get_keyboard().unwrap();
        let touch = self.seat.get_touch();
        let input_method = self.seat.input_method();
        // change the keyboard focus unless the pointer or keyboard is grabbed
        // We test for any matching surface type here but always use the root
        // (in case of a window the toplevel) surface for the focus.
        // So for example if a user clicks on a subsurface or popup the toplevel
        // will receive the keyboard focus. Directly assigning the focus to the
        // matching surface leads to issues with clients dismissing popups and
        // subsurface menus (for example firefox-wayland).
        // see here for a discussion about that issue:
        // https://gitlab.freedesktop.org/wayland/wayland/-/issues/294
        if !self.pointer.is_grabbed()
            && (!keyboard.is_grabbed() || input_method.keyboard_grabbed())
            && !touch.map(|touch| touch.is_grabbed()).unwrap_or(false)
        {
            let output = self.space.output_under(location).next().cloned();
            if let Some(output) = output.as_ref() {
                let output_geo = self.space.output_geometry(output).unwrap();
                // (Only while it's on top: a click on a window, the taskbar
                // or the start menu in front of it is theirs, R14.)
                if let Some(window) = crate::shell::manage::fullscreen_on_top(&self.space, output) {
                    if let Some((_, _)) =
                        window.surface_under(location - output_geo.loc.to_f64(), WindowSurfaceType::ALL)
                    {
                        #[cfg(feature = "xwayland")]
                        if let Some(surface) = window.0.x11_surface() {
                            if let Some(xwm) = self.xwm.as_mut() {
                                let _ = xwm.raise_window(surface);
                            }
                        }
                        let newly = x11_click_newly(&keyboard, &window);
                        debug!("keyboard: a click on the full-screen window");
                        keyboard.set_focus(self, Some(window.clone().into()), serial);
                        #[cfg(feature = "xwayland")]
                        x11_click(newly, &window);
                        return;
                    }
                }

                let layers = layer_map_for_output(output);
                if let Some(layer) = layers
                    .layer_under(WlrLayer::Overlay, location - output_geo.loc.to_f64())
                    .or_else(|| layers.layer_under(WlrLayer::Top, location - output_geo.loc.to_f64()))
                {
                    if let Some((_, _)) = layer.surface_under(
                        location
                            - output_geo.loc.to_f64()
                            - layers.layer_geometry(layer).unwrap().loc.to_f64(),
                        WindowSurfaceType::ALL,
                    ) {
                        if layer.can_receive_keyboard_focus() {
                            keyboard.set_focus(self, Some(layer.clone().into()), serial);
                        }
                        // A click on the taskbar (which takes no keyboard)
                        // leaves the windows as they are: it went through to
                        // the window under it, which a full-screen game is,
                        // so clicking the start button brought the game back
                        // over everything (R14).
                        return;
                    }
                }
            }

            if let Some((window, _)) = self.space.element_under(location).map(|(w, p)| (w.clone(), p)) {
                // An X11 program's own pop-up (a menu, a list, a tooltip:
                // override-redirect) takes no focus and isn't raised: given
                // the keyboard, the program saw its window lose focus and
                // closed the menu before the click arrived, so no menu item
                // of a Windows program could be clicked (NoteTab, Wine's
                // Notepad, on the Dell M4700).
                // But one that is a program's only way in (a game's
                // full-screen window, made like a pop-up: Starsworn) does
                // get the keyboard when it's clicked while the keyboard is
                // somewhere else, not with an X11 window: otherwise its keys
                // went nowhere.
                #[cfg(feature = "xwayland")]
                if window.0.x11_surface().is_some_and(|x| x.is_override_redirect()) {
                    let on_x11 = keyboard.current_focus().is_some_and(|f| matches!(&f, crate::focus::KeyboardFocusTarget::Window(w) if w.x11_surface().is_some()));
                    if !on_x11 {
                        keyboard.set_focus(self, Some(window.into()), serial);
                    }
                    return;
                }
                self.space.raise_element(&window, true);
                #[cfg(feature = "xwayland")]
                if let Some(surface) = window.0.x11_surface() {
                    if let Some(xwm) = self.xwm.as_mut() {
                        let _ = xwm.raise_window(surface);
                    }
                }
                #[cfg(feature = "xwayland")]
                let newly = x11_click_newly(&keyboard, &window);
                debug!("keyboard: a click on a window");
                keyboard.set_focus(self, Some(window.clone().into()), serial);
                #[cfg(feature = "xwayland")]
                x11_click(newly, &window);
                return;
            }

            if let Some(output) = output.as_ref() {
                let output_geo = self.space.output_geometry(output).unwrap();
                let layers = layer_map_for_output(output);
                if let Some(layer) = layers
                    .layer_under(WlrLayer::Bottom, location - output_geo.loc.to_f64())
                    .or_else(|| layers.layer_under(WlrLayer::Background, location - output_geo.loc.to_f64()))
                {
                    if layer.can_receive_keyboard_focus() {
                        if let Some((_, _)) = layer.surface_under(
                            location
                                - output_geo.loc.to_f64()
                                - layers.layer_geometry(layer).unwrap().loc.to_f64(),
                            WindowSurfaceType::ALL,
                        ) {
                            keyboard.set_focus(self, Some(layer.clone().into()), serial);
                        }
                    }
                }
            };
        }
    }

    pub fn surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(PointerFocusTarget, Point<f64, Logical>)> {
        let output = self.space.outputs().find(|o| {
            let geometry = self.space.output_geometry(o).unwrap();
            geometry.contains(pos.to_i32_round())
        })?;
        let output_geo = self.space.output_geometry(output).unwrap();
        let layers = layer_map_for_output(output);

        let mut under = None;
        // A full-screen window takes the pointer only while it's on top, as
        // it is drawn (fullscreen_on_top).
        if let Some((surface, loc)) = crate::shell::manage::fullscreen_on_top(&self.space, output)
            .and_then(|w| w.surface_under(pos - output_geo.loc.to_f64(), WindowSurfaceType::ALL))
        {
            under = Some((surface, loc + output_geo.loc));
        } else if let Some(focus) = layers
            .layer_under(WlrLayer::Overlay, pos - output_geo.loc.to_f64())
            .or_else(|| layers.layer_under(WlrLayer::Top, pos - output_geo.loc.to_f64()))
            .and_then(|layer| {
                let layer_loc = layers.layer_geometry(layer).unwrap().loc;
                layer
                    .surface_under(
                        pos - output_geo.loc.to_f64() - layer_loc.to_f64(),
                        WindowSurfaceType::ALL,
                    )
                    .map(|(surface, loc)| {
                        (
                            PointerFocusTarget::from(surface),
                            loc + layer_loc + output_geo.loc,
                        )
                    })
            })
        {
            under = Some(focus)
        } else if let Some(focus) = self.space.element_under(pos).and_then(|(window, loc)| {
            window
                .surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL)
                .map(|(surface, surf_loc)| (surface, surf_loc + loc))
        }) {
            under = Some(focus);
        } else if let Some(focus) = layers
            .layer_under(WlrLayer::Bottom, pos - output_geo.loc.to_f64())
            .or_else(|| layers.layer_under(WlrLayer::Background, pos - output_geo.loc.to_f64()))
            .and_then(|layer| {
                let layer_loc = layers.layer_geometry(layer).unwrap().loc;
                layer
                    .surface_under(
                        pos - output_geo.loc.to_f64() - layer_loc.to_f64(),
                        WindowSurfaceType::ALL,
                    )
                    .map(|(surface, loc)| {
                        (
                            PointerFocusTarget::from(surface),
                            loc + layer_loc + output_geo.loc,
                        )
                    })
            })
        {
            under = Some(focus)
        };
        under.map(|(s, l)| (s, l.to_f64()))
    }

    fn on_pointer_axis<B: InputBackend>(&mut self, evt: B::PointerAxisEvent) {
        let horizontal_amount = evt
            .amount(input::Axis::Horizontal)
            .unwrap_or_else(|| evt.amount_v120(input::Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.);
        let vertical_amount = evt
            .amount(input::Axis::Vertical)
            .unwrap_or_else(|| evt.amount_v120(input::Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.);
        let horizontal_amount_discrete = evt.amount_v120(input::Axis::Horizontal);
        let vertical_amount_discrete = evt.amount_v120(input::Axis::Vertical);

        {
            let mut frame = AxisFrame::new(evt.time_msec()).source(evt.source());
            if horizontal_amount != 0.0 {
                frame = frame.relative_direction(Axis::Horizontal, evt.relative_direction(Axis::Horizontal));
                frame = frame.value(Axis::Horizontal, horizontal_amount);
                if let Some(discrete) = horizontal_amount_discrete {
                    frame = frame.v120(Axis::Horizontal, discrete as i32);
                }
            }
            if vertical_amount != 0.0 {
                frame = frame.relative_direction(Axis::Vertical, evt.relative_direction(Axis::Vertical));
                frame = frame.value(Axis::Vertical, vertical_amount);
                if let Some(discrete) = vertical_amount_discrete {
                    frame = frame.v120(Axis::Vertical, discrete as i32);
                }
            }
            if evt.source() == AxisSource::Finger {
                if evt.amount(Axis::Horizontal) == Some(0.0) {
                    frame = frame.stop(Axis::Horizontal);
                }
                if evt.amount(Axis::Vertical) == Some(0.0) {
                    frame = frame.stop(Axis::Vertical);
                }
            }
            let pointer = self.pointer.clone();
            pointer.axis(self, frame);
            pointer.frame(self);
        }
    }
}

// The input path for a backend with one output and no seat of its own:
// anvil's nested windows, here the remote desktop (headless.rs).
impl<BackendData: Backend + 'static> AnvilState<BackendData> {
    pub fn process_input_event_windowed<B: InputBackend>(&mut self, event: InputEvent<B>, output_name: &str) {
        // The sign-in or lock screen, the secure prompt or the window
        // switcher takes all input while it shows.
        let event = if self.screen.is_some() || self.prompt.is_some() || self.switcher.is_some() {
            match self.screen_input::<B>(event) {
                Some(e) => e,
                None => return,
            }
        } else {
            event
        };
        match event {
            InputEvent::Keyboard { event } => match self.keyboard_key_to_action::<B>(event) {
                KeyAction::ScaleUp => {
                    let output = self
                        .space
                        .outputs()
                        .find(|o| o.name() == output_name)
                        .unwrap()
                        .clone();

                    let current_scale = output.current_scale().fractional_scale();
                    let new_scale = current_scale + 0.25;
                    output.change_current_state(None, None, Some(Scale::Fractional(new_scale)), None);

                    crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
                    self.backend_data.reset_buffers(&output);
                    #[cfg(feature = "xwayland")]
                    self.sync_xwayland_scale();
                }

                KeyAction::ScaleDown => {
                    let output = self
                        .space
                        .outputs()
                        .find(|o| o.name() == output_name)
                        .unwrap()
                        .clone();

                    let current_scale = output.current_scale().fractional_scale();
                    let new_scale = f64::max(1.0, current_scale - 0.25);
                    output.change_current_state(None, None, Some(Scale::Fractional(new_scale)), None);

                    crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
                    self.backend_data.reset_buffers(&output);
                    #[cfg(feature = "xwayland")]
                    self.sync_xwayland_scale();
                }

                KeyAction::RotateOutput => {
                    let output = self
                        .space
                        .outputs()
                        .find(|o| o.name() == output_name)
                        .unwrap()
                        .clone();

                    let current_transform = output.current_transform();
                    let new_transform = match current_transform {
                        Transform::Normal => Transform::_90,
                        Transform::_90 => Transform::_180,
                        Transform::_180 => Transform::_270,
                        Transform::_270 => Transform::Flipped,
                        Transform::Flipped => Transform::Flipped90,
                        Transform::Flipped90 => Transform::Flipped180,
                        Transform::Flipped180 => Transform::Flipped270,
                        Transform::Flipped270 => Transform::Normal,
                    };
                    tracing::info!(?current_transform, ?new_transform, output = ?output.name(), "changing output transform");
                    output.change_current_state(None, Some(new_transform), None, None);
                    crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
                    self.backend_data.reset_buffers(&output);
                    #[cfg(feature = "xwayland")]
                    self.sync_xwayland_scale();
                }

                action => match action {
                    KeyAction::None
                    | KeyAction::Quit
                    | KeyAction::Run(_)
                    | KeyAction::TogglePreview
                    | KeyAction::ToggleDecorations
                    | KeyAction::Desktop(_) => self.process_common_key_action(action),

                    _ => tracing::warn!(
                        ?action,
                        output_name,
                        "Key action unsupported on on output backend.",
                    ),
                },
            },

            InputEvent::PointerMotionAbsolute { event } => {
                let output = self
                    .space
                    .outputs()
                    .find(|o| o.name() == output_name)
                    .unwrap()
                    .clone();
                self.on_pointer_move_absolute_windowed::<B>(event, &output)
            }
            InputEvent::PointerButton { event } => self.on_pointer_button::<B>(event),
            InputEvent::PointerAxis { event } => self.on_pointer_axis::<B>(event),
            _ => (), // other events are not handled in anvil (yet)
        }
    }

    fn on_pointer_move_absolute_windowed<B: InputBackend>(
        &mut self,
        evt: B::PointerMotionAbsoluteEvent,
        output: &Output,
    ) {
        let output_geo = self.space.output_geometry(output).unwrap();

        let pos = evt.position_transformed(output_geo.size) + output_geo.loc.to_f64();
        let serial = SCOUNTER.next_serial();

        let pointer = self.pointer.clone();
        let under = self.surface_under(pos);
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: pos,
                serial,
                time: evt.time_msec(),
            },
        );
        pointer.frame(self);
    }

    pub fn release_all_keys(&mut self) {
        let keyboard = self.seat.get_keyboard().unwrap();
        for keycode in keyboard.pressed_keys() {
            keyboard.input(
                self,
                keycode,
                KeyState::Released,
                SCOUNTER.next_serial(),
                0,
                |_, _, _| FilterResult::Forward::<bool>,
            );
        }
    }
}

// The sign-in and lock screens, the secure prompt and the window switcher,
// for every backend (the remote desktop's too, headless.rs).
impl<BackendData: Backend + 'static> AnvilState<BackendData> {
    /// Input while a full-screen view shows: it goes to the view, never to
    /// a program. Only switching to a text console still works.
    fn screen_input<B: InputBackend>(&mut self, event: InputEvent<B>) -> Option<InputEvent<B>> {
        use slint::platform::{PointerEventButton, WindowEvent};
        use slint::LogicalPosition;
        match event {
            InputEvent::Keyboard { event, .. } => {
                let keyboard = self.seat.get_keyboard().unwrap();
                let pressed = event.state() == KeyState::Pressed;
                // Alt+Tab and task view have keys of their own.
                if self.screen.is_none() && self.prompt.is_none() && self.capture.picker.is_none() && self.capture.snip.is_none() && self.switcher.is_some() {
                    let task_view = self.switcher.as_ref().is_some_and(|s| s.task_view);
                    let act = keyboard
                        .input::<i32, _>(self, event.key_code(), event.state(), SCOUNTER.next_serial(), Event::time_msec(&event), |_, mods, handle| {
                            let sym = handle.modified_sym();
                            let code = match (pressed, sym) {
                                (false, Keysym::Alt_L | Keysym::Alt_R) if !task_view => 10,
                                (true, Keysym::Tab | Keysym::ISO_Left_Tab) if mods.shift => -1,
                                (true, Keysym::Tab | Keysym::ISO_Left_Tab) => 1,
                                (true, Keysym::Left | Keysym::Up) => -1,
                                (true, Keysym::Right | Keysym::Down) => 1,
                                (true, Keysym::Return | Keysym::KP_Enter) => 10,
                                (true, Keysym::Escape) => 11,
                                _ => 0,
                            };
                            FilterResult::Intercept(code)
                        })
                        .unwrap_or(0);
                    match act {
                        10 => self.close_switcher(true),
                        11 => self.close_switcher(false),
                        d @ (-1 | 1) => self.switcher_step(d),
                        _ => {}
                    }
                    return None;
                }
                let (text, vt) = keyboard
                    .input::<(Option<slint::SharedString>, Option<i32>), _>(self, event.key_code(), event.state(), SCOUNTER.next_serial(), Event::time_msec(&event), |_, _, handle| {
                        let sym = handle.modified_sym();
                        if pressed && (xkb::KEY_XF86Switch_VT_1..=xkb::KEY_XF86Switch_VT_12).contains(&sym.raw()) {
                            return FilterResult::Intercept((None, Some((sym.raw() - xkb::KEY_XF86Switch_VT_1 + 1) as i32)));
                        }
                        FilterResult::Intercept((crate::ui::keys::text(sym), None))
                    })
                    .unwrap_or((None, None));
                if let Some(vt) = vt {
                    self.backend_data.change_vt(vt);
                }
                if let Some(text) = text {
                    self.screen_event(if pressed { WindowEvent::KeyPressed { text } } else { WindowEvent::KeyReleased { text } });
                }
                None
            }
            InputEvent::PointerMotion { event, .. } => {
                let loc = self.clamp_coords(self.pointer.current_location() + event.delta());
                self.screen_pointer_to(loc, event.time_msec());
                None
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let (w, h) = self.space.outputs().next().and_then(|o| self.space.output_geometry(o)).map_or((1, 1), |g| (g.size.w, g.size.h));
                let loc = self.clamp_coords((event.x_transformed(w), event.y_transformed(h)).into());
                self.screen_pointer_to(loc, event.time_msec());
                None
            }
            InputEvent::PointerButton { event, .. } => {
                let loc = self.pointer.current_location();
                let position = LogicalPosition::new(loc.x as f32, loc.y as f32);
                let button = match event.button_code() {
                    0x110 => PointerEventButton::Left,
                    0x111 => PointerEventButton::Right,
                    0x112 => PointerEventButton::Middle,
                    _ => PointerEventButton::Other,
                };
                self.screen_event(match event.state() {
                    smithay::backend::input::ButtonState::Pressed => WindowEvent::PointerPressed { position, button },
                    smithay::backend::input::ButtonState::Released => WindowEvent::PointerReleased { position, button },
                });
                None
            }
            InputEvent::PointerAxis { .. } => None,
            other => Some(other),
        }
    }

    pub(crate) fn screen_pointer_to(&mut self, loc: Point<f64, Logical>, time: u32) {
        let pointer = self.pointer.clone();
        pointer.motion(self, None, &MotionEvent { location: loc, serial: SCOUNTER.next_serial(), time });
        pointer.frame(self);
        self.screen_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(loc.x as f32, loc.y as f32) });
    }

    fn clamp_coords(&self, pos: Point<f64, Logical>) -> Point<f64, Logical> {
        if self.space.outputs().next().is_none() {
            return pos;
        }

        let (pos_x, pos_y) = pos.into();
        let max_x = self
            .space
            .outputs()
            .fold(0, |acc, o| acc + self.space.output_geometry(o).map_or(0, |g| g.size.w));
        let clamped_x = pos_x.clamp(0.0, max_x as f64);
        let max_y = self
            .space
            .outputs()
            .find(|o| {
                let geo = self.space.output_geometry(o).unwrap();
                geo.contains((clamped_x as i32, 0))
            })
            .map(|o| self.space.output_geometry(o).unwrap().size.h);

        if let Some(max_y) = max_y {
            let clamped_y = pos_y.clamp(0.0, max_y as f64);
            (clamped_x, clamped_y).into()
        } else {
            (clamped_x, pos_y).into()
        }
    }
}

impl<BackendData: Backend> AnvilState<BackendData> {
    /// Whether a pointer confinement or lock on this surface may hold: only
    /// while its window has the keyboard. Away from it (Alt+Tab, the
    /// Windows key), the pointer is free again (R14: away from EVE Online,
    /// which confines the cursor to itself, the pointer stayed shut inside
    /// the part of it still showing, and the taskbar and start menu took no
    /// clicks).
    pub(crate) fn constraint_may_hold(&self, surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface) -> bool {
        use smithay::wayland::seat::WaylandFocus as _;
        let Some(focus) = self.seat.get_keyboard().and_then(|k| k.current_focus()) else { return false };
        let Some(focused) = focus.wl_surface() else { return false };
        // The surface itself, or one of its subsurfaces.
        let mut s = surface.clone();
        loop {
            if s == *focused {
                return true;
            }
            match smithay::wayland::compositor::get_parent(&s) {
                Some(parent) => s = parent,
                None => return false,
            }
        }
    }

    /// The window a surface belongs to, for the log: its X11 window number
    /// or "wayland", and its title.
    pub(crate) fn surface_label(&self, surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface) -> String {
        let mut s = surface.clone();
        while let Some(parent) = smithay::wayland::compositor::get_parent(&s) {
            s = parent;
        }
        let Some(w) = self.space.elements().find(|w| w.wl_surface().as_deref() == Some(&s)) else {
            return "a surface of no window".into();
        };
        #[cfg(feature = "xwayland")]
        if let Some(x) = w.0.x11_surface() {
            return format!("x11 {:#x} {} {}", x.window_id(), x.class(), crate::log_cap::title(x.title()));
        }
        format!("wayland {}", crate::log_cap::title(w.title()))
    }

    /// The keyboard moved: a constraint (on the surface that last asked for
    /// one) that may no longer hold is let go (the program is told it's
    /// unconfined or unlocked; a persistent one comes back when the pointer
    /// moves over its surface with the keyboard back on it).
    pub(crate) fn release_constraint_off_focus(&mut self) {
        use smithay::{reexports::wayland_server::Resource as _, wayland::pointer_constraints::with_pointer_constraint};
        let pointer = self.pointer.clone();
        let Some(surface) = self.constrained.clone().filter(|s| s.is_alive()) else {
            self.constrained = None;
            return;
        };
        if self.constraint_may_hold(&surface) {
            return;
        }
        with_pointer_constraint(&surface, &pointer, |constraint| {
            if let Some(constraint) = constraint.filter(|c| c.is_active()) {
                info!("pointer constraint let go: its window lost the keyboard");
                constraint.deactivate();
            }
        });
    }
}

#[cfg(feature = "udev")]
impl AnvilState<UdevData> {
    pub fn process_input_event<B: InputBackend>(&mut self, dh: &DisplayHandle, event: InputEvent<B>) {
        // The pointer moves, and a key or click may change what is shown.
        self.needs_redraw = true;
        self.activity();
        // Accessibility first (R14, access.rs): the Magnifier's and the
        // other accessibility keys, sticky, filter and mouse keys, before
        // the sign-in screen, the secure prompt or a program sees the key.
        if let InputEvent::Keyboard { event } = &event {
            use smithay::backend::input::KeyboardKeyEvent;
            if self.access_key(event.key_code(), event.state()) {
                return;
            }
        }
        // The sign-in or lock screen, or the secure prompt, takes all input
        // while it shows.
        let event = if self.screen.is_some() || self.prompt.is_some() || self.switcher.is_some() || self.capture.picker.is_some() || self.capture.snip.is_some() {
            match self.screen_input::<B>(event) {
                Some(e) => e,
                None => return,
            }
        } else {
            event
        };
        match event {
            InputEvent::Keyboard { event, .. } => match self.keyboard_key_to_action::<B>(event) {
                #[cfg(feature = "udev")]
                KeyAction::VtSwitch(vt) => {
                    info!(to = vt, "Trying to switch vt");
                    if let Err(err) = self.backend_data.session.change_vt(vt) {
                        error!(vt, "Error switching vt: {}", err);
                    }
                }
                KeyAction::Screen(num) => {
                    let geometry = self
                        .space
                        .outputs()
                        .nth(num)
                        .map(|o| self.space.output_geometry(o).unwrap());

                    if let Some(geometry) = geometry {
                        let x = geometry.loc.x as f64 + geometry.size.w as f64 / 2.0;
                        let y = geometry.size.h as f64 / 2.0;
                        let location = (x, y).into();
                        let pointer = self.pointer.clone();
                        let under = self.surface_under(location);
                        pointer.motion(
                            self,
                            under,
                            &MotionEvent {
                                location,
                                serial: SCOUNTER.next_serial(),
                                time: self.clock.now().as_millis(),
                            },
                        );
                        pointer.frame(self);
                    }
                }
                KeyAction::ScaleUp => {
                    let pos = self.pointer.current_location().to_i32_round();
                    let output = self
                        .space
                        .outputs()
                        .find(|o| self.space.output_geometry(o).unwrap().contains(pos))
                        .cloned();

                    if let Some(output) = output {
                        let (output_location, scale) = (
                            self.space.output_geometry(&output).unwrap().loc,
                            output.current_scale().fractional_scale(),
                        );
                        let new_scale = scale + 0.25;
                        output.change_current_state(None, None, Some(Scale::Fractional(new_scale)), None);

                        let rescale = scale / new_scale;
                        let output_location = output_location.to_f64();
                        let mut pointer_output_location = self.pointer.current_location() - output_location;
                        pointer_output_location.x *= rescale;
                        pointer_output_location.y *= rescale;
                        let pointer_location = output_location + pointer_output_location;

                        crate::shell::fixup_positions(&mut self.space, pointer_location);
                        let pointer = self.pointer.clone();
                        let under = self.surface_under(pointer_location);
                        pointer.motion(
                            self,
                            under,
                            &MotionEvent {
                                location: pointer_location,
                                serial: SCOUNTER.next_serial(),
                                time: self.clock.now().as_millis(),
                            },
                        );
                        pointer.frame(self);
                        self.backend_data.reset_buffers(&output);
                    }
                }
                KeyAction::ScaleDown => {
                    let pos = self.pointer.current_location().to_i32_round();
                    let output = self
                        .space
                        .outputs()
                        .find(|o| self.space.output_geometry(o).unwrap().contains(pos))
                        .cloned();

                    if let Some(output) = output {
                        let (output_location, scale) = (
                            self.space.output_geometry(&output).unwrap().loc,
                            output.current_scale().fractional_scale(),
                        );
                        let new_scale = f64::max(1.0, scale - 0.25);
                        output.change_current_state(None, None, Some(Scale::Fractional(new_scale)), None);

                        let rescale = scale / new_scale;
                        let output_location = output_location.to_f64();
                        let mut pointer_output_location = self.pointer.current_location() - output_location;
                        pointer_output_location.x *= rescale;
                        pointer_output_location.y *= rescale;
                        let pointer_location = output_location + pointer_output_location;

                        crate::shell::fixup_positions(&mut self.space, pointer_location);
                        let pointer = self.pointer.clone();
                        let under = self.surface_under(pointer_location);
                        pointer.motion(
                            self,
                            under,
                            &MotionEvent {
                                location: pointer_location,
                                serial: SCOUNTER.next_serial(),
                                time: self.clock.now().as_millis(),
                            },
                        );
                        pointer.frame(self);
                        self.backend_data.reset_buffers(&output);
                    }
                }
                KeyAction::RotateOutput => {
                    let pos = self.pointer.current_location().to_i32_round();
                    let output = self
                        .space
                        .outputs()
                        .find(|o| self.space.output_geometry(o).unwrap().contains(pos))
                        .cloned();

                    if let Some(output) = output {
                        let current_transform = output.current_transform();
                        let new_transform = match current_transform {
                            Transform::Normal => Transform::_90,
                            Transform::_90 => Transform::_180,
                            Transform::_180 => Transform::_270,
                            Transform::_270 => Transform::Flipped,
                            Transform::Flipped => Transform::Flipped90,
                            Transform::Flipped90 => Transform::Flipped180,
                            Transform::Flipped180 => Transform::Flipped270,
                            Transform::Flipped270 => Transform::Normal,
                        };
                        output.change_current_state(None, Some(new_transform), None, None);
                        crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
                        self.backend_data.reset_buffers(&output);
                    }
                }
                KeyAction::ToggleTint => {
                    let mut debug_flags = self.backend_data.debug_flags();
                    debug_flags.toggle(DebugFlags::TINT);
                    self.backend_data.set_debug_flags(debug_flags);
                }

                action => match action {
                    KeyAction::None
                    | KeyAction::Quit
                    | KeyAction::Run(_)
                    | KeyAction::TogglePreview
                    | KeyAction::ToggleDecorations
                    | KeyAction::Desktop(_) => self.process_common_key_action(action),

                    _ => unreachable!(),
                },
            },
            InputEvent::PointerMotion { event, .. } => self.on_pointer_move::<B>(dh, event),
            InputEvent::PointerMotionAbsolute { event, .. } => self.on_pointer_move_absolute::<B>(dh, event),
            InputEvent::PointerButton { event, .. } => self.on_pointer_button::<B>(event),
            InputEvent::PointerAxis { event, .. } => self.on_pointer_axis::<B>(event),
            InputEvent::TabletToolAxis { event, .. } => self.on_tablet_tool_axis::<B>(event),
            InputEvent::TabletToolProximity { event, .. } => self.on_tablet_tool_proximity::<B>(dh, event),
            InputEvent::TabletToolTip { event, .. } => self.on_tablet_tool_tip::<B>(event),
            InputEvent::TabletToolButton { event, .. } => self.on_tablet_button::<B>(event),
            InputEvent::GestureSwipeBegin { event, .. } => self.on_gesture_swipe_begin::<B>(event),
            InputEvent::GestureSwipeUpdate { event, .. } => self.on_gesture_swipe_update::<B>(event),
            InputEvent::GestureSwipeEnd { event, .. } => self.on_gesture_swipe_end::<B>(event),
            InputEvent::GesturePinchBegin { event, .. } => self.on_gesture_pinch_begin::<B>(event),
            InputEvent::GesturePinchUpdate { event, .. } => self.on_gesture_pinch_update::<B>(event),
            InputEvent::GesturePinchEnd { event, .. } => self.on_gesture_pinch_end::<B>(event),
            InputEvent::GestureHoldBegin { event, .. } => self.on_gesture_hold_begin::<B>(event),
            InputEvent::GestureHoldEnd { event, .. } => self.on_gesture_hold_end::<B>(event),

            InputEvent::TouchDown { event } => self.on_touch_down::<B>(event),
            InputEvent::TouchUp { event } => self.on_touch_up::<B>(event),
            InputEvent::TouchMotion { event } => self.on_touch_motion::<B>(event),
            InputEvent::TouchFrame { event } => self.on_touch_frame::<B>(event),
            InputEvent::TouchCancel { event } => self.on_touch_cancel::<B>(event),

            InputEvent::DeviceAdded { device } => {
                if device.has_capability(DeviceCapability::TabletTool) {
                    self.seat
                        .tablet_seat()
                        .add_tablet::<Self>(dh, &TabletDescriptor::from(&device));
                }
                if device.has_capability(DeviceCapability::Touch) && !self.touch_emu.seen {
                    self.touch_emu.seen = true;
                    tracing::info!("touchscreen: {} (touches work as the mouse)", device.name());
                }
            }
            InputEvent::DeviceRemoved { device } => {
                if device.has_capability(DeviceCapability::TabletTool) {
                    let tablet_seat = self.seat.tablet_seat();

                    tablet_seat.remove_tablet(&TabletDescriptor::from(&device));

                    // If there are no tablets in seat we can remove all tools
                    if tablet_seat.count_tablets() == 0 {
                        tablet_seat.clear_tools();
                    }
                }
            }
            _ => {
                // other events are not handled in anvil (yet)
            }
        }
    }

    fn on_pointer_move<B: InputBackend>(&mut self, _dh: &DisplayHandle, evt: B::PointerMotionEvent) {
        let mut pointer_location = self.pointer.current_location();
        let serial = SCOUNTER.next_serial();

        let pointer = self.pointer.clone();
        let under = self.surface_under(pointer_location);

        let mut pointer_locked = false;
        let mut pointer_confined = false;
        let mut confine_region = None;
        if let Some((surface, surface_loc)) = under
            .as_ref()
            .and_then(|(target, l)| Some((target.wl_surface()?, l)))
        {
            let may_hold = self.constraint_may_hold(&surface);
            with_pointer_constraint(&surface, &pointer, |constraint| match constraint {
                Some(constraint) if constraint.is_active() && may_hold => {
                    // Constraint does not apply if not within region
                    if !constraint.region().map_or(true, |x| {
                        x.contains((pointer_location - *surface_loc).to_i32_round())
                    }) {
                        return;
                    }
                    match &*constraint {
                        PointerConstraint::Locked(_locked) => {
                            pointer_locked = true;
                        }
                        PointerConstraint::Confined(confine) => {
                            pointer_confined = true;
                            confine_region = confine.region().cloned();
                        }
                    }
                }
                _ => {}
            });
        }

        // A pointer locked by an X11 program moves without acceleration:
        // XWayland moves its own pointer by the accelerated motion while
        // locked and reports the unaccelerated motion as raw input, and a
        // game drawing its own cursor from one and taking clicks at the
        // other drifted apart the faster the mouse moved (R14, Euro Truck
        // Simulator 2's native build: slow moves landed right, quick ones
        // overshot). Both now carry the mouse's own motion, as Windows'
        // raw input does.
        // So too while XWayland's lock is held back: XWayland moves its
        // pointer by the relative motion as soon as it asks for the lock
        // (its warp emulation), active or not. It locks the window under
        // the pointer, which for ETS2 was Steam's (the game's window then
        // 1x1, made full screen after), so the lock never became active
        // and the game's clicks still overshot (R14 patch 3, M4700).
        let x11_lock = self.xwayland_lock_held();
        let under_x11 = under.as_ref().and_then(|(t, _)| t.wl_surface()).is_some_and(|s| self.is_xwayland_surface(&s));
        let locked_x11 = (pointer_locked || x11_lock) && under_x11;
        // (Diagnostics, once per change.)
        {
            static LAST: std::sync::Mutex<Option<(bool, bool, bool, bool)>> = std::sync::Mutex::new(None);
            let now = (locked_x11, pointer_locked, x11_lock, under_x11);
            let mut last = LAST.lock().unwrap();
            if *last != Some(now) {
                *last = Some(now);
                let on = self.constrained.as_ref().map(|s| self.surface_label(s)).unwrap_or_else(|| "nothing".into());
                info!("pointer motion to X11 unaccelerated {locked_x11}: lock active {pointer_locked}, XWayland lock {x11_lock} (last constraint on {on}), pointer on X11 {under_x11}");
            }
        }
        pointer.relative_motion(
            self,
            under.clone(),
            &RelativeMotionEvent {
                delta: if locked_x11 { evt.delta_unaccel() } else { evt.delta() },
                delta_unaccel: evt.delta_unaccel(),
                utime: evt.time(),
            },
        );

        // If pointer is locked, only emit relative motion
        if pointer_locked {
            let mut m = LOCKED_MOTION.lock().unwrap();
            m.count += 1;
            m.accel += evt.delta();
            m.raw += evt.delta_unaccel();
            drop(m);
            pointer.frame(self);
            return;
        }

        // The desktop's pointer moves as XWayland's does while XWayland
        // holds a lock it couldn't activate (above): XWayland puts its
        // pointer where the desktop's is at each motion the desktop sends
        // on its own, as at every click (R14 patch 3: the clicks of a quick
        // move landed where the accelerated pointer was, in the VM 415 of
        // the screen's pixels for the 250 raw input said).
        pointer_location += if locked_x11 { evt.delta_unaccel() } else { evt.delta() };

        // clamp to screen limits
        // this event is never generated by winit
        pointer_location = self.clamp_coords(pointer_location);

        let new_under = self.surface_under(pointer_location);

        // If confined, don't move pointer if it would go outside surface or region
        if pointer_confined {
            if let Some((surface, surface_loc)) = &under {
                if new_under.as_ref().and_then(|(under, _)| under.wl_surface()) != surface.wl_surface() {
                    pointer.frame(self);
                    return;
                }
                if let Some(region) = confine_region {
                    if !region.contains((pointer_location - *surface_loc).to_i32_round()) {
                        pointer.frame(self);
                        return;
                    }
                }
            }
        }

        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: pointer_location,
                serial,
                time: evt.time_msec(),
            },
        );
        pointer.frame(self);

        // If pointer is now in a constraint region, activate it
        // TODO Anywhere else pointer is moved needs to do this
        if let Some((under, surface_location)) =
            new_under.and_then(|(target, loc)| Some((target.wl_surface()?.into_owned(), loc)))
        {
            let may_hold = self.constraint_may_hold(&under);
            let mut note = None;
            with_pointer_constraint(&under, &pointer, |constraint| match constraint {
                Some(constraint) if !constraint.is_active() && may_hold => {
                    let point = (pointer_location - surface_location).to_i32_round();
                    if constraint.region().map_or(true, |region| region.contains(point)) {
                        constraint.activate();
                        note = Some("on");
                    }
                }
                Some(constraint) if !constraint.is_active() => note = Some("held back: its window hasn't the keyboard"),
                _ => {}
            });
            // (Diagnostics: once each time it changes.)
            static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
            if let Some(note) = note {
                let line = format!("pointer constraint {note}, on {}", self.surface_label(&under));
                let mut last = LAST.lock().unwrap();
                if *last != line {
                    info!("{line}");
                    *last = line;
                }
            }
        }
    }

    fn on_pointer_move_absolute<B: InputBackend>(
        &mut self,
        _dh: &DisplayHandle,
        evt: B::PointerMotionAbsoluteEvent,
    ) {
        let serial = SCOUNTER.next_serial();

        let max_x = self
            .space
            .outputs()
            .fold(0, |acc, o| acc + self.space.output_geometry(o).map_or(0, |g| g.size.w));

        // (No screen at all, for a moment while one is plugged in.)
        let Some(max_h_output) = self.space.outputs().max_by_key(|o| self.space.output_geometry(o).map_or(0, |g| g.size.h)) else { return };

        let Some(max_y) = self.space.output_geometry(max_h_output).map(|g| g.size.h) else { return };

        let mut pointer_location = (evt.x_transformed(max_x), evt.y_transformed(max_y)).into();

        // clamp to screen limits
        pointer_location = self.clamp_coords(pointer_location);

        let pointer = self.pointer.clone();
        let under = self.surface_under(pointer_location);

        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: pointer_location,
                serial,
                time: evt.time_msec(),
            },
        );
        pointer.frame(self);
    }

    fn on_tablet_tool_axis<B: InputBackend>(&mut self, evt: B::TabletToolAxisEvent) {
        let tablet_seat = self.seat.tablet_seat();

        if let Some(pointer_location) = self.touch_location_transformed(&evt) {
            let pointer = self.pointer.clone();
            let under = self.surface_under(pointer_location);
            let tablet = tablet_seat.get_tablet(&TabletDescriptor::from(&evt.device()));
            let tool = tablet_seat.get_tool(&evt.tool());

            pointer.motion(
                self,
                under.clone(),
                &MotionEvent {
                    location: pointer_location,
                    serial: SCOUNTER.next_serial(),
                    time: self.clock.now().as_millis(),
                },
            );

            if let (Some(tablet), Some(tool)) = (tablet, tool) {
                if evt.pressure_has_changed() {
                    tool.pressure(evt.pressure());
                }
                if evt.distance_has_changed() {
                    tool.distance(evt.distance());
                }
                if evt.tilt_has_changed() {
                    tool.tilt(evt.tilt());
                }
                if evt.slider_has_changed() {
                    tool.slider_position(evt.slider_position());
                }
                if evt.rotation_has_changed() {
                    tool.rotation(evt.rotation());
                }
                if evt.wheel_has_changed() {
                    tool.wheel(evt.wheel_delta(), evt.wheel_delta_discrete());
                }

                tool.motion(
                    pointer_location,
                    under.and_then(|(f, loc)| f.wl_surface().map(|s| (s.into_owned(), loc))),
                    &tablet,
                    SCOUNTER.next_serial(),
                    evt.time_msec(),
                );
            }

            pointer.frame(self);
        }
    }

    fn on_tablet_tool_proximity<B: InputBackend>(
        &mut self,
        dh: &DisplayHandle,
        evt: B::TabletToolProximityEvent,
    ) {
        let tablet_seat = self.seat.tablet_seat();

        if let Some(pointer_location) = self.touch_location_transformed(&evt) {
            let tool = evt.tool();
            tablet_seat.add_tool::<Self>(self, dh, &tool);

            let pointer = self.pointer.clone();
            let under = self.surface_under(pointer_location);
            let tablet = tablet_seat.get_tablet(&TabletDescriptor::from(&evt.device()));
            let tool = tablet_seat.get_tool(&tool);

            pointer.motion(
                self,
                under.clone(),
                &MotionEvent {
                    location: pointer_location,
                    serial: SCOUNTER.next_serial(),
                    time: evt.time_msec(),
                },
            );
            pointer.frame(self);

            if let (Some(under), Some(tablet), Some(tool)) = (
                under.and_then(|(f, loc)| f.wl_surface().map(|s| (s.into_owned(), loc))),
                tablet,
                tool,
            ) {
                match evt.state() {
                    ProximityState::In => tool.proximity_in(
                        pointer_location,
                        under,
                        &tablet,
                        SCOUNTER.next_serial(),
                        evt.time_msec(),
                    ),
                    ProximityState::Out => tool.proximity_out(evt.time_msec()),
                }
            }
        }
    }

    fn on_tablet_tool_tip<B: InputBackend>(&mut self, evt: B::TabletToolTipEvent) {
        let tool = self.seat.tablet_seat().get_tool(&evt.tool());

        if let Some(tool) = tool {
            match evt.tip_state() {
                TabletToolTipState::Down => {
                    let serial = SCOUNTER.next_serial();
                    tool.tip_down(serial, evt.time_msec());

                    // change the keyboard focus
                    self.update_keyboard_focus(self.pointer.current_location(), serial);
                }
                TabletToolTipState::Up => {
                    tool.tip_up(evt.time_msec());
                }
            }
        }
    }

    fn on_tablet_button<B: InputBackend>(&mut self, evt: B::TabletToolButtonEvent) {
        let tool = self.seat.tablet_seat().get_tool(&evt.tool());

        if let Some(tool) = tool {
            tool.button(
                evt.button(),
                evt.button_state(),
                SCOUNTER.next_serial(),
                evt.time_msec(),
            );
        }
    }

    fn on_gesture_swipe_begin<B: InputBackend>(&mut self, evt: B::GestureSwipeBeginEvent) {
        let serial = SCOUNTER.next_serial();
        let pointer = self.pointer.clone();
        pointer.gesture_swipe_begin(
            self,
            &GestureSwipeBeginEvent {
                serial,
                time: evt.time_msec(),
                fingers: evt.fingers(),
            },
        );
    }

    fn on_gesture_swipe_update<B: InputBackend>(&mut self, evt: B::GestureSwipeUpdateEvent) {
        let pointer = self.pointer.clone();
        pointer.gesture_swipe_update(
            self,
            &GestureSwipeUpdateEvent {
                time: evt.time_msec(),
                delta: evt.delta(),
            },
        );
    }

    fn on_gesture_swipe_end<B: InputBackend>(&mut self, evt: B::GestureSwipeEndEvent) {
        let serial = SCOUNTER.next_serial();
        let pointer = self.pointer.clone();
        pointer.gesture_swipe_end(
            self,
            &GestureSwipeEndEvent {
                serial,
                time: evt.time_msec(),
                cancelled: evt.cancelled(),
            },
        );
    }

    // A touchpad's pinch zooms as Ctrl and the wheel (R16, touch.rs), as
    // Windows sends it to most programs; it isn't passed on as a gesture.
    fn on_gesture_pinch_begin<B: InputBackend>(&mut self, evt: B::GesturePinchBeginEvent) {
        self.pad_pinch(true, 1.0, evt.time_msec());
    }

    fn on_gesture_pinch_update<B: InputBackend>(&mut self, evt: B::GesturePinchUpdateEvent) {
        self.pad_pinch(false, evt.scale(), evt.time_msec());
    }

    fn on_gesture_pinch_end<B: InputBackend>(&mut self, _evt: B::GesturePinchEndEvent) {}

    fn on_gesture_hold_begin<B: InputBackend>(&mut self, evt: B::GestureHoldBeginEvent) {
        let serial = SCOUNTER.next_serial();
        let pointer = self.pointer.clone();
        pointer.gesture_hold_begin(
            self,
            &GestureHoldBeginEvent {
                serial,
                time: evt.time_msec(),
                fingers: evt.fingers(),
            },
        );
    }

    fn on_gesture_hold_end<B: InputBackend>(&mut self, evt: B::GestureHoldEndEvent) {
        let serial = SCOUNTER.next_serial();
        let pointer = self.pointer.clone();
        pointer.gesture_hold_end(
            self,
            &GestureHoldEndEvent {
                serial,
                time: evt.time_msec(),
                cancelled: evt.cancelled(),
            },
        );
    }

    fn touch_location_transformed<B: InputBackend, E: AbsolutePositionEvent<B>>(
        &self,
        evt: &E,
    ) -> Option<Point<f64, Logical>> {
        let output = self
            .space
            .outputs()
            .find(|output| output.name().starts_with("eDP"))
            .or_else(|| self.space.outputs().next());

        let output = output?;
        let output_geometry = self.space.output_geometry(output)?;

        let transform = output.current_transform();
        let size = transform.invert().transform_size(output_geometry.size);
        Some(
            transform.transform_point_in(evt.position_transformed(size), &size.to_f64())
                + output_geometry.loc.to_f64(),
        )
    }

    // A touchscreen works as a mouse for every program (R15, touch.rs):
    // a tap clicks, a finger moved drags, a long press right-clicks, two
    // fingers scroll.
    fn on_touch_down<B: InputBackend>(&mut self, evt: B::TouchDownEvent) {
        let Some(at) = self.touch_location_transformed(&evt) else { return };
        self.touch_down(i32::from(evt.slot()), at, evt.time_msec());
    }
    fn on_touch_up<B: InputBackend>(&mut self, evt: B::TouchUpEvent) {
        self.touch_up(i32::from(evt.slot()), evt.time_msec());
    }
    fn on_touch_motion<B: InputBackend>(&mut self, evt: B::TouchMotionEvent) {
        let Some(at) = self.touch_location_transformed(&evt) else { return };
        self.touch_motion(i32::from(evt.slot()), at, evt.time_msec());
    }
    fn on_touch_frame<B: InputBackend>(&mut self, _evt: B::TouchFrameEvent) {}
    fn on_touch_cancel<B: InputBackend>(&mut self, _evt: B::TouchCancelEvent) {
        self.touch_cancel();
    }
}

/// Possible results of a keyboard action
#[allow(dead_code)] // some of these are only read if udev is enabled
#[derive(Debug)]
enum KeyAction {
    /// Quit the compositor
    Quit,
    /// Trigger a vt-switch
    VtSwitch(i32),
    /// run a command
    Run(String),
    /// Switch the current screen
    Screen(usize),
    ScaleUp,
    ScaleDown,
    TogglePreview,
    RotateOutput,
    ToggleTint,
    ToggleDecorations,
    /// Windows desktop shortcuts.
    Desktop(DesktopAction),
    /// Do nothing more
    None,
}

/// What the Windows-style shortcuts do.
#[derive(Debug, Clone, Copy)]
pub enum DesktopAction {
    /// Passed to the shell: "start", "search", "run", "notifications", "quick-settings",
    /// "clipboard", "emoji",
    /// and the media keys ("volume-up", "brightness-down" ...).
    Shell(&'static str),
    /// Starts a program (one of transom-desktop's).
    Launch(&'static str),
    ShowDesktop,
    Lock,
    CloseWindow,
    /// Windows+arrow: 'l', 'r', 'u', 'd'.
    Snap(char),
    /// Alt+Tab (true: Alt+Shift+Tab, backwards).
    Switch(bool),
    /// Windows+Tab.
    TaskView,
    /// Print Screen: every screen to the clipboard and Pictures\Screenshots.
    PrintScreen,
    /// Windows+Shift+S: the snip view.
    Snip,
    /// Ctrl+Alt+Del: in a kiosk (R13), leave it (an administrator's password).
    KioskExit,
}

/// Whether this desktop is a kiosk (R13, [kiosk]: transom-login says so):
/// one program, full screen, no shell and none of the desktop's keys.
pub fn kiosk() -> bool {
    std::env::var_os("TRANSOM_KIOSK").is_some()
}

fn process_keyboard_shortcut(modifiers: ModifiersState, keysym: Keysym) -> Option<KeyAction> {
    // Windows' own shortcuts (docs/desktop.md lists them), plus
    // Ctrl+Alt+Backspace to end the session and Ctrl+Alt+F1..F12 to switch to
    // a text console. anvil's developer shortcuts are left out: on Windows
    // those keys mean other things.
    let win = modifiers.logo;
    let lower = keysym.key_char().map(|c| c.to_ascii_lowercase());
    if win && !modifiers.ctrl && !modifiers.alt && !modifiers.shift {
        let dir = match keysym {
            Keysym::Left => Some('l'),
            Keysym::Right => Some('r'),
            Keysym::Up => Some('u'),
            Keysym::Down => Some('d'),
            _ => None,
        };
        if let Some(d) = dir {
            return Some(KeyAction::Desktop(DesktopAction::Snap(d)));
        }
    }
    // Screenshots (capture/snip.rs). Alt+Print Screen (a window) is left
    // to programs for now; Windows+Shift+S chooses a window instead.
    if keysym == Keysym::Print && !modifiers.ctrl && !modifiers.alt && !win {
        return Some(KeyAction::Desktop(DesktopAction::PrintScreen));
    }
    if win && modifiers.shift && !modifiers.ctrl && !modifiers.alt && lower == Some('s') {
        return Some(KeyAction::Desktop(DesktopAction::Snip));
    }
    if win && !modifiers.ctrl && !modifiers.alt {
        // Not a letter shortcut (None): Windows+Tab is checked below.
        let a = match lower {
            Some('e') => Some(DesktopAction::Launch("transom-explorer")),
            Some('i') => Some(DesktopAction::Launch("transom-settings")),
            Some('d') => Some(DesktopAction::ShowDesktop),
            Some('l') => Some(DesktopAction::Lock),
            Some('r') => Some(DesktopAction::Shell("run")),
            Some('s') => Some(DesktopAction::Shell("search")),
            Some('a') => Some(DesktopAction::Shell("quick-settings")),
            Some('n') => Some(DesktopAction::Shell("notifications")),
            // Clipboard history and the emoji panel (R15); Windows also
            // opens the emoji panel with Windows+;.
            Some('v') => Some(DesktopAction::Shell("clipboard")),
            Some('.') | Some(';') => Some(DesktopAction::Shell("emoji")),
            _ => None,
        };
        if let Some(a) = a {
            return Some(KeyAction::Desktop(a));
        }
    }
    if modifiers.alt && !modifiers.ctrl && !win && matches!(keysym, Keysym::Tab | Keysym::ISO_Left_Tab) {
        return Some(KeyAction::Desktop(DesktopAction::Switch(modifiers.shift)));
    }
    if win && !modifiers.alt && keysym == Keysym::Tab {
        return Some(KeyAction::Desktop(DesktopAction::TaskView));
    }
    if modifiers.ctrl && modifiers.alt && keysym == Keysym::Delete {
        return Some(KeyAction::Desktop(DesktopAction::KioskExit));
    }
    if modifiers.ctrl && modifiers.shift && keysym == Keysym::Escape {
        return Some(KeyAction::Desktop(DesktopAction::Launch("transom-taskmgr")));
    }
    if modifiers.alt && !modifiers.ctrl && keysym == Keysym::F4 {
        return Some(KeyAction::Desktop(DesktopAction::CloseWindow));
    }
    // Media keys go to the shell, which changes the volume or brightness and
    // shows how far. The power and sleep keys belong to the power service
    // (transom-powerd reads them itself), so programs never get them.
    let media = match keysym.raw() {
        xkb::KEY_XF86AudioRaiseVolume => Some("volume-up"),
        xkb::KEY_XF86AudioLowerVolume => Some("volume-down"),
        xkb::KEY_XF86AudioMute => Some("volume-mute"),
        xkb::KEY_XF86AudioMicMute => Some("mic-mute"),
        xkb::KEY_XF86MonBrightnessUp => Some("brightness-up"),
        xkb::KEY_XF86MonBrightnessDown => Some("brightness-down"),
        _ => None,
    };
    if let Some(m) = media {
        return Some(KeyAction::Desktop(DesktopAction::Shell(m)));
    }
    if matches!(keysym.raw(), xkb::KEY_XF86PowerOff | xkb::KEY_XF86Sleep | xkb::KEY_XF86Suspend | xkb::KEY_XF86Hibernate) {
        return Some(KeyAction::None);
    }
    if modifiers.ctrl && modifiers.alt && keysym == Keysym::BackSpace {
        Some(KeyAction::Quit)
    } else if (xkb::KEY_XF86Switch_VT_1..=xkb::KEY_XF86Switch_VT_12).contains(&keysym.raw()) {
        Some(KeyAction::VtSwitch((keysym.raw() - xkb::KEY_XF86Switch_VT_1 + 1) as i32))
    } else {
        None
    }
}

/// Whether a click gives the window the keyboard anew (None: not an X11
/// window the click check is for).
fn x11_click_newly<B: Backend>(keyboard: &smithay::input::keyboard::KeyboardHandle<AnvilState<B>>, window: &crate::shell::WindowElement) -> Option<bool> {
    #[cfg(feature = "xwayland")]
    {
        let x = window.0.x11_surface()?;
        if x.is_override_redirect() {
            return None;
        }
        let already = keyboard.current_focus().is_some_and(|f| matches!(&f, crate::focus::KeyboardFocusTarget::Window(w) if w == &window.0));
        Some(!already)
    }
    #[cfg(not(feature = "xwayland"))]
    {
        let _ = (keyboard, window);
        None
    }
}

/// After a click on an X11 window: its X focus, or an embedded page's
/// (shell/x11focus.rs, click).
#[cfg(feature = "xwayland")]
fn x11_click(newly: Option<bool>, window: &crate::shell::WindowElement) {
    if let (Some(newly), Some(x)) = (newly, window.0.x11_surface()) {
        crate::shell::x11focus::click(x.window_id(), newly);
    }
}
