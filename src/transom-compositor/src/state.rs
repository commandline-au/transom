use std::{
    collections::HashMap,
    os::unix::io::OwnedFd,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use tracing::{info, warn};

use smithay::{
    backend::{
        input::TabletToolDescriptor,
        renderer::element::{
            default_primary_scanout_output_compare, utils::select_dmabuf_feedback, RenderElementStates,
        },
    },
    delegate_compositor, delegate_data_control, delegate_data_device, delegate_fractional_scale,
    delegate_input_method_manager, delegate_keyboard_shortcuts_inhibit, delegate_layer_shell,
    delegate_output, delegate_pointer_constraints, delegate_pointer_gestures, delegate_presentation,
    delegate_primary_selection, delegate_relative_pointer, delegate_seat, delegate_security_context,
    delegate_shm, delegate_tablet_manager, delegate_text_input_manager, delegate_viewporter,
    delegate_virtual_keyboard_manager, delegate_xdg_activation, delegate_xdg_decoration, delegate_xdg_shell,
    desktop::{
        space::SpaceElement,
        utils::{
            surface_presentation_feedback_flags_from_states, surface_primary_scanout_output,
            update_surface_primary_scanout_output, with_surfaces_surface_tree, OutputPresentationFeedback,
        },
        PopupKind, PopupManager, Space,
    },
    input::{
        keyboard::{LedState, XkbConfig},
        pointer::{CursorImageStatus, CursorImageSurfaceData, PointerHandle},
        Seat, SeatHandler, SeatState,
    },
    output::Output,
    reexports::{
        calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction},
        wayland_protocols::xdg::decoration::{
            self as xdg_decoration, zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
        },
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{wl_data_source::WlDataSource, wl_surface::WlSurface},
            Client, Display, DisplayHandle, Resource,
        },
    },
    utils::{Clock, Logical, Monotonic, Point, Rectangle, Time},
    wayland::{
        commit_timing::{CommitTimerBarrierStateUserData, CommitTimingManagerState},
        compositor::{get_parent, with_states, CompositorClientState, CompositorHandler, CompositorState},
        dmabuf::DmabufFeedback,
        fifo::{FifoBarrierCachedState, FifoManagerState},
        fractional_scale::{with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState},
        input_method::{InputMethodHandler, InputMethodManagerState, PopupSurface},
        keyboard_shortcuts_inhibit::{
            KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
        },
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler, PointerConstraintsState},
        pointer_gestures::PointerGesturesState,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        seat::WaylandFocus,
        security_context::{
            SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
        },
        selection::{
            data_device::{
                set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState,
                ServerDndGrabHandler,
            },
            primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState},
            wlr_data_control::{DataControlHandler, DataControlState},
            SelectionHandler,
        },
        shell::{
            wlr_layer::WlrLayerShellState,
            xdg::{
                decoration::{XdgDecorationHandler, XdgDecorationState},
                ToplevelSurface, XdgShellState,
            },
        },
        shm::{ShmHandler, ShmState},
        single_pixel_buffer::SinglePixelBufferState,
        socket::ListeningSocketSource,
        tablet_manager::{TabletManagerState, TabletSeatHandler},
        text_input::TextInputManagerState,
        viewporter::ViewporterState,
        virtual_keyboard::VirtualKeyboardManagerState,
        xdg_activation::{
            XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
        },
        xdg_foreign::{XdgForeignHandler, XdgForeignState},
    },
};

#[cfg(feature = "xwayland")]
use crate::cursor::Cursor;
use crate::{
    focus::{KeyboardFocusTarget, PointerFocusTarget},
    shell::WindowElement,
};
#[cfg(feature = "xwayland")]
use smithay::{
    delegate_xwayland_keyboard_grab, delegate_xwayland_shell,
    utils::Size,
    wayland::selection::{SelectionSource, SelectionTarget},
    wayland::xwayland_keyboard_grab::{XWaylandKeyboardGrabHandler, XWaylandKeyboardGrabState},
    wayland::xwayland_shell,
    xwayland::{X11Wm, XWayland, XWaylandEvent},
};

#[derive(Debug, Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    pub security_context: Option<SecurityContext>,
    /// This client is the desktop shell (see foreign.rs).
    pub is_shell: bool,
    /// This client is transom-portal, which may ask for the capture picker
    /// (capture/mod.rs).
    pub is_portal: bool,
}
impl ClientData for ClientState {
    /// Notification that a client was initialized
    fn initialized(&self, _client_id: ClientId) {}
    /// Notification that a client is disconnected
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

#[derive(Debug)]
pub struct AnvilState<BackendData: Backend + 'static> {
    pub backend_data: BackendData,
    pub socket_name: Option<String>,
    pub display_handle: DisplayHandle,
    pub running: Arc<AtomicBool>,
    pub handle: LoopHandle<'static, AnvilState<BackendData>>,

    // desktop
    pub space: Space<WindowElement>,
    pub popups: PopupManager,

    // smithay state
    pub compositor_state: CompositorState,
    pub data_device_state: DataDeviceState,
    pub layer_shell_state: WlrLayerShellState,
    pub output_manager_state: OutputManagerState,
    pub primary_selection_state: PrimarySelectionState,
    pub data_control_state: DataControlState,
    pub seat_state: SeatState<AnvilState<BackendData>>,
    pub keyboard_shortcuts_inhibit_state: KeyboardShortcutsInhibitState,
    pub shm_state: ShmState,
    pub viewporter_state: ViewporterState,
    pub xdg_activation_state: XdgActivationState,
    pub xdg_decoration_state: XdgDecorationState,
    pub xdg_shell_state: XdgShellState,
    pub presentation_state: PresentationState,
    pub fractional_scale_manager_state: FractionalScaleManagerState,
    pub xdg_foreign_state: XdgForeignState,
    #[cfg(feature = "xwayland")]
    pub xwayland_shell_state: xwayland_shell::XWaylandShellState,
    pub single_pixel_buffer_state: SinglePixelBufferState,
    pub fifo_manager_state: FifoManagerState,
    pub commit_timing_manager_state: CommitTimingManagerState,

    pub dnd_icon: Option<DndIcon>,

    // input-related fields
    pub suppressed_keys: Vec<smithay::input::keyboard::Keycode>,
    pub cursor_status: CursorImageStatus,
    pub seat_name: String,
    pub seat: Seat<AnvilState<BackendData>>,
    pub clock: Clock<Monotonic>,
    pub pointer: PointerHandle<AnvilState<BackendData>>,

    #[cfg(feature = "xwayland")]
    pub xwm: Option<X11Wm>,
    /// XWayland's own Wayland connection, for its scale.
    #[cfg(feature = "xwayland")]
    pub xwayland_client: Option<smithay::reexports::wayland_server::Client>,
    #[cfg(feature = "xwayland")]
    pub xdisplay: Option<u32>,

    #[cfg(feature = "debug")]
    pub renderdoc: Option<renderdoc::RenderDoc<renderdoc::V141>>,

    pub show_window_preview: bool,

