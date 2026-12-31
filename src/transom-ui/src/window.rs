//! Slint windows on Wayland surfaces: an xdg toplevel (an ordinary window,
//! with the compositor's title bar) or a layer surface (the shell's taskbar,
//! start menu and pop-ups).
//!
//! Drawing: Slint's software renderer paints only what changed. Each window
//! keeps two shared-memory buffers; before painting into one, the parts that
//! changed while it was with the compositor are copied over from the other,
//! so both stay complete without redrawing everything.

use crate::wl::{globals, Wl};
use i_slint_core::items::BuiltInMouseCursor;
use i_slint_core::window::WindowAdapterInternal;
use slint::platform::software_renderer::{PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer, TargetPixel};
use slint::platform::{Renderer, WindowAdapter, WindowEvent, WindowProperties};
use slint::{LogicalSize, PhysicalSize, PlatformError, WindowSize};
use smithay_client_toolkit::compositor::FrameCallbackData;
use smithay_client_toolkit::reexports::client::protocol::{wl_shm, wl_surface::WlSurface};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
pub use smithay_client_toolkit::shell::wlr_layer::{Anchor, Layer};
use smithay_client_toolkit::shell::wlr_layer::{KeyboardInteractivity, LayerSurface};
use smithay_client_toolkit::shell::xdg::window::{Window as XdgWindow, WindowDecorations};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// What kind of surface a Slint window gets.
#[derive(Clone, Debug)]
pub enum Role {
    /// An ordinary window.
    Window,
    /// A shell surface on the layer shell.
    Layer(LayerOptions),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardMode {
    /// Never takes the keyboard (the taskbar).
    None,
    /// Takes the keyboard while shown (the start menu).
    Exclusive,
    /// Takes the keyboard when clicked.
    OnDemand,
}

#[derive(Clone, Debug)]
pub struct LayerOptions {
    pub layer: Layer,
    pub anchor: Anchor,
    /// 0 in a direction stretches the surface between its anchors.
    pub size: (u32, u32),
    /// Space kept free of maximised windows (the taskbar's height).
    pub exclusive_zone: i32,
    /// Top, right, bottom, left.
    pub margin: (i32, i32, i32, i32),
    pub keyboard: KeyboardMode,
    pub namespace: String,
    /// The screen (connector name) to show on; None: the main screen.
    pub output: Option<String>,
}

impl Default for LayerOptions {
    fn default() -> Self {
        LayerOptions { layer: Layer::Top, anchor: Anchor::empty(), size: (0, 0), exclusive_zone: 0, margin: (0, 0, 0, 0), keyboard: KeyboardMode::None, namespace: "transom".into(), output: None }
    }
}

thread_local! {
    static NEXT_ROLE: RefCell<Option<Role>> = const { RefCell::new(None) };
    static WINDOWS: RefCell<Vec<Weak<WaylandWindow>>> = const { RefCell::new(Vec::new()) };
}

/// The role for the next Slint component created on this thread (by
/// `Component::new()`). Without it, components become ordinary windows.
pub fn next_role(role: Role) {
    NEXT_ROLE.with(|r| *r.borrow_mut() = Some(role));
}

/// Changes a layer surface's options (for example the start menu's size).
pub fn set_layer_options(window: &slint::Window, options: LayerOptions) {
    if let Some(w) = of(window) {
        w.set_layer_options(options);
    }
}

pub fn layer_options(window: &slint::Window) -> Option<LayerOptions> {
    let w = of(window)?;
    match &w.inner.borrow().role {
        Role::Layer(o) => Some(o.clone()),
        Role::Window => None,
    }
}

/// Whether the window is on screen as far as the compositor goes: false
/// once a layer surface has been closed by it (its screen went away), until
/// it is shown again.
pub fn has_surface(window: &slint::Window) -> bool {
    of(window).is_some_and(|w| w.inner.borrow().surf.is_some())
}

/// Draws the whole window at its next frame, not only what Slint found
/// changed. Slint 1.18's partial renderer sometimes misses a change: found
/// in R14 (and present in R13), a notification's new text left the
/// previous one's on screen when only its summary had changed before, and
/// glyphs reaching below a text's box (g, y) leave traces. For windows
/// whose whole content changes at once, such as a notification.
pub fn repaint_all(window: &slint::Window) {
    if let Some(w) = of(window) {
        let mut i = w.inner.borrow_mut();
        for b in &mut i.bufs {
            b.fresh = true;
        }
        i.needs_redraw = true;
    }
    window.request_redraw();
}

pub(crate) fn of(window: &slint::Window) -> Option<Rc<WaylandWindow>> {
    all().into_iter().find(|w| std::ptr::eq(&w.window, window))
}

pub(crate) fn all() -> Vec<Rc<WaylandWindow>> {
    WINDOWS.with(|ws| {
        let mut ws = ws.borrow_mut();
        ws.retain(|w| w.strong_count() > 0);
        ws.iter().filter_map(Weak::upgrade).collect()
    })
}

pub(crate) fn find(surface: &WlSurface) -> Option<Rc<WaylandWindow>> {
    all().into_iter().find(|w| w.surface().as_ref() == Some(surface))
}

/// One pixel as wl_shm's ARGB8888 lays it out in memory (little-endian),
/// with premultiplied alpha.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Bgra {
    b: u8,
    g: u8,
    r: u8,
    a: u8,
}

