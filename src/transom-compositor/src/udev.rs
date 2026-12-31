use std::{
    collections::hash_map::HashMap,
    io,
    ops::Not,
    path::Path,
    sync::{atomic::Ordering, Mutex, Once},
    time::{Duration, Instant},
};

use crate::{
    drawing::*,
    render::*,
    shell::WindowElement,
    state::{take_presentation_feedback, update_primary_scanout_output, AnvilState, Backend},
};
use crate::{
    shell::WindowRenderElement,
    state::{DndIcon, SurfaceDmabufFeedback},
};
#[cfg(feature = "renderer_sync")]
use smithay::backend::drm::compositor::PrimaryPlaneElement;
#[cfg(feature = "egl")]
use smithay::backend::renderer::ImportEgl;
#[cfg(feature = "debug")]
use smithay::backend::renderer::{multigpu::MultiTexture, ImportMem};
use smithay::{
    backend::{
        allocator::{
            dmabuf::Dmabuf,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc, Modifier,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
            CreateDrmNodeError, DrmAccessError, DrmDevice, DrmDeviceFd, DrmError, DrmEvent, DrmEventMetadata,
            DrmEventTime, DrmNode, DrmSurface, GbmBufferedSurface, NodeType,
        },
        egl::{self, context::ContextPriority, EGLDevice, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            damage::Error as OutputDamageTrackerError,
            element::{memory::MemoryRenderBuffer, AsRenderElements, RenderElementStates},
            gles::GlesRenderer,
            multigpu::{gbm::GbmGlesBackend, GpuManager, MultiRenderer},
            DebugFlags, ImportDma, ImportMemWl,
        },
        session::{
            libseat::{self, LibSeatSession},
            Event as SessionEvent, Session,
        },
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
        SwapBuffersError,
    },
    delegate_dmabuf, delegate_drm_lease,
    desktop::{
        space::{Space, SurfaceTree},
        utils::OutputPresentationFeedback,
    },
    input::{
        keyboard::LedState,
        pointer::{CursorImageAttributes, CursorImageStatus},
    },
    output::{Mode as WlMode, Output, PhysicalProperties},
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            EventLoop, RegistrationToken,
        },
        drm::{
            control::{connector, crtc, Device, ModeTypeFlags},
            Device as _,
        },
        input::{DeviceCapability, Libinput},
        rustix::fs::OFlags,
        wayland_protocols::wp::{
            linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1,
            presentation_time::server::wp_presentation_feedback,
        },
        wayland_server::{backend::GlobalId, protocol::wl_surface, Display, DisplayHandle},
    },
    utils::{DeviceFd, IsAlive, Logical, Monotonic, Point, Scale, Time, Transform},
    wayland::{
        compositor,
        dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        drm_lease::{
            DrmLease, DrmLeaseBuilder, DrmLeaseHandler, DrmLeaseRequest, DrmLeaseState, LeaseRejected,
        },
        drm_syncobj::{supports_syncobj_eventfd, DrmSyncobjHandler, DrmSyncobjState},
        presentation::Refresh,
    },
};
use smithay_drm_extras::{
    drm_scanner::{DrmScanEvent, DrmScanner},
};
use tracing::{debug, error, info, trace, warn};

// we cannot simply pick the first supported format of the intersection of *all* formats, because:
// - we do not want something like Abgr4444, which looses color information, if something better is available
// - some formats might perform terribly
// - we might need some work-arounds, if one supports modifiers, but the other does not
//
// So lets just pick `ARGB2101010` (10-bit) or `ARGB8888` (8-bit) for now, they are widely supported.
const SUPPORTED_FORMATS: &[Fourcc] = &[
    Fourcc::Abgr2101010,
    Fourcc::Argb2101010,
    Fourcc::Abgr8888,
    Fourcc::Argb8888,
];
const SUPPORTED_FORMATS_8BIT_ONLY: &[Fourcc] = &[Fourcc::Abgr8888, Fourcc::Argb8888];

type UdevRenderer<'a> = MultiRenderer<
    'a,
    'a,
    GbmGlesBackend<GlesRenderer, DrmDeviceFd>,
    GbmGlesBackend<GlesRenderer, DrmDeviceFd>,
>;

#[derive(Debug, PartialEq)]
struct UdevOutputId {
    device_id: DrmNode,
    crtc: crtc::Handle,
}

pub struct UdevData {
    pub session: LibSeatSession,
    dh: DisplayHandle,
    dmabuf_state: Option<(DmabufState, DmabufGlobal)>,
    syncobj_state: Option<DrmSyncobjState>,
    primary_gpu: DrmNode,
    gpus: GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>,
    backends: HashMap<DrmNode, BackendData>,
    pointer_images: Vec<(xcursor::parser::Image, MemoryRenderBuffer)>,
    pointer_element: PointerElement,
    #[cfg(feature = "debug")]
    fps_texture: Option<MultiTexture>,
    pointer_image: crate::cursor::Cursor,
    /// Other pointer shapes from the theme, loaded when first shown.
    named_cursors: HashMap<String, Option<crate::cursor::Cursor>>,
    debug_flags: DebugFlags,
    keyboards: Vec<smithay::reexports::input::Device>,
    /// Touchpads and mice, which follow the user's touchpad and pointer
    /// speed settings as they change.
    touchpads: Vec<smithay::reexports::input::Device>,
    /// Screens whose connector went away a moment ago, kept as they were
    /// for SCREEN_GRACE in case the same screen comes back.
    departed: Vec<Departed>,
}

/// How long a screen that went away is kept, in case it comes back: many
/// monitors (HDMI ones especially) drop off for a second or two as they
/// wake from standby, after sleep or when the screen turns back on. Kept,
/// its Output and wl_output stay, so programs' windows and the desktop's
/// taskbar and wallpaper stay where they were; if it doesn't come back in
/// time, it is removed as before.
const SCREEN_GRACE: Duration = Duration::from_secs(5);

/// A screen whose connector went away, waiting out SCREEN_GRACE.
struct Departed {
    node: DrmNode,
    crtc: crtc::Handle,
    output: Output,
    global: Option<GlobalId>,
    timer: Option<RegistrationToken>,
}

/// Which monitor a screen is: a hash of its EDID (the monitor's own
/// description), so another monitor on the same connector isn't taken
/// for the one that went. None if the connector gives none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScreenEdid(Option<u64>);

fn edid_hash(dev: &impl Device, conn: connector::Handle) -> Option<u64> {
    let props = dev.get_properties(conn).ok()?;
    let (_, value) = props.into_iter().find(|(h, _)| dev.get_property(*h).is_ok_and(|i| i.name().to_str() == Ok("EDID")))?;
    if value == 0 {
        return None;
    }
    let blob = dev.get_property_blob(value).ok()?;
    if blob.is_empty() {
        return None;
    }
    // FNV-1a: telling monitors apart, not security.
    Some(blob.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)))
}

/// Whether a departed screen is the one now connected: the same GPU,
/// connector (name) and CRTC, and the same monitor (EDID), where known.
fn same_screen(d: (u64, crtc::Handle, &str, Option<u64>), now: (u64, crtc::Handle, &str, Option<u64>)) -> bool {
    d.0 == now.0 && d.1 == now.1 && d.2 == now.2 && (d.3.is_none() || now.3.is_none() || d.3 == now.3)
}

impl UdevData {
    pub fn set_debug_flags(&mut self, flags: DebugFlags) {
        if self.debug_flags != flags {
            self.debug_flags = flags;

            for (_, backend) in self.backends.iter_mut() {
                for (_, surface) in backend.surfaces.iter_mut() {
                    surface.drm_output.set_debug_flags(flags);
                }
            }
        }
    }

    pub fn debug_flags(&self) -> DebugFlags {
        self.debug_flags
    }
}

impl DmabufHandler for AnvilState<UdevData> {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.backend_data.dmabuf_state.as_mut().unwrap().0
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if self
            .backend_data
            .gpus
            .single_renderer(&self.backend_data.primary_gpu)
            .and_then(|mut renderer| renderer.import_dmabuf(&dmabuf, None))
            .is_ok()
        {
            dmabuf.set_node(self.backend_data.primary_gpu);
            let _ = notifier.successful::<AnvilState<UdevData>>();
        } else {
            notifier.failed();
        }
    }
}
delegate_dmabuf!(AnvilState<UdevData>);

impl Backend for UdevData {
    const HAS_RELATIVE_MOTION: bool = true;
    const HAS_GESTURES: bool = true;

    fn seat_name(&self) -> String {
        self.session.seat()
    }

    fn reset_buffers(&mut self, output: &Output) {
        if let Some(id) = output.user_data().get::<UdevOutputId>() {
            if let Some(gpu) = self.backends.get_mut(&id.device_id) {
                if let Some(surface) = gpu.surfaces.get_mut(&id.crtc) {
                    surface.drm_output.reset_buffers();
                }
            }
        }
    }

    fn early_import(&mut self, surface: &wl_surface::WlSurface) {
        if let Err(err) = self.gpus.early_import(self.primary_gpu, surface) {
            warn!("Early buffer import failed: {}", err);
        }
    }

    fn update_led_state(&mut self, led_state: LedState) {
        for keyboard in self.keyboards.iter_mut() {
            keyboard.led_update(led_state.into());
        }
    }

    fn set_mode(&mut self, output: &Output, wanted: Option<(u16, u16, u32)>) -> Option<WlMode> {
        let id = output.user_data().get::<UdevOutputId>()?;
        let device = self.backends.get_mut(&id.device_id)?;
        let surface = device.surfaces.get_mut(&id.crtc)?;
        let info = device.drm_output_manager.device().get_connector(surface.connector, false).ok()?;
        let modes = info.modes();
        let mode = *modes.get(pick_mode(modes, wanted))?;
        let wl_mode = WlMode::from(mode);
        if output.current_mode() == Some(wl_mode) {
            return None;
        }
        let render_node = device.render_node.unwrap_or(self.primary_gpu);
        let mut renderer = self.gpus.single_renderer(&render_node).ok()?;
        if let Err(err) = surface
            .drm_output
            .use_mode::<_, OutputRenderElements<UdevRenderer<'_>, WindowRenderElement<UdevRenderer<'_>>>>(mode, &mut renderer, &DrmOutputRenderElements::default())
        {
            warn!(output = output.name(), "the screen's new mode failed: {err}");
            return None;
        }
        output.set_preferred(WlMode::from(*modes.get(pick_mode(modes, None))?));
        Some(wl_mode)
    }