    /// Something on screen changed since the last repaint.
    pub needs_redraw: bool,
    /// displays.ini as last applied (Settings' Display page changes it).
    pub displays_applied: Option<String>,
    /// The desktop's layer surfaces for the main screen (the taskbar, its
    /// wallpaper, flyouts) while there is no screen at all: the only one
    /// went away (a monitor unplugged, or one that drops off as it wakes).
    /// They go on the next screen to appear, rather than being lost.
    pub homeless_layers: Vec<smithay::desktop::LayerSurface>,
    /// The shell started a program: until then (or its window appears) the
    /// pointer shows Windows' "working in background" shape (foreign.rs).
    pub launching_until: Option<std::time::Instant>,
    /// The timer that animates that pointer is running.
    pub launch_timer: bool,
    /// Every top-level window in the order it opened (the taskbar's order).
    pub window_order: Vec<WindowElement>,
    /// Windows taken off screen by minimising.
    pub minimized: Vec<WindowElement>,
    /// The window list changed and the taskbar hasn't been told yet.
    pub windows_dirty: bool,
    /// The keyboard moved this pass (after_dispatch lets go of a pointer
    /// constraint whose window lost it, names the root X's active window
    /// when no X11 window has it, and redraws).
    pub focus_moved: bool,
    /// The cursor's kind changed (cursor_image), to log.
    pub cursor_changed: Option<String>,
    /// The surface that last asked for a pointer constraint
    /// (release_constraint_off_focus: the pointer may be on another
    /// surface by the time its window loses the keyboard).
    pub constrained: Option<WlSurface>,
    pub shell_state: crate::foreign::ShellState,
    /// Windows minimised by Windows+D, brought back by pressing it again.
    pub desktop_shown: Vec<WindowElement>,
    /// The Windows key is down and no other key has been pressed with it.
    pub super_alone: bool,
    /// Accessibility (R14, access.rs): the Magnifier, sticky, filter and
    /// mouse keys.
    #[cfg(feature = "udev")]
    pub access: crate::access::AccessState,
    /// Night light (R15, night.rs).
    pub night: crate::night::NightState,
    /// The touchscreen as the mouse (R15, touch.rs).
    pub touch_emu: crate::touch::TouchEmu,
    /// When the desktop shell last stopped (see start_shell).
    pub shell_failures: Vec<std::time::Instant>,
    /// Recent failures of each session helper (sound server ...), by name.
    pub helper_failures: std::collections::HashMap<&'static str, Vec<std::time::Instant>>,
    /// Surfaces asking for the screen to stay on (idle-inhibit protocol).
    pub idle_inhibitors: Vec<WlSurface>,
    pub power: crate::power::PowerState,
    /// The sign-in or lock screen, while it shows (screens.rs).
    pub screen: Option<crate::screens::Screen>,
    /// Started by transom-login as the sign-in screen (--greeter).
    pub greeter: bool,
    /// A remote desktop (headless.rs): drawn in memory, nothing here reads
    /// the picture back for screenshots or sharing.
    pub remote: bool,
    /// The secure prompt showing, those waiting, and the line to authd (prompt.rs).
    pub prompt: Option<crate::prompt::Prompt>,
    pub prompt_queue: Vec<crate::prompt::Ask>,
    pub prompt_conn: Option<std::os::unix::net::UnixStream>,
    /// Where a dragged window would snap, shown while dragging.
    pub snap_preview: Option<Rectangle<i32, Logical>>,
    /// Alt+Tab or task view, while open (switcher.rs).
    pub switcher: Option<crate::switcher::Switcher>,
    /// Screen sharing and screenshots (capture/).
    pub capture: crate::capture::CaptureState,
}

#[derive(Debug)]
pub struct DndIcon {
    pub surface: WlSurface,
    pub offset: Point<i32, Logical>,
}

delegate_compositor!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> DataDeviceHandler for AnvilState<BackendData> {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl<BackendData: Backend> ClientDndGrabHandler for AnvilState<BackendData> {
    fn started(&mut self, _source: Option<WlDataSource>, icon: Option<WlSurface>, _seat: Seat<Self>) {
        let offset = if let CursorImageStatus::Surface(ref surface) = self.cursor_status {
            with_states(surface, |states| {
                let hotspot = states
                    .data_map
                    .get::<CursorImageSurfaceData>()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .hotspot;
                Point::from((-hotspot.x, -hotspot.y))
            })
        } else {
            (0, 0).into()
        };
        self.dnd_icon = icon.map(|surface| DndIcon { surface, offset });
    }
    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        self.dnd_icon = None;
    }
}
impl<BackendData: Backend> ServerDndGrabHandler for AnvilState<BackendData> {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {
        unreachable!("Anvil doesn't do server-side grabs");
    }
}
delegate_data_device!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> OutputHandler for AnvilState<BackendData> {}
delegate_output!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> SelectionHandler for AnvilState<BackendData> {
    type SelectionUserData = ();

    #[cfg(feature = "xwayland")]
    fn new_selection(&mut self, ty: SelectionTarget, source: Option<SelectionSource>, _seat: Seat<Self>) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(err) = xwm.new_selection(ty, source.map(|source| source.mime_types())) {
                warn!(?err, ?ty, "Failed to set Xwayland selection");
            }
        }
    }

    #[cfg(feature = "xwayland")]
    fn send_selection(
        &mut self,
        ty: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        _user_data: &(),
    ) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(err) = xwm.send_selection(ty, mime_type, fd, self.handle.clone()) {
                warn!(?err, "Failed to send primary (X11 -> Wayland)");
            }
        }
    }
}

impl<BackendData: Backend> PrimarySelectionHandler for AnvilState<BackendData> {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}
delegate_primary_selection!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> DataControlHandler for AnvilState<BackendData> {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control_state
    }
}

delegate_data_control!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> ShmHandler for AnvilState<BackendData> {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}
delegate_shm!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> SeatHandler for AnvilState<BackendData> {
    type KeyboardFocus = KeyboardFocusTarget;
    type PointerFocus = PointerFocusTarget;
    type TouchFocus = PointerFocusTarget;

    fn seat_state(&mut self) -> &mut SeatState<AnvilState<BackendData>> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, target: Option<&KeyboardFocusTarget>) {
        let dh = &self.display_handle;

        let wl_surface = target.and_then(WaylandFocus::wl_surface);

        let focus = wl_surface.and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, focus.clone());
        set_primary_focus(dh, seat, focus);
        crate::focus::note_focus(target, true);
        crate::shell::manage::SHELL_HAS_KEYBOARD
            .store(matches!(target, Some(KeyboardFocusTarget::LayerSurface(_))), std::sync::atomic::Ordering::Relaxed);
        #[cfg(feature = "xwayland")]
        crate::shell::x11focus::KEYBOARD_X.store(
            match target {
                Some(KeyboardFocusTarget::Window(w)) => w.x11_surface().map_or(0, |x| x.window_id()),
                _ => 0,
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        // (After this pass's events: smithay calls this holding the
        // keyboard, and sometimes the pointer.)
        self.focus_moved = true;
    }
    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        // (Diagnostics, R14: a game's cursor not shown. Once each time the
        // kind changes: hidden, a named one, or a program's picture.)
        let kind = |c: &CursorImageStatus| match c {
            CursorImageStatus::Hidden => "hidden".to_string(),
            CursorImageStatus::Named(n) => format!("named {}", n.name()),
            CursorImageStatus::Surface(_) => "a program's picture".to_string(),
        };
        // (Logged after this pass's events, with where the pointer is:
        // smithay calls this holding the pointer, and asking it here hung
        // the desktop.)
        let (was, now) = (kind(&self.cursor_status), kind(&image));
        if was != now {
            self.cursor_changed = Some(format!("cursor: {now} (was {was})"));
        }
        self.cursor_status = image;
    }

    fn led_state_changed(&mut self, _seat: &Seat<Self>, led_state: LedState) {
        self.backend_data.update_led_state(led_state)
    }
}
delegate_seat!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> TabletSeatHandler for AnvilState<BackendData> {
    fn tablet_tool_image(&mut self, _tool: &TabletToolDescriptor, image: CursorImageStatus) {
        // TODO: tablet tools should have their own cursors
        self.cursor_status = image;
    }
}
delegate_tablet_manager!(@<BackendData: Backend + 'static> AnvilState<BackendData>);
smithay::delegate_cursor_shape!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_text_input_manager!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> InputMethodHandler for AnvilState<BackendData> {
    fn new_popup(&mut self, surface: PopupSurface) {
        if let Err(err) = self.popups.track_popup(PopupKind::from(surface)) {
            warn!("Failed to track popup: {}", err);
        }
    }

    fn popup_repositioned(&mut self, _: PopupSurface) {}

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if let Some(parent) = surface.get_parent().map(|parent| parent.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(surface));
        }
    }

    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, smithay::utils::Logical> {
        self.space
            .elements()
            .find_map(|window| (window.wl_surface().as_deref() == Some(parent)).then(|| window.geometry()))
            .unwrap_or_default()
    }
}