impl TargetPixel for Bgra {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let a = (255 - c.alpha) as u16;
        self.r = (self.r as u16 * a / 255) as u8 + c.red;
        self.g = (self.g as u16 * a / 255) as u8 + c.green;
        self.b = (self.b as u16 * a / 255) as u8 + c.blue;
        self.a = (self.a as u16 + c.alpha as u16 - (self.a as u16 * c.alpha as u16) / 255) as u8;
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Bgra { b, g, r, a: 255 }
    }
    fn background() -> Self {
        Bgra::default()
    }
}

enum Surf {
    Xdg(XdgWindow),
    Layer(LayerSurface),
}

impl Surf {
    fn wl_surface(&self) -> &WlSurface {
        match self {
            Surf::Xdg(w) => w.wl_surface(),
            Surf::Layer(l) => l.wl_surface(),
        }
    }
    fn commit(&self) {
        match self {
            Surf::Xdg(w) => w.commit(),
            Surf::Layer(l) => l.commit(),
        }
    }
}

struct Buf {
    buffer: Buffer,
    /// Parts drawn into the other buffer since this one was last drawn.
    missed: Vec<(i32, i32, i32, i32)>,
    fresh: bool,
}

struct Inner {
    role: Role,
    surf: Option<Surf>,
    configured: bool,
    size: (u32, u32),
    /// The size the program's layout asks for.
    preferred: (u32, u32),
    min: Option<(u32, u32)>,
    max: Option<(u32, u32)>,
    title: String,
    needs_redraw: bool,
    frame_pending: bool,
    maximized: bool,
    pool: Option<SlotPool>,
    bufs: Vec<Buf>,
    last: Option<usize>,
    /// The screen's scale (1.25 = 125%). Sizes above are logical; buffers
    /// are drawn this much larger and shown at the logical size.
    scale: f32,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
}

pub(crate) struct WaylandWindow {
    window: slint::Window,
    renderer: SoftwareRenderer,
    inner: RefCell<Inner>,
    cursor: Cell<Shape>,
    /// The window on the accessibility bus (R14, transom-a11y) while shown,
    /// whether it has the keyboard, and itself (to start that).
    access: RefCell<Option<transom_a11y::Access>>,
    focused: Cell<bool>,
    me: Weak<WaylandWindow>,
}

