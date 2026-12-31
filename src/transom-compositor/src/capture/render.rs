//! Filling capture buffers (docs/screen-sharing.md, "Capture in the
//! compositor").
//!
//! After a screen is repainted, each session showing that screen (or a
//! window on it) with a frame waiting is checked for damage since its last
//! frame; with some (or for a first frame) the elements are drawn again
//! into the client's buffer: straight into a dmabuf on the GPU, or into a
//! renderbuffer read back into shm. Nothing changes on screen, nothing is
//! drawn: an idle desktop costs a capture nothing. A session never gets
//! more than one frame per repaint of its screen; the portal paces it
//! further (its stream's frame rate).
//!
//! The elements are the screen's windows (and the pointer when the client
//! asked for cursors), never the compositor's own views: the secure prompt
//! and the lock and sign-in screens turn the whole picture black; the
//! picker, the snip view and the sharing border aren't drawn.
//!
//! Nothing is kept between frames but each session's damage tracker (a
//! list of element ids and their damage): the renderbuffer for shm and the
//! client's buffer are dropped once the frame is ready.

use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, Buffer as _, Fourcc},
        renderer::{
            damage::OutputDamageTracker,
            element::{AsRenderElements, Wrap},
            gles::GlesRenderbuffer,
            buffer_type, BufferType, Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer, Texture,
        },
    },
    desktop::{space::SpaceElement, Space},
    output::Output,
    reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_frame_v1::FailureReason,
    reexports::wayland_server::{protocol::wl_buffer::WlBuffer, Resource},
    utils::{Point, Rectangle, Scale, Size, Transform},
    wayland::{dmabuf::get_dmabuf, shm::with_buffer_contents_mut},
};

use super::geometry::{self, Picture, Rect};
use super::{CaptureState, FrameData, Target};
use crate::render::{CustomRenderElements, OutputRenderElements};
use crate::shell::{WindowElement, WindowRenderElement};

type Elements<R> = Vec<OutputRenderElements<R, WindowRenderElement<R>>>;

/// What renderers can capture with.
pub trait CaptureRenderer: Renderer + ImportAll + ImportMem + Bind<Dmabuf> + Offscreen<GlesRenderbuffer> + ExportMem {}
impl<T: Renderer + ImportAll + ImportMem + Bind<Dmabuf> + Offscreen<GlesRenderbuffer> + ExportMem> CaptureRenderer for T {}

/// Copies an ABGR8888 picture into a client's shm buffer (its own format
/// and stride). False if the buffer isn't shm, or has the wrong size or a
/// format not offered.
pub fn copy_picture_to_shm(p: &Picture, buffer: &WlBuffer) -> bool {
    with_buffer_contents_mut(buffer, |ptr, len, data| {
        if data.width as u32 != p.width || data.height as u32 != p.height {
            return false;
        }
        let Some(dst) = shm_slice(ptr, len, data.offset as usize) else { return false };
        geometry::write_rows(&p.pixels, p.stride as usize, p.width as usize, p.height as usize, u32::from(data.format), dst, data.stride as usize)
    })
    .unwrap_or(false)
}

fn shm_slice<'a>(ptr: *mut u8, len: usize, offset: usize) -> Option<&'a mut [u8]> {
    if offset > len {
        return None;
    }
    // The pool is the client's memory, mapped by smithay for this call.
    Some(unsafe { std::slice::from_raw_parts_mut(ptr.add(offset), len - offset) })
}

/// Reads a framebuffer back into a picture (ABGR8888, top row first).
fn read_back<R: CaptureRenderer>(renderer: &mut R, fb: &R::Framebuffer<'_>, size: Size<i32, smithay::utils::Buffer>) -> Result<Picture, String> {
    let mapping = renderer.copy_framebuffer(fb, Rectangle::from_size(size), Fourcc::Abgr8888).map_err(|e| format!("reading back: {e:?}"))?;
    let data = renderer.map_texture(&mapping).map_err(|e| format!("mapping: {e:?}"))?;
    let (w, h) = (size.w as u32, size.h as u32);
    // Rows come back top first, as on screen: smithay's GLES renderer
    // draws the top of the picture at the framebuffer's first row (its
    // projection turns GL's bottom-up rows round), so the read-back needs
    // no turning, whatever the mapping's `flipped()` says (always true for
    // GLES; turning by it put every screenshot and shm frame upside down,
    // seen in the VM, 2026-12-04).
    Picture::from_rows(w, h, w * 4, data).ok_or_else(|| "short read-back".into())
}

