//! The compositor's own drawing: title bars, the secure prompt, the window
//! switcher and the lock screen.
//!
//! They are Slint components, the same toolkit and Fluent look as the
//! desktop programs, drawn with Slint's software renderer into memory
//! buffers that are composed like any window. Slint never runs an event loop
//! here: the compositor passes input in, calls `tick()` once per pass of its
//! own loop (timers, animations) and draws what changed when it repaints.

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                Kind,
            },
            ImportMem, Renderer,
        },
    },
    utils::{Buffer, Physical, Point, Rectangle, Transform},
};
use slint::platform::software_renderer::{PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer, TargetPixel};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{LogicalSize, PhysicalSize, PlatformError};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

slint::include_modules!();

pub mod keys;
pub mod settings;

thread_local! {
    /// The adapter made for the component being created (see `Ui::new`).
    static LAST: RefCell<Option<Rc<UiWindow>>> = const { RefCell::new(None) };
    /// Some component changed and wants drawing.
    static DIRTY: Cell<bool> = const { Cell::new(false) };
}

/// One pixel of a DRM ARGB8888 buffer in memory (B, G, R, A), premultiplied.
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

/// A Slint window that lives in a memory buffer.
pub struct UiWindow {
    window: slint::Window,
    renderer: SoftwareRenderer,
    size: Cell<(u32, u32)>,
    dirty: Cell<bool>,
    buffer: RefCell<MemoryRenderBuffer>,
    /// The buffer is new (or resized) and must be painted whole.
    fresh: Cell<bool>,
    /// On the accessibility bus (R14, transom-a11y), for the views that
    /// ask (Ui::accessible: not title bars).
    access: RefCell<Option<transom_a11y::Access>>,
}

impl transom_a11y::Host for UiWindow {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn renderer(&self) -> &dyn i_slint_core::renderer::Renderer {
        &self.renderer
    }
    /// The compositor's views have the keyboard while they show.
    fn has_focus(&self) -> bool {
        true
    }
    fn access(&self) -> &RefCell<Option<transom_a11y::Access>> {
        &self.access
    }
}

impl i_slint_core::window::WindowAdapterInternal for UiWindow {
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
}

impl WindowAdapter for UiWindow {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn size(&self) -> PhysicalSize {
        let (w, h) = self.size.get();
        PhysicalSize::new(w, h)
    }
    fn request_redraw(&self) {
        self.dirty.set(true);
        DIRTY.with(|d| d.set(true));
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    fn internal(&self, _: i_slint_core::InternalToken) -> Option<&dyn i_slint_core::window::WindowAdapterInternal> {
        Some(self)
    }
}

struct CompositorPlatform;

impl Platform for CompositorPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let w = Rc::new_cyclic(|weak: &Weak<UiWindow>| UiWindow {
            window: slint::Window::new(weak.clone() as Weak<dyn WindowAdapter>),
            renderer: SoftwareRenderer::new_with_repaint_buffer_type(RepaintBufferType::ReusedBuffer),
            size: Cell::new((1, 1)),
            dirty: Cell::new(true),
            buffer: RefCell::new(MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None)),
            fresh: Cell::new(true),
            access: RefCell::new(None),
        });
        LAST.with(|l| *l.borrow_mut() = Some(w.clone()));
        Ok(w)
    }
}

/// Sets Slint up for the compositor. Call once, before any component.
pub fn init() {
    if let Err(e) = slint::platform::set_platform(Box::new(CompositorPlatform)) {
        tracing::warn!("Slint: {e}");
    }
    settings::apply();
}

/// Runs Slint's timers and animations. Returns true if anything needs
/// repainting, and when the next timer is due.
pub fn tick() -> (bool, Option<std::time::Duration>) {
    slint::platform::update_timers_and_animations();
    let dirty = DIRTY.with(|d| d.replace(false));
    (dirty, slint::platform::duration_until_next_timer_update())
}

/// A component with its window and buffer.
pub struct Ui<C: slint::ComponentHandle> {
    pub component: C,
    win: Rc<UiWindow>,
}

/// Slint's show() keeps a strong reference to the component until hide():
/// without this every lock screen, secure prompt, Alt+Tab switcher and title
/// bar stayed in memory with its buffers once gone (a full-screen buffer per
/// lock: the compositor grew by 8 MB at a time, 2026-11-26).
impl<C: slint::ComponentHandle> Drop for Ui<C> {
    fn drop(&mut self) {
        let _ = self.component.hide();
    }
}