delegate_input_method_manager!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> KeyboardShortcutsInhibitHandler for AnvilState<BackendData> {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.keyboard_shortcuts_inhibit_state
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        // Just grant the wish for everyone
        inhibitor.activate();
    }
}

delegate_keyboard_shortcuts_inhibit!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_virtual_keyboard_manager!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_pointer_gestures!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_relative_pointer!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> PointerConstraintsHandler for AnvilState<BackendData> {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // XXX region
        self.constrained = Some(surface.clone());
        let Some(current_focus) = pointer.current_focus() else {
            return;
        };
        // Under the pointer, and its window has the keyboard
        // (constraint_may_hold).
        let focused = current_focus.wl_surface().as_deref() == Some(surface) && self.constraint_may_hold(surface);
        if focused {
            with_pointer_constraint(surface, pointer, |constraint| {
                constraint.unwrap().activate();
            });
        }
        // (R14 diagnostics for games' clicks landing away from the pointer.)
        let locked = with_pointer_constraint(surface, pointer, |c| matches!(c.as_deref(), Some(smithay::wayland::pointer_constraints::PointerConstraint::Locked(_))));
        let keyboard = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|f| f.wl_surface().map(|s| self.surface_label(&s))).unwrap_or_else(|| "nothing".into());
        let under = current_focus.wl_surface().map(|s| self.surface_label(&s)).unwrap_or_else(|| "nothing".into());
        info!(
            "pointer constraint: {} at {:?}, active {focused}, on {}; pointer on {under}, keyboard on {keyboard}",
            if locked { "lock" } else { "confine" },
            pointer.current_location(),
            self.surface_label(surface)
        );
        *crate::input_handler::LOCKED_MOTION.lock().unwrap() = Default::default();
    }

    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<Self>,
        location: Point<f64, Logical>,
    ) {
        if with_pointer_constraint(surface, pointer, |constraint| {
            constraint.is_some_and(|c| c.is_active())
        }) {
            // The hint is in the surface's own coordinates: its origin is
            // where hit-testing puts it (a full-screen window at the
            // screen's corner, a framed one below its title bar), found at
            // the pointer, which is on it while its constraint is active.
            // (It was the window's geometry, which for an X11 window is
            // where X last thought it was, and for a Wayland one isn't a
            // position at all; R14: Euro Truck Simulator 2's clicks jumped
            // down and right of the pointer.)
            let at_pointer = self
                .surface_under(pointer.current_location())
                .and_then(|(target, loc)| (target.wl_surface().as_deref() == Some(surface)).then_some(loc));
            let origin = at_pointer.unwrap_or_else(|| {
                self.space
                    .elements()
                    .find_map(|window| (window.wl_surface().as_deref() == Some(surface)).then(|| window.geometry()))
                    .unwrap_or_default()
                    .loc
                    .to_f64()
            });

            // In the client's own scale: XWayland's coordinates are the
            // screen's real pixels (sync_xwayland_scale), and smithay passes
            // the hint on unconverted. At 125% it landed 1.25 times as far
            // from the window's corner (R14: Euro Truck Simulator 2's
            // native build on the Dell M4700, its clicks jumping down and to
            // the right of the pointer).
            let scale = {
                use smithay::reexports::wayland_server::Resource;
                use smithay::wayland::compositor::CompositorHandler;
                surface.client().map(|c| self.client_compositor_state(&c).client_scale()).unwrap_or(1.0)
            };
            let hint = location;
            let location = Point::<f64, Logical>::from((location.x / scale, location.y / scale));
            let moved = std::mem::take(&mut *crate::input_handler::LOCKED_MOTION.lock().unwrap());
            info!(
                "pointer lock hint {hint:?} scale {scale} origin {origin:?}: pointer {:?} -> {:?}; while locked {} motions, {:?} accelerated, {:?} raw",
                pointer.current_location(),
                origin + location,
                moved.count,
                moved.accel,
                moved.raw
            );
            pointer.set_location(origin + location);
        }
    }
}
delegate_pointer_constraints!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_viewporter!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> XdgActivationHandler for AnvilState<BackendData> {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let valid = if let Some((serial, seat)) = &data.serial {
            let keyboard = self.seat.get_keyboard().unwrap();
            Seat::from_resource(seat) == Some(self.seat.clone())
                && keyboard
                    .last_enter()
                    .map(|last_enter| serial.is_no_older_than(&last_enter))
                    .unwrap_or(false)
        } else {
            false
        };
        // Every token is kept: one without a fresh input event of the
        // window with the keyboard can't bring a window forward, but
        // marks it as wanting attention (request_activation).
        data.user_data.insert_if_missing(|| TokenValid(valid));
        true
    }

    fn request_activation(
        &mut self,
        _token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        let w = self
            .space
            .elements()
            .find(|window| window.wl_surface().map(|s| *s == surface).unwrap_or(false))
            .cloned();
        let Some(window) = w else { return };
        let valid = token_data.user_data.get::<TokenValid>().is_some_and(|v| v.0);
        if valid && token_data.timestamp.elapsed().as_secs() < 10 {
            // Just grant the wish
            self.space.raise_element(&window, true);
        } else {
            self.set_attention(&window, true);
        }
    }
}
delegate_xdg_activation!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

/// Whether an activation token came with a fresh input event (token_created).
struct TokenValid(bool);

impl<BackendData: Backend> XdgDecorationHandler for AnvilState<BackendData> {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        use xdg_decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
        // Set the default to client side
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(Mode::ClientSide);
        });
    }
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        use xdg_decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;

        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(match mode {
                DecorationMode::ServerSide => Mode::ServerSide,
                _ => Mode::ClientSide,
            });
        });

        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        use xdg_decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(Mode::ClientSide);
        });

        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
}
delegate_xdg_decoration!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

