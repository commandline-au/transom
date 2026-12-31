use std::{cell::RefCell, os::unix::io::OwnedFd};

use smithay::{
    desktop::{space::SpaceElement, Window},
    input::pointer::Focus,
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        compositor::with_states,
        selection::{
            data_device::{
                clear_data_device_selection, current_data_device_selection_userdata,
                request_data_device_client_selection, set_data_device_selection,
            },
            primary_selection::{
                clear_primary_selection, current_primary_selection_userdata,
                request_primary_client_selection, set_primary_selection,
            },
            SelectionTarget,
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        xwm::{Reorder, ResizeEdge as X11ResizeEdge, XwmId},
        X11Surface, X11Wm, XwmHandler,
    },
};
use tracing::{error, trace};

use crate::{focus::KeyboardFocusTarget, state::Backend, AnvilState};

use super::{
    place_new_window, FullscreenSurface, PointerMoveSurfaceGrab, PointerResizeSurfaceGrab, ResizeData,
    ResizeState, SurfaceData, TouchMoveSurfaceGrab, WindowElement,
};

impl<BackendData: Backend> XWaylandShellHandler for AnvilState<BackendData> {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }
}

impl<BackendData: Backend> XwmHandler for AnvilState<BackendData> {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().unwrap()
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_mapped(true);
        let elem = WindowElement(Window::new_x11_window(window.clone()));
        // Decided first, so the window is placed with its title bar.
        elem.set_ssd(!window.is_decorated());
        place_new_window(&mut self.space, self.pointer.current_location(), &elem, true);
        // The X window itself sits below the title bar, so its X position
        // matches where it is drawn (menus and tooltips use it).
        let loc = self.space.element_location(&elem).unwrap();
        let size = window.geometry().size;
        let _ = window.configure(Rectangle::new(loc + Point::from((0, elem.content_offset())), size));
        self.window_order.push(elem.clone());
        // A Windows program's window that must never be activated
        // (WS_EX_NOACTIVATE, from Wine's _WINE_HWND_EXSTYLE) is shown
        // without the keyboard (R14: a helper's small window over Anno 2070
        // took it, and the game minimised itself, stuck at its first screen).
        const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
        // A window its program shows minimised (WM_HINTS initial_state
        // IconicState, ICCCM 4.1.2.4) starts on the taskbar, minimised. Wine
        // maps a window that way when it is minimised already, and waits
        // for WM_STATE IconicState; shown instead, it stayed minimised to
        // Wine, which then never activated it nor made it full screen
        // (R14: C&C Remastered under the taskbar, without its cursor).
        // (Not in a kiosk, which has no taskbar to bring it back.)
        let iconic = matches!(window.hints().and_then(|h| h.initial_state), Some(x11rb::properties::WmHintsState::Iconic))
            && !crate::input_handler::kiosk();
        if window.wine_ex_style().is_some_and(|s| s & WS_EX_NOACTIVATE != 0) {
            elem.user_data().insert_if_missing(|| crate::shell::manage::NoActivate);
        } else if !iconic {
            self.focus_window(&elem);
        }
        self.windows_changed();
        self.launch_done();
        // A kiosk (R13): its program fills the screen. So does a window its
        // program made full screen before showing it (R14: Wine does, for a
        // game's window, writing _NET_WM_STATE itself; Anno 2070 and Command
        // & Conquer Remastered opened under the taskbar), and a maximised one
        // starts maximised.
        // (Diagnostics: what each X11 window is when shown.)
        tracing::info!(
            "x11 window shown: {:#x} {} class {:?} at {:?}, full screen {}, maximised {}, minimised {}, decorated {}, type {:?}, Wine ex-style {:?}",
            window.window_id(),
            crate::log_cap::title(window.title()),
            window.class(),
            window.geometry(),
            window.is_fullscreen(),
            window.is_maximized(),
            iconic,
            window.is_decorated(),
            window.window_type(),
            window.wine_ex_style()
        );
        if crate::input_handler::kiosk() || window.is_fullscreen() {
            self.fullscreen_request(_xwm, window);
        } else if window.is_maximized() {
            // (Restored, it goes back to where it was placed.)
            if let Some(loc) = self.space.element_location(&elem) {
                elem.save_restore_geometry(Rectangle::new(loc, elem.geometry().size));
            }
            self.maximize_request_x11(&window);
        }
        // Minimised after: full screen or maximised when restored (Wine
        // asks for full screen once, before showing the window; restored
        // from the taskbar without it, the game was under the taskbar).
        if iconic {
            self.minimize(&elem);
        }
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // An InputOnly window has nothing to show and no surface to send
        // input to: Wine maps one over a game, the size of the screen, while
        // it confines the cursor (its "clip window"). Mapped as a window, it
        // was the window under the pointer, so the game's cursor wasn't
        // shown, and it was given the keyboard, so no key reached the game
        // until it was clicked (R14, Command & Conquer Remastered on the
        // Dell M4700). It is left out, as if it weren't there.
        if window.is_input_only() {
            return;
        }
        let geometry = window.geometry();
        tracing::info!("x11 override-redirect window shown: {:#x} {} at {geometry:?}, type {:?}", window.window_id(), crate::log_cap::title(window.title()), window.window_type());
        let location = geometry.loc;
        // A program's own small pop-up (a tooltip, a menu) isn't activated:
        // mapped as the active window it made the program's real window
        // inactive, and its next click was lost (qupid's Run button after
        // resting on it, its tooltip shown; Windows programs' toolbar
        // buttons needed several clicks, on the Dell M4700). A large one
        // that isn't a menu or tooltip (a Windows program's WS_POPUP window,
        // a game's full-screen window) is the program's window and is
        // activated, as before (a Direct3D program's didn't show without).
        use smithay::xwayland::xwm::WmWindowType as T;
        let popup = matches!(window.window_type(), Some(T::Tooltip | T::Menu | T::PopupMenu | T::DropdownMenu | T::Notification | T::Toolbar | T::Utility));
        let large = geometry.size.w as i64 * geometry.size.h as i64 >= 200_000;
        let elem = WindowElement(Window::new_x11_window(window));
        self.space.map_element(elem.clone(), location, large && !popup);
        // Such a window gets the keyboard too when no X11 program has it
        // (R14, Command & Conquer Remastered: no key reached the game until
        // it was clicked, Esc didn't skip its videos). Its launcher's
        // window had gone, which leaves the keyboard on nothing, and a
        // game's borderless window is override-redirect, which the
        // compositor never focused. With another X11 window focused, X
        // already has the keyboard and Wine moves it to its own window.
        if large && !popup {
            if let Some(keyboard) = self.seat.get_keyboard() {
                let x11_has_it = keyboard.current_focus().is_some_and(|f| matches!(&f, crate::focus::KeyboardFocusTarget::Window(w) if w.x11_surface().is_some()));
                if !x11_has_it && !keyboard.is_grabbed() {
                    keyboard.set_focus(self, Some(crate::focus::KeyboardFocusTarget::from(elem.clone())), smithay::utils::SERIAL_COUNTER.next_serial());
                }
            }
        }
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // When the last X11 window goes, the keyboard leaves it now, while
        // its surface still exists, so XWayland hears of it and lets go of
        // the keys held: otherwise a key that closed the window
        // (Ctrl+Shift+W) stays down in XWayland and repeats into the next
        // X11 window. The next window then gets it. While other X11 windows
        // remain, the keyboard goes to the top window left, as on Windows.
        // (It used to stay with the window that had gone, trusting X11
        // programs to move their own focus: a short-lived window of Wine's
        // at a game's start took the keyboard, went, and left the X server's
        // focus on nothing, so no key reached Starsworn, and clicking it
        // didn't help, as the desktop thought it had the keyboard already.)
        let mut refocus = false;
        let others = self.space.elements().any(|e| e.0.x11_surface().is_some_and(|x| x != &window && !x.is_override_redirect()));
        if let Some(keyboard) = self.seat.get_keyboard() {
            let focused_here = keyboard.current_focus().is_some_and(|f| matches!(&f, crate::focus::KeyboardFocusTarget::Window(w) if w.x11_surface() == Some(&window)));
            if focused_here && !keyboard.is_grabbed() {
                if !others {
                    keyboard.set_focus(self, None, smithay::utils::SERIAL_COUNTER.next_serial());
                }
                refocus = true;
            }
        }
        let maybe = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window))
            .cloned();
        if let Some(elem) = maybe {
            self.space.unmap_elem(&elem);
            // Withdrawn by its program (closed to the tray, as Steam and
            // Discord do), not minimised: it is no window that can be shown,
            // so it leaves the list the taskbar shows (R13: the button goes,
            // unless the app is pinned, which then shows no running mark).
            // Shown again, it comes back as a new window.
            if !elem.is_minimized() {
                self.window_order.retain(|w| w != &elem);
                self.windows_changed();
            }
        } else if let Some(elem) = self.minimized.iter().find(|e| e.0.x11_surface() == Some(&window)).cloned() {
            // Withdrawn while minimised: so too. Wine restores a minimised
            // window by withdrawing it and showing it again, which comes
            // as a new window (the old button stayed, a second one beside
            // it).
            self.minimized.retain(|w| w != &elem);
            self.window_order.retain(|w| w != &elem);
            self.windows_changed();
        }
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
        if refocus {
            self.focus_top(smithay::utils::SERIAL_COUNTER.next_serial());
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // Its title-bar icon goes from the cache.
        crate::shell::icons::forget(window.window_id());
        crate::shell::x11focus::forget(window.window_id());
    }

    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, property: smithay::xwayland::xwm::WmWindowProperty) {
        // The urgency hint (WM_HINTS): wants attention, or no longer.
        if property == smithay::xwayland::xwm::WmWindowProperty::Hints {
            if let Some(elem) = self.element_of_x11(&window) {
                let urgent = window.hints().is_some_and(|h| h.urgent);
                if urgent != elem.wants_attention() {
                    self.set_attention(&elem, urgent);
                }
            }
        }
        // Titles and classes show in the title bar and taskbar.
        self.windows_changed();
    }

    // _NET_WM_STATE_DEMANDS_ATTENTION, as Wine sends it for FlashWindowEx.
    fn demands_attention_request(&mut self, _xwm: XwmId, window: X11Surface, action: u32) {
        if let Some(elem) = self.element_of_x11(&window) {
            let on = match action {
                0 => false,
                1 => true,
                _ => !elem.wants_attention(),
            };
            self.set_attention(&elem, on);
        }
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        _x: Option<i32>,
        _y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        // we just set the new size, but don't let windows move themselves around freely
        let mut geo = window.geometry();
        if let Some(w) = w {
            geo.size.w = w as i32;
        }
        if let Some(h) = h {
            geo.size.h = h as i32;
        }
        let _ = window.configure(geo);
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        geometry: Rectangle<i32, Logical>,
        _above: Option<u32>,
    ) {
        let Some(elem) = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window))
            .cloned()
        else {
            return;
        };
        let loc = geometry.loc - Point::from((0, elem.content_offset()));
        self.space.map_element(elem, loc, false);
        // TODO: We don't properly handle the order of override-redirect windows here,
        //       they are always mapped top and then never reordered.
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.maximize_request_x11(&window);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.unmaximize_request_x11(&window);
    }

    // Programs that draw their own title bar (Jalousie, some games) ask to
    // be minimised themselves; the taskbar brings them back.
    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let elem = self.space.elements().find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window)).cloned();
        if let Some(elem) = elem {
            self.minimize(&elem);
        }
    }

    // ...and some ask to be shown again (WM_CHANGE_STATE NormalState).
    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let elem = self.minimized.iter().find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window)).cloned();
        if let Some(elem) = elem {
            self.unminimize(&elem);
        }
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(elem) = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window))
        {
            let outputs_for_window = self.space.outputs_for_element(elem);
            let output = outputs_for_window
                .first()
                // The window hasn't been mapped yet, use the primary output instead
                .or_else(|| self.space.outputs().next());
            // (No screen at all, for a moment while one is plugged in.)
            let Some(output) = output else { return };
            let Some(geometry) = self.space.output_geometry(output) else { return };

            let _ = window.set_fullscreen(true);
            elem.set_ssd(false);
            let _ = window.configure(geometry);
            output.user_data().insert_if_missing(FullscreenSurface::default);
            output
                .user_data()
                .get::<FullscreenSurface>()
                .unwrap()
                .set(elem.clone());
            tracing::info!("x11 window full screen: {:#x} {} on {}", window.window_id(), crate::log_cap::title(window.title()), output.name());
        }
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(elem) = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window))
        {
            let _ = window.set_fullscreen(false);
            elem.set_ssd(!window.is_decorated());
            if let Some(output) = self.space.outputs().find(|o| {
                o.user_data()
                    .get::<FullscreenSurface>()
                    .and_then(|f| f.get())
                    .map(|w| &w == elem)
                    .unwrap_or(false)
            }) {
                tracing::info!("x11 window no longer full screen: {:#x} {}", window.window_id(), crate::log_cap::title(window.title()));
                output.user_data().get::<FullscreenSurface>().unwrap().clear();
                let loc = self.space.element_location(elem).unwrap_or_default();
                let size = window.geometry().size;
                let _ = window.configure(Rectangle::new(loc + Point::from((0, elem.content_offset())), size));
                self.backend_data.reset_buffers(output);
            }
        }
    }

    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32, edges: X11ResizeEdge) {
        // Only while a button is held (a quick click may be over by the
        // time the request arrives), for a window that is shown.
        let Some(start_data) = self.pointer.grab_start_data() else { return };

        let Some(element) = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == &window))
        else {
            return;
        };

        let geometry = element.geometry();
        let Some(loc) = self.space.element_location(element) else { return };
        let (initial_window_location, initial_window_size) = (loc, geometry.size);
        let Some(surface) = element.wl_surface() else { return };

        with_states(&surface, move |states| {
            states
                .data_map
                .get::<RefCell<SurfaceData>>()
                .unwrap()
                .borrow_mut()
                .resize_state = ResizeState::Resizing(ResizeData {
                edges: edges.into(),
                initial_window_location,
                initial_window_size,
            });
        });

        let grab = PointerResizeSurfaceGrab {
            start_data,
            window: element.clone(),
            edges: edges.into(),
            initial_window_location,
            initial_window_size,
            last_window_size: initial_window_size,
        };

        let pointer = self.pointer.clone();
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32) {
        self.move_request_x11(&window)
    }

    fn allow_selection_access(&mut self, xwm: XwmId, _selection: SelectionTarget) -> bool {
        if let Some(keyboard) = self.seat.get_keyboard() {
            // check that an X11 window is focused
            if let Some(KeyboardFocusTarget::Window(w)) = keyboard.current_focus() {
                if let Some(surface) = w.x11_surface() {
                    if surface.xwm_id().unwrap() == xwm {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        match selection {
            SelectionTarget::Clipboard => {
                if let Err(err) = request_data_device_client_selection(&self.seat, mime_type, fd) {
                    error!(?err, "Failed to request current wayland clipboard for Xwayland",);
                }
            }
            SelectionTarget::Primary => {
                if let Err(err) = request_primary_client_selection(&self.seat, mime_type, fd) {
                    error!(
                        ?err,
                        "Failed to request current wayland primary selection for Xwayland",
                    );
                }
            }
        }
    }

    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        trace!(?selection, ?mime_types, "Got Selection from X11",);
        // TODO check, that focused windows is X11 window before doing this
        match selection {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.display_handle, &self.seat, mime_types, ())
            }
            SelectionTarget::Primary => {
                set_primary_selection(&self.display_handle, &self.seat, mime_types, ())
            }
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        match selection {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).is_some() {
                    clear_data_device_selection(&self.display_handle, &self.seat)
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(&self.display_handle, &self.seat)
                }
            }
        }
    }
}