impl transom_a11y::Host for WaylandWindow {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn renderer(&self) -> &dyn i_slint_core::renderer::Renderer {
        &self.renderer
    }
    fn has_focus(&self) -> bool {
        self.focused.get()
    }
    fn access(&self) -> &RefCell<Option<transom_a11y::Access>> {
        &self.access
    }
}

impl WaylandWindow {
    pub(crate) fn new() -> Rc<WaylandWindow> {
        let role = NEXT_ROLE.with(|r| r.borrow_mut().take()).unwrap_or(Role::Window);
        let w = Rc::new_cyclic(|weak: &Weak<WaylandWindow>| WaylandWindow {
            window: slint::Window::new(weak.clone() as Weak<dyn WindowAdapter>),
            renderer: SoftwareRenderer::new_with_repaint_buffer_type(RepaintBufferType::ReusedBuffer),
            inner: RefCell::new(Inner {
                role,
                surf: None,
                configured: false,
                size: (0, 0),
                preferred: (0, 0),
                min: None,
                max: None,
                title: String::new(),
                needs_redraw: true,
                frame_pending: false,
                maximized: false,
                pool: None,
                bufs: Vec::new(),
                last: None,
                scale: 1.0,
                viewport: None,
                fractional: None,
            }),
            cursor: Cell::new(Shape::Default),
            access: RefCell::new(None),
            focused: Cell::new(false),
            me: weak.clone(),
        });
        WINDOWS.with(|ws| ws.borrow_mut().push(Rc::downgrade(&w)));
        w
    }

    pub(crate) fn slint_window(&self) -> &slint::Window {
        &self.window
    }

    pub(crate) fn surface(&self) -> Option<WlSurface> {
        self.inner.borrow().surf.as_ref().map(|s| s.wl_surface().clone())
    }

    pub(crate) fn cursor_shape(&self) -> Shape {
        self.cursor.get()
    }

    /// Passes an event to Slint. No borrow of the window is held, because
    /// Slint's handlers may call back into the window.
    pub(crate) fn dispatch(&self, event: WindowEvent) {
        let _ = self.window.dispatch_event_with_result(event);
    }