delegate_xdg_shell!(@<BackendData: Backend + 'static> AnvilState<BackendData>);
delegate_layer_shell!(@<BackendData: Backend + 'static> AnvilState<BackendData>);
delegate_presentation!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> FractionalScaleHandler for AnvilState<BackendData> {
    fn new_fractional_scale(
        &mut self,
        surface: smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    ) {
        // Here we can set the initial fractional scale
        //
        // First we look if the surface already has a primary scan-out output, if not
        // we test if the surface is a subsurface and try to use the primary scan-out output
        // of the root surface. If the root also has no primary scan-out output we just try
        // to use the first output of the toplevel.
        // If the surface is the root we also try to use the first output of the toplevel.
        //
        // If all the above tests do not lead to a output we just use the first output
        // of the space (which in case of anvil will also be the output a toplevel will
        // initially be placed on)
        #[allow(clippy::redundant_clone)]
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }

        with_states(&surface, |states| {
            let primary_scanout_output = surface_primary_scanout_output(&surface, states)
                .or_else(|| {
                    if root != surface {
                        with_states(&root, |states| {
                            surface_primary_scanout_output(&root, states).or_else(|| {
                                self.window_for_surface(&root).and_then(|window| {
                                    self.space.outputs_for_element(&window).first().cloned()
                                })
                            })
                        })
                    } else {
                        self.window_for_surface(&root)
                            .and_then(|window| self.space.outputs_for_element(&window).first().cloned())
                    }
                })
                .or_else(|| self.space.outputs().next().cloned());
            if let Some(output) = primary_scanout_output {
                with_fractional_scale(states, |fractional_scale| {
                    fractional_scale.set_preferred_scale(output.current_scale().fractional_scale());
                });
            }
        });
    }
}
delegate_fractional_scale!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend + 'static> SecurityContextHandler for AnvilState<BackendData> {
    fn context_created(&mut self, source: SecurityContextListenerSource, security_context: SecurityContext) {
        self.handle
            .insert_source(source, move |client_stream, _, data| {
                let client_state = ClientState {
                    security_context: Some(security_context.clone()),
                    ..ClientState::default()
                };
                if let Err(err) = data
                    .display_handle
                    .insert_client(client_stream, Arc::new(client_state))
                {
                    warn!("Error adding wayland client: {}", err);
                };
            })
            .expect("Failed to init wayland socket source");
    }
}
delegate_security_context!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

#[cfg(feature = "xwayland")]
impl<BackendData: Backend + 'static> XWaylandKeyboardGrabHandler for AnvilState<BackendData> {
    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<KeyboardFocusTarget> {
        let elem = self
            .space
            .elements()
            .find(|elem| elem.wl_surface().as_deref() == Some(surface))?;
        Some(KeyboardFocusTarget::Window(elem.0.clone()))
    }
}
#[cfg(feature = "xwayland")]
delegate_xwayland_keyboard_grab!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

#[cfg(feature = "xwayland")]
delegate_xwayland_shell!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend> XdgForeignHandler for AnvilState<BackendData> {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.xdg_foreign_state
    }
}
smithay::delegate_xdg_foreign!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

smithay::delegate_single_pixel_buffer!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

smithay::delegate_fifo!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