impl<BackendData: Backend> AnvilState<BackendData> {
    /// The managed window of an X11 window (minimised ones too).
    pub fn element_of_x11(&self, window: &X11Surface) -> Option<WindowElement> {
        self.all_windows().into_iter().find(|e| matches!(e.0.x11_surface(), Some(w) if w == window))
    }

    pub fn maximize_request_x11(&mut self, window: &X11Surface) {
        let elem = self.space.elements().find(|e| matches!(e.0.x11_surface(), Some(w) if w == window)).cloned();
        if let Some(elem) = elem {
            self.maximize(&elem);
        }
    }

    pub fn unmaximize_request_x11(&mut self, window: &X11Surface) {
        let elem = self.space.elements().find(|e| matches!(e.0.x11_surface(), Some(w) if w == window)).cloned();
        if let Some(elem) = elem {
            self.unmaximize(&elem);
        }
    }

    pub fn move_request_x11(&mut self, window: &X11Surface) {
        if let Some(touch) = self.seat.get_touch() {
            if let Some(start_data) = touch.grab_start_data() {
                let element = self
                    .space
                    .elements()
                    .find(|e| matches!(e.0.x11_surface(), Some(w) if w == window))
                    .cloned();

                if let Some(element) = element {
                    let mut initial_window_location = self.space.element_location(&element).unwrap();

                    // If surface is maximized then unmaximize it
                    if element.is_maximized() || element.is_snapped() {
                        initial_window_location = self.restore_for_drag(&element, start_data.location);
                    }

                    let grab = TouchMoveSurfaceGrab {
                        start_data,
                        window: element.clone(),
                        initial_window_location,
                    };

                    touch.set_grab(self, grab, SERIAL_COUNTER.next_serial());
                    return;
                }
            }
        }

        // luckily anvil only supports one seat anyway...
        let Some(start_data) = self.pointer.grab_start_data() else {
            return;
        };

        let Some(element) = self
            .space
            .elements()
            .find(|e| matches!(e.0.x11_surface(), Some(w) if w == window))
            .cloned()
        else {
            return;
        };

        let mut initial_window_location = self.space.element_location(&element).unwrap();

        // If surface is maximized then unmaximize it
        if element.is_maximized() || element.is_snapped() {
            initial_window_location = self.restore_for_drag(&element, self.pointer.current_location());
        }

        let grab = PointerMoveSurfaceGrab {
            start_data,
            window: element.clone(),
            initial_window_location,
        };

        let pointer = self.pointer.clone();
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    }
}
