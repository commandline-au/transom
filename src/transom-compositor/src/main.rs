//! transom-compositor: Transom's Wayland compositor, with XWayland for X11
//! programs. It runs on the computer's own screens and input devices (DRM/KMS
//! and libinput), getting access to them through seatd.
//!
//! This started as Smithay's "anvil" example compositor (MIT licence, see
//! LICENSE-smithay-anvil.txt) and is being reshaped into Transom's desktop
//! compositor (design 6).

fn main() {
    if let Ok(env_filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt().compact().with_env_filter(env_filter).init();
    } else {
        tracing_subscriber::fmt().compact().init();
    }
    profiling::register_thread!("Main Thread");
    // With software rendering (llvmpipe) there is no fence telling the
    // display when a frame is finished, so llvmpipe's worker threads could
    // still be drawing when the frame is shown: half-drawn windows that
    // never get redrawn. Drawing on the calling thread makes every frame
    // complete before it is shown. GPU drivers ignore this setting. It must
    // be set before Mesa starts, so it is set for the whole process.
    if std::env::var_os("LP_NUM_THREADS").is_none() {
        std::env::set_var("LP_NUM_THREADS", "0");
        // Programs started from here use all cores again (see shell/manage.rs).
        std::env::set_var("TRANSOM_LP_SET", "1");
    }
    // --greeter: transom-login's sign-in screen (no programs, no shell).
    let greeter = std::env::args().any(|a| a == "--greeter");
    // --remote WIDTHxHEIGHT: the remote desktop's session, without screens
    // (headless.rs, docs/remote.md).
    let args: Vec<String> = std::env::args().collect();
    if let Some(size) = args.iter().position(|a| a == "--remote").and_then(|i| args.get(i + 1)) {
        let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((1280, 800));
        tracing::info!(w, h, greeter, "transom-compositor starting for a remote desktop");
        // With --greeter, the sign-in screen for a connection that brought
        // no password.
        transom_compositor::headless::run_headless(w, h, greeter);
        return;
    }
    tracing::info!(greeter, "transom-compositor starting");
    transom_compositor::udev::run_udev(greeter);
}