impl<C: slint::ComponentHandle> Ui<C> {
    pub fn new(make: impl FnOnce() -> Result<C, PlatformError>) -> Option<Ui<C>> {
        let component = make().map_err(|e| tracing::warn!("Slint component: {e}")).ok()?;
        let win = LAST.with(|l| l.borrow_mut().take())?;
        let _ = component.show();
        win.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        // It has the keyboard (the compositor sends it keys only while it shows).
        win.window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        Some(Ui { component, win })
    }

    /// Puts the view on the accessibility bus, so a screen reader reads it
    /// (R14): the sign-in and lock screens, the secure prompt, the snip
    /// bar, the switcher and the share picker.
    pub fn accessible(self) -> Self {
        let host: Rc<dyn transom_a11y::Host> = self.win.clone();
        let a = transom_a11y::Access::new(&host);
        *self.win.access.borrow_mut() = Some(a);
        self
    }

    pub fn size(&self) -> (u32, u32) {
        self.win.size.get()
    }

    pub fn set_size(&self, w: u32, h: u32) {
        let (w, h) = (w.max(1), h.max(1));
        if self.win.size.get() == (w, h) {
            return;
        }
        self.win.size.set((w, h));
        self.win.buffer.borrow_mut().render().resize((w as i32, h as i32));
        self.win.fresh.set(true);
        self.win.window.dispatch_event(WindowEvent::Resized { size: LogicalSize::new(w as f32, h as f32) });
        self.win.request_redraw();
    }

    /// Repaints the whole view at the next draw.
    pub fn touch(&self) {
        self.win.fresh.set(true);
        DIRTY.with(|d| d.set(true));
    }

    pub fn dispatch(&self, event: WindowEvent) {
        self.win.window.dispatch_event(event);
    }

    /// Paints what changed into the buffer.
    pub fn draw(&self) {
        if !self.win.dirty.replace(false) && !self.win.fresh.get() {
            return;
        }
        if self.win.fresh.replace(false) {
            // A new buffer: paint all of it.
            self.win.renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            self.win.renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        }
        let (w, h) = self.win.size.get();
        let mut buffer = self.win.buffer.borrow_mut();
        let mut ctx = buffer.render();
        let _ = ctx.draw(|mem: &mut [u8]| -> Result<Vec<Rectangle<i32, Buffer>>, ()> {
            if mem.len() < (w * h * 4) as usize {
                return Ok(Vec::new());
            }
            // Bgra is four plain bytes, so the byte buffer is a pixel buffer.
            let px: &mut [Bgra] = unsafe { std::slice::from_raw_parts_mut(mem.as_mut_ptr().cast::<Bgra>(), mem.len() / 4) };
            let region = self.win.renderer.render(px, w as usize);
            Ok(region.iter().map(|(p, s)| Rectangle::new((p.x, p.y).into(), (s.width as i32, s.height as i32).into())).collect())
        });
    }

    /// A render element at `location` (drawing first if needed).
    pub fn element<R>(&self, renderer: &mut R, location: Point<i32, Physical>, alpha: f32) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        self.draw();
        MemoryRenderBufferRenderElement::from_buffer(renderer, location.to_f64(), &self.win.buffer.borrow(), Some(alpha), None, None, Kind::Unspecified).ok()
    }
}