    fn set_night_light(&mut self, kelvin: Option<u32>) {
        use smithay::reexports::drm::control::Device as _;
        for device in self.backends.values() {
            let drm = device.drm_output_manager.device();
            for crtc in device.surfaces.keys() {
                let size = drm.get_crtc(*crtc).map(|c| c.gamma_length() as usize).unwrap_or(0);
                if size < 2 {
                    info!("night light: this screen's driver has no gamma ramps ({crtc:?})");
                    continue;
                }
                let (r, g, b) = crate::night::ramps(kelvin, size);
                if let Err(e) = drm.set_gamma(*crtc, &r, &g, &b) {
                    warn!("night light: setting the gamma ramps: {e}");
                }
            }
        }
    }

    fn set_screens_on(&mut self, on: bool) {
        // Off: each screen's display power goes off (DPMS) and nothing is
        // drawn; the next frame turns it back on (see render_surface).
        if !on {
            for device in self.backends.values_mut() {
                for surface in device.surfaces.values_mut() {
                    if let Err(e) = surface.drm_output.with_compositor(|c| c.clear()) {
                        warn!("turning a screen off: {e}");
                    }
                }
            }
        }
    }
}

pub fn run_udev(greeter: bool) {
    let mut event_loop = EventLoop::try_new().unwrap();
    let display = Display::new().unwrap();
    let mut display_handle = display.handle();

    /*
     * Initialize session
     */
    let (session, notifier) = match LibSeatSession::new() {
        Ok(ret) => ret,
        Err(err) => {
            error!("Could not initialize a session: {}", err);
            return;
        }
    };

    /*
     * Initialize the compositor
     */
    let mut primary_gpu = if let Ok(var) = std::env::var("TRANSOM_DRM_DEVICE") {
        DrmNode::from_path(var).expect("Invalid drm device path")
    } else {
        primary_gpu(session.seat())
            .unwrap()
            .and_then(|x| DrmNode::from_path(x).ok()?.node_with_type(NodeType::Render)?.ok())
            .unwrap_or_else(|| {
                all_gpus(session.seat())
                    .unwrap()
                    .into_iter()
                    .find_map(|x| DrmNode::from_path(x).ok())
                    .expect("No GPU!")
            })
    };
    info!("Using {} as primary gpu.", primary_gpu);

    let gpus = GpuManager::new(GbmGlesBackend::with_context_priority(ContextPriority::High)).unwrap();

    let data = UdevData {
        dh: display_handle.clone(),
        dmabuf_state: None,
        syncobj_state: None,
        session,
        primary_gpu,
        gpus,
        backends: HashMap::new(),
        pointer_image: crate::cursor::Cursor::load(),
        named_cursors: HashMap::new(),
        pointer_images: Vec::new(),
        pointer_element: PointerElement::default(),
        #[cfg(feature = "debug")]
        fps_texture: None,
        debug_flags: DebugFlags::empty(),
        keyboards: Vec::new(),
        touchpads: Vec::new(),
        departed: Vec::new(),
    };
    let mut state = AnvilState::init(display, event_loop.handle(), data, true);
    state.greeter = greeter;
    crate::ui::init();
    if greeter {
        // The sign-in screen's own message bus (transom-login gives it one,
        // R14): its views on the accessibility bus for the screen reader.
        state.start_session_bus();
        state.show_screen(crate::screens::ScreenKind::Greeter);
        // The screen reader from the start ([accessibility]
        // sign_in_screen_reader), or carried on from a sign-in screen.
        if std::env::var_os("TRANSOM_SCREEN_READER").is_some() {
            state.screen_reader_toggle(true);
        }
    } else {
        state.start_session();
    }
    // Screen off and sleep when idle, the lock before sleep (power.rs).
    state.start_power();
    // desktop.log, in memory, kept small (log_cap.rs).
    state.start_log_cap();
    // The user's light/dark choice, followed while running.
    if let Some(fd) = crate::ui::settings::watch() {
        use smithay::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
        use std::os::fd::AsFd;
        let _ = event_loop.handle().insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, fd, data| {
            crate::ui::settings::drain(fd.as_fd());
            // displays.ini is in the same folder.
            data.apply_display_settings();
            if crate::ui::settings::reload() {
                data.redraw();
            }
            data.night_update(false);
            let tp = crate::ui::settings::touchpad();
            for t in data.backend_data.touchpads.iter_mut() {
                touchpad_settings(t, tp);
            }
            Ok(PostAction::Continue)
        });
    }

    /*
     * Initialize the udev backend
     */
    let udev_backend = match UdevBackend::new(&state.seat_name) {
        Ok(ret) => ret,
        Err(err) => {
            error!(error = ?err, "Failed to initialize udev backend");
            return;
        }
    };

    /*
     * Initialize libinput backend
     */
    let mut libinput_context = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(
        state.backend_data.session.clone().into(),
    );
    libinput_context.udev_assign_seat(&state.seat_name).unwrap();
    let libinput_backend = LibinputInputBackend::new(libinput_context.clone());

    /*
     * Bind all our objects that get driven by the event loop
     */
    event_loop
        .handle()
        .insert_source(libinput_backend, move |mut event, _, data| {
            let dh = data.backend_data.dh.clone();
            if let InputEvent::DeviceAdded { device } = &mut event {
                // Touchpads: tapping clicks, as on Windows (libinput leaves
                // it off), unless the user switched it off; two-finger
                // scrolling and ignoring the pad while typing are libinput's
                // defaults already.
                // Mice too, for the pointer speed.
                if device.config_tap_finger_count() > 0 || device.config_accel_is_available() {
                    touchpad_settings(device, crate::ui::settings::touchpad());
                    data.backend_data.touchpads.push(device.clone());
                }
                if device.has_capability(DeviceCapability::Keyboard) {
                    if let Some(led_state) = data.seat.get_keyboard().map(|keyboard| keyboard.led_state()) {
                        device.led_update(led_state.into());
                    }
                    data.backend_data.keyboards.push(device.clone());
                }
            } else if let InputEvent::DeviceRemoved { ref device } = event {
                if device.has_capability(DeviceCapability::Keyboard) {
                    data.backend_data.keyboards.retain(|item| item != device);
                }
                data.backend_data.touchpads.retain(|item| item != device);
            }

            data.process_input_event(&dh, event)
        })
        .unwrap();

    event_loop
        .handle()
        .insert_source(notifier, move |event, &mut (), data| match event {
            SessionEvent::PauseSession => {
                libinput_context.suspend();
                info!("pausing session");

                for backend in data.backend_data.backends.values_mut() {
                    backend.drm_output_manager.pause();
                    backend.active_leases.clear();
                    if let Some(lease_global) = backend.leasing_global.as_mut() {
                        lease_global.suspend();
                    }
                }
            }
            SessionEvent::ActivateSession => {
                info!("resuming session");

                if let Err(err) = libinput_context.resume() {
                    error!("Failed to resume libinput context: {:?}", err);
                }
                for (node, backend) in data
                    .backend_data
                    .backends
                    .iter_mut()
                    .map(|(handle, backend)| (*handle, backend))
                {
                    // if we do not care about flicking (caused by modesetting) we could just
                    // pass true for disable connectors here. this would make sure our drm
                    // device is in a known state (all connectors and planes disabled).
                    // but for demonstration we choose a more optimistic path by leaving the
                    // state as is and assume it will just work. If this assumption fails
                    // we will try to reset the state when trying to queue a frame.
                    backend
                        .drm_output_manager
                        .activate(false)
                        .expect("failed to activate drm backend");
                    if let Some(lease_global) = backend.leasing_global.as_mut() {
                        lease_global.resume::<AnvilState<UdevData>>();
                    }
                    data.handle
                        .insert_idle(move |data| data.render(node, None, data.clock.now()));
                }
                // A text console may have reset the gamma ramps.
                data.handle.insert_idle(|data| data.night_update(true));
            }
        })
        .unwrap();

    // We try to initialize the primary node before others to make sure
    // any display only node can fall back to the primary node for rendering
    let primary_node = primary_gpu
        .node_with_type(NodeType::Primary)
        .and_then(|node| node.ok());
    let primary_device = udev_backend.device_list().find(|(device_id, _)| {
        primary_node
            .map(|primary_node| *device_id == primary_node.dev_id())
            .unwrap_or(false)
            || *device_id == primary_gpu.dev_id()
    });

    if let Some((device_id, path)) = primary_device {
        let node = DrmNode::from_dev_id(device_id).expect("failed to get primary node");
        state
            .device_added(node, path)
            .expect("failed to initialize primary node");
    }

    let primary_device_id = primary_device.map(|(device_id, _)| device_id);
    for (device_id, path) in udev_backend.device_list() {
        if Some(device_id) == primary_device_id {
            continue;
        }

        if let Err(err) = DrmNode::from_dev_id(device_id)
            .map_err(DeviceAddError::DrmNode)
            .and_then(|node| state.device_added(node, path))
        {
            error!("Skipping device {device_id}: {err}");
        }
    }
    // The GPU chosen as primary may have no driver that draws (QEMU's
    // virtio-vga without 3D, a GPU whose firmware is missing): its device then
    // draws in software on its display node, so that is the primary one.
    if state.backend_data.gpus.single_renderer(&primary_gpu).is_err() {
        if let Some(node) = state.backend_data.backends.values().find_map(|b| b.render_node) {
            warn!(?primary_gpu, ?node, "the primary GPU can't draw; drawing with the display's own node");
            primary_gpu = node;
            state.backend_data.primary_gpu = node;
        }
    }
    state.shm_state.update_formats(
        state
            .backend_data
            .gpus
            .single_renderer(&primary_gpu)
            .unwrap()
            .shm_formats(),
    );

    #[cfg_attr(not(feature = "egl"), allow(unused_mut))]
    let mut renderer = state.backend_data.gpus.single_renderer(&primary_gpu).unwrap();

    // What draws the desktop: the GPU's own driver, or software (llvmpipe)
    // when it has none. Kept for `transom gpus` and the hardware report.
    let gl_info = renderer.as_mut().with_context(|gl| unsafe {
        let get = |name| {
            let p = gl.GetString(name);
            if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p.cast()).to_string_lossy().into_owned() }
        };
        (get(smithay::backend::renderer::gles::ffi::RENDERER), get(smithay::backend::renderer::gles::ffi::VERSION))
    });
    if let Ok((gl_renderer, gl_version)) = gl_info {
        info!(renderer = %gl_renderer, version = %gl_version, "desktop renderer");
        if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
            let _ = std::fs::write(format!("{dir}/transom-renderer"), format!("{gl_renderer}\n{gl_version}\n{primary_gpu}\n"));
        }
    }

    #[cfg(feature = "debug")]
    {
        #[allow(deprecated)]
        let fps_image =
            image::io::Reader::with_format(std::io::Cursor::new(FPS_NUMBERS_PNG), image::ImageFormat::Png)
                .decode()
                .unwrap();
        let fps_texture = renderer
            .import_memory(
                &fps_image.to_rgba8(),
                Fourcc::Abgr8888,
                (fps_image.width() as i32, fps_image.height() as i32).into(),
                false,
            )
            .expect("Unable to upload FPS texture");

        for backend in state.backend_data.backends.values_mut() {
            for surface in backend.surfaces.values_mut() {
                surface.fps_element = Some(FpsElement::new(fps_texture.clone()));
            }
        }
        state.backend_data.fps_texture = Some(fps_texture);
    }

    #[cfg(feature = "egl")]
    {
        info!(?primary_gpu, "Trying to initialize EGL Hardware Acceleration",);
        match renderer.bind_wl_display(&display_handle) {
            Ok(_) => info!("EGL hardware-acceleration enabled"),
            Err(err) => info!(?err, "Failed to initialize EGL hardware-acceleration"),
        }
    }

    // init dmabuf support with format list from our primary gpu
    let dmabuf_formats = renderer.dmabuf_formats();
    let default_feedback = DmabufFeedbackBuilder::new(primary_gpu.dev_id(), dmabuf_formats)
        .build()
        .unwrap();
    let mut dmabuf_state = DmabufState::new();
    let global = dmabuf_state
        .create_global_with_default_feedback::<AnvilState<UdevData>>(&display_handle, &default_feedback);
    state.backend_data.dmabuf_state = Some((dmabuf_state, global));

    // Screen capture into dmabufs (capture/render.rs): the formats the
    // primary GPU can draw into, 8 bits per channel only (what PipeWire
    // consumers take).
    {
        use smithay::backend::renderer::Bind;
        let wanted = [Fourcc::Argb8888, Fourcc::Xrgb8888, Fourcc::Abgr8888, Fourcc::Xbgr8888];
        let formats = Bind::<smithay::backend::allocator::dmabuf::Dmabuf>::supported_formats(renderer.as_mut()).unwrap_or_default();
        let mut list: Vec<(u32, Vec<u64>)> = Vec::new();
        for f in formats.iter().filter(|f| wanted.contains(&f.code)) {
            let m: u64 = f.modifier.into();
            match list.iter_mut().find(|(c, _)| *c == f.code as u32) {
                Some((_, mods)) => mods.push(m),
                None => list.push((f.code as u32, vec![m])),
            }
        }
        info!(formats = list.len(), "screen capture into dmabufs");
        if !list.is_empty() {
            state.capture.dmabuf = Some(crate::capture::DmabufTarget { dev: primary_gpu.dev_id(), formats: list });
        }
    }

    let gpus = &mut state.backend_data.gpus;
    state
        .backend_data
        .backends
        .iter_mut()
        .for_each(|(node, backend_data)| {
            // Update the per drm surface dmabuf feedback
            backend_data.surfaces.values_mut().for_each(|surface_data| {
                surface_data.dmabuf_feedback = surface_data.dmabuf_feedback.take().or_else(|| {
                    surface_data.drm_output.with_compositor(|compositor| {
                        get_surface_dmabuf_feedback(
                            primary_gpu,
                            surface_data.render_node,
                            *node,
                            gpus,
                            compositor.surface(),
                        )
                    })
                });
            });
        });

    // Expose syncobj protocol if supported by primary GPU
    if let Some(primary_node) = state
        .backend_data
        .primary_gpu
        .node_with_type(NodeType::Primary)
        .and_then(|x| x.ok())
    {
        if let Some(backend) = state.backend_data.backends.get(&primary_node) {
            let import_device = backend.drm_output_manager.device().device_fd().clone();
            if supports_syncobj_eventfd(&import_device) {
                let syncobj_state =
                    DrmSyncobjState::new::<AnvilState<UdevData>>(&display_handle, import_device);
                state.backend_data.syncobj_state = Some(syncobj_state);
            }
        }
    }

    event_loop
        .handle()
        .insert_source(udev_backend, move |event, _, data| match event {
            UdevEvent::Added { device_id, path } => {
                if let Err(err) = DrmNode::from_dev_id(device_id)
                    .map_err(DeviceAddError::DrmNode)
                    .and_then(|node| data.device_added(node, &path))
                {
                    error!("Skipping device {device_id}: {err}");
                }
            }
            UdevEvent::Changed { device_id } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id) {
                    data.device_changed(node)
                }
            }
            UdevEvent::Removed { device_id } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id) {
                    data.device_removed(node)
                }
            }
        })
        .unwrap();

    /*
     * Start XWayland if supported
     */
    #[cfg(feature = "xwayland")]
    // The sign-in screen runs no programs, so it needs no X11.
    if !greeter {
        state.start_xwayland();
    }

    /*
     * And run our loop
     */

    // No timeout: with nothing happening the compositor sleeps (design 9,
    // no periodic wake-ups). Anything that changes the screen sets
    // needs_redraw; the outputs repaint once and go idle again.
    let mut windows = 0;
    // A fault in handling one event (a click, a program's request, a frame)
    // is logged and the desktop carries on: ending the compositor ends every
    // program in the session, and their unsaved work (the maintainer lost a copy
    // that way on the Dell M4700). Faults that keep coming (more than 5 in
    // 10 seconds) still end it, so the session starts afresh.
    let mut faults: std::collections::VecDeque<Instant> = std::collections::VecDeque::new();
    while state.running.load(Ordering::SeqCst) {
        // The whole pass is guarded: the work after the events (focus, the
        // window list, the prompt's and lock screen's timers) too.
        let pass = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), ()> {
            event_loop.dispatch(None, &mut state).map_err(|_| ())?;
            state.space.refresh();
            state.popups.cleanup();
            let now = state.space.elements().count();
            if now != windows {
                windows = now;
                state.needs_redraw = true;
            }
            state.after_dispatch();
            if std::mem::take(&mut state.needs_redraw) {
                state.schedule_redraw();
            }
            // A client that has gone away isn't the compositor's failure.
            let _ = display_handle.flush_clients();
            Ok(())
        }));
        match pass {
            Ok(Ok(())) => {}
            Ok(Err(())) => state.running.store(false, Ordering::SeqCst),
            Err(fault) => {
                let now = Instant::now();
                faults.push_back(now);
                while faults.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(10)) {
                    faults.pop_front();
                }
                if faults.len() > 5 {
                    error!("the compositor keeps failing: ending the session");
                    std::panic::resume_unwind(fault);
                }
                let what = fault.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| fault.downcast_ref::<String>().cloned()).unwrap_or_default();
                error!("an event's handling failed ({what}); the desktop carries on");
                state.needs_redraw = true;
            }
        }
    }
}

