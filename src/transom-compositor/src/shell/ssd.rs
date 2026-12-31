//! Title bars drawn by the compositor, Windows 11 style, for windows that
//! leave their decorations to it (design 6). The bar is a Slint component
//! (ui/titlebar.slint); this works out what the pointer is doing.

use smithay::{
    backend::renderer::{
        element::{
            memory::MemoryRenderBufferRenderElement,
            solid::{SolidColorBuffer, SolidColorRenderElement},
            Kind,
        },
        ImportMem, Renderer,
    },
    desktop::WindowSurface,
    input::{pointer::ButtonEvent, Seat},
    utils::{Logical, Physical, Point, Scale, Serial},
    wayland::shell::xdg::XdgShellHandler,
};

use std::cell::{RefCell, RefMut};
use std::time::{Duration, Instant};

use crate::{state::Backend, ui, AnvilState};

use super::WindowElement;

pub struct WindowState {
    pub header_bar: HeaderBar,
}

/// Whether the compositor draws the window's title bar. Kept apart from
/// WindowState: the window's size (geometry) needs it, and asking for the
/// size while the title bar was handling a click (WindowState borrowed)
/// panicked the compositor: "RefCell already borrowed", ending the whole
/// desktop (the maintainer, closing Jalousie on the Dell M4700).
struct SsdFlag(std::cell::Cell<bool>);

pub const HEADER_BAR_HEIGHT: i32 = 32;
const BUTTON_WIDTH: f64 = 46.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const BTN_LEFT: u32 = 0x110;

pub struct HeaderBar {
    pub pointer_loc: Option<Point<f64, Logical>>,
    pub width: u32,
    pub active: bool,
    ui: Option<ui::Ui<ui::TitleBar>>,
    /// The caption button being pressed (1 minimise, 2 maximise, 3 close).
    pressed: i32,
    last_press: Option<Instant>,
    /// The 1-pixel border around the window.
    border: SolidColorBuffer,
    /// The X11 window whose icon the bar shows, once found; until then the
    /// tries so far and the last (a program may set it just after its
    /// window appears).
    icon_window: Option<u32>,
    icon_tries: (u8, Option<Instant>),
}

impl std::fmt::Debug for HeaderBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeaderBar").field("width", &self.width).finish()
    }
}

impl HeaderBar {
    fn new() -> HeaderBar {
        HeaderBar { pointer_loc: None, width: 0, active: false, ui: None, pressed: 0, last_press: None, border: SolidColorBuffer::default(), icon_window: None, icon_tries: (0, None) }
    }

    /// Which caption button a point is over (0 for none).
    fn button_at(&self, loc: Point<f64, Logical>, can_maximize: bool) -> i32 {
        let from_right = self.width as f64 - loc.x;
        if loc.y < 0.0 || loc.y >= HEADER_BAR_HEIGHT as f64 || from_right < 0.0 {
            return 0;
        }
        let n = (from_right / BUTTON_WIDTH) as i32;
        match (n, can_maximize) {
            (0, _) => 3,
            (1, true) => 2,
            (1, false) | (2, true) => 1,
            _ => 0,
        }
    }

    pub fn pointer_enter(&mut self, loc: Point<f64, Logical>) {
        self.pointer_loc = Some(loc);
    }

    pub fn pointer_leave(&mut self) {
        self.pointer_loc = None;
    }

