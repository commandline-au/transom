//! The Wayland side: one connection per program, with the seat (keyboard,
//! pointer, clipboard) and the events that are passed on to Slint windows.

use crate::window;
use crate::keys;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, SharedString};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler, DragSource};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, WritePipe};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::LoopHandle;
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{wl_data_device, wl_data_device_manager, wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::cursor_shape::CursorShapeManager;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure};
use smithay_client_toolkit::shell::xdg::window::{Window as XdgWindow, WindowConfigure, WindowHandler};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_registry, registry_handlers};
use std::cell::RefCell;
use std::collections::HashMap;
use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1::{self, WpFractionalScaleV1}};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use std::io::{Read, Write};
use std::rc::Rc;

/// What windows need from the connection, outside the event handlers.
pub(crate) struct Globals {
    pub conn: Connection,
    pub qh: QueueHandle<Wl>,
    pub list: GlobalList,
    pub compositor: CompositorState,
    pub xdg: Option<XdgShell>,
    pub layer: Option<LayerShell>,
    pub fractional: Option<WpFractionalScaleManagerV1>,
    pub viewporter: Option<WpViewporter>,
    pub app_id: String,
}

thread_local! {
    pub(crate) static GLOBALS: RefCell<Option<Rc<Globals>>> = const { RefCell::new(None) };
    /// Clipboard text offered by other programs, read as soon as it is
    /// offered, because Slint asks for it synchronously.
    pub(crate) static CLIPBOARD_IN: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Text this program put on the clipboard, waiting to be offered.
    pub(crate) static CLIPBOARD_OUT: RefCell<Option<String>> = const { RefCell::new(None) };
    pub(crate) static SEAT: RefCell<Option<wl_seat::WlSeat>> = const { RefCell::new(None) };
}

/// The clipboard's text, for programs that handle copy and paste themselves
/// (Slint's text boxes do it on their own).
pub fn clipboard() -> Option<String> {
    CLIPBOARD_IN.with(|c| c.borrow().clone())
}

/// Puts text on the clipboard.
pub fn set_clipboard(text: &str) {
    CLIPBOARD_OUT.with(|c| *c.borrow_mut() = Some(text.to_string()));
}

/// The seat (for protocols that name one, such as activating a window).
pub fn seat() -> Option<wl_seat::WlSeat> {
    SEAT.with(|s| s.borrow().clone())
}

pub(crate) fn globals() -> Rc<Globals> {
    GLOBALS.with(|g| g.borrow().clone()).expect("transom_ui::init() was not called")
}

/// The Wayland event handlers' state. Programs see it only as the data
/// passed to their own event sources on the loop.
pub struct Wl {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    pub(crate) shm: Shm,
    cursor_shape: Option<CursorShapeManager>,
    data_manager: Option<DataDeviceManagerState>,
    pub(crate) loop_handle: LoopHandle<'static, Wl>,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    data_device: Option<DataDevice>,
    copy_source: Option<(CopyPasteSource, String)>,
    /// A drag of files this program started (crate::dnd), with the files.
    drag_source: Option<(DragSource, Vec<std::path::PathBuf>)>,
    /// Files being dragged over one of this program's windows.
    drag_in: Option<DragIn>,
    /// The serial of the last button press (a drag starts from it).
    press_serial: u32,
    /// Ask the program again where the dragged files would go, at the next
    /// loop turns: its own answer may depend on things that change only once
    /// its window has handled the move (Slint's change handlers): a drop
    /// straight after a move was refused with the target of the move before.
    drag_reask: u8,

    kb_focus: Option<wl_surface::WlSurface>,
    ptr_focus: Option<wl_surface::WlSurface>,
    ptr_pos: LogicalPosition,
    enter_serial: u32,
    /// Latest input serial (needed to set the clipboard).
    serial: u32,
    /// Text sent for each held key, so its release matches.
    held: HashMap<u32, SharedString>,
    applied_cursor: Option<Shape>,
}