impl AnvilState<UdevData> {
    /// Repaints every idle output soon (outputs already repainting pick the
    /// change up on their next frame).
    pub fn schedule_redraw(&mut self) {
        for (node, device) in self.backend_data.backends.iter_mut() {
            for (crtc, surface) in device.surfaces.iter_mut() {
                if surface.pending {
                    continue;
                }
                surface.pending = true;
                let (node, crtc) = (*node, *crtc);
                // A timer, not insert_idle: this runs after the loop has
                // dispatched, and an idle callback would wait for the next
                // event (with no timeout, possibly for ever).
                let _ = self.handle.insert_source(Timer::immediate(), move |_, _, data| {
                    data.render(node, Some(crtc), data.clock.now());
                    TimeoutAction::Drop
                });
            }
        }
    }
}

impl DrmLeaseHandler for AnvilState<UdevData> {
    fn drm_lease_state(&mut self, node: DrmNode) -> &mut DrmLeaseState {
        self.backend_data
            .backends
            .get_mut(&node)
            .unwrap()
            .leasing_global
            .as_mut()
            .unwrap()
    }

    fn lease_request(
        &mut self,
        node: DrmNode,
        request: DrmLeaseRequest,
    ) -> Result<DrmLeaseBuilder, LeaseRejected> {
        let backend = self
            .backend_data
            .backends
            .get(&node)
            .ok_or(LeaseRejected::default())?;

        let drm_device = backend.drm_output_manager.device();
        let mut builder = DrmLeaseBuilder::new(drm_device);
        for conn in request.connectors {
            if let Some((_, crtc)) = backend
                .non_desktop_connectors
                .iter()
                .find(|(handle, _)| *handle == conn)
            {
                builder.add_connector(conn);
                builder.add_crtc(*crtc);
                let planes = drm_device.planes(crtc).map_err(LeaseRejected::with_cause)?;
                let (primary_plane, primary_plane_claim) = planes
                    .primary
                    .iter()
                    .find_map(|plane| {
                        drm_device
                            .claim_plane(plane.handle, *crtc)
                            .map(|claim| (plane, claim))
                    })
                    .ok_or_else(LeaseRejected::default)?;
                builder.add_plane(primary_plane.handle, primary_plane_claim);
                if let Some((cursor, claim)) = planes.cursor.iter().find_map(|plane| {
                    drm_device
                        .claim_plane(plane.handle, *crtc)
                        .map(|claim| (plane, claim))
                }) {
                    builder.add_plane(cursor.handle, claim);
                }
            } else {
                tracing::warn!(?conn, "Lease requested for desktop connector, denying request");
                return Err(LeaseRejected::default());
            }
        }

        Ok(builder)
    }

    fn new_active_lease(&mut self, node: DrmNode, lease: DrmLease) {
        let backend = self.backend_data.backends.get_mut(&node).unwrap();
        backend.active_leases.push(lease);
    }

    fn lease_destroyed(&mut self, node: DrmNode, lease: u32) {
        let backend = self.backend_data.backends.get_mut(&node).unwrap();
        backend.active_leases.retain(|l| l.id() != lease);
    }
}

delegate_drm_lease!(AnvilState<UdevData>);

impl DrmSyncobjHandler for AnvilState<UdevData> {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.backend_data.syncobj_state.as_mut()
    }
}
smithay::delegate_drm_syncobj!(AnvilState<UdevData>);

pub type RenderSurface = GbmBufferedSurface<GbmAllocator<DrmDeviceFd>, Option<OutputPresentationFeedback>>;

pub type GbmDrmCompositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmDevice<DrmDeviceFd>,
    Option<OutputPresentationFeedback>,
    DrmDeviceFd,
>;