    pub fn button<BackendData: Backend>(&mut self, seat: &Seat<AnvilState<BackendData>>, state: &mut AnvilState<BackendData>, window: &WindowElement, event: &ButtonEvent) {
        if event.button != BTN_LEFT {
            return;
        }
        let Some(loc) = self.pointer_loc else { return };
        let can_max = window.can_maximize();
        let over = self.button_at(loc, can_max);
        let pressed = event.state == smithay::backend::input::ButtonState::Pressed;
        if pressed {
            let edges = edges_at(window, loc);
            if !edges.is_empty() {
                let w = window.clone();
                let serial = event.serial;
                state.handle.insert_idle(move |data| data.start_resize(&w, edges, serial));
                return;
            }
            if over != 0 {
                self.pressed = over;
                return;
            }
            // Double-click on the bar maximises or restores, as on Windows.
            let now = Instant::now();
            if self.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                self.last_press = None;
                if can_max {
                    let w = window.clone();
                    state.handle.insert_idle(move |data| data.toggle_maximize(&w));
                }
                return;
            }
            self.last_press = Some(now);
            start_move(seat, state, window, event.serial);
        } else {
            let was = std::mem::take(&mut self.pressed);
            if was != 0 && was == over {
                act(state, window, was);
            }
        }
    }

    pub fn touch_down<BackendData: Backend>(&mut self, seat: &Seat<AnvilState<BackendData>>, state: &mut AnvilState<BackendData>, window: &WindowElement, serial: Serial) {
        let Some(loc) = self.pointer_loc else { return };
        self.pressed = self.button_at(loc, window.can_maximize());
        if self.pressed == 0 {
            start_move(seat, state, window, serial);
        }
    }

    pub fn touch_up<BackendData: Backend>(&mut self, _seat: &Seat<AnvilState<BackendData>>, state: &mut AnvilState<BackendData>, window: &WindowElement, _serial: Serial) {
        let Some(loc) = self.pointer_loc else { return };
        let was = std::mem::take(&mut self.pressed);
        if was != 0 && was == self.button_at(loc, window.can_maximize()) {
            act(state, window, was);
        }
    }

    /// Brings the bar up to date before drawing.
    pub fn redraw(&mut self, width: u32, window: &WindowElement) {
        self.width = width;
        if width == 0 {
            return;
        }
        if self.ui.is_none() {
            self.ui = ui::Ui::new(ui::TitleBar::new);
        }
        let can_max = window.can_maximize();
        let hover = self.pointer_loc.map_or(0, |l| self.button_at(l, can_max));
        let dark = ui::settings::dark();
        if let Some(u) = &self.ui {
            u.set_size(width, HEADER_BAR_HEIGHT as u32);
            let c = &u.component;
            let title = window.title();
            if c.get_caption() != title.as_str() {
                c.set_caption(title.into());
            }
            // An X11 window's own icon, beside its title (Windows 11's).
            if let Some(x) = window.0.x11_surface() {
                let id = x.window_id();
                // Read in the background: shown as soon as it's there; a
                // window with none yet is asked again, up to 5 times a second apart.
                if self.icon_window != Some(id) {
                    if let Some(i) = crate::shell::icons::get(id, 32) {
                        self.icon_window = Some(id);
                        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&i.rgba, i.width, i.height);
                        c.set_window_icon(slint::Image::from_rgba8(buf));
                    } else if self.icon_tries.0 < 5 && self.icon_tries.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                        crate::shell::icons::retry(id);
                        self.icon_tries = (self.icon_tries.0 + 1, Some(Instant::now()));
                    }
                }
            }
            c.set_active(self.active);
            c.set_max_state(window.is_maximized());
            c.set_can_maximize(can_max);
            c.set_dark(dark);
            c.set_hover(hover);
            c.set_pressed(if self.pressed == hover { self.pressed } else { 0 });
        }
        let border = if dark { [0.24, 0.24, 0.24, 1.0] } else { [0.0, 0.0, 0.0, 0.18] };
        self.border.update((1, 1), border);
    }

    pub fn title_element<R>(&self, renderer: &mut R, location: Point<i32, Physical>, alpha: f32) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        self.ui.as_ref()?.element(renderer, location, alpha)
    }

    /// The 1-pixel border around a window of this size (title bar included).
    pub fn border_elements(&self, location: Point<i32, Physical>, size: (i32, i32), scale: Scale<f64>, alpha: f32) -> Vec<SolidColorRenderElement> {
        let (w, h) = size;
        let colour = self.border.color();
        let rect = |x: i32, y: i32, rw: i32, rh: i32| {
            let b = SolidColorBuffer::new((rw, rh), colour);
            SolidColorRenderElement::from_buffer(&b, location + Point::from((x, y)), scale, alpha, Kind::Unspecified)
        };
        vec![rect(-1, -1, w + 2, 1), rect(-1, h, w + 2, 1), rect(-1, 0, 1, h), rect(w, 0, 1, h)]
    }
}

/// Which edges a point outside the frame is beside. Near a corner both.
pub fn edges_at(window: &WindowElement, loc: Point<f64, Logical>) -> super::ResizeEdge {
    use super::ResizeEdge;
    if window.is_maximized() {
        return ResizeEdge::NONE;
    }
    let frame = smithay::desktop::space::SpaceElement::geometry(window).size;
    let (w, h) = (frame.w as f64, frame.h as f64);
    const CORNER: f64 = 16.0;
    let mut e = ResizeEdge::NONE;
    let outside = loc.x < 0.0 || loc.y < 0.0 || loc.x >= w || loc.y >= h;
    if !outside {
        return e;
    }
    if loc.x < CORNER {
        e |= ResizeEdge::LEFT;
    } else if loc.x >= w - CORNER {
        e |= ResizeEdge::RIGHT;
    }
    if loc.y < CORNER {
        e |= ResizeEdge::TOP;
    } else if loc.y >= h - CORNER {
        e |= ResizeEdge::BOTTOM;
    }
    // Along an edge (not near a corner) only that edge counts.
    if loc.x >= 0.0 && loc.x < w && loc.y < 0.0 && !(loc.x < CORNER || loc.x >= w - CORNER) {
        e = ResizeEdge::TOP;
    }
    if loc.x >= 0.0 && loc.x < w && loc.y >= h && !(loc.x < CORNER || loc.x >= w - CORNER) {
        e = ResizeEdge::BOTTOM;
    }
    e
}