impl Wl {
    pub(crate) fn new(globals: &GlobalList, qh: &QueueHandle<Wl>, loop_handle: LoopHandle<'static, Wl>) -> Result<Wl, String> {
        let seat = SeatState::new(globals, qh);
        let data_manager = DataDeviceManagerState::bind(globals, qh).ok();
        // The seat there at the start isn't announced as new (only ones
        // added later are), so it is noted here, with the clipboard's data
        // device for it, as new_seat does for later ones.
        let first = seat.seats().next();
        let data_device = match (&first, &data_manager) {
            (Some(s), Some(dm)) => Some(dm.get_data_device(qh, s)),
            _ => None,
        };
        if let Some(s) = first {
            SEAT.with(|x| *x.borrow_mut() = Some(s));
        }
        Ok(Wl {
            registry: RegistryState::new(globals),
            seat,
            output: OutputState::new(globals, qh),
            shm: Shm::bind(globals, qh).map_err(|e| format!("wl_shm: {e}"))?,
            cursor_shape: CursorShapeManager::bind(globals, qh).ok(),
            data_manager,
            loop_handle,
            keyboard: None,
            pointer: None,
            cursor_device: None,
            data_device,
            copy_source: None,
            drag_source: None,
            drag_in: None,
            press_serial: 0,
            drag_reask: 0,
            kb_focus: None,
            ptr_focus: None,
            ptr_pos: LogicalPosition::new(0.0, 0.0),
            enter_serial: 0,
            serial: 0,
            held: HashMap::new(),
            applied_cursor: None,
        })
    }

    /// Work the Slint side asked for while no Wayland state was at hand:
    /// clipboard offers and pointer shapes.
    pub(crate) fn sync(&mut self, qh: &QueueHandle<Wl>) {
        if let Some(text) = CLIPBOARD_OUT.with(|c| c.borrow_mut().take()) {
            if let (Some(dm), Some(dev)) = (&self.data_manager, &self.data_device) {
                let src = dm.create_copy_paste_source(qh, ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"]);
                src.set_selection(dev, self.serial);
                self.copy_source = Some((src, text.clone()));
                CLIPBOARD_IN.with(|c| *c.borrow_mut() = Some(text));
            }
        }
        if self.drag_reask > 0 {
            self.drag_reask -= 1;
            self.drag_over();
        }
        if let Some((w, paths)) = crate::dnd::OUT_REQUEST.with(|r| r.borrow_mut().take()) {
            if let (Some(dm), Some(dev), Some(surface)) = (&self.data_manager, &self.data_device, w.surface()) {
                use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
                let src = dm.create_drag_and_drop_source(qh, ["text/uri-list", "text/plain;charset=utf-8"], DndAction::Copy | DndAction::Move);
                src.start_drag(dev, &surface, None, self.press_serial);
                eprintln!("transom-ui: a drag of {} file(s) started", paths.len());
                self.drag_source = Some((src, paths));
            }
        }
        if let (Some(dev), Some(focus)) = (&self.cursor_device, &self.ptr_focus) {
            let shape = window::find(focus).map_or(Shape::Default, |w| w.cursor_shape());
            if self.applied_cursor != Some(shape) {
                dev.set_shape(self.enter_serial, shape);
                self.applied_cursor = Some(shape);
            }
        }
    }

    fn dispatch_key(&mut self, event: &KeyEvent, kind: KeyKind) {
        // Diagnosis (see the compositor's input handler): when the app saw
        // each key event.
        if std::path::Path::new("/run/transom-keylog").exists() {
            use std::io::Write;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/run/transom-keylog") {
                let k = match kind { KeyKind::Pressed => "pressed", KeyKind::Repeated => "repeated", KeyKind::Released => "released" };
                let _ = writeln!(f, "{now} app key {} {k} (event time {})", event.raw_code, event.time);
            }
        }
        let Some(focus) = self.kb_focus.clone() else { return };
        let Some(w) = window::find(&focus) else { return };
        let text = match kind {
            KeyKind::Released => self.held.remove(&event.raw_code).or_else(|| keys::text(event.keysym, None)),
            _ => {
                let t = keys::text(event.keysym, event.utf8.as_deref());
                if let Some(t) = &t {
                    self.held.insert(event.raw_code, t.clone());
                }
                t
            }
        };
        let Some(text) = text else { return };
        let ev = match kind {
            KeyKind::Pressed => WindowEvent::KeyPressed { text },
            KeyKind::Repeated => WindowEvent::KeyPressRepeated { text },
            KeyKind::Released => WindowEvent::KeyReleased { text },
        };
        w.dispatch(ev);
    }
}

#[derive(Clone, Copy)]
enum KeyKind {
    Pressed,
    Repeated,
    Released,
}