struct SurfaceData {
    dh: DisplayHandle,
    device_id: DrmNode,
    render_node: Option<DrmNode>,
    global: Option<GlobalId>,
    drm_output: DrmOutput<
        GbmAllocator<DrmDeviceFd>,
        GbmFramebufferExporter<DrmDeviceFd>,
        Option<OutputPresentationFeedback>,
        DrmDeviceFd,
    >,
    disable_direct_scanout: bool,
    #[cfg(feature = "debug")]
    fps: fps_ticker::Fps,
    #[cfg(feature = "debug")]
    fps_element: Option<FpsElement<MultiTexture>>,
    dmabuf_feedback: Option<SurfaceDmabufFeedback>,
    last_presentation_time: Option<Time<Monotonic>>,
    vblank_throttle_timer: Option<RegistrationToken>,
    /// A repaint is scheduled or a frame is on its way to the screen. When
    /// false the output is idle and only redraws once something changes.
    pending: bool,
    connector: connector::Handle,
    /// displays.ini's variable refresh setting, and whether it is on now.
    vrr_mode: crate::displays::Vrr,
    vrr_on: bool,
    /// Device resets in a row after failed frames (DRM_RESETS_MAX at most).
    drm_resets: u32,
}

/// Failed frames in a row, each followed by a reset of the device's
/// state, before the compositor gives up on the output.
const DRM_RESETS_MAX: u32 = 10;

impl Drop for SurfaceData {
    fn drop(&mut self) {
        if let Some(global) = self.global.take() {
            self.dh.remove_global::<AnvilState<UdevData>>(global);
        }
    }
}

struct BackendData {
    surfaces: HashMap<crtc::Handle, SurfaceData>,
    non_desktop_connectors: Vec<(connector::Handle, crtc::Handle)>,
    leasing_global: Option<DrmLeaseState>,
    active_leases: Vec<DrmLease>,
    drm_output_manager: DrmOutputManager<
        GbmAllocator<DrmDeviceFd>,
        GbmFramebufferExporter<DrmDeviceFd>,
        Option<OutputPresentationFeedback>,
        DrmDeviceFd,
    >,
    drm_scanner: DrmScanner,
    render_node: Option<DrmNode>,
    registration_token: RegistrationToken,
}

#[derive(Debug, thiserror::Error)]
enum DeviceAddError {
    #[error("Failed to open device using libseat: {0}")]
    DeviceOpen(libseat::Error),
    #[error("Failed to initialize drm device: {0}")]
    DrmDevice(DrmError),
    #[error("Failed to initialize gbm device: {0}")]
    GbmDevice(std::io::Error),
    #[error("Failed to access drm node: {0}")]
    DrmNode(CreateDrmNodeError),
    #[error("Failed to add device to GpuManager: {0}")]
    AddNode(egl::Error),
    #[error("Primary GPU is missing")]
    PrimaryGpuMissing,
}

fn get_surface_dmabuf_feedback(
    primary_gpu: DrmNode,
    render_node: Option<DrmNode>,
    scanout_node: DrmNode,
    gpus: &mut GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>,
    surface: &DrmSurface,
) -> Option<SurfaceDmabufFeedback> {
    let primary_formats = gpus.single_renderer(&primary_gpu).ok()?.dmabuf_formats();
    let render_formats = if let Some(render_node) = render_node {
        gpus.single_renderer(&render_node).ok()?.dmabuf_formats()
    } else {
        FormatSet::default()
    };

    let all_render_formats = primary_formats
        .iter()
        .chain(render_formats.iter())
        .copied()
        .collect::<FormatSet>();

    let planes = surface.planes().clone();

    // We limit the scan-out tranche to formats we can also render from
    // so that there is always a fallback render path available in case
    // the supplied buffer can not be scanned out directly
    let planes_formats = surface
        .plane_info()
        .formats
        .iter()
        .copied()
        .chain(planes.overlay.into_iter().flat_map(|p| p.formats))
        .collect::<FormatSet>()
        .intersection(&all_render_formats)
        .copied()
        .collect::<FormatSet>();

    let builder = DmabufFeedbackBuilder::new(primary_gpu.dev_id(), primary_formats);
    let render_feedback = if let Some(render_node) = render_node {
        builder
            .clone()
            .add_preference_tranche(render_node.dev_id(), None, render_formats.clone())
            .build()
            .unwrap()
    } else {
        builder.clone().build().unwrap()
    };

    let scanout_feedback = builder
        .add_preference_tranche(
            surface.device_fd().dev_id().unwrap(),
            Some(zwp_linux_dmabuf_feedback_v1::TrancheFlags::Scanout),
            planes_formats,
        )
        .add_preference_tranche(scanout_node.dev_id(), None, render_formats)
        .build()
        .unwrap();

    Some(SurfaceDmabufFeedback {
        render_feedback,
        scanout_feedback,
    })
}

impl AnvilState<UdevData> {
    fn device_added(&mut self, node: DrmNode, path: &Path) -> Result<(), DeviceAddError> {
        // Try to open the device
        let fd = self
            .backend_data
            .session
            .open(
                path,
                OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            )
            .map_err(DeviceAddError::DeviceOpen)?;

        let fd = DrmDeviceFd::new(DeviceFd::from(fd));

        let (drm, notifier) = DrmDevice::new(fd.clone(), true).map_err(DeviceAddError::DrmDevice)?;
        let gbm = GbmDevice::new(fd).map_err(DeviceAddError::GbmDevice)?;

        let registration_token = self
            .handle
            .insert_source(
                notifier,
                move |event, metadata, data: &mut AnvilState<_>| match event {
                    DrmEvent::VBlank(crtc) => {
                        profiling::scope!("vblank", &format!("{crtc:?}"));
                        data.frame_finish(node, crtc, metadata);
                    }
                    DrmEvent::Error(error) => {
                        error!("{:?}", error);
                    }
                },
            )
            .unwrap();

        let mut try_initialize_gpu = || {
            let display = unsafe { EGLDisplay::new(gbm.clone()).map_err(DeviceAddError::AddNode)? };
            let egl_device = EGLDevice::device_for_display(&display).map_err(DeviceAddError::AddNode)?;

            // A display with no GPU driver behind it (QEMU's standard VGA,
            // simpledrm, a GPU whose firmware is missing) only has Mesa's
            // software renderer. anvil refused those; Transom draws with
            // them, slowly but usably (design 4.2).
            if egl_device.is_software() {
                warn!(?node, "no GPU driver for this display; drawing in software (llvmpipe)");
            }

            let render_node = egl_device.try_get_render_node().ok().flatten().unwrap_or(node);
            self.backend_data
                .gpus
                .as_mut()
                .add_node(render_node, gbm.clone())
                .map_err(DeviceAddError::AddNode)?;

            std::result::Result::<DrmNode, DeviceAddError>::Ok(render_node)
        };

        let render_node = try_initialize_gpu()
            .inspect_err(|err| {
                warn!(?err, "failed to initialize gpu");
            })
            .ok();

        let allocator = render_node
            .is_some()
            .then(|| GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT))
            .or_else(|| {
                self.backend_data
                    .backends
                    .get(&self.backend_data.primary_gpu)
                    .or_else(|| {
                        self.backend_data
                            .backends
                            .values()
                            .find(|backend| backend.render_node == Some(self.backend_data.primary_gpu))
                    })
                    .map(|backend| backend.drm_output_manager.allocator().clone())
            })
            .ok_or(DeviceAddError::PrimaryGpuMissing)?;

        let framebuffer_exporter = GbmFramebufferExporter::new(gbm.clone(), render_node);

        let color_formats = if std::env::var("TRANSOM_DISABLE_10BIT").is_ok() {
            SUPPORTED_FORMATS_8BIT_ONLY
        } else {
            SUPPORTED_FORMATS
        };
        let mut renderer = self
            .backend_data
            .gpus
            .single_renderer(&render_node.unwrap_or(self.backend_data.primary_gpu))
            .unwrap();
        let render_formats = renderer
            .as_mut()
            .egl_context()
            .dmabuf_render_formats()
            .iter()
            .filter(|format| render_node.is_some() || format.modifier == Modifier::Linear)
            .copied()
            .collect::<FormatSet>();

        let drm_output_manager = DrmOutputManager::new(
            drm,
            allocator,
            framebuffer_exporter,
            Some(gbm),
            color_formats.iter().copied(),
            render_formats,
        );

        self.backend_data.backends.insert(
            node,
            BackendData {
                registration_token,
                drm_output_manager,
                drm_scanner: DrmScanner::new(),
                non_desktop_connectors: Vec::new(),
                render_node,
                surfaces: HashMap::new(),
                leasing_global: DrmLeaseState::new::<AnvilState<UdevData>>(&self.display_handle, &node)
                    .inspect_err(|err| {
                        warn!(?err, "Failed to initialize drm lease global for: {}", node);
                    })
                    .ok(),
                active_leases: Vec::new(),
            },
        );

        self.device_changed(node);