/// Draws `elements` into an offscreen buffer and reads it back.
/// A screen's windows and its wallpaper (background and bottom layers),
/// without the desktop's layers above windows (the taskbar, its menus,
/// notifications): a screenshot with Taskbar off (R13).
fn without_desktop_layers<R: CaptureRenderer>(renderer: &mut R, space: &Space<WindowElement>, output: &Output, scale: f64) -> Elements<R>
where
    R::TextureId: Texture + Clone + Send + 'static,
{
    use smithay::desktop::layer_map_for_output;
    use smithay::wayland::shell::wlr_layer::Layer;
    let Some(g) = space.output_geometry(output) else { return Vec::new() };
    let mut out: Elements<R> = space.render_elements_for_region(renderer, &g, scale, 1.0).into_iter().map(|e| OutputRenderElements::Window(Wrap::from(e))).collect();
    let map = layer_map_for_output(output);
    for layer in [Layer::Bottom, Layer::Background] {
        for l in map.layers_on(layer).rev() {
            let Some(geo) = map.layer_geometry(l) else { continue };
            let at: Point<i32, smithay::utils::Physical> = geo.loc.to_physical_precise_round(scale);
            out.extend(l.render_elements::<CustomRenderElements<R>>(renderer, at, Scale::from(scale), 1.0).into_iter().map(OutputRenderElements::Custom));
        }
    }
    out
}

pub fn render_to_picture<R: CaptureRenderer>(renderer: &mut R, size: (u32, u32), scale: f64, elements: &Elements<R>) -> Result<Picture, String>
where
    R::TextureId: Texture + Clone + Send + 'static,
{
    let bsize: Size<i32, smithay::utils::Buffer> = (size.0 as i32, size.1 as i32).into();
    let mut rb: GlesRenderbuffer = renderer.create_buffer(Fourcc::Abgr8888, bsize).map_err(|e| format!("offscreen buffer: {e:?}"))?;
    let mut fb = renderer.bind(&mut rb).map_err(|e| format!("binding: {e:?}"))?;
    let mut tracker = OutputDamageTracker::new((size.0 as i32, size.1 as i32), Scale::from(scale), Transform::Normal);
    let r = tracker.render_output(renderer, &mut fb, 0, elements, [0.0, 0.0, 0.0, 1.0]).map_err(|e| format!("drawing: {e:?}"))?;
    let _ = r.sync.wait();
    let mut p = read_back(renderer, &fb, bsize)?;
    p.make_opaque();
    Ok(p)
}

/// Fills one client buffer: a dmabuf drawn into on the GPU, or shm by way
/// of a renderbuffer.
fn fill_buffer<R: CaptureRenderer>(renderer: &mut R, buffer: &WlBuffer, size: (u32, u32), scale: f64, elements: &Elements<R>, dmabuf_formats: &[u32]) -> Result<(), FailureReason>
where
    R::TextureId: Texture + Clone + Send + 'static,
{
    match buffer_type(buffer) {
        Some(BufferType::Dma) => {
            let mut dmabuf = get_dmabuf(buffer).map_err(|_| FailureReason::BufferConstraints)?.clone();
            let ds = dmabuf.size();
            if ds.w as u32 != size.0 || ds.h as u32 != size.1 || !dmabuf_formats.contains(&(dmabuf.format().code as u32)) {
                return Err(FailureReason::BufferConstraints);
            }
            let mut fb = renderer.bind(&mut dmabuf).map_err(|e| {
                tracing::warn!("capture: binding the client's dmabuf: {e:?}");
                FailureReason::BufferConstraints
            })?;
            let mut tracker = OutputDamageTracker::new((size.0 as i32, size.1 as i32), Scale::from(scale), Transform::Normal);
            let r = tracker.render_output(renderer, &mut fb, 0, elements, [0.0, 0.0, 0.0, 1.0]).map_err(|e| {
                tracing::warn!("capture: drawing: {e:?}");
                FailureReason::Unknown
            })?;
            // The client hands the buffer on at once: it must be finished.
            // (Implicit fences would let this wait go; most Mesa drivers
            // attach them, not all.)
            let _ = r.sync.wait();
            Ok(())
        }
        Some(BufferType::Shm) => {
            let p = render_to_picture(renderer, size, scale, elements).map_err(|e| {
                tracing::warn!("capture: {e}");
                FailureReason::Unknown
            })?;
            if copy_picture_to_shm(&p, buffer) {
                Ok(())
            } else {
                Err(FailureReason::BufferConstraints)
            }
        }
        _ => Err(FailureReason::BufferConstraints),
    }
}