smithay::delegate_commit_timing!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend + 'static> smithay::wayland::idle_inhibit::IdleInhibitHandler for AnvilState<BackendData> {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle_inhibitors.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle_inhibitors.retain(|s| *s != surface);
    }
}
smithay::delegate_idle_inhibit!(@<BackendData: Backend + 'static> AnvilState<BackendData>);

impl<BackendData: Backend + 'static> AnvilState<BackendData> {
    pub fn init(
        display: Display<AnvilState<BackendData>>,
        handle: LoopHandle<'static, AnvilState<BackendData>>,
        backend_data: BackendData,
        listen_on_socket: bool,
    ) -> AnvilState<BackendData> {
        let dh = display.handle();

        // The screen reader's requests (R14, transom-a11y) come from
        // AccessKit's own thread: run here, on the compositor's loop.
        {
            let (tx, rx) = smithay::reexports::calloop::channel::channel::<transom_a11y::Job>();
            let _ = handle.insert_source(rx, |e, _, _| {
                if let smithay::reexports::calloop::channel::Event::Msg(job) = e {
                    job();
                }
            });
            let tx = std::sync::Mutex::new(tx);
            transom_a11y::set_poster(move |job| {
                let _ = tx.lock().map(|t| t.send(job));
            });
        }

        let clock = Clock::new();

        // init wayland clients
        let socket_name = if listen_on_socket {
            let source = ListeningSocketSource::new_auto().unwrap();
            let socket_name = source.socket_name().to_string_lossy().into_owned();
            handle
                .insert_source(source, |client_stream, _, data| {
                    let client_state = ClientState { is_shell: crate::foreign::is_shell_stream(&client_stream), is_portal: crate::capture::is_portal_stream(&client_stream), ..ClientState::default() };
                    if let Err(err) = data
                        .display_handle
                        .insert_client(client_stream, Arc::new(client_state))
                    {
                        warn!("Error adding wayland client: {}", err);
                    };
                })
                .expect("Failed to init wayland socket source");
            info!(name = socket_name, "Listening on wayland socket");
            write_session_env(Some(&socket_name), None);
            Some(socket_name)
        } else {
            None
        };
        handle
            .insert_source(
                Generic::new(display, Interest::READ, Mode::Level),
                |_, display, data| {
                    profiling::scope!("dispatch_clients");
                    // Safety: we don't drop the display
                    unsafe {
                        display.get_mut().dispatch_clients(data).unwrap();
                    }
                    Ok(PostAction::Continue)
                },
            )
            .expect("Failed to init wayland server source");

        // init globals
        let compositor_state = CompositorState::new::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let data_control_state =
            DataControlState::new::<Self, _>(&dh, Some(&primary_selection_state), |_| true);
        let mut seat_state = SeatState::new();
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let viewporter_state = ViewporterState::new::<Self>(&dh);
        let xdg_activation_state = XdgActivationState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let presentation_state = PresentationState::new::<Self>(&dh, clock.id() as u32);
        let fractional_scale_manager_state = FractionalScaleManagerState::new::<Self>(&dh);
        let xdg_foreign_state = XdgForeignState::new::<Self>(&dh);
        let single_pixel_buffer_state = SinglePixelBufferState::new::<Self>(&dh);
        let fifo_manager_state = FifoManagerState::new::<Self>(&dh);
        let commit_timing_manager_state = CommitTimingManagerState::new::<Self>(&dh);
        smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&dh);
        TextInputManagerState::new::<Self>(&dh);
        InputMethodManagerState::new::<Self, _>(&dh, |_client| true);
        VirtualKeyboardManagerState::new::<Self, _>(&dh, |_client| true);
        // Expose global only if backend supports relative motion events
        if BackendData::HAS_RELATIVE_MOTION {
            RelativePointerManagerState::new::<Self>(&dh);
        }
        PointerConstraintsState::new::<Self>(&dh);
        if BackendData::HAS_GESTURES {
            PointerGesturesState::new::<Self>(&dh);
        }
        TabletManagerState::new::<Self>(&dh);
        crate::foreign::init::<BackendData>(&dh);
        crate::capture::init::<BackendData>(&dh);
        // Programs choose their pointer shape by name (text, hand, resize).
        smithay::wayland::cursor_shape::CursorShapeManagerState::new::<Self>(&dh);
        SecurityContextState::new::<Self, _>(&dh, |client| {
            client
                .get_data::<ClientState>()
                .map_or(true, |client_state| client_state.security_context.is_none())
        });

        // init input
        let seat_name = backend_data.seat_name();
        let mut seat = seat_state.new_wl_seat(&dh, seat_name.clone());

        let pointer = seat.add_pointer();
        // A held key repeats after half a second, 30 times a second, as on
        // Windows (200 ms repeated keys whose release came a little late:
        // a slow typist, or a busy computer).
        // The layout from [system] keyboard (us by default).
        let kb = transom_config::Config::load(std::path::Path::new(transom_config::DEFAULTS), Some(std::path::Path::new(transom_config::OVERRIDES)))
            .map(|l| l.config.system.keyboard)
            .unwrap_or_else(|_| "us".into());
        let (layout, variant) = kb.split_once(':').unwrap_or((kb.as_str(), ""));
        let xkb = XkbConfig { layout, variant, ..XkbConfig::default() };
        // A layout XKB doesn't know falls back to us (the desktop must start).
        tracing::info!(layout = kb, "keyboard layout");
        if seat.add_keyboard(xkb, 500, 30).is_err() {
            tracing::warn!(layout = kb, "unknown keyboard layout; using us");
            seat.add_keyboard(XkbConfig::default(), 500, 30).expect("Failed to initialize the keyboard");
        }

        let keyboard_shortcuts_inhibit_state = KeyboardShortcutsInhibitState::new::<Self>(&dh);

        #[cfg(feature = "xwayland")]
        let xwayland_shell_state = xwayland_shell::XWaylandShellState::new::<Self>(&dh.clone());

        #[cfg(feature = "xwayland")]
        XWaylandKeyboardGrabState::new::<Self>(&dh.clone());

        AnvilState {
            backend_data,
            display_handle: dh,
            socket_name,
            running: Arc::new(AtomicBool::new(true)),
            handle,
            space: Space::default(),
            popups: PopupManager::default(),
            compositor_state,
            data_device_state,
            layer_shell_state,
            output_manager_state,
            primary_selection_state,
            data_control_state,
            seat_state,
            keyboard_shortcuts_inhibit_state,
            shm_state,
            viewporter_state,
            xdg_activation_state,
            xdg_decoration_state,
            xdg_shell_state,
            presentation_state,
            fractional_scale_manager_state,
            xdg_foreign_state,
            single_pixel_buffer_state,
            fifo_manager_state,
            commit_timing_manager_state,
            dnd_icon: None,
            suppressed_keys: Vec::new(),
            cursor_status: CursorImageStatus::default_named(),
            seat_name,
            seat,
            pointer,
            clock,

            #[cfg(feature = "xwayland")]
            xwayland_shell_state,
            #[cfg(feature = "xwayland")]
            xwm: None,
            #[cfg(feature = "xwayland")]
            xwayland_client: None,
            #[cfg(feature = "xwayland")]
            xdisplay: None,
            #[cfg(feature = "debug")]
            renderdoc: renderdoc::RenderDoc::new().ok(),
            show_window_preview: false,
            needs_redraw: true,
            displays_applied: crate::displays::path().and_then(|p| std::fs::read_to_string(p).ok()),
            homeless_layers: Vec::new(),
            launching_until: None,
            launch_timer: false,
            window_order: Vec::new(),
            minimized: Vec::new(),
            windows_dirty: false,
            focus_moved: false,
            cursor_changed: None,
            constrained: None,
            shell_state: Default::default(),
            desktop_shown: Vec::new(),
            super_alone: false,
            #[cfg(feature = "udev")]
            access: crate::access::AccessState::new(),
            night: crate::night::NightState::default(),
            touch_emu: crate::touch::TouchEmu::default(),
            shell_failures: Vec::new(),
            helper_failures: Default::default(),
            idle_inhibitors: Vec::new(),
            power: crate::power::PowerState::new(),
            screen: None,
            greeter: false,
            remote: false,
            prompt: None,
            prompt_queue: Vec::new(),
            prompt_conn: None,
            snap_preview: None,
            switcher: None,
            capture: crate::capture::CaptureState::default(),
        }
    }

    #[cfg(feature = "xwayland")]
    pub fn start_xwayland(&mut self) {
        use std::process::Stdio;

        let (xwayland, client) = XWayland::spawn(
            &self.display_handle,
            None,
            std::iter::empty::<(String, String)>(),
            // Only /tmp/.X11-unix/X<n>, no abstract socket: Windows
            // programs' bottles may not reach abstract sockets outside them
            // (Landlock), and libxcb, refused one, wouldn't try the file.
            false,
            Stdio::null(),
            Stdio::null(),
            |_| (),
        )
        .expect("failed to start XWayland");

        let ret = self
            .handle
            .insert_source(xwayland, move |event, _, data| match event {
                XWaylandEvent::Ready {
                    x11_socket,
                    display_number,
                } => {
                    data.xwayland_client = Some(client.clone());
                    data.sync_xwayland_scale();
                    let mut wm = X11Wm::start_wm(data.handle.clone(), x11_socket, client.clone())
                        .expect("Failed to attach X11 Window Manager");

                    let cursor = Cursor::load();
                    let image = cursor.get_image(1, Duration::ZERO);
                    wm.set_cursor(
                        &image.pixels_rgba,
                        Size::from((image.width as u16, image.height as u16)),
                        Point::from((image.xhot as u16, image.yhot as u16)),
                    )
                    .expect("Failed to set xwayland default cursor");
                    data.xwm = Some(wm);
                    data.xdisplay = Some(display_number);
                    write_session_env(data.socket_name.as_deref(), Some(display_number));
                    crate::shell::activate::start(&data.handle, display_number);
                    crate::shell::icons::set_display(&data.handle, display_number);
                    crate::shell::x11focus::set_display(display_number);
                }
                XWaylandEvent::Error => {
                    warn!("XWayland crashed on startup");
                }
            });
        if let Err(e) = ret {
            tracing::error!("Failed to insert the XWaylandSource into the event loop: {}", e);
        }
    }
}

