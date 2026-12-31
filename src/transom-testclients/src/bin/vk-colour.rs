//! vk-colour COLOUR [WIDTH HEIGHT]: an X11 window that Vulkan clears to one
//! colour every frame and presents, as games do (through XWayland). Prints
//! the device's name, then "presenting" after the first frame. Runs until
//! killed. With VK_COLOUR_CHILD=1 it draws into a child window covering the
//! window, as Wine does.

use ash::{khr, vk};
use std::ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void};

/// The few Xlib calls needed, opened at run time (VK_KHR_xlib_surface wants
/// an Xlib display, as Wine gives it).
struct Xlib {
    open_display: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    default_screen: unsafe extern "C" fn(*mut c_void) -> c_int,
    root_window: unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong,
    create_simple_window: unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> c_ulong,
    store_name: unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char) -> c_int,
    map_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    flush: unsafe extern "C" fn(*mut c_void) -> c_int,
}

impl Xlib {
    fn load() -> Result<Xlib, String> {
        let lib = unsafe { libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW) };
        if lib.is_null() {
            return Err("libX11.so.6 not found".into());
        }
        let sym = |name: &CStr| {
            let p = unsafe { libc::dlsym(lib, name.as_ptr()) };
            if p.is_null() { Err(format!("{name:?} not in libX11")) } else { Ok(p) }
        };
        unsafe {
            Ok(Xlib {
                open_display: std::mem::transmute(sym(c"XOpenDisplay")?),
                default_screen: std::mem::transmute(sym(c"XDefaultScreen")?),
                root_window: std::mem::transmute(sym(c"XRootWindow")?),
                create_simple_window: std::mem::transmute(sym(c"XCreateSimpleWindow")?),
                store_name: std::mem::transmute(sym(c"XStoreName")?),
                map_window: std::mem::transmute(sym(c"XMapWindow")?),
                flush: std::mem::transmute(sym(c"XFlush")?),
            })
        }
    }
}

fn main() {
    let ((r, g, b), w, h) = transom_testclients::args().unwrap_or_else(|e| {
        eprintln!("vk-colour: {e}");
        std::process::exit(2)
    });
    if let Err(e) = run([r, g, b], w as u32, h as u32) {
        eprintln!("vk-colour: {e}");
        std::process::exit(1);
    }
}

fn vkerr(what: &'static str) -> impl Fn(vk::Result) -> String {
    move |e| format!("{what}: {e}")
}