impl CompositorHandler for Wl {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(w) = window::find(surface) {
            w.frame_done();
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Wl {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.outputs_changed();
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.outputs_changed();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        OUTPUTS.with(|l| l.borrow_mut().retain(|(_, w)| *w != o));
        self.outputs_changed_except(Some(&o));
    }
}

/// A screen, as programs see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    /// The connector name, as displays.ini uses it (HDMI-A-1).
    pub name: String,
    /// Logical size (after scaling).
    pub size: (i32, i32),
}

thread_local! {
    static OUTPUTS: RefCell<Vec<(String, wl_output::WlOutput)>> = const { RefCell::new(Vec::new()) };
    static SCREENS: RefCell<Vec<Screen>> = const { RefCell::new(Vec::new()) };
    static ON_SCREENS: RefCell<Vec<Box<dyn Fn(&[Screen])>>> = const { RefCell::new(Vec::new()) };
}

/// The screens now connected.
pub fn screens() -> Vec<Screen> {
    SCREENS.with(|s| s.borrow().clone())
}

/// Calls `f` whenever a screen is connected, disconnected or changed.
pub fn on_screens_changed(f: impl Fn(&[Screen]) + 'static) {
    ON_SCREENS.with(|l| l.borrow_mut().push(Box::new(f)));
}

pub(crate) fn output_named(name: &str) -> Option<wl_output::WlOutput> {
    OUTPUTS.with(|l| l.borrow().iter().find(|(n, _)| n == name).map(|(_, o)| o.clone()))
}

impl Wl {
    fn outputs_changed(&mut self) {
        self.outputs_changed_except(None);
    }

    fn outputs_changed_except(&mut self, gone: Option<&wl_output::WlOutput>) {
        let mut list = Vec::new();
        let mut screens = Vec::new();
        for o in self.output.outputs() {
            if Some(&o) == gone {
                continue;
            }
            let Some(info) = self.output.info(&o) else { continue };
            let Some(name) = info.name.clone() else { continue };
            let size = info.logical_size.unwrap_or_else(|| info.modes.iter().find(|m| m.current).map_or((0, 0), |m| m.dimensions));
            screens.push(Screen { name: name.clone(), size });
            list.push((name, o));
        }
        screens.sort_by(|a, b| a.name.cmp(&b.name));
        OUTPUTS.with(|l| *l.borrow_mut() = list);
        let changed = SCREENS.with(|s| {
            let mut s = s.borrow_mut();
            let c = *s != screens;
            *s = screens.clone();
            c
        });
        if changed {
            ON_SCREENS.with(|l| {
                for f in l.borrow().iter() {
                    f(&screens);
                }
            });
        }
    }
}

impl WindowHandler for Wl {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &XdgWindow) {
        if let Some(w) = window::find(window.wl_surface()) {
            w.dispatch(WindowEvent::CloseRequested);
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &XdgWindow, configure: WindowConfigure, _: u32) {
        if let Some(w) = window::find(window.wl_surface()) {
            let size = (configure.new_size.0.map(|v| v.get()), configure.new_size.1.map(|v| v.get()));
            w.configured(size, Some(configure.is_activated()), configure.is_maximized());
        }
    }
}

impl LayerShellHandler for Wl {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(w) = window::find(layer.wl_surface()) {
            w.layer_closed();
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        if let Some(w) = window::find(layer.wl_surface()) {
            let (cw, ch) = configure.new_size;
            w.configured((Some(cw).filter(|v| *v > 0), Some(ch).filter(|v| *v > 0)), None, false);
        }
    }
}