/// The pointer's shape over the title bar or the resize band.
pub fn edge_cursor(window: &WindowElement, loc: Point<f64, Logical>) -> smithay::input::pointer::CursorIcon {
    use super::ResizeEdge;
    use smithay::input::pointer::CursorIcon;
    let e = edges_at(window, loc);
    if e == ResizeEdge::TOP_LEFT || e == ResizeEdge::BOTTOM_RIGHT {
        CursorIcon::NwseResize
    } else if e == ResizeEdge::TOP_RIGHT || e == ResizeEdge::BOTTOM_LEFT {
        CursorIcon::NeswResize
    } else if e.intersects(ResizeEdge::LEFT | ResizeEdge::RIGHT) {
        CursorIcon::EwResize
    } else if e.intersects(ResizeEdge::TOP | ResizeEdge::BOTTOM) {
        CursorIcon::NsResize
    } else {
        CursorIcon::Default
    }
}

/// A caption button was clicked.
fn act<BackendData: Backend>(state: &mut AnvilState<BackendData>, window: &WindowElement, button: i32) {
    let w = window.clone();
    match button {
        1 => {
            state.handle.insert_idle(move |data| data.minimize(&w));
        }
        2 => {
            state.handle.insert_idle(move |data| data.toggle_maximize(&w));
        }
        _ => close(window),
    }
}

fn start_move<BackendData: Backend>(seat: &Seat<AnvilState<BackendData>>, state: &mut AnvilState<BackendData>, window: &WindowElement, serial: Serial) {
    match window.0.underlying_surface() {
        WindowSurface::Wayland(w) => {
            let seat = seat.clone();
            let toplevel = w.clone();
            state.handle.insert_idle(move |data| data.move_request_xdg(&toplevel, &seat, serial));
        }
        #[cfg(feature = "xwayland")]
        WindowSurface::X11(w) => {
            let window = w.clone();
            state.handle.insert_idle(move |data| data.move_request_x11(&window));
        }
    };
}

pub fn close(window: &WindowElement) {
    match window.0.underlying_surface() {
        WindowSurface::Wayland(w) => w.send_close(),
        #[cfg(feature = "xwayland")]
        WindowSurface::X11(w) => {
            let _ = w.close();
        }
    };
}

impl<BackendData: Backend> AnvilState<BackendData> {
    /// Maximises a window, or restores it if it is maximised.
    pub fn toggle_maximize(&mut self, window: &WindowElement) {
        let max = window.is_maximized();
        match window.0.underlying_surface() {
            WindowSurface::Wayland(w) => {
                if max {
                    self.unmaximize_request(w.clone())
                } else {
                    self.maximize_request(w.clone())
                }
            }
            #[cfg(feature = "xwayland")]
            WindowSurface::X11(w) => {
                let w = w.clone();
                if max {
                    self.unmaximize_request_x11(&w)
                } else {
                    self.maximize_request_x11(&w)
                }
            }
        }
    }
}

impl WindowElement {
    /// The title bar's state. Held only while the title bar itself is
    /// handled or drawn; nothing it calls may ask for it again.
    pub fn decoration_state(&self) -> RefMut<'_, WindowState> {
        self.user_data().insert_if_missing(|| RefCell::new(WindowState { header_bar: HeaderBar::new() }));
        self.user_data().get::<RefCell<WindowState>>().unwrap().borrow_mut()
    }

    /// Whether the compositor draws this window's title bar (safe to ask
    /// at any time, also while the title bar is handling a click).
    pub fn is_ssd(&self) -> bool {
        self.user_data().get::<SsdFlag>().is_some_and(|f| f.0.get())
    }

    pub fn set_ssd(&self, ssd: bool) {
        self.user_data().insert_if_missing(|| SsdFlag(std::cell::Cell::new(false)));
        self.user_data().get::<SsdFlag>().unwrap().0.set(ssd);
    }
}