impl<BackendData: Backend + 'static> AnvilState<BackendData> {
    /// The main screen: the one displays.ini names, else the built-in panel
    /// of a laptop, else the first.
    /// X11 programs (most games, through Wine; Jalousie) see the main
    /// screen's real pixels: a full-screen game at 1920x1080 renders
    /// 1920x1080 even when the desktop is at 125%. XWayland learns the
    /// screens' sizes in its scale, so they are sent to it again whenever
    /// the scale changes: set after XWayland had read them, its screen
    /// stayed at the unscaled size (1536 wide on a 1920 screen at 125%) and
    /// the pointer stopped at that edge, so nothing in the right-hand fifth
    /// of the screen could be clicked (Jalousie's window and menu buttons
    /// on the Dell M4700).
    #[cfg(feature = "xwayland")]
    pub fn sync_xwayland_scale(&mut self) {
        use smithay::wayland::compositor::CompositorHandler;
        let Some(client) = self.xwayland_client.clone() else { return };
        let scale = std::env::var("TRANSOM_XWAYLAND_SCALE")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| self.main_output().map(|o| o.current_scale().fractional_scale()))
            .unwrap_or(1.);
        self.client_compositor_state(&client).set_client_scale(scale);
        // A state change with nothing changed: smithay sends each client
        // whose scale changed the sizes in its scale.
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            output.change_current_state(None, None, None, None);
        }
    }

    pub fn main_output(&self) -> Option<smithay::output::Output> {
        let named = crate::displays::Displays::load().main;
        // Not a screen that has just gone and may come back (udev.rs,
        // SCREEN_GRACE), while there is another.
        let all: Vec<_> = self.space.outputs().cloned().collect();
        let here: Vec<_> = all.iter().filter(|o| !Departing::is(o)).cloned().collect();
        let outputs = if here.is_empty() { all } else { here };
        outputs
            .iter()
            .find(|o| named.as_deref() == Some(o.name().as_str()))
            .or_else(|| outputs.iter().find(|o| ["eDP", "LVDS", "DSI"].iter().any(|p| o.name().starts_with(p))))
            .or(outputs.first())
            .cloned()
    }

    /// The desktop's own layer surfaces made for the main screen (the
    /// taskbar, its wallpaper and flyouts) move to the main screen when
    /// another one becomes main.
    fn follow_main_screen(&mut self) -> bool {
        let Some(main) = self.main_output() else { return false };
        let mut moved = Vec::new();
        for o in self.space.outputs().filter(|o| **o != main) {
            let mut map = smithay::desktop::layer_map_for_output(o);
            let layers: Vec<_> = map.layers().filter(|l| l.user_data().get::<crate::shell::FollowsMain>().is_some()).cloned().collect();
            for l in layers {
                map.unmap_layer(&l);
                moved.push(l);
            }
            if !moved.is_empty() {
                map.arrange();
            }
        }
        if moved.is_empty() {
            return false;
        }
        let mut map = smithay::desktop::layer_map_for_output(&main);
        for l in &moved {
            let _ = map.map_layer(l);
        }
        map.arrange();
        drop(map);
        for l in &moved {
            l.layer_surface().send_configure();
        }
        tracing::info!(output = main.name(), layers = moved.len(), "the desktop moved to the new main screen");
        true
    }

    /// A screen has gone (unmapped from the space already): its layer
    /// surfaces leave it. The desktop's own for the main screen (made
    /// without naming one) go to the main screen now, or wait for the next
    /// screen if there is none; those made for that screen are told it has
    /// gone (closed), as the protocol asks, and their programs make new
    /// ones for the screens there are.
    pub fn screen_gone(&mut self, gone: &smithay::output::Output) {
        let mut map = smithay::desktop::layer_map_for_output(gone);
        let layers: Vec<_> = map.layers().cloned().collect();
        for l in &layers {
            map.unmap_layer(l);
        }
        drop(map);
        let main = self.main_output().filter(|m| m != gone);
        let mut moved = Vec::new();
        for l in layers {
            if l.user_data().get::<crate::shell::FollowsMain>().is_none() {
                l.layer_surface().send_close();
            } else if main.is_some() {
                moved.push(l);
            } else {
                self.homeless_layers.push(l);
            }
        }
        if let Some(main) = main.filter(|_| !moved.is_empty()) {
            let mut map = smithay::desktop::layer_map_for_output(&main);
            for l in &moved {
                let _ = map.map_layer(l);
            }
            map.arrange();
            drop(map);
            for l in &moved {
                l.layer_surface().send_configure();
            }
            tracing::info!(output = main.name(), layers = moved.len(), "the desktop moved to the main screen from one that went");
        }
        if !self.homeless_layers.is_empty() {
            tracing::info!(layers = self.homeless_layers.len(), "no screen left: the desktop waits for the next one");
        }
    }

    /// A screen has appeared: the desktop's layer surfaces waiting for one
    /// go on the main screen.
    pub fn place_homeless_layers(&mut self) {
        if self.homeless_layers.is_empty() {
            return;
        }
        let Some(main) = self.main_output() else { return };
        let layers: Vec<_> = std::mem::take(&mut self.homeless_layers).into_iter().filter(|l| smithay::utils::IsAlive::alive(l)).collect();
        let mut map = smithay::desktop::layer_map_for_output(&main);
        for l in &layers {
            let _ = map.map_layer(l);
        }
        map.arrange();
        drop(map);
        for l in &layers {
            l.layer_surface().send_configure();
        }
        tracing::info!(output = main.name(), layers = layers.len(), "the desktop is back on a screen");
    }

    /// displays.ini changed (Settings' Display page): each screen's mode,
    /// scale and position apply now, and the desktop moves to a new main
    /// screen (the one with the taskbar).
    pub fn apply_display_settings(&mut self) {
        let text = crate::displays::path().and_then(|p| std::fs::read_to_string(p).ok());
        if text == self.displays_applied {
            return;
        }
        self.displays_applied = text;
        let settings = crate::displays::Displays::load();
        let mut changed = false;
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            let wanted = settings.screen(&output.name());
            // The mode first: the automatic scale and the screen's size follow it.
            if let Some(mode) = self.backend_data.set_mode(&output, wanted.mode) {
                output.change_current_state(Some(mode), None, None, None);
                tracing::info!(output = output.name(), w = mode.size.w, h = mode.size.h, refresh = mode.refresh, "screen mode changed by its settings");
                changed = true;
            }
            let Some(mode) = output.current_mode() else { continue };
            let scale = wanted.scale.unwrap_or_else(|| crate::displays::auto_scale(mode.size.w, output.physical_properties().size.w));
            let now = self.space.output_geometry(&output).map(|g| g.loc);
            let position = wanted.position.map(smithay::utils::Point::from).or(now).unwrap_or_default();
            if (output.current_scale().fractional_scale() - scale).abs() < 0.001 && now == Some(position) {
                if changed {
                    smithay::desktop::layer_map_for_output(&output).arrange();
                }
                continue;
            }
            output.change_current_state(None, None, Some(smithay::output::Scale::Fractional(scale)), Some(position));
            self.space.map_output(&output, position);
            smithay::desktop::layer_map_for_output(&output).arrange();
            tracing::info!(output = output.name(), scale, x = position.x, y = position.y, "screen changed by its settings");
            changed = true;
        }
        if self.follow_main_screen() {
            changed = true;
        }
        if changed {
            self.publish_displays();
            #[cfg(feature = "xwayland")]
            self.sync_xwayland_scale();
            self.redraw();
        }
    }

    /// Writes the screens in use for `transom displays`.
    pub fn publish_displays(&self) {
        let main = self.main_output().map(|o| o.name());
        let lines: Vec<(String, String)> = self
            .space
            .outputs()
            .map(|o| {
                let g = self.space.output_geometry(o).unwrap_or_default();
                let m = o.current_mode();
                let modes = o.user_data().get::<crate::displays::ModeList>().map(|l| l.text()).unwrap_or_default();
                let body = format!(
                    "mode = {}\nmodes = {}\nscale = {}%\nposition = {},{}\nsize = {}x{} (as programs see it)\nmain = {}\n",
                    m.map_or("?".into(), |m| format!("{}x{}@{}", m.size.w, m.size.h, (m.refresh as f64 / 1000.0).round())),
                    modes,
                    (o.current_scale().fractional_scale() * 100.0).round(),
                    g.loc.x,
                    g.loc.y,
                    g.size.w,
                    g.size.h,
                    if main.as_deref() == Some(o.name().as_str()) { "yes" } else { "no" },
                );
                (o.name(), body)
            })
            .collect();
        crate::displays::publish(&lines);
    }

    /// Windows+L.
    pub fn lock_screen(&mut self) {
        if !self.greeter {
            self.show_screen(crate::screens::ScreenKind::Lock);
        }
    }

    /// Asks for a repaint (see the main loop in udev.rs).
    pub fn redraw(&mut self) {
        self.needs_redraw = true;
    }

    /// A full-screen view (prompt, lock, switcher) just opened: repaint
    /// again shortly. Its first frame can come out without it when nothing
    /// else is happening (seen with the secure prompt; root cause not yet
    /// found), so a second repaint makes sure it shows.
    pub fn redraw_again_soon(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        self.redraw();
        let _ = self.handle.insert_source(Timer::from_duration(Duration::from_millis(40)), |_, _, data| {
            data.needs_redraw = true;
            if let Some(s) = &data.screen {
                s.ui.touch();
            }
            if let Some(p) = &data.prompt {
                p.ui.touch();
            }
            if let Some(w) = &data.switcher {
                w.ui.touch();
            }
            TimeoutAction::Drop
        });
    }

    /// Work done once per pass of the event loop, after the events.
    pub fn after_dispatch(&mut self) {
        if self.window_order.iter().any(|w| !smithay::utils::IsAlive::alive(w)) {
            self.windows_changed();
        }
        self.fix_focus();
        self.focus_exclusive_layer();
        if std::mem::take(&mut self.focus_moved) {
            self.release_constraint_off_focus();
            #[cfg(feature = "xwayland")]
            crate::shell::x11focus::name_active(crate::shell::x11focus::KEYBOARD_X.load(std::sync::atomic::Ordering::Relaxed));
            // (A full-screen window is drawn alone or not by where the
            // keyboard is: fullscreen_on_top.)
            self.redraw();
        }
        if let Some(line) = self.cursor_changed.take() {
            let on = self.pointer.current_focus().and_then(|f| f.wl_surface().map(|s| self.surface_label(&s))).unwrap_or_else(|| "nothing".into());
            info!("{line}, pointer on {on}");
        }
        self.refresh_window_list();
        let (dirty, _next) = crate::ui::tick();
        if dirty {
            self.redraw();
        }
    }

    pub fn pre_repaint(&mut self, output: &Output, frame_target: impl Into<Time<Monotonic>>) {
        let frame_target = frame_target.into();

        #[allow(clippy::mutable_key_type)]
        let mut clients: HashMap<ClientId, Client> = HashMap::new();
        self.space.elements().for_each(|window| {
            window.with_surfaces(|surface, states| {
                if let Some(mut commit_timer_state) = states
                    .data_map
                    .get::<CommitTimerBarrierStateUserData>()
                    .map(|commit_timer| commit_timer.lock().unwrap())
                {
                    commit_timer_state.signal_until(frame_target);
                    let client = surface.client().unwrap();
                    clients.insert(client.id(), client);
                }
            });
        });

        let map = smithay::desktop::layer_map_for_output(output);
        for layer_surface in map.layers() {
            layer_surface.with_surfaces(|surface, states| {
                if let Some(mut commit_timer_state) = states
                    .data_map
                    .get::<CommitTimerBarrierStateUserData>()
                    .map(|commit_timer| commit_timer.lock().unwrap())
                {
                    commit_timer_state.signal_until(frame_target);
                    let client = surface.client().unwrap();
                    clients.insert(client.id(), client);
                }
            });
        }
        // Drop the lock to the layer map before calling blocker_cleared, which might end up
        // calling the commit handler which in turn again could access the layer map.
        std::mem::drop(map);

        if let CursorImageStatus::Surface(ref surface) = self.cursor_status {
            with_surfaces_surface_tree(surface, |surface, states| {
                if let Some(mut commit_timer_state) = states
                    .data_map
                    .get::<CommitTimerBarrierStateUserData>()
                    .map(|commit_timer| commit_timer.lock().unwrap())
                {
                    commit_timer_state.signal_until(frame_target);
                    let client = surface.client().unwrap();
                    clients.insert(client.id(), client);
                }
            });
        }

        if let Some(surface) = self.dnd_icon.as_ref().map(|icon| &icon.surface) {
            with_surfaces_surface_tree(surface, |surface, states| {
                if let Some(mut commit_timer_state) = states
                    .data_map
                    .get::<CommitTimerBarrierStateUserData>()
                    .map(|commit_timer| commit_timer.lock().unwrap())
                {
                    commit_timer_state.signal_until(frame_target);
                    let client = surface.client().unwrap();
                    clients.insert(client.id(), client);
                }
            });
        }

        let dh = self.display_handle.clone();
        for client in clients.into_values() {
            self.client_compositor_state(&client).blocker_cleared(self, &dh);
        }
    }

    pub fn post_repaint(
        &mut self,
        output: &Output,
        time: impl Into<Duration>,
        dmabuf_feedback: Option<SurfaceDmabufFeedback>,
        render_element_states: &RenderElementStates,
    ) {
        let time = time.into();
        let throttle = Some(Duration::from_secs(1));

        #[allow(clippy::mutable_key_type)]
        let mut clients: HashMap<ClientId, Client> = HashMap::new();

        self.space.elements().for_each(|window| {
            window.with_surfaces(|surface, states| {
                let primary_scanout_output = surface_primary_scanout_output(surface, states);

                if let Some(output) = primary_scanout_output.as_ref() {
                    with_fractional_scale(states, |fraction_scale| {
                        fraction_scale.set_preferred_scale(output.current_scale().fractional_scale());
                    });
                }

                if primary_scanout_output
                    .as_ref()
                    .map(|o| o == output)
                    .unwrap_or(true)
                {
                    let fifo_barrier = states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .take();

                    if let Some(fifo_barrier) = fifo_barrier {
                        fifo_barrier.signal();
                        let client = surface.client().unwrap();
                        clients.insert(client.id(), client);
                    }
                }
            });

            if self.space.outputs_for_element(window).contains(output) {
                window.send_frame(output, time, throttle, surface_primary_scanout_output);
                if let Some(dmabuf_feedback) = dmabuf_feedback.as_ref() {
                    window.send_dmabuf_feedback(output, surface_primary_scanout_output, |surface, _| {
                        select_dmabuf_feedback(
                            surface,
                            render_element_states,
                            &dmabuf_feedback.render_feedback,
                            &dmabuf_feedback.scanout_feedback,
                        )
                    });
                }
            }
        });
        let map = smithay::desktop::layer_map_for_output(output);
        for layer_surface in map.layers() {
            layer_surface.with_surfaces(|surface, states| {
                let primary_scanout_output = surface_primary_scanout_output(surface, states);

                if let Some(output) = primary_scanout_output.as_ref() {
                    with_fractional_scale(states, |fraction_scale| {
                        fraction_scale.set_preferred_scale(output.current_scale().fractional_scale());
                    });
                }

                if primary_scanout_output
                    .as_ref()
                    .map(|o| o == output)
                    .unwrap_or(true)
                {
                    let fifo_barrier = states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .take();

                    if let Some(fifo_barrier) = fifo_barrier {
                        fifo_barrier.signal();
                        let client = surface.client().unwrap();
                        clients.insert(client.id(), client);
                    }
                }
            });

            layer_surface.send_frame(output, time, throttle, surface_primary_scanout_output);
            if let Some(dmabuf_feedback) = dmabuf_feedback.as_ref() {
                layer_surface.send_dmabuf_feedback(output, surface_primary_scanout_output, |surface, _| {
                    select_dmabuf_feedback(
                        surface,
                        render_element_states,
                        &dmabuf_feedback.render_feedback,
                        &dmabuf_feedback.scanout_feedback,
                    )
                });
            }
        }
        // Drop the lock to the layer map before calling blocker_cleared, which might end up
        // calling the commit handler which in turn again could access the layer map.
        std::mem::drop(map);

        // The cursor's own picture is told it was drawn, as windows are
        // (R14 patch 5, C&C Remastered: Xwayland sends a new cursor
        // picture only once the last one's frame callback has come; without
        // it the first picture after the pointer came in stayed until the
        // pointer left, the game's own cursor never shown; tests/vm/
        // x11-cursor-later.ini). On the screen it was drawn on, or this one
        // if none says so.
        if let CursorImageStatus::Surface(ref surface) = self.cursor_status {
            smithay::desktop::utils::send_frames_surface_tree(surface, output, time, throttle, |s, st| {
                surface_primary_scanout_output(s, st).or_else(|| Some(output.clone()))
            });
        }

        if let CursorImageStatus::Surface(ref surface) = self.cursor_status {
            with_surfaces_surface_tree(surface, |surface, states| {
                let primary_scanout_output = surface_primary_scanout_output(surface, states);

                if let Some(output) = primary_scanout_output.as_ref() {
                    with_fractional_scale(states, |fraction_scale| {
                        fraction_scale.set_preferred_scale(output.current_scale().fractional_scale());
                    });
                }

                if primary_scanout_output
                    .as_ref()
                    .map(|o| o == output)
                    .unwrap_or(true)
                {
                    let fifo_barrier = states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .take();

                    if let Some(fifo_barrier) = fifo_barrier {
                        fifo_barrier.signal();
                        let client = surface.client().unwrap();
                        clients.insert(client.id(), client);
                    }
                }
            });
        }

        if let Some(surface) = self.dnd_icon.as_ref().map(|icon| &icon.surface) {
            with_surfaces_surface_tree(surface, |surface, states| {
                let primary_scanout_output = surface_primary_scanout_output(surface, states);

                if let Some(output) = primary_scanout_output.as_ref() {
                    with_fractional_scale(states, |fraction_scale| {
                        fraction_scale.set_preferred_scale(output.current_scale().fractional_scale());
                    });
                }

                if primary_scanout_output
                    .as_ref()
                    .map(|o| o == output)
                    .unwrap_or(true)
                {
                    let fifo_barrier = states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .take();

                    if let Some(fifo_barrier) = fifo_barrier {
                        fifo_barrier.signal();
                        let client = surface.client().unwrap();
                        clients.insert(client.id(), client);
                    }
                }
            });
        }

        let dh = self.display_handle.clone();
        for client in clients.into_values() {
            self.client_compositor_state(&client).blocker_cleared(self, &dh);
        }
    }
}