impl SeatHandler for Wl {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        SEAT.with(|s| *s.borrow_mut() = Some(seat.clone()));
        if self.data_device.is_none() {
            if let Some(dm) = &self.data_manager {
                self.data_device = Some(dm.get_data_device(qh, &seat));
            }
        }
    }
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat.get_keyboard_with_repeat(qh, &seat, None, self.loop_handle.clone(), Box::new(|wl: &mut Wl, _, event| wl.dispatch_key(&event, KeyKind::Repeated))).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(p) = self.seat.get_pointer(qh, &seat) {
                self.cursor_device = self.cursor_shape.as_ref().map(|m| m.get_shape_device(&p, qh));
                self.pointer = Some(p);
            }
        }
        if self.data_device.is_none() {
            if let Some(dm) = &self.data_manager {
                self.data_device = Some(dm.get_data_device(qh, &seat));
            }
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(d) = self.cursor_device.take() {
                d.destroy();
            }
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for Wl {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, surface: &wl_surface::WlSurface, serial: u32, _: &[u32], _: &[Keysym]) {
        self.serial = serial;
        self.kb_focus = Some(surface.clone());
        if let Some(w) = window::find(surface) {
            w.keyboard_focus(true);
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, surface: &wl_surface::WlSurface, _: u32) {
        // Keys held when focus moves away are released, so Slint doesn't
        // think Ctrl is still down when the window comes back.
        if let Some(w) = window::find(surface) {
            for (_, text) in self.held.drain() {
                w.dispatch(WindowEvent::KeyReleased { text });
            }
            w.keyboard_focus(false);
        }
        self.held.clear();
        if self.kb_focus.as_ref() == Some(surface) {
            self.kb_focus = None;
        }
    }

    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, event: KeyEvent) {
        self.serial = serial;
        self.dispatch_key(&event, KeyKind::Pressed);
    }

    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.dispatch_key(&event, KeyKind::Repeated);
    }

    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.dispatch_key(&event, KeyKind::Released);
    }

    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: RawModifiers, _: u32) {}
}

impl PointerHandler for Wl {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for event in events {
            let Some(w) = window::find(&event.surface) else { continue };
            let pos = LogicalPosition::new(event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.ptr_focus = Some(event.surface.clone());
                    self.applied_cursor = None;
                    self.ptr_pos = pos;
                    w.dispatch(WindowEvent::PointerMoved { position: pos });
                }
                PointerEventKind::Leave { .. } => {
                    if self.ptr_focus.as_ref() == Some(&event.surface) {
                        self.ptr_focus = None;
                    }
                    w.dispatch(WindowEvent::PointerExited);
                }
                PointerEventKind::Motion { .. } => {
                    self.ptr_pos = pos;
                    w.dispatch(WindowEvent::PointerMoved { position: pos });
                }
                PointerEventKind::Press { button, serial, .. } => {
                    self.serial = serial;
                    self.press_serial = serial;
                    w.dispatch(WindowEvent::PointerPressed { position: self.ptr_pos, button: map_button(button) });
                }
                PointerEventKind::Release { button, serial, .. } => {
                    self.serial = serial;
                    w.dispatch(WindowEvent::PointerReleased { position: self.ptr_pos, button: map_button(button) });
                }
                PointerEventKind::Axis { horizontal, vertical, .. } => {
                    // Wayland's positive is down/right, Slint's is up/left.
                    // A wheel notch is 15 units; Slint scrolls about 60 px a line.
                    let dy = if vertical.value120 != 0 { -(vertical.value120 as f32) / 2.0 } else { -(vertical.absolute as f32) * 4.0 };
                    let dx = if horizontal.value120 != 0 { -(horizontal.value120 as f32) / 2.0 } else { -(horizontal.absolute as f32) * 4.0 };
                    w.dispatch(WindowEvent::PointerScrolled { position: self.ptr_pos, delta_x: dx, delta_y: dy });
                }
            }
        }
    }
}

fn map_button(code: u32) -> PointerEventButton {
    match code {
        0x110 => PointerEventButton::Left,
        0x111 => PointerEventButton::Right,
        0x112 => PointerEventButton::Middle,
        0x113 => PointerEventButton::Back,
        0x114 => PointerEventButton::Forward,
        _ => PointerEventButton::Other,
    }
}

impl ShmHandler for Wl {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

/// Files dragged over one of this program's windows (crate::dnd).
pub(crate) struct DragIn {
    window: Rc<window::WaylandWindow>,
    offer: DragOffer,
    /// The files, once read (at once for a drag of this program's own).
    paths: Option<Vec<std::path::PathBuf>>,
    pos: (f32, f32),
    /// Dropped before the list was read: the drop is handled when it is.
    dropped: bool,
}

impl Wl {
    /// Tells the program where the files are and passes its answer on.
    fn drag_over(&mut self) {
        let Some(d) = &self.drag_in else { return };
        let empty = Vec::new();
        let paths = d.paths.as_ref().unwrap_or(&empty);
        let action = crate::dnd::tell(crate::dnd::FileDrag::Over { window: d.window.slint_window(), paths, x: d.pos.0, y: d.pos.1 });
        Self::answer(&d.offer, action);
    }