        Ok(())
    }

    fn connector_connected(&mut self, node: DrmNode, connector: connector::Info, crtc: crtc::Handle) {
        let primary = self.backend_data.primary_gpu;
        let on_other_gpu = self.backend_data.backends.get(&node).is_some_and(|d| d.render_node != Some(primary))
            && self.backend_data.backends.values().any(|d| d.render_node == Some(primary));
        // Screens on a second GPU get its number, so names never clash
        // (two virtual GPUs both have a "Virtual-1").
        let output_name = if !on_other_gpu {
            format!("{}-{}", connector.interface().as_str(), connector.interface_id())
        } else {
            format!("{}-{}-gpu{}", connector.interface().as_str(), connector.interface_id(), node.minor())
        };
        // The same screen back within its grace (a monitor that dropped off
        // as it woke): its Output and wl_output are kept. Another monitor on
        // that connector: the old one goes now.
        let edid = self.backend_data.backends.get(&node).and_then(|d| edid_hash(d.drm_output_manager.device(), connector.handle()));
        let mut back = None;
        if let Some(i) = self.backend_data.departed.iter().position(|d| d.output.name() == output_name) {
            let d = &self.backend_data.departed[i];
            let was = d.output.user_data().get::<ScreenEdid>().and_then(|e| e.0);
            if same_screen((d.node.dev_id(), d.crtc, &output_name, was), (node.dev_id(), crtc, &output_name, edid)) {
                let d = self.backend_data.departed.remove(i);
                if let Some(t) = d.timer {
                    self.handle.remove(t);
                }
                info!(output = output_name, "the screen came back within its grace: kept as it was");
                crate::state::Departing::set(&d.output, false);
                back = Some(d);
            } else {
                self.screen_grace_over(&output_name);
            }
        }
        let device = if let Some(device) = self.backend_data.backends.get_mut(&node) {
            device
        } else {
            return;
        };

        let render_node = device.render_node.unwrap_or(self.backend_data.primary_gpu);
        let mut renderer = self.backend_data.gpus.single_renderer(&render_node).unwrap();

        info!(?crtc, "Trying to setup connector {}", output_name,);

        let drm_device = device.drm_output_manager.device();

        let non_desktop = drm_device
            .get_properties(connector.handle())
            .ok()
            .and_then(|props| {
                let (info, value) = props
                    .into_iter()
                    .filter_map(|(handle, value)| {
                        let info = drm_device.get_property(handle).ok()?;

                        Some((info, value))
                    })
                    .find(|(info, _)| info.name().to_str() == Ok("non-desktop"))?;

                info.value_type().convert_value(value).as_boolean()
            })
            .unwrap_or(false);

        // Monitor make and model from EDID need libdisplay-info 0.2, but Transom
        // ships 0.3; until that binding catches up, outputs are named by
        // connector only.
        let make = String::from("Unknown");
        let model = output_name.clone();

        if non_desktop {
            info!("Connector {} is non-desktop, setting up for leasing", output_name);
            device.non_desktop_connectors.push((connector.handle(), crtc));
            if let Some(lease_state) = device.leasing_global.as_mut() {
                lease_state.add_connector::<AnvilState<UdevData>>(
                    connector.handle(),
                    output_name,
                    format!("{} {}", make, model),
                );
            }
        } else {
            // The screen's own settings (displays.rs), else its preferred mode.
            let settings = crate::displays::Displays::load();
            let wanted = settings.screen(&output_name);
            let mode_id = pick_mode(connector.modes(), wanted.mode);
            let preferred = pick_mode(connector.modes(), None);
            let mode_list = crate::displays::ModeList::new(
                connector.modes().iter().map(|m| (m.size().0, m.size().1, m.vrefresh())),
                connector.modes().get(preferred).map(|m| (m.size().0, m.size().1, m.vrefresh())),
            );

            let drm_mode = connector.modes()[mode_id];
            let wl_mode = WlMode::from(drm_mode);

            let (phys_w, phys_h) = connector.size().unwrap_or((0, 0));
            let scale = wanted.scale.unwrap_or_else(|| crate::displays::auto_scale(wl_mode.size.w, phys_w as i32));
            let returned = back.is_some();
            let (output, global) = match back {
                // Back within its grace: the same Output where it was.
                Some(d) => {
                    let global = d.global.unwrap_or_else(|| d.output.create_global::<AnvilState<UdevData>>(&self.display_handle));
                    (d.output, global)
                }
                None => {
                    let output = Output::new(
                        output_name,
                        PhysicalProperties {
                            size: (phys_w as i32, phys_h as i32).into(),
                            subpixel: connector.subpixel().into(),
                            make,
                            model,
                        },
                    );
                    output.user_data().insert_if_missing(|| ScreenEdid(edid));
                    let global = output.create_global::<AnvilState<UdevData>>(&self.display_handle);
                    (output, global)
                }
            };

            // Placed where the settings say, else to the right of the others
            // (a screen back within its grace stays where it was).
            let x = self
                .space
                .outputs()
                .filter(|o| **o != output)
                .fold(0, |acc, o| acc.max(self.space.output_geometry(o).map_or(0, |g| g.loc.x + g.size.w)));
            let kept = returned.then(|| self.space.output_geometry(&output).map(|g| g.loc)).flatten();
            let position = wanted.position.map(Point::from).or(kept).unwrap_or_else(|| (x, 0).into());

            output.set_preferred(wl_mode);
            output.change_current_state(Some(wl_mode), None, Some(smithay::output::Scale::Fractional(scale)), Some(position));
            self.space.map_output(&output, position);
            info!(output = output.name(), scale, "screen set up");
            // The desktop's layer surfaces that lost their only screen.
            self.handle.insert_idle(|data| data.place_homeless_layers());
            // A screen added while XWayland runs (or the main one changing).
            #[cfg(feature = "xwayland")]
            self.handle.insert_idle(|data| data.sync_xwayland_scale());
            // The pointer starts in the middle of the first screen, as on
            // Windows (it was in the top left corner).
            if self.space.outputs().count() == 1 && !returned {
                if let Some(g) = self.space.output_geometry(&output) {
                    let centre = g.loc.to_f64() + Point::from((g.size.w as f64 / 2.0, g.size.h as f64 / 2.0));
                    self.handle.insert_idle(move |data| data.screen_pointer_to(centre, 0));
                }
            }

            output.user_data().insert_if_missing(|| mode_list);
            output.user_data().insert_if_missing(|| UdevOutputId {
                crtc,
                device_id: node,
            });

            #[cfg(feature = "debug")]
            let fps_element = self.backend_data.fps_texture.clone().map(FpsElement::new);

            let driver = match drm_device.get_driver() {
                Ok(driver) => driver,
                Err(err) => {
                    warn!("Failed to query drm driver: {}", err);
                    return;
                }
            };

            let mut planes = match drm_device.planes(&crtc) {
                Ok(planes) => planes,
                Err(err) => {
                    warn!("Failed to query crtc planes: {}", err);
                    return;
                }
            };

            // Using an overlay plane on a nvidia card breaks
            if driver.name().to_string_lossy().to_lowercase().contains("nvidia")
                || driver
                    .description()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains("nvidia")
            {
                planes.overlay = vec![];
            }

            let drm_output = match device
                .drm_output_manager
                .initialize_output::<_, OutputRenderElements<UdevRenderer<'_>, WindowRenderElement<UdevRenderer<'_>>>>(
                    crtc,
                    drm_mode,
                    &[connector.handle()],
                    &output,
                    Some(planes),
                    &mut renderer,
                    &DrmOutputRenderElements::default(),
                ) {
                Ok(drm_output) => drm_output,
                Err(err) => {
                    warn!("Failed to initialize drm output: {}", err);
                    return;
                }
            };

            let disable_direct_scanout = std::env::var("TRANSOM_DISABLE_DIRECT_SCANOUT").is_ok();

            let dmabuf_feedback = drm_output.with_compositor(|compositor| {
                compositor.set_debug_flags(self.backend_data.debug_flags);

                get_surface_dmabuf_feedback(
                    self.backend_data.primary_gpu,
                    device.render_node,
                    node,
                    &mut self.backend_data.gpus,
                    compositor.surface(),
                )
            });

            let surface = SurfaceData {
                dh: self.display_handle.clone(),
                device_id: node,
                render_node: device.render_node,
                global: Some(global),
                drm_output,
                disable_direct_scanout,
                #[cfg(feature = "debug")]
                fps: fps_ticker::Fps::default(),
                #[cfg(feature = "debug")]
                fps_element,
                dmabuf_feedback,
                last_presentation_time: None,
                vblank_throttle_timer: None,
                pending: true,
                connector: connector.handle(),
                vrr_mode: settings.vrr,
                vrr_on: false,
                drm_resets: 0,
            };

            device.surfaces.insert(crtc, surface);
            self.publish_displays();
            // A new screen gets night light too, if it is on.
            self.handle.insert_idle(|state| state.night_update(true));

            // kick-off rendering
            self.handle.insert_idle(move |state| {
                state.render_surface(node, crtc, state.clock.now());
            });
        }
    }

    fn connector_disconnected(&mut self, node: DrmNode, connector: connector::Info, crtc: crtc::Handle) {
        let device = if let Some(device) = self.backend_data.backends.get_mut(&node) {
            device
        } else {
            return;
        };

        if let Some(pos) = device
            .non_desktop_connectors
            .iter()
            .position(|(handle, _)| *handle == connector.handle())
        {
            let _ = device.non_desktop_connectors.remove(pos);
            if let Some(leasing_state) = device.leasing_global.as_mut() {
                leasing_state.withdraw_connector(connector.handle());
            }
        } else {
            let surface = device.surfaces.remove(&crtc);

            let output = self
                .space
                .outputs()
                .find(|o| {
                    o.user_data()
                        .get::<UdevOutputId>()
                        .map(|id| id.device_id == node && id.crtc == crtc)
                        .unwrap_or(false)
                })
                .cloned();

            // Kept for its grace, in case it comes back (a monitor waking
            // from standby drops off for a moment): its wl_output stays.
            if let Some(output) = output {
                let global = surface.and_then(|mut s| s.global.take());
                let name = output.name();
                let timer = self
                    .handle
                    .insert_source(Timer::from_duration(SCREEN_GRACE), move |_, _, state| {
                        state.screen_grace_over(&name);
                        TimeoutAction::Drop
                    })
                    .ok();
                info!(output = output.name(), grace = ?SCREEN_GRACE, "screen disconnected: kept a moment in case it comes back");
                crate::state::Departing::set(&output, true);
                self.backend_data.departed.push(Departed { node, crtc, output, global, timer });
            }
        }
        let Some(device) = self.backend_data.backends.get_mut(&node) else { return };

        let render_node = device.render_node.unwrap_or(self.backend_data.primary_gpu);
        let mut renderer = self.backend_data.gpus.single_renderer(&render_node).unwrap();
        let _ = device.drm_output_manager.try_to_restore_modifiers::<_, OutputRenderElements<
            UdevRenderer<'_>,
            WindowRenderElement<UdevRenderer<'_>>,
        >>(
            &mut renderer,
            // FIXME: For a flicker free operation we should return the actual elements for this output..
            // Instead we just use black to "simulate" a modeset :)
            &DrmOutputRenderElements::default(),
        );
        self.publish_displays();
    }

    /// A screen that went away didn't come back within its grace (or
    /// another monitor took its connector): removed, its wl_output first,
    /// and the desktop's layer surfaces leave it (state.rs, screen_gone).
    fn screen_grace_over(&mut self, name: &str) {
        let Some(i) = self.backend_data.departed.iter().position(|d| d.output.name() == name) else { return };
        let d = self.backend_data.departed.remove(i);
        if let Some(t) = d.timer {
            self.handle.remove(t);
        }
        if let Some(g) = d.global {
            self.display_handle.remove_global::<AnvilState<UdevData>>(g);
        }
        self.space.unmap_output(&d.output);
        self.screen_gone(&d.output);
        info!(output = name, "the screen didn't come back: removed");
        self.publish_displays();
        crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
        #[cfg(feature = "xwayland")]
        self.sync_xwayland_scale();
        self.redraw();
    }

    fn device_changed(&mut self, node: DrmNode) {
        let device = if let Some(device) = self.backend_data.backends.get_mut(&node) {
            device
        } else {
            return;
        };

        let scan_result = match device
            .drm_scanner
            .scan_connectors(device.drm_output_manager.device())
        {
            Ok(scan_result) => scan_result,
            Err(err) => {
                tracing::warn!(?err, "Failed to scan connectors");
                return;
            }
        };

        for event in scan_result {
            match event {
                DrmScanEvent::Connected {
                    connector,
                    crtc: Some(crtc),
                } => {
                    self.connector_connected(node, connector, crtc);
                }
                DrmScanEvent::Disconnected {
                    connector,
                    crtc: Some(crtc),
                } => {
                    self.connector_disconnected(node, connector, crtc);
                }
                _ => {}
            }
        }

        // fixup window coordinates
        crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
    }

    fn device_removed(&mut self, node: DrmNode) {
        let device = if let Some(device) = self.backend_data.backends.get_mut(&node) {
            device
        } else {
            return;
        };

        let crtcs: Vec<_> = device
            .drm_scanner
            .crtcs()
            .map(|(info, crtc)| (info.clone(), crtc))
            .collect();

        for (connector, crtc) in crtcs {
            self.connector_disconnected(node, connector, crtc);
        }

        debug!("Surfaces dropped");

        // drop the backends on this side
        if let Some(mut backend_data) = self.backend_data.backends.remove(&node) {
            if let Some(mut leasing_global) = backend_data.leasing_global.take() {
                leasing_global.disable_global::<AnvilState<UdevData>>();
            }

            if let Some(render_node) = backend_data.render_node {
                self.backend_data.gpus.as_mut().remove_node(&render_node);
            }

            self.handle.remove(backend_data.registration_token);

            debug!("Dropping device");
        }

        crate::shell::fixup_positions(&mut self.space, self.pointer.current_location());
    }

    fn frame_finish(&mut self, dev_id: DrmNode, crtc: crtc::Handle, metadata: &mut Option<DrmEventMetadata>) {
        profiling::scope!("frame_finish", &format!("{crtc:?}"));

        let device_backend = match self.backend_data.backends.get_mut(&dev_id) {
            Some(backend) => backend,
            None => {
                error!("Trying to finish frame on non-existent backend {}", dev_id);
                return;
            }
        };

        let surface = match device_backend.surfaces.get_mut(&crtc) {
            Some(surface) => surface,
            None => {
                // A page flip finishing for a screen that has just gone (a
                // monitor dropping off as it wakes): nothing more to draw
                // there; it starts afresh if the screen comes back.
                debug!("A frame finished on a screen that has gone ({:?})", crtc);
                return;
            }
        };

        if let Some(timer_token) = surface.vblank_throttle_timer.take() {
            self.handle.remove(timer_token);
        }

        let output = if let Some(output) = self.space.outputs().find(|o| {
            o.user_data().get::<UdevOutputId>()
                == Some(&UdevOutputId {
                    device_id: surface.device_id,
                    crtc,
                })
        }) {
            output.clone()
        } else {
            // somehow we got called with an invalid output
            return;
        };

        let Some(frame_duration) = output
            .current_mode()
            .map(|mode| Duration::from_secs_f64(1_000f64 / mode.refresh as f64))
        else {
            return;
        };

        let tp = metadata.as_ref().and_then(|metadata| match metadata.time {
            smithay::backend::drm::DrmEventTime::Monotonic(tp) => tp.is_zero().not().then_some(tp),
            smithay::backend::drm::DrmEventTime::Realtime(_) => None,
        });

        let seq = metadata.as_ref().map(|metadata| metadata.sequence).unwrap_or(0);

        let (clock, flags) = if let Some(tp) = tp {
            (
                tp.into(),
                wp_presentation_feedback::Kind::Vsync
                    | wp_presentation_feedback::Kind::HwClock
                    | wp_presentation_feedback::Kind::HwCompletion,
            )
        } else {
            (self.clock.now(), wp_presentation_feedback::Kind::Vsync)
        };

        let vblank_remaining_time = surface.last_presentation_time.map(|last_presentation_time| {
            frame_duration.saturating_sub(Time::elapsed(&last_presentation_time, clock))
        });

        if let Some(vblank_remaining_time) = vblank_remaining_time {
            if vblank_remaining_time > frame_duration / 2 {
                static WARN_ONCE: Once = Once::new();
                WARN_ONCE.call_once(|| {
                    warn!("display running faster than expected, throttling vblanks and disabling HwClock")
                });
                let throttled_time = tp
                    .map(|tp| tp.saturating_add(vblank_remaining_time))
                    .unwrap_or(Duration::ZERO);
                let throttled_metadata = DrmEventMetadata {
                    sequence: seq,
                    time: DrmEventTime::Monotonic(throttled_time),
                };
                let timer_token = self
                    .handle
                    .insert_source(Timer::from_duration(vblank_remaining_time), move |_, _, data| {
                        data.frame_finish(dev_id, crtc, &mut Some(throttled_metadata));
                        TimeoutAction::Drop
                    })
                    .expect("failed to register vblank throttle timer");
                surface.vblank_throttle_timer = Some(timer_token);
                return;
            }
        }
        surface.last_presentation_time = Some(clock);

        let submit_result = surface
            .drm_output
            .frame_submitted()
            .map_err(Into::<SwapBuffersError>::into);

        let schedule_render = match submit_result {
            Ok(user_data) => {
                if let Some(mut feedback) = user_data.flatten() {
                    feedback.presented(clock, Refresh::fixed(frame_duration), seq as u64, flags);
                }

                true
            }
            Err(err) => {
                warn!("Error during rendering: {:?}", err);
                match err {
                    SwapBuffersError::AlreadySwapped => true,
                    // If the device has been deactivated do not reschedule, this will be done
                    // by session resume
                    SwapBuffersError::TemporaryFailure(err)
                        if matches!(err.downcast_ref::<DrmError>(), Some(&DrmError::DeviceInactive)) =>
                    {
                        false
                    }
                    SwapBuffersError::TemporaryFailure(err) => matches!(
                        err.downcast_ref::<DrmError>(),
                        Some(DrmError::Access(DrmAccessError {
                            source,
                            ..
                        })) if source.kind() == io::ErrorKind::PermissionDenied
                    ),
                    SwapBuffersError::ContextLost(err) => panic!("Rendering loop lost: {}", err),
                }
            }
        };

        surface.pending = schedule_render;
        if schedule_render {
            let next_frame_target = clock + frame_duration;

            // What are we trying to solve by introducing a delay here:
            //
            // Basically it is all about latency of client provided buffers.
            // A client driven by frame callbacks will wait for a frame callback
            // to repaint and submit a new buffer. As we send frame callbacks
            // as part of the repaint in the compositor the latency would always
            // be approx. 2 frames. By introducing a delay before we repaint in
            // the compositor we can reduce the latency to approx. 1 frame + the
            // remaining duration from the repaint to the next VBlank.
            //
            // With the delay it is also possible to further reduce latency if
            // the client is driven by presentation feedback. As the presentation
            // feedback is directly sent after a VBlank the client can submit a
            // new buffer during the repaint delay that can hit the very next
            // VBlank, thus reducing the potential latency to below one frame.
            //
            // Choosing a good delay is a topic on its own so we just implement
            // a simple strategy here. We just split the duration between two
            // VBlanks into two steps, one for the client repaint and one for the
            // compositor repaint. Theoretically the repaint in the compositor should
            // be faster so we give the client a bit more time to repaint. On a typical
            // modern system the repaint in the compositor should not take more than 2ms
            // so this should be safe for refresh rates up to at least 120 Hz. For 120 Hz
            // this results in approx. 3.33ms time for repainting in the compositor.
            // A too big delay could result in missing the next VBlank in the compositor.
            //
            // A more complete solution could work on a sliding window analyzing past repaints
            // and do some prediction for the next repaint.
            let repaint_delay = Duration::from_secs_f64(frame_duration.as_secs_f64() * 0.6f64);

            let timer = if surface
                .render_node
                .map(|render_node| render_node != self.backend_data.primary_gpu)
                .unwrap_or(true)
            {
                // However, if we need to do a copy, that might not be enough.
                // (And without actual comparision to previous frames we cannot really know.)
                // So lets ignore that in those cases to avoid thrashing performance.
                trace!("scheduling repaint timer immediately on {:?}", crtc);
                Timer::immediate()
            } else {
                trace!(
                    "scheduling repaint timer with delay {:?} on {:?}",
                    repaint_delay,
                    crtc
                );
                Timer::from_duration(repaint_delay)
            };

            self.handle
                .insert_source(timer, move |_, _, data| {
                    data.render(dev_id, Some(crtc), next_frame_target);
                    TimeoutAction::Drop
                })
                .expect("failed to schedule frame timer");
        }
    }

    // If crtc is `Some()`, render it, else render all crtcs
    fn render(&mut self, node: DrmNode, crtc: Option<crtc::Handle>, frame_target: Time<Monotonic>) {
        let device_backend = match self.backend_data.backends.get_mut(&node) {
            Some(backend) => backend,
            None => {
                error!("Trying to render on non-existent backend {}", node);
                return;
            }
        };

        if let Some(crtc) = crtc {
            self.render_surface(node, crtc, frame_target);
        } else {
            let crtcs: Vec<_> = device_backend.surfaces.keys().copied().collect();
            for crtc in crtcs {
                self.render_surface(node, crtc, frame_target);
            }
        };
    }

    fn render_surface(&mut self, node: DrmNode, crtc: crtc::Handle, frame_target: Time<Monotonic>) {
        profiling::scope!("render_surface", &format!("{crtc:?}"));
        // Screens off for idleness: nothing is drawn (a frame would turn the
        // screen back on) until someone uses the computer.
        if self.power.screens_off {
            if let Some(s) = self.backend_data.backends.get_mut(&node).and_then(|d| d.surfaces.get_mut(&crtc)) {
                s.pending = false;
            }
            return;
        }

        let output = if let Some(output) = self.space.outputs().find(|o| {
            o.user_data().get::<UdevOutputId>()
                == Some(&UdevOutputId {
                    device_id: node,
                    crtc,
                })
        }) {
            output.clone()
        } else {
            // somehow we got called with an invalid output
            return;
        };

        self.pre_repaint(&output, frame_target);
        // Screen capture: views give way to the lock screen and prompt;
        // sessions follow mode and window size changes (capture/).
        self.capture_views_give_way();
        self.capture_refresh();
        let borders = self.sharing_borders();
        let blackout = self.capture_blacked_out();
        let device = if let Some(device) = self.backend_data.backends.get_mut(&node) {
            device
        } else {
            return;
        };

        let surface = if let Some(surface) = device.surfaces.get_mut(&crtc) {
            surface
        } else {
            return;
        };

        // Variable refresh rate: on while a window is full screen here
        // (games) with vrr = auto, always, or never.
        let want_vrr = match surface.vrr_mode {
            crate::displays::Vrr::Always => true,
            crate::displays::Vrr::Off => false,
            crate::displays::Vrr::Auto => output.user_data().get::<crate::shell::FullscreenSurface>().and_then(|f| f.get()).is_some(),
        };
        if surface.vrr_on != want_vrr {
            surface.vrr_on = want_vrr;
            let conn = surface.connector;
            surface.drm_output.with_compositor(|c| {
                if matches!(c.vrr_supported(conn), Ok(smithay::backend::drm::VrrSupport::Supported)) {
                    match c.use_vrr(want_vrr) {
                        Ok(()) => info!(on = want_vrr, "variable refresh rate"),
                        Err(e) => warn!("variable refresh rate: {e}"),
                    }
                }
            });
        }

        let start = Instant::now();
        // The pointer is drawn larger on screens at 200% and more.
        let cursor_scale = output.current_scale().integer_scale().max(1) as u32;
        // The shape a program (or the compositor itself) asked for.
        let named = match &self.cursor_status {
            CursorImageStatus::Named(icon) if *icon != smithay::input::pointer::CursorIcon::Default => Some(icon.name().to_string()),
            // A program is starting: the arrow shows the computer is working.
            CursorImageStatus::Named(_) if self.launching_until.is_some() => Some("progress".to_string()),
            _ => None,
        };
        let now = self.clock.now().into();
        // The pointer's size (R14), as the person set it.
        self.access.refresh();
        let want = self.access.settings.pointer_pixels();
        if self.backend_data.pointer_image.size() != want {
            self.backend_data.pointer_image.set_size(want);
            for c in self.backend_data.named_cursors.values_mut().flatten() {
                c.set_size(want);
            }
        }
        let frame = match named {
            Some(n) => {
                let c = self.backend_data.named_cursors.entry(n.clone()).or_insert_with(|| {
                    crate::cursor::Cursor::load_named(&n).map(|mut c| {
                        c.set_size(want);
                        c
                    })
                });
                match c {
                    Some(c) => c.get_image(cursor_scale, now),
                    None => self.backend_data.pointer_image.get_image(cursor_scale, now),
                }
            }
            None => self.backend_data.pointer_image.get_image(cursor_scale, now),
        };
        let named_hotspot: Point<i32, Logical> = ((frame.xhot / cursor_scale) as i32, (frame.yhot / cursor_scale) as i32).into();
        // A screenshot being taken keeps the pointer's picture (drawn in
        // only if the person wants it, capture/snip.rs). A program's own
        // pointer surface isn't kept.
        if let Some(f) = self.capture.freeze.as_mut() {
            if f.cursor.is_none() && !matches!(self.cursor_status, CursorImageStatus::Surface(_)) {
                f.set_cursor(&frame.pixels_rgba, frame.width, frame.height, frame.xhot, frame.yhot, cursor_scale);
            }
        }

        let primary_gpu = self.backend_data.primary_gpu;
        let render_node = surface.render_node.unwrap_or(primary_gpu);
        let mut renderer = if primary_gpu == render_node {
            self.backend_data.gpus.single_renderer(&render_node)
        } else {
            let format = surface.drm_output.format();
            self.backend_data
                .gpus
                .renderer(&primary_gpu, &render_node, format)
        }
        .unwrap();

        let pointer_images = &mut self.backend_data.pointer_images;
        let pointer_image = pointer_images
            .iter()
            .find_map(|(image, texture)| {
                if image == &frame {
                    Some(texture.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                let buffer = MemoryRenderBuffer::from_slice(
                    &frame.pixels_rgba,
                    Fourcc::Argb8888,
                    (frame.width as i32, frame.height as i32),
                    cursor_scale as i32,
                    Transform::Normal,
                    None,
                );
                pointer_images.push((frame, buffer.clone()));
                buffer
            });

        // The sign-in or lock screen covers everything (screens.rs).
        if let (Some(s), Some(g)) = (&self.screen, self.space.output_geometry(&output)) {
            s.ui.set_size(g.size.w as u32, g.size.h as u32);
        }
        if let (Some(p), Some(g)) = (&self.prompt, self.space.output_geometry(&output)) {
            p.ui.set_size(g.size.w as u32, g.size.h as u32);
        }
        if let (Some(p), Some(g)) = (&self.capture.picker, self.space.output_geometry(&output)) {
            p.ui.set_size(g.size.w as u32, g.size.h as u32);
        }
        let og = self.space.output_geometry(&output).unwrap_or_default();
        let oscale = output.current_scale().fractional_scale();
        let overlay = match (&self.screen, &self.prompt, &self.capture.picker, &self.capture.snip, &self.switcher) {
            (Some(s), _, _, _, _) => s.ui.element(&mut renderer, (0, 0).into(), 1.0),
            (None, Some(p), _, _, _) => p.ui.element(&mut renderer, (0, 0).into(), 1.0),
            (None, None, Some(p), _, _) => p.ui.element(&mut renderer, (0, 0).into(), 1.0),
            // The snip view spans the desktop; each screen shows its part.
            (None, None, None, Some(s), _) => s.ui.element(&mut renderer, (s.origin - og.loc).to_physical_precise_round(oscale), 1.0),
            (None, None, None, None, Some(w)) => w.ui.element(&mut renderer, (0, 0).into(), 1.0),
            _ => None,
        };
        // Alt+Tab's window pictures, or the sharing picker's (none while a
        // screen or prompt covers it).
        let thumbs: Vec<(WindowElement, smithay::utils::Rectangle<i32, Logical>)> = match (&self.screen, &self.prompt, &self.capture.picker, &self.switcher) {
            (None, None, Some(p), _) => p.thumbs.clone(),
            (None, None, None, Some(w)) => w.windows.iter().cloned().zip(w.thumbs.iter().copied()).collect(),
            _ => Vec::new(),
        };
        // Under the views: the snip view's frozen picture of this screen,
        // the delayed snip's countdown, the border round what is shared.
        let mut extra: Vec<CustomRenderElements<UdevRenderer<'_>>> = Vec::new();
        if let Some(c) = &self.capture.countdown {
            if self.space.outputs().next() == Some(&output) {
                let at = Point::<i32, Logical>::from((og.size.w - 364, 24)).to_physical_precise_round(oscale);
                extra.extend(c.ui.element(&mut renderer, at, 1.0).map(CustomRenderElements::Overlay));
            }
        }
        if let Some(s) = &self.capture.snip {
            if self.screen.is_none() && self.prompt.is_none() {
                if let Some((_, _, _, buf)) = s.frames.iter().find(|f| f.0 == output) {
                    use smithay::backend::renderer::element::{memory::MemoryRenderBufferRenderElement, Kind};
                    if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(&mut renderer, (0.0, 0.0), buf, None, None, Some(og.size), Kind::Unspecified) {
                        extra.push(CustomRenderElements::Overlay(e));
                    }
                }
            }
        }
        // Windows' yellow, 3 pixels, inside a shared screen's edge (on that
        // screen only) or round a shared window (kept on its screen).
        let screen_rect = crate::capture::geometry::Rect::new(og.loc.x, og.loc.y, og.size.w, og.size.h);
        for (shared, is_screen, home) in borders {
            use smithay::backend::renderer::element::{solid::{SolidColorBuffer, SolidColorRenderElement}, Kind};
            for e in crate::capture::geometry::border_strips(shared, is_screen, home, screen_rect) {
                let buf = SolidColorBuffer::new((e.w, e.h), [1.0, 0.73, 0.0, 1.0]);
                let at = Point::<i32, Logical>::from((e.x - og.loc.x, e.y - og.loc.y));
                extra.push(CustomRenderElements::Solid(SolidColorRenderElement::from_buffer(&buf, at.to_physical_precise_round(oscale), oscale, 1.0, Kind::Unspecified)));
            }
        }
        // The snap preview: a translucent accent-coloured rectangle.
        let snap = self.snap_preview.and_then(|r| {
            let o = self.space.output_geometry(&output)?;
            let r = r.intersection(o)?;
            let buf = smithay::backend::renderer::element::solid::SolidColorBuffer::new(r.size, [1.0, 0.42, 0.10, 0.30]);
            Some(smithay::backend::renderer::element::solid::SolidColorRenderElement::from_buffer(&buf, (r.loc - o.loc).to_physical(1), 1.0, 1.0, smithay::backend::renderer::element::Kind::Unspecified))
        });
        let result = render_surface(
            surface,
            &mut renderer,
            overlay,
            snap,
            &thumbs,
            &self.space,
            &output,
            self.pointer.current_location(),
            &pointer_image,
            named_hotspot,
            &mut self.backend_data.pointer_element,
            &self.dnd_icon,
            &mut self.cursor_status,
            self.show_window_preview,
            extra,
            &mut self.capture,
            blackout,
            self.access.zoom,
        );
        let reschedule = match result {
            Ok((has_rendered, states)) => {
                let dmabuf_feedback = surface.dmabuf_feedback.clone();
                // Nothing changed: the output goes idle until something does
                // (anvil polled again every frame here).
                surface.pending = has_rendered;
                surface.drm_resets = 0;
                self.post_repaint(&output, frame_target, dmabuf_feedback, &states);
                false
            }
            Err(err) => {
                warn!("Error during rendering: {:#?}", err);
                match err {
                    SwapBuffersError::AlreadySwapped => false,
                    SwapBuffersError::TemporaryFailure(err) => match err.downcast_ref::<DrmError>() {
                        Some(DrmError::DeviceInactive) => true,
                        Some(DrmError::Access(DrmAccessError { source, .. })) => {
                            source.kind() == io::ErrorKind::PermissionDenied
                        }
                        _ => false,
                    },
                    SwapBuffersError::ContextLost(err) => match err.downcast_ref::<DrmError>() {
                        // After a VT switch (sleep switches to the kernel's
                        // console and back) another DRM master may have
                        // changed the CRTCs: the next frame fails, an
                        // atomic driver's test commit with TestFailed, a
                        // legacy driver's page flip with an access error
                        // (radeon: EINVAL, found on the HP dv6, where the
                        // compositor ended after every wake-up). Reset the
                        // whole state, so the next frame sets the mode
                        // again; give up only if that keeps failing.
                        Some(DrmError::TestFailed(_)) | Some(DrmError::Access(_)) if surface.drm_resets < DRM_RESETS_MAX => {
                            surface.drm_resets += 1;
                            warn!(resets = surface.drm_resets, "resetting the DRM state after a failed frame");
                            // The whole screen is drawn again at the next
                            // frame (which sets the mode): without damage it
                            // stayed black until something changed (4 s on
                            // the dv6).
                            surface.drm_output.reset_buffers();
                            if let Err(e) = device.drm_output_manager.device_mut().reset_state() {
                                warn!("resetting the DRM state failed: {e}");
                            }
                            true
                        }
                        _ => panic!("Rendering loop lost: {}", err),
                    },
                }
            }
        };

        if reschedule {
            let output_refresh = match output.current_mode() {
                Some(mode) => mode.refresh,
                None => return,
            };

            // If reschedule is true we either hit a temporary failure or more likely rendering
            // did not cause any damage on the output. In this case we just re-schedule a repaint
            // after approx. one frame to re-test for damage.
            let next_frame_target = frame_target + Duration::from_millis(1_000_000 / output_refresh as u64);
            let reschedule_timeout =
                Duration::from(next_frame_target).saturating_sub(self.clock.now().into());
            trace!(
                "reschedule repaint timer with delay {:?} on {:?}",
                reschedule_timeout,
                crtc,
            );
            let timer = Timer::from_duration(reschedule_timeout);
            self.handle
                .insert_source(timer, move |_, _, data| {
                    data.render(node, Some(crtc), next_frame_target);
                    TimeoutAction::Drop
                })
                .expect("failed to schedule frame timer");
        } else {
            let elapsed = start.elapsed();
            tracing::trace!(?elapsed, "rendered surface");
        }
        // A screenshot whose screens are all read back goes on (capture/snip.rs).
        self.capture_after_repaint();

        profiling::finish_frame!();
    }
}

#[allow(clippy::too_many_arguments)]
#[profiling::function]
fn render_surface<'a>(
    surface: &'a mut SurfaceData,
    renderer: &mut UdevRenderer<'a>,
    overlay: Option<smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement<UdevRenderer<'a>>>,
    snap: Option<smithay::backend::renderer::element::solid::SolidColorRenderElement>,
    thumbs: &[(WindowElement, smithay::utils::Rectangle<i32, Logical>)],
    space: &Space<WindowElement>,
    output: &Output,
    pointer_location: Point<f64, Logical>,
    pointer_image: &MemoryRenderBuffer,
    named_hotspot: Point<i32, Logical>,
    pointer_element: &mut PointerElement,
    dnd_icon: &Option<DndIcon>,
    cursor_status: &mut CursorImageStatus,
    show_window_preview: bool,
    extra: Vec<CustomRenderElements<UdevRenderer<'a>>>,
    capture: &mut crate::capture::CaptureState,
    blackout: bool,
    zoom: f64,
) -> Result<(bool, RenderElementStates), SwapBuffersError> {
    let output_geometry = space.output_geometry(output).unwrap();
    let scale = Scale::from(output.current_scale().fractional_scale());

    let mut custom_elements: Vec<CustomRenderElements<_>> = Vec::new();

    if output_geometry.to_f64().contains(pointer_location) {
        let cursor_hotspot = if let CursorImageStatus::Surface(ref surface) = cursor_status {
            compositor::with_states(surface, |states| {
                states
                    .data_map
                    .get::<Mutex<CursorImageAttributes>>()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .hotspot
            })
        } else {
            named_hotspot
        };
        let cursor_pos = pointer_location - output_geometry.loc.to_f64();

        // set cursor
        pointer_element.set_buffer(pointer_image.clone());

        // draw the cursor as relevant
        {
            // reset the cursor if the surface is no longer alive
            let mut reset = false;
            if let CursorImageStatus::Surface(ref surface) = *cursor_status {
                reset = !surface.alive();
            }
            if reset {
                *cursor_status = CursorImageStatus::default_named();
            }

            pointer_element.set_status(cursor_status.clone());
        }

        custom_elements.extend(
            pointer_element.render_elements(
                renderer,
                (cursor_pos - cursor_hotspot.to_f64())
                    .to_physical(scale)
                    .to_i32_round(),
                scale,
                1.0,
            ),
        );

        // draw the dnd icon if applicable
        {
            if let Some(icon) = dnd_icon.as_ref() {
                let dnd_icon_pos = (cursor_pos + icon.offset.to_f64())
                    .to_physical(scale)
                    .to_i32_round();
                if icon.surface.alive() {
                    custom_elements.extend(AsRenderElements::<UdevRenderer<'a>>::render_elements(
                        &SurfaceTree::from_surface(&icon.surface),
                        renderer,
                        dnd_icon_pos,
                        scale,
                        1.0,
                    ));
                }
            }
        }
    }

    // Over every window, under the pointer; nothing is scanned out directly
    // past it, so no full-screen program can show through.
    let covered = overlay.is_some() || !thumbs.is_empty();
    let mut below: Vec<CustomRenderElements<_>> = Vec::new();
    if let Some(s) = snap {
        below.push(CustomRenderElements::Solid(s));
    }
    if let Some(o) = overlay {
        below.push(CustomRenderElements::Overlay(o));
    }
    let covered = covered || !extra.is_empty();
    below.extend(extra);

    #[cfg(feature = "debug")]
    if let Some(element) = surface.fps_element.as_mut() {
        element.update_fps(surface.fps.avg().round() as u32);
        surface.fps.tick();
        custom_elements.push(CustomRenderElements::Fps(element.clone()));
    }

    let (elements, clear_color) =
        crate::render::output_elements_with(output, space, custom_elements, thumbs, below, renderer, show_window_preview);

    // The Magnifier (R14, access.rs): this screen, if the pointer is on it,
    // drawn zoomed around the pointer, which keeps its place (so the part
    // shown follows it, and nothing beyond the screen's edge is shown).
    let zoomed = zoom > 1.0 && output_geometry.to_f64().contains(pointer_location);
    let frame_mode = if surface.disable_direct_scanout || covered || zoomed {
        FrameFlags::empty()
    } else {
        FrameFlags::DEFAULT
    };
    let result = if zoomed {
        use smithay::backend::renderer::element::utils::RescaleRenderElement;
        let at = (pointer_location - output_geometry.loc.to_f64()).to_physical(scale).to_i32_round();
        let elements: Vec<_> = elements.into_iter().map(|e| RescaleRenderElement::from_element(e, at, zoom)).collect();
        surface.drm_output.render_frame(renderer, &elements, clear_color, frame_mode).map(|r| {
            #[cfg(feature = "renderer_sync")]
            if let PrimaryPlaneElement::Swapchain(element) = r.primary_element {
                element.sync.wait();
            }
            (!r.is_empty, r.states)
        })
    } else {
        surface.drm_output.render_frame(renderer, &elements, clear_color, frame_mode).map(|r| {
            #[cfg(feature = "renderer_sync")]
            if let PrimaryPlaneElement::Swapchain(element) = r.primary_element {
                element.sync.wait();
            }
            (!r.is_empty, r.states)
        })
    };
    let (rendered, states) = result
        .map_err(|err| match err {
            smithay::backend::drm::compositor::RenderFrameError::PrepareFrame(err) => {
                SwapBuffersError::from(err)
            }
            smithay::backend::drm::compositor::RenderFrameError::RenderFrame(
                OutputDamageTrackerError::Rendering(err),
            ) => SwapBuffersError::from(err),
            _ => unreachable!(),
        })?;

    update_primary_scanout_output(space, output, dnd_icon, cursor_status, &states);

    // Screen capture after the repaint (capture/render.rs): frames waiting
    // on this screen, a screenshot being taken. The pointer is drawn into
    // captures that asked for cursors.
    if !capture.sessions.is_empty() || capture.freeze.is_some() {
        let pointer_here = output_geometry.to_f64().contains(pointer_location);
        let cursor_pos = pointer_location - output_geometry.loc.to_f64() - named_hotspot.to_f64();
        let pe: &PointerElement = pointer_element;
        crate::capture::render::capture_pass(capture, renderer, space, output, blackout, |r| {
            if !pointer_here {
                return Vec::new();
            }
            pe.render_elements::<CustomRenderElements<UdevRenderer<'a>>>(r, cursor_pos.to_physical(scale).to_i32_round(), scale, 1.0)
        });
    }

    if rendered {
        let output_presentation_feedback = take_presentation_feedback(output, space, &states);
        surface
            .drm_output
            .queue_frame(Some(output_presentation_feedback))
            .map_err(Into::<SwapBuffersError>::into)?;
    }

    Ok((rendered, states))
}