fn run(rgb: [u8; 3], w: u32, h: u32) -> Result<(), String> {
    let x = Xlib::load()?;
    let (dpy, win) = unsafe {
        let dpy = (x.open_display)(std::ptr::null());
        if dpy.is_null() {
            return Err("cannot open the X display".into());
        }
        let root = (x.root_window)(dpy, (x.default_screen)(dpy));
        let win = (x.create_simple_window)(dpy, root, 0, 0, w, h, 0, 0, 0);
        (x.store_name)(dpy, win, c"vk-colour".as_ptr());
        (x.map_window)(dpy, win);
        let win = if std::env::var_os("VK_COLOUR_CHILD").is_some() {
            let child = (x.create_simple_window)(dpy, win, 0, 0, w, h, 0, 0, 0);
            (x.map_window)(dpy, child);
            child
        } else {
            win
        };
        (x.flush)(dpy);
        (dpy, win)
    };
    let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("Vulkan loader: {e}"))?;
    let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
    let exts = [khr::surface::NAME.as_ptr(), khr::xlib_surface::NAME.as_ptr()];
    let instance = unsafe { entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&exts), None) }
        .map_err(vkerr("instance"))?;
    let surfaces = khr::surface::Instance::new(&entry, &instance);
    let surface = unsafe { khr::xlib_surface::Instance::new(&entry, &instance).create_xlib_surface(&vk::XlibSurfaceCreateInfoKHR::default().dpy(dpy.cast()).window(win), None) }
        .map_err(vkerr("surface"))?;

    // The first device with a queue that draws and presents to the window.
    let mut chosen = None;
    for pd in unsafe { instance.enumerate_physical_devices() }.map_err(vkerr("devices"))? {
        let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        for (i, f) in families.iter().enumerate() {
            let presents = unsafe { surfaces.get_physical_device_surface_support(pd, i as u32, surface) }.unwrap_or(false);
            if f.queue_flags.contains(vk::QueueFlags::GRAPHICS) && presents {
                chosen = Some((pd, i as u32));
                break;
            }
        }
        if chosen.is_some() {
            break;
        }
    }
    let (pd, family) = chosen.ok_or("no Vulkan device can present to the window")?;
    let props = unsafe { instance.get_physical_device_properties(pd) };
    println!("vk-colour: device {}", props.device_name_as_c_str().map(|n| n.to_string_lossy()).unwrap_or_default());

    let prio = [1.0];
    let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio)];
    let dev_exts = [khr::swapchain::NAME.as_ptr()];
    let device = unsafe { instance.create_device(pd, &vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_extension_names(&dev_exts), None) }
        .map_err(vkerr("device"))?;
    let queue = unsafe { device.get_device_queue(family, 0) };

    let caps = unsafe { surfaces.get_physical_device_surface_capabilities(pd, surface) }.map_err(vkerr("surface capabilities"))?;
    let formats = unsafe { surfaces.get_physical_device_surface_formats(pd, surface) }.map_err(vkerr("surface formats"))?;
    let format = formats.iter().find(|f| f.format == vk::Format::B8G8R8A8_UNORM).or(formats.first()).copied().ok_or("no surface format")?;
    let extent = if caps.current_extent.width == u32::MAX { vk::Extent2D { width: w, height: h } } else { caps.current_extent };
    let mut count = caps.min_image_count.max(2);
    if caps.max_image_count > 0 {
        count = count.min(caps.max_image_count);
    }
    let alpha = [vk::CompositeAlphaFlagsKHR::OPAQUE, vk::CompositeAlphaFlagsKHR::INHERIT, vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED, vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED]
        .into_iter()
        .find(|a| caps.supported_composite_alpha.contains(*a))
        .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE);
    let swapchains = khr::swapchain::Device::new(&instance, &device);
    let swapchain = unsafe {
        swapchains.create_swapchain(
            &vk::SwapchainCreateInfoKHR::default()
                .surface(surface)
                .min_image_count(count)
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST)
                .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                .pre_transform(caps.current_transform)
                .composite_alpha(alpha)
                .present_mode(vk::PresentModeKHR::FIFO)
                .clipped(true),
            None,
        )
    }
    .map_err(vkerr("swapchain"))?;
    let images = unsafe { swapchains.get_swapchain_images(swapchain) }.map_err(vkerr("swapchain images"))?;

    let pool = unsafe { device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER), None) }
        .map_err(vkerr("command pool"))?;
    let cmd = unsafe { device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)) }.map_err(vkerr("command buffer"))?[0];
    let acquired = unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.map_err(vkerr("semaphore"))?;
    let rendered = unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.map_err(vkerr("semaphore"))?;
    let done = unsafe { device.create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None) }.map_err(vkerr("fence"))?;

    let colour = vk::ClearColorValue { float32: [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0] };
    let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
    let mut first = true;
    loop {
        unsafe {
            device.wait_for_fences(&[done], true, u64::MAX).map_err(vkerr("wait"))?;
            device.reset_fences(&[done]).map_err(vkerr("reset"))?;
            let (index, _) = swapchains.acquire_next_image(swapchain, u64::MAX, acquired, vk::Fence::null()).map_err(vkerr("acquire"))?;
            let image = images[index as usize];
            device.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default()).map_err(vkerr("record"))?;
            let to_clear = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &[to_clear]);
            device.cmd_clear_color_image(cmd, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &colour, &[range]);
            let to_present = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::empty())
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::BOTTOM_OF_PIPE, vk::DependencyFlags::empty(), &[], &[], &[to_present]);
            device.end_command_buffer(cmd).map_err(vkerr("record"))?;
            let waits = [acquired];
            let stages = [vk::PipelineStageFlags::TRANSFER];
            let cmds = [cmd];
            let signals = [rendered];
            let submit = vk::SubmitInfo::default().wait_semaphores(&waits).wait_dst_stage_mask(&stages).command_buffers(&cmds).signal_semaphores(&signals);
            device.queue_submit(queue, &[submit], done).map_err(vkerr("submit"))?;
            let chains = [swapchain];
            let indices = [index];
            swapchains
                .queue_present(queue, &vk::PresentInfoKHR::default().wait_semaphores(&signals).swapchains(&chains).image_indices(&indices))
                .map_err(vkerr("present"))?;
        }
        if first {
            println!("vk-colour: presenting");
            first = false;
        }
    }
}