    /// A move or a new drag: answered now, and again at the next loop turn.
    fn drag_moved(&mut self) {
        self.drag_over();
        // Twice: once after the change handlers, once after drawing.
        self.drag_reask = if self.drag_in.is_some() { 2 } else { 0 };
    }

    fn answer(offer: &DragOffer, action: crate::dnd::DropAction) {
        use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
        let a = match action {
            crate::dnd::DropAction::Copy => DndAction::Copy,
            crate::dnd::DropAction::Move => DndAction::Move,
            crate::dnd::DropAction::None => DndAction::empty(),
        };
        offer.accept_mime_type(offer.serial, (!a.is_empty()).then(|| "text/uri-list".to_string()));
        offer.set_actions(a, a);
    }

    /// The drop, once the list is known: the program does the work.
    fn drag_drop(&mut self) {
        let Some(d) = self.drag_in.take() else { return };
        let paths = d.paths.clone().unwrap_or_default();
        let action = crate::dnd::tell(crate::dnd::FileDrag::Dropped { window: d.window.slint_window(), paths: &paths, x: d.pos.0, y: d.pos.1 });
        eprintln!("transom-ui: {} file(s) dropped here: {action:?}", paths.len());
        if action != crate::dnd::DropAction::None {
            d.offer.finish();
        }
        d.offer.destroy();
    }

    /// The list of a drag from another program has been read.
    fn drag_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let dropped = match &mut self.drag_in {
            Some(d) => {
                d.paths = Some(paths);
                d.dropped
            }
            None => return,
        };
        if dropped {
            self.drag_drop();
        } else {
            self.drag_over();
        }
    }
}

