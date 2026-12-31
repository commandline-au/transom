//! transom-ui: Slint on Wayland for Transom's desktop programs.
//!
//! The shell (taskbar, start menu, tray) and the core apps (File Explorer,
//! Terminal, Notepad, Task Manager) all draw with Slint's software renderer
//! into shared memory and talk Wayland themselves, through
//! smithay-client-toolkit. That keeps them the same on a real GPU and on
//! software rendering, costs no GPU context per program, and lets the shell
//! put its surfaces on the layer shell (Slint's own backends can't).
//!
//! A program calls [`init`] once, then uses Slint as usual. Windows are
//! ordinary xdg toplevels with the compositor's own title bar; before
//! creating a component, [`next_role`] can ask for a layer surface instead.

mod dnd;
mod keys;
mod platform;
mod settings;
mod window;
mod wl;

pub use dnd::{on_file_drag, parse_uri_list, start_file_drag, uri_list, DropAction, FileDrag};
pub use platform::{init, loop_handle, quit, session_env, spawn, with_wayland};
pub use settings::{desktop, high_contrast, on_desktop_changed, read_desktop, scheme_colours, set_desktop, Desktop, Theme, DEFAULT_ACCENT, SCHEMES};
pub use window::{has_surface, layer_options, next_role, repaint_all, set_layer_options, Anchor, KeyboardMode, Layer, LayerOptions, Role};
pub use wl::{clipboard, on_screens_changed, screens, seat, set_clipboard, Screen, Wl};

/// Re-exports for programs that bind their own Wayland protocols (the shell).
pub mod reexports {
    pub use smithay_client_toolkit as sctk;
    pub use smithay_client_toolkit::reexports::calloop;
    pub use smithay_client_toolkit::reexports::client;
    pub use smithay_client_toolkit::reexports::protocols;
}