/// Applies the user's touchpad settings (quick settings' tiles,
/// Personalise) and the pointer speed (mice too).
fn touchpad_settings(device: &mut smithay::reexports::input::Device, tp: crate::ui::settings::Touchpad) {
    use smithay::reexports::input::SendEventsMode;
    if device.config_accel_is_available() {
        let _ = device.config_accel_set_speed(tp.speed as f64 / 100.0);
    }
    if device.config_tap_finger_count() == 0 {
        return;
    }
    let _ = device.config_tap_set_enabled(tp.tap);
    use smithay::reexports::input::TapButtonMap;
    let _ = device.config_tap_set_button_map(if tp.two_finger_right { TapButtonMap::LeftRightMiddle } else { TapButtonMap::LeftMiddleRight });
    if device.config_scroll_has_natural_scroll() {
        let _ = device.config_scroll_set_natural_scroll_enabled(tp.reverse);
    }
    // Off while a mouse is plugged in: libinput does it, following mice as
    // they come and go.
    if device.config_send_events_modes().contains(SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE) {
        let mode = if tp.off_with_mouse { SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE } else { SendEventsMode::ENABLED };
        let _ = device.config_send_events_set_mode(mode);
    }
}

/// The mode a screen's settings name (the highest refresh rate at that size
/// unless one is named), else its preferred mode.
fn pick_mode(modes: &[smithay::reexports::drm::control::Mode], wanted: Option<(u16, u16, u32)>) -> usize {
    let preferred = modes.iter().position(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED)).unwrap_or(0);
    wanted
        .and_then(|(w, h, hz)| (0..modes.len()).filter(|&i| modes[i].size() == (w, h) && (hz == 0 || modes[i].vrefresh() == hz)).max_by_key(|&i| modes[i].vrefresh()))
        .unwrap_or(preferred)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_screen_back_is_the_same_monitor() {
        use smithay::reexports::drm::control::{crtc, from_u32};
        // GPUs by their device numbers.
        let node = |n: u64| 0xe200 + n;
        let c: crtc::Handle = from_u32(64).unwrap();
        let other: crtc::Handle = from_u32(65).unwrap();
        let same = |a, b| super::same_screen(a, b);
        assert!(same((node(0), c, "HDMI-A-1", Some(7)), (node(0), c, "HDMI-A-1", Some(7))));
        // A monitor whose EDID can't be read either time still counts.
        assert!(same((node(0), c, "HDMI-A-1", None), (node(0), c, "HDMI-A-1", Some(7))));
        // Another monitor, connector, CRTC or GPU doesn't.
        assert!(!same((node(0), c, "HDMI-A-1", Some(7)), (node(0), c, "HDMI-A-1", Some(8))));
        assert!(!same((node(0), c, "HDMI-A-1", Some(7)), (node(0), c, "DP-1", Some(7))));
        assert!(!same((node(0), c, "HDMI-A-1", Some(7)), (node(0), other, "HDMI-A-1", Some(7))));
        assert!(!same((node(0), c, "HDMI-A-1", Some(7)), (node(1), c, "HDMI-A-1", Some(7))));
    }
}