pub fn update_primary_scanout_output(
    space: &Space<WindowElement>,
    output: &Output,
    dnd_icon: &Option<DndIcon>,
    cursor_status: &CursorImageStatus,
    render_element_states: &RenderElementStates,
) {
    space.elements().for_each(|window| {
        window.with_surfaces(|surface, states| {
            update_surface_primary_scanout_output(
                surface,
                output,
                states,
                render_element_states,
                default_primary_scanout_output_compare,
            );
        });
    });
    let map = smithay::desktop::layer_map_for_output(output);
    for layer_surface in map.layers() {
        layer_surface.with_surfaces(|surface, states| {
            update_surface_primary_scanout_output(
                surface,
                output,
                states,
                render_element_states,
                default_primary_scanout_output_compare,
            );
        });
    }

    if let CursorImageStatus::Surface(ref surface) = cursor_status {
        with_surfaces_surface_tree(surface, |surface, states| {
            update_surface_primary_scanout_output(
                surface,
                output,
                states,
                render_element_states,
                default_primary_scanout_output_compare,
            );
        });
    }

    if let Some(surface) = dnd_icon.as_ref().map(|icon| &icon.surface) {
        with_surfaces_surface_tree(surface, |surface, states| {
            update_surface_primary_scanout_output(
                surface,
                output,
                states,
                render_element_states,
                default_primary_scanout_output_compare,
            );
        });
    }
}