impl<C: slint::ComponentHandle> std::fmt::Debug for Ui<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui").field("size", &self.win.size.get()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::Key;

    fn key(u: &Ui<impl slint::ComponentHandle>, t: impl Into<slint::SharedString>) {
        let t: slint::SharedString = t.into();
        u.dispatch(WindowEvent::KeyPressed { text: t.clone() });
        u.dispatch(WindowEvent::KeyReleased { text: t });
    }

    // One test: Slint's platform is set once per process, on one thread.
    #[test]
    fn views_have_the_keyboard() {
        init();
        // The secure prompt: Enter approves for the live account.
        let p = Ui::new(PromptScreen::new).unwrap();
        p.component.set_kind("live".into());
        p.set_size(1280, 800);
        p.component.invoke_take_keys();
        let hit = Rc::new(Cell::new(0));
        let h = hit.clone();
        p.component.on_approve(move || h.set(h.get() + 1));
        key(&p, Key::Return);
        assert_eq!(hit.get(), 1, "Enter didn't approve the prompt");
        // gone means gone: the window and its buffer are freed
        let left = Rc::downgrade(&p.win);
        drop(p);
        assert!(left.upgrade().is_none(), "a closed view stayed in memory (Slint kept it shown)");

        // The lock screen: a key lifts the curtain, then typing fills the
        // password and Enter submits.
        let s = Ui::new(SignInScreen::new).unwrap();
        s.component.set_mode("lock".into());
        s.component.set_needs_password(true);
        s.set_size(1280, 800);
        s.component.invoke_take_keys();
        let sub = Rc::new(Cell::new(0));
        let h = sub.clone();
        s.component.on_submit(move || h.set(h.get() + 1));
        key(&s, Key::Return);
        assert!(!s.component.get_curtain(), "a key didn't lift the curtain");
        for c in ["p", "w"] {
            key(&s, c);
        }
        assert_eq!(s.component.get_password(), "pw", "typing didn't reach the password box");
        key(&s, Key::Return);
        assert_eq!(sub.get(), 1, "Enter didn't submit");
        let left = Rc::downgrade(&s.win);
        drop(s);
        assert!(left.upgrade().is_none(), "the lock screen stayed in memory once gone");

        // The sharing picker: keys do nothing until it is armed (half a
        // second after it opens); then Tab picks a card and Enter shares
        // it; Esc cancels at any time.
        let pk = Ui::new(SharePicker::new).unwrap();
        pk.set_size(1280, 800);
        pk.component.set_cards(slint::ModelRc::new(slint::VecModel::from(vec![
            ShareCard { title: "Screen 1".into(), x: 100.0, y: 100.0, w: 200.0, h: 140.0 },
            ShareCard { title: "Notepad".into(), x: 320.0, y: 100.0, w: 200.0, h: 140.0 },
        ])));
        pk.component.invoke_take_keys();
        let shared = Rc::new(Cell::new(-5));
        let h = shared.clone();
        pk.component.on_share(move |i| h.set(i));
        let cancelled = Rc::new(Cell::new(0));
        let h = cancelled.clone();
        pk.component.on_cancel(move || h.set(h.get() + 1));
        key(&pk, Key::Tab);
        key(&pk, Key::Return);
        assert_eq!(shared.get(), -5, "the picker took keys before it was armed");
        pk.component.set_armed(true);
        key(&pk, Key::Tab);
        key(&pk, Key::Tab);
        key(&pk, Key::Return);
        assert_eq!(shared.get(), 1, "Tab, Tab, Enter didn't share the second card");
        key(&pk, Key::Escape);
        assert_eq!(cancelled.get(), 1, "Esc didn't cancel the picker");
        let left = Rc::downgrade(&pk.win);
        drop(pk);
        assert!(left.upgrade().is_none(), "the picker stayed in memory once gone");

        // The snip view: Esc cancels; a drag in rectangle mode chooses.
        let sn = Ui::new(SnipScreen::new).unwrap();
        sn.set_size(1280, 800);
        sn.component.invoke_take_keys();
        let chosen = Rc::new(Cell::new((0.0f32, 0.0f32, 0.0f32, 0.0f32)));
        let h = chosen.clone();
        sn.component.on_chosen(move |x, y, w, h2| h.set((x, y, w, h2)));
        let cancelled = Rc::new(Cell::new(0));
        let h = cancelled.clone();
        sn.component.on_cancel(move || h.set(h.get() + 1));
        sn.component.set_armed(true);
        use slint::platform::PointerEventButton;
        use slint::LogicalPosition;
        let at = |x: f32, y: f32| LogicalPosition::new(x, y);
        sn.dispatch(WindowEvent::PointerMoved { position: at(300.0, 400.0) });
        sn.dispatch(WindowEvent::PointerPressed { position: at(300.0, 400.0), button: PointerEventButton::Left });
        sn.dispatch(WindowEvent::PointerMoved { position: at(200.0, 300.0) });
        sn.dispatch(WindowEvent::PointerReleased { position: at(200.0, 300.0), button: PointerEventButton::Left });
        assert_eq!(chosen.get(), (200.0, 300.0, 100.0, 100.0), "a drag up and left didn't choose its rectangle");
        key(&sn, Key::Escape);
        assert_eq!(cancelled.get(), 1, "Esc didn't cancel the snip view");
        let left = Rc::downgrade(&sn.win);
        drop(sn);
        assert!(left.upgrade().is_none(), "the snip view stayed in memory once gone");
    }
}