impl DataDeviceHandler for Wl {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, data_device: &wl_data_device::WlDataDevice, x: f64, y: f64, surface: &wl_surface::WlSurface) {
        let Some(dev) = &self.data_device else { return };
        if dev.inner() != data_device {
            return;
        }
        let Some(offer) = dev.data().drag_offer() else { return };
        let Some(window) = window::find(surface) else {
            Self::answer(&offer, crate::dnd::DropAction::None);
            return;
        };
        // A drag this program started: its files are known (reading them
        // from itself through a pipe would be needless).
        let own = self.drag_source.as_ref().map(|(_, p)| p.clone());
        let uri_list = offer.with_mime_types(|m| m.iter().any(|t| t == "text/uri-list"));
        if own.is_none() && uri_list {
            if let Ok(pipe) = offer.receive("text/uri-list".into()) {
                let mut data = Vec::new();
                let _ = self.loop_handle.insert_source(pipe, move |_, f, wl: &mut Wl| {
                    let mut buf = [0u8; 8192];
                    loop {
                        match unsafe { f.get_mut() }.read(&mut buf) {
                            Ok(0) => {
                                wl.drag_paths(crate::dnd::parse_uri_list(&String::from_utf8_lossy(&data)));
                                return smithay_client_toolkit::reexports::calloop::PostAction::Remove;
                            }
                            Ok(n) if data.len() < 4 << 20 => data.extend_from_slice(&buf[..n]),
                            Ok(_) => return smithay_client_toolkit::reexports::calloop::PostAction::Remove,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return smithay_client_toolkit::reexports::calloop::PostAction::Continue,
                            Err(_) => return smithay_client_toolkit::reexports::calloop::PostAction::Remove,
                        }
                    }
                });
            }
        }
        let paths = own.or(if uri_list { None } else { Some(Vec::new()) });
        self.drag_in = Some(DragIn { window, offer, paths, pos: (x as f32, y as f32), dropped: false });
        self.drag_moved();
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {
        // A drop waiting for its list stays until the list is read.
        if self.drag_in.as_ref().is_some_and(|d| d.dropped) {
            return;
        }
        if let Some(d) = self.drag_in.take() {
            crate::dnd::tell(crate::dnd::FileDrag::Left { window: d.window.slint_window() });
            d.offer.destroy();
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice, x: f64, y: f64) {
        if let Some(d) = &mut self.drag_in {
            d.pos = (x as f32, y as f32);
        }
        self.drag_moved();
    }

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {
        let ready = match &mut self.drag_in {
            Some(d) => {
                d.dropped = d.paths.is_none();
                d.paths.is_some()
            }
            None => return,
        };
        if ready {
            self.drag_drop();
        }
    }

    /// Another program (or this one) put something on the clipboard: read
    /// its text now, on the loop, so a paste can be answered at once.
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, data_device: &wl_data_device::WlDataDevice) {
        let Some(dev) = &self.data_device else { return };
        if dev.inner() != data_device {
            return;
        }
        let Some(offer) = dev.data().selection_offer() else {
            CLIPBOARD_IN.with(|c| *c.borrow_mut() = None);
            return;
        };
        // Our own offer: the text is already known.
        if self.copy_source.is_some() {
            return;
        }
        let mime = offer.with_mime_types(|m| ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"].into_iter().find(|t| m.iter().any(|x| x == t)).map(String::from));
        let Some(mime) = mime else {
            CLIPBOARD_IN.with(|c| *c.borrow_mut() = None);
            return;
        };
        let Ok(pipe) = offer.receive(mime) else { return };
        let mut data = Vec::new();
        let _ = self.loop_handle.insert_source(pipe, move |_, f, _| {
            let mut buf = [0u8; 8192];
            loop {
                match unsafe { f.get_mut() }.read(&mut buf) {
                    Ok(0) => {
                        CLIPBOARD_IN.with(|c| *c.borrow_mut() = Some(String::from_utf8_lossy(&data).into_owned()));
                        return smithay_client_toolkit::reexports::calloop::PostAction::Remove;
                    }
                    Ok(n) if data.len() < 16 << 20 => data.extend_from_slice(&buf[..n]),
                    Ok(_) => return smithay_client_toolkit::reexports::calloop::PostAction::Remove,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return smithay_client_toolkit::reexports::calloop::PostAction::Continue,
                    Err(_) => return smithay_client_toolkit::reexports::calloop::PostAction::Remove,
                }
            }
        });
    }
}

impl DataOfferHandler for Wl {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
}

impl DataSourceHandler for Wl {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &wl_data_source::WlDataSource, mime: String, pipe: WritePipe) {
        if let Some((s, paths)) = &self.drag_source {
            if s.inner() == source {
                // Written from a thread: the reader may be this program's
                // own loop, which a full pipe would otherwise block.
                let text = if mime == "text/uri-list" { crate::dnd::uri_list(paths) } else { paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n") };
                let mut f = std::fs::File::from(std::os::fd::OwnedFd::from(pipe));
                std::thread::spawn(move || {
                    let _ = f.write_all(text.as_bytes());
                });
                return;
            }
        }
        if let Some((s, text)) = &self.copy_source {
            if s.inner() == source {
                let mut f = std::fs::File::from(std::os::fd::OwnedFd::from(pipe));
                let _ = f.write_all(text.as_bytes());
            }
        }
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &wl_data_source::WlDataSource) {
        if self.copy_source.as_ref().is_some_and(|(s, _)| s.inner() == source) {
            self.copy_source = None;
        }
        if self.drag_source.as_ref().is_some_and(|(s, _)| s.inner() == source) {
            self.drag_source = None;
            eprintln!("transom-ui: the drag ended without a drop");
            crate::dnd::tell(crate::dnd::FileDrag::Ended);
        }
        source.destroy();
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource) {}
    /// The program dropped on has done its work (it moves or copies the
    /// files itself; nothing is deleted here).
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &wl_data_source::WlDataSource) {
        if self.drag_source.as_ref().is_some_and(|(s, _)| s.inner() == source) {
            self.drag_source = None;
            crate::dnd::tell(crate::dnd::FileDrag::Ended);
        }
        source.destroy();
    }
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: wl_data_device_manager::DndAction) {}
}

impl ProvidesRegistryState for Wl {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Wl);
smithay_client_toolkit::delegate_dispatch2!(Wl);


// Fractional scaling: the compositor says each surface's scale (in 120ths).
impl smithay_client_toolkit::reexports::client::Dispatch<WpFractionalScaleManagerV1, ()> for Wl {
    fn event(_: &mut Self, _: &WpFractionalScaleManagerV1, _: <WpFractionalScaleManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl smithay_client_toolkit::reexports::client::Dispatch<WpViewporter, ()> for Wl {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl smithay_client_toolkit::reexports::client::Dispatch<WpViewport, ()> for Wl {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl smithay_client_toolkit::reexports::client::Dispatch<WpFractionalScaleV1, wl_surface::WlSurface> for Wl {
    fn event(_: &mut Self, _: &WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, surface: &wl_surface::WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if let Some(w) = crate::window::find(surface) {
                w.set_scale(scale as f32 / 120.0);
            }
        }
    }
}