/// The elements of a window alone, its outline's corner at (0, 0) (what
/// lies outside the outline, its resize band or shadows, falls outside the
/// picture).
fn window_elements<R: CaptureRenderer>(renderer: &mut R, w: &WindowElement, scale: f64) -> Elements<R>
where
    R::TextureId: Texture + Clone + Send + 'static,
{
    let g = w.geometry();
    let loc: Point<i32, smithay::utils::Physical> = Point::<i32, smithay::utils::Logical>::from((-g.loc.x, -g.loc.y)).to_physical_precise_round(scale);
    let elems: Vec<WindowRenderElement<R>> = AsRenderElements::<R>::render_elements(w, renderer, loc, Scale::from(scale), 1.0);
    elems.into_iter().map(|e| OutputRenderElements::Window(Wrap::from(e))).collect()
}

/// The capture pass after `output` was repainted: fills the frames waiting
/// for it, and freezes it for a screenshot being taken. `pointer` gives
/// the pointer's elements on this screen (for sessions that asked for
/// cursors). `blackout`: the lock screen or secure prompt is up.
pub fn capture_pass<R, P>(cap: &mut CaptureState, renderer: &mut R, space: &Space<WindowElement>, output: &Output, blackout: bool, mut pointer: P)
where
    R: CaptureRenderer,
    R::TextureId: Texture + Clone + Send + 'static,
    P: FnMut(&mut R) -> Vec<CustomRenderElements<R>>,
{
    let scale = output.current_scale().fractional_scale();
    let dmabuf_formats: Vec<u32> = cap.dmabuf.as_ref().map(|d| d.formats.iter().map(|f| f.0).collect()).unwrap_or_default();

    // A screenshot being taken: this screen's picture, as it is now; with
    // the taskbar (the desktop's own layers above windows) unless the
    // person's snip bar says to leave it out (R13).
    let with_taskbar = cap.settings.taskbar;
    if let Some(f) = cap.freeze.as_mut() {
        if f.wants(output) {
            let picture = if blackout {
                Err("the lock screen or secure prompt is up".to_string())
            } else {
                let size = output.current_mode().map(|m| output.current_transform().transform_size(m.size)).unwrap_or_default();
                let elements: Elements<R> = if with_taskbar {
                    crate::render::output_elements_with(output, space, Vec::new(), &[], Vec::new(), renderer, false).0
                } else {
                    without_desktop_layers(renderer, space, output, scale)
                };
                render_to_picture(renderer, (size.w.max(1) as u32, size.h.max(1) as u32), scale, &elements)
            };
            match picture {
                Ok(p) => f.add(output, p),
                Err(e) => {
                    tracing::warn!("screenshot of {}: {e}", output.name());
                    f.failed = true;
                }
            }
        }
    }

    // Which sessions wait on this screen.
    let mut todo: Vec<(u32, Target)> = Vec::new();
    for s in cap.sessions.iter().filter(|s| s.frame.is_some() && !s.stopped) {
        let Some(l) = cap.live_of(s) else { continue };
        let here = match &l.target {
            Target::Output(o) => o == output,
            // A window is captured with the repaints of the screen it is
            // mostly on (the first smithay lists for it).
            Target::Window(w) => space.outputs_for_element(w).first() == Some(output),
            Target::Picture(_) => false,
        };
        if here {
            todo.push((s.id, l.target.clone()));
        }
    }

    for (id, target) in todo {
        let Some(s) = cap.sessions.iter_mut().find(|s| s.id == id) else { continue };
        let size = s.size;
        let elements: Elements<R> = if blackout {
            Vec::new()
        } else {
            match &target {
                Target::Output(o) => {
                    let top = if s.cursors { pointer(renderer) } else { Vec::new() };
                    crate::render::output_elements_with(o, space, top, &[], Vec::new(), renderer, false).0
                }
                Target::Window(w) => window_elements(renderer, w, scale),
                Target::Picture(_) => continue,
            }
        };
        // Damage since the last frame; none (and not a first frame): wait.
        let tracker = s.damage.get_or_insert_with(|| OutputDamageTracker::new((size.0 as i32, size.1 as i32), Scale::from(scale), Transform::Normal));
        let damage: Vec<Rect> = match tracker.damage_output(1, &elements) {
            Ok((Some(d), _)) => d.iter().map(|r| Rect::new(r.loc.x, r.loc.y, r.size.w, r.size.h)).collect(),
            _ => Vec::new(),
        };
        let first = !s.delivered;
        if damage.is_empty() && !first {
            continue;
        }
        let frame = s.frame.take().unwrap();
        let Some(buffer) = frame.data::<FrameData>().and_then(|d| d.buffer()) else {
            frame.failed(FailureReason::Unknown);
            continue;
        };
        match fill_buffer(renderer, &buffer, size, scale, &elements, &dmabuf_formats) {
            Ok(()) => {
                let full = [Rect::new(0, 0, size.0 as i32, size.1 as i32)];
                super::frame_ready(&frame, if first { &full } else { &damage });
                s.delivered = true;
            }
            Err(reason) => frame.failed(reason),
        }
    }
}