    /// The compositor's preferred scale for this window changed (it moved
    /// to another screen, or the screen's scale was changed).
    pub(crate) fn set_scale(&self, scale: f32) {
        {
            let mut i = self.inner.borrow_mut();
            if (i.scale - scale).abs() < 0.001 || i.viewport.is_none() {
                return;
            }
            i.scale = scale;
            i.bufs.clear();
            i.last = None;
            i.pool = None;
            i.needs_redraw = true;
        }
        self.dispatch(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        self.window.request_redraw();
    }

    fn physical(i: &Inner) -> (u32, u32) {
        ((i.size.0 as f32 * i.scale).round() as u32, (i.size.1 as f32 * i.scale).round() as u32)
    }

    pub(crate) fn frame_done(&self) {
        self.inner.borrow_mut().frame_pending = false;
    }

    pub(crate) fn keyboard_focus(&self, focused: bool) {
        self.focused.set(focused);
        self.dispatch(WindowEvent::WindowActiveChanged(focused));
        if let Ok(mut a) = self.access.try_borrow_mut() {
            if let Some(a) = a.as_mut() {
                a.focus_changed(focused);
            }
        }
    }

    pub(crate) fn layer_closed(&self) {
        self.destroy_surface();
        self.dispatch(WindowEvent::CloseRequested);
    }

    /// The compositor sized (or first showed) the surface.
    pub(crate) fn configured(&self, size: (Option<u32>, Option<u32>), _activated: Option<bool>, maximized: bool) {
        let new = {
            let mut i = self.inner.borrow_mut();
            let (pw, ph) = if i.preferred.0 > 0 && i.preferred.1 > 0 { i.preferred } else { (800, 600) };
            let (mut w, mut h) = (size.0.unwrap_or(pw), size.1.unwrap_or(ph));
            if let Some((mw, mh)) = i.min {
                w = w.max(mw);
                h = h.max(mh);
            }
            i.configured = true;
            i.maximized = maximized;
            i.needs_redraw = true;
            let changed = i.size != (w, h);
            i.size = (w, h);
            changed.then_some((w, h))
        };
        if let Some((w, h)) = new {
            self.dispatch(WindowEvent::Resized { size: LogicalSize::new(w as f32, h as f32) });
        }
    }

    fn create_surface(&self) -> Result<(), PlatformError> {
        let g = globals();
        let surface = g.compositor.create_surface(&g.qh);
        let mut i = self.inner.borrow_mut();
        let surf = match &i.role {
            Role::Window => {
                let xdg = g.xdg.as_ref().ok_or_else(|| PlatformError::Other("the compositor has no xdg_wm_base".into()))?;
                let w = xdg.create_window(surface, WindowDecorations::RequestServer, &g.qh);
                w.set_app_id(g.app_id.clone());
                w.set_title(i.title.clone());
                w.set_min_size(i.min);
                w.set_max_size(i.max);
                Surf::Xdg(w)
            }
            Role::Layer(o) => {
                let ls = g.layer.as_ref().ok_or_else(|| PlatformError::Other("the compositor has no layer shell".into()))?;
                let output = o.output.as_deref().and_then(crate::wl::output_named);
                let l = ls.create_layer_surface(&g.qh, surface, o.layer, Some(o.namespace.clone()), output.as_ref());
                apply_layer(&l, o);
                Surf::Layer(l)
            }
        };
        if let (Some(f), Some(v)) = (&g.fractional, &g.viewporter) {
            let ws = surf.wl_surface().clone();
            i.fractional = Some(f.get_fractional_scale(&ws, &g.qh, ws.clone()));
            i.viewport = Some(v.get_viewport(&ws, &g.qh, ()));
        }
        surf.commit();
        i.surf = Some(surf);
        i.configured = false;
        i.frame_pending = false;
        i.needs_redraw = true;
        Ok(())
    }

    fn destroy_surface(&self) {
        let mut i = self.inner.borrow_mut();
        i.bufs.clear();
        i.pool = None;
        i.last = None;
        if let Some(v) = i.viewport.take() {
            v.destroy();
        }
        if let Some(f) = i.fractional.take() {
            f.destroy();
        }
        i.surf = None;
        i.configured = false;
        // Shown again, the first configure always counts as a new size: the
        // window told Slint its preferred size meanwhile (set_visible).
        i.size = (0, 0);
    }

    fn set_layer_options(&self, o: LayerOptions) {
        let mut i = self.inner.borrow_mut();
        if let Some(Surf::Layer(l)) = &i.surf {
            apply_layer(l, &o);
            l.commit();
        }
        i.role = Role::Layer(o);
    }

    /// Draws the window if Slint asked for it and the compositor is ready.
    pub(crate) fn render(&self, wl: &mut Wl) {
        let (size, surface, mut pool, mut bufs, mut last, logical) = {
            let mut i = self.inner.borrow_mut();
            // A size of nothing, or one too large to be real (a negative
            // size wrapped round, as a menu placed off the screen once got),
            // isn't drawn: drawing it crashed the program.
            if !i.needs_redraw || i.frame_pending || !i.configured || i.surf.is_none() || i.size.0 == 0 || i.size.1 == 0 || i.size.0 > 16384 || i.size.1 > 16384 {
                return;
            }
            let s = i.surf.as_ref().unwrap().wl_surface().clone();
            if let Some(v) = &i.viewport {
                v.set_destination(i.size.0 as i32, i.size.1 as i32);
            }
            (Self::physical(&i), s, i.pool.take(), std::mem::take(&mut i.bufs), i.last, i.size)
        };
        // Slint's idea of the size must be the buffer's: drawing a window
        // larger than its buffer panics in Slint's renderer (R14: the shell
        // crashed showing a notification again after one had hidden).
        let cur = self.window.size();
        // (Only larger matters: Slint truncates where this rounds.)
        if cur.width > size.0 || cur.height > size.1 {
            self.dispatch(WindowEvent::Resized { size: LogicalSize::new(logical.0 as f32, logical.1 as f32) });
        }
        if pool.is_none() {
            pool = SlotPool::new((size.0 * size.1 * 8) as usize, &wl.shm).ok();
        }
        if let Some(p) = pool.as_mut() {
            if self.draw_into(p, &mut bufs, &mut last, size, &surface) {
                let mut i = self.inner.borrow_mut();
                i.needs_redraw = false;
                i.frame_pending = true;
            }
        }
        let mut i = self.inner.borrow_mut();
        if i.surf.is_some() {
            i.pool = pool;
            i.bufs = bufs;
            i.last = last;
        }
    }

    /// Paints into a free buffer and shows it. False if both buffers are
    /// still with the compositor (drawing waits for one to come back).
    fn draw_into(&self, pool: &mut SlotPool, bufs: &mut Vec<Buf>, last: &mut Option<usize>, size: (u32, u32), surface: &WlSurface) -> bool {
        let (w, h) = (size.0 as i32, size.1 as i32);
        let stride = w * 4;
        let before = bufs.len();
        bufs.retain(|b| b.buffer.height() == h && b.buffer.stride() == stride);
        if bufs.len() != before {
            *last = None;
        }
        let idx = match bufs.iter().position(|b| b.buffer.canvas(pool).is_some()) {
            Some(i) => i,
            None if bufs.len() < 2 => match pool.create_buffer(w, h, stride, wl_shm::Format::Argb8888) {
                Ok((buffer, _)) => {
                    bufs.push(Buf { buffer, missed: Vec::new(), fresh: true });
                    bufs.len() - 1
                }
                Err(_) => return false,
            },
            None => return false,
        };

        if bufs[idx].fresh {
            // Nothing in it yet: paint everything.
            self.renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            self.renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        } else if let Some(l) = last.filter(|l| *l != idx && *l < bufs.len()) {
            let missed = std::mem::take(&mut bufs[idx].missed);
            if !missed.is_empty() {
                let src = pool.raw_data_mut(&bufs[l].buffer.slot()).to_vec();
                if let Some(dst) = bufs[idx].buffer.canvas(pool) {
                    for (x, y, rw, rh) in missed {
                        let (x, rw) = (x.clamp(0, w), rw.min(w - x.clamp(0, w)));
                        for row in y.max(0)..(y + rh).min(h) {
                            let a = (row * stride + x * 4) as usize;
                            let b = a + (rw * 4) as usize;
                            if b <= src.len() && b <= dst.len() {
                                dst[a..b].copy_from_slice(&src[a..b]);
                            }
                        }
                    }
                }
            }
        }
        bufs[idx].missed.clear();

        let canvas = bufs[idx].buffer.canvas(pool).expect("buffer is free");
        // Bgra is four bytes with no padding, so the byte buffer is a pixel buffer.
        let pixels: &mut [Bgra] = unsafe { std::slice::from_raw_parts_mut(canvas.as_mut_ptr().cast::<Bgra>(), canvas.len() / 4) };
        let region = self.renderer.render(pixels, w as usize);
        let mut rects: Vec<(i32, i32, i32, i32)> = region.iter().map(|(p, s)| (p.x, p.y, s.width as i32, s.height as i32)).collect();
        if bufs[idx].fresh {
            rects = vec![(0, 0, w, h)];
            bufs[idx].fresh = false;
        }
        for (j, b) in bufs.iter_mut().enumerate() {
            if j != idx {
                b.missed.extend(rects.iter().copied());
                // A buffer left unused a long time (the compositor freed
                // the other at once each frame) gathered rectangles without
                // end: past a few dozen, the whole window instead.
                if b.missed.len() > 32 {
                    b.missed = vec![(0, 0, w, h)];
                }
            }
        }
        for (x, y, rw, rh) in &rects {
            surface.damage_buffer(*x, *y, *rw, *rh);
        }
        let g = globals();
        surface.frame(&g.qh, FrameCallbackData(surface.clone()));
        if bufs[idx].buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
        *last = Some(idx);
        true
    }
}

fn apply_layer(l: &LayerSurface, o: &LayerOptions) {
    l.set_layer(o.layer);
    l.set_anchor(o.anchor);
    l.set_size(o.size.0, o.size.1);
    l.set_exclusive_zone(o.exclusive_zone);
    l.set_margin(o.margin.0, o.margin.1, o.margin.2, o.margin.3);
    l.set_keyboard_interactivity(match o.keyboard {
        KeyboardMode::None => KeyboardInteractivity::None,
        KeyboardMode::Exclusive => KeyboardInteractivity::Exclusive,
        KeyboardMode::OnDemand => KeyboardInteractivity::OnDemand,
    });
}

impl WindowAdapter for WaylandWindow {
    fn window(&self) -> &slint::Window {
        &self.window
    }