#[derive(Debug, Clone)]
pub struct SurfaceDmabufFeedback {
    pub render_feedback: DmabufFeedback,
    pub scanout_feedback: DmabufFeedback,
}

#[profiling::function]
pub fn take_presentation_feedback(
    output: &Output,
    space: &Space<WindowElement>,
    render_element_states: &RenderElementStates,
) -> OutputPresentationFeedback {
    let mut output_presentation_feedback = OutputPresentationFeedback::new(output);

    space.elements().for_each(|window| {
        if space.outputs_for_element(window).contains(output) {
            window.take_presentation_feedback(
                &mut output_presentation_feedback,
                surface_primary_scanout_output,
                |surface, _| surface_presentation_feedback_flags_from_states(surface, render_element_states),
            );
        }
    });
    let map = smithay::desktop::layer_map_for_output(output);
    for layer_surface in map.layers() {
        layer_surface.take_presentation_feedback(
            &mut output_presentation_feedback,
            surface_primary_scanout_output,
            |surface, _| surface_presentation_feedback_flags_from_states(surface, render_element_states),
        );
    }

    output_presentation_feedback
}

pub trait Backend {
    const HAS_RELATIVE_MOTION: bool = false;
    const HAS_GESTURES: bool = false;
    fn seat_name(&self) -> String;
    fn reset_buffers(&mut self, output: &Output);
    fn early_import(&mut self, surface: &WlSurface);
    fn update_led_state(&mut self, led_state: LedState);
    /// Turns every screen off (idle) or back on.
    fn set_screens_on(&mut self, _on: bool) {}
    /// Changes a screen's mode to the one its settings name (width, height,
    /// refresh rate in Hz, 0 for the highest; None for the screen's preferred
    /// mode): the mode now in use, or None when nothing changed.
    fn set_mode(&mut self, _output: &Output, _wanted: Option<(u16, u16, u32)>) -> Option<smithay::output::Mode> {
        None
    }
    /// Night light (R15): every screen's gamma ramps for a colour
    /// temperature, or back to neutral (None).
    fn set_night_light(&mut self, _kelvin: Option<u32>) {}
    /// Switches to a text console (Ctrl+Alt+F1 to F12); a remote desktop has none.
    fn change_vt(&mut self, _vt: i32) {}
}

/// Writes $XDG_RUNTIME_DIR/transom-session.env (WAYLAND_DISPLAY and, once
/// XWayland is ready, DISPLAY), so programs started from a console or by the
/// desktop shell can find this session: `. "$XDG_RUNTIME_DIR/transom-session.env"`.
pub fn write_session_env(socket: Option<&str>, xdisplay: Option<u32>) {
    let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") else { return };
    let mut text = String::new();
    if let Some(s) = socket {
        text.push_str(&format!("export WAYLAND_DISPLAY={s}\n"));
    }
    if let Some(d) = xdisplay {
        text.push_str(&format!("export DISPLAY=:{d}\n"));
    }
    let path = std::path::Path::new(&dir).join("transom-session.env");
    if let Err(e) = std::fs::write(&path, text) {
        warn!("writing {}: {}", path.display(), e);
    }
}

/// Marks a screen whose connector has gone while it waits out its grace
/// (udev.rs): new desktop surfaces go on another screen meanwhile.
pub struct Departing(std::cell::Cell<bool>);

impl Departing {
    pub fn set(o: &smithay::output::Output, gone: bool) {
        o.user_data().insert_if_missing(|| Departing(std::cell::Cell::new(false)));
        if let Some(d) = o.user_data().get::<Departing>() {
            d.0.set(gone);
        }
    }

    pub fn is(o: &smithay::output::Output) -> bool {
        o.user_data().get::<Departing>().is_some_and(|d| d.0.get())
    }
}