    fn size(&self) -> PhysicalSize {
        let i = self.inner.borrow();
        let (w, h) = if i.configured { i.size } else if let Role::Layer(o) = &i.role { (o.size.0.max(i.preferred.0), o.size.1.max(i.preferred.1)) } else { i.preferred };
        PhysicalSize::new((w as f32 * i.scale).round() as u32, (h as f32 * i.scale).round() as u32)
    }

    fn set_size(&self, size: WindowSize) {
        let scale = self.inner.borrow().scale;
        let l = size.to_logical(scale);
        let s = PhysicalSize::new(l.width.round() as u32, l.height.round() as u32);
        let mut guard = self.inner.borrow_mut();
        let i = &mut *guard;
        i.preferred = (s.width, s.height);
        if let (Some(Surf::Layer(l)), Role::Layer(o)) = (&i.surf, &mut i.role) {
            o.size = (s.width, s.height);
            l.set_size(s.width, s.height);
            l.commit();
        }
    }

    fn set_visible(&self, visible: bool) -> Result<(), PlatformError> {
        let has = self.inner.borrow().surf.is_some();
        if visible && !has {
            let scale = self.inner.borrow().scale;
            self.dispatch(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            let s = self.size();
            if s.width > 0 && s.height > 0 {
                self.dispatch(WindowEvent::Resized { size: LogicalSize::new(s.width as f32 / scale, s.height as f32 / scale) });
            }
            self.create_surface()?;
            // On the accessibility bus (built only once a screen reader asks).
            if self.access.borrow().is_none() {
                if let Some(me) = self.me.upgrade() {
                    let host: Rc<dyn transom_a11y::Host> = me;
                    let a = transom_a11y::Access::new(&host);
                    *self.access.borrow_mut() = Some(a);
                }
            }
        } else if !visible && has {
            self.destroy_surface();
            let gone = self.access.borrow_mut().take();
            drop(gone);
        }
        Ok(())
    }

    fn request_redraw(&self) {
        self.inner.borrow_mut().needs_redraw = true;
    }

    fn renderer(&self) -> &dyn Renderer {
        &self.renderer
    }

    fn update_window_properties(&self, p: WindowProperties<'_>) {
        let c = p.layout_constraints();
        let title = p.title().to_string();
        let to_u = |s: LogicalSize| (s.width.ceil() as u32, s.height.ceil() as u32);
        let mut i = self.inner.borrow_mut();
        let min = c.min.map(to_u);
        let max = c.max.map(to_u).filter(|m| m.0 < 100_000 && m.1 < 100_000);
        if !i.configured {
            i.preferred = to_u(c.preferred);
        }
        let surf_changes = (i.title != title, i.min != min, i.max != max);
        i.title = title;
        i.min = min;
        i.max = max;
        if let Some(Surf::Xdg(w)) = &i.surf {
            if surf_changes.0 {
                w.set_title(i.title.clone());
            }
            if surf_changes.1 {
                w.set_min_size(i.min);
            }
            if surf_changes.2 {
                w.set_max_size(i.max);
            }
            if p.is_minimized() {
                w.set_minimized();
            }
            if p.is_maximized() != i.maximized {
                if p.is_maximized() { w.set_maximized() } else { w.unset_maximized() }
            }
        }
    }

    fn internal(&self, _: i_slint_core::InternalToken) -> Option<&dyn WindowAdapterInternal> {
        Some(self)
    }
}

impl WindowAdapterInternal for WaylandWindow {
    // The accessibility tree follows Slint's element trees and focus (R14).
    fn register_item_tree(&self, _: i_slint_core::item_tree::ItemTreeRefPin<'_>) {
        if let Ok(mut a) = self.access.try_borrow_mut() {
            if let Some(a) = a.as_mut() {
                a.reload_tree();
            }
        }
    }

    fn unregister_item_tree(&self, component: i_slint_core::item_tree::ItemTreeRef<'_>, _: &mut dyn Iterator<Item = std::pin::Pin<i_slint_core::items::ItemRef<'_>>>) {
        if let Ok(mut a) = self.access.try_borrow_mut() {
            if let Some(a) = a.as_mut() {
                a.unregister_item_tree(component);
            }
        }
    }

    fn handle_focus_change(&self, _old: Option<i_slint_core::items::ItemRc>, _new: Option<i_slint_core::items::ItemRc>) {
        if let Ok(mut a) = self.access.try_borrow_mut() {
            if let Some(a) = a.as_mut() {
                a.handle_focus_item_change();
            }
        }
    }

    fn set_mouse_cursor(&self, cursor: i_slint_core::cursor::MouseCursorInner) {
        let i_slint_core::cursor::MouseCursorInner::BuiltIn(c) = cursor else {
            self.cursor.set(Shape::Default);
            return;
        };
        self.cursor.set(match c {
            BuiltInMouseCursor::Help => Shape::Help,
            BuiltInMouseCursor::Pointer => Shape::Pointer,
            BuiltInMouseCursor::Progress => Shape::Progress,
            BuiltInMouseCursor::Wait => Shape::Wait,
            BuiltInMouseCursor::Crosshair => Shape::Crosshair,
            BuiltInMouseCursor::Text => Shape::Text,
            BuiltInMouseCursor::Alias => Shape::Alias,
            BuiltInMouseCursor::Copy => Shape::Copy,
            BuiltInMouseCursor::Move => Shape::Move,
            BuiltInMouseCursor::NoDrop => Shape::NoDrop,
            BuiltInMouseCursor::NotAllowed => Shape::NotAllowed,
            BuiltInMouseCursor::Grab => Shape::Grab,
            BuiltInMouseCursor::Grabbing => Shape::Grabbing,
            BuiltInMouseCursor::ColResize => Shape::ColResize,
            BuiltInMouseCursor::RowResize => Shape::RowResize,
            BuiltInMouseCursor::NResize => Shape::NResize,
            BuiltInMouseCursor::EResize => Shape::EResize,
            BuiltInMouseCursor::SResize => Shape::SResize,
            BuiltInMouseCursor::WResize => Shape::WResize,
            BuiltInMouseCursor::NeResize => Shape::NeResize,
            BuiltInMouseCursor::NwResize => Shape::NwResize,
            BuiltInMouseCursor::SeResize => Shape::SeResize,
            BuiltInMouseCursor::SwResize => Shape::SwResize,
            BuiltInMouseCursor::EwResize => Shape::EwResize,
            BuiltInMouseCursor::NsResize => Shape::NsResize,
            BuiltInMouseCursor::NeswResize => Shape::NeswResize,
            BuiltInMouseCursor::NwseResize => Shape::NwseResize,
            _ => Shape::Default,
        });
    }

}
