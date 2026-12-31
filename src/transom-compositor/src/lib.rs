//! Transom's compositor library (started from Smithay's anvil example; MIT
//! licence, see LICENSE-smithay-anvil.txt).

#![warn(rust_2018_idioms)]
// If no backend is enabled, a large portion of the codebase is unused.
// So silence this useless warning for the CI.
#![cfg_attr(
    not(any(feature = "winit", feature = "x11", feature = "udev")),
    allow(dead_code, unused_imports)
)]

#[cfg(any(feature = "udev", feature = "xwayland"))]
pub mod cursor;
pub mod capture;
pub mod drawing;
pub mod focus;
pub mod foreign;
pub mod input_handler;
pub mod night;
pub mod touch;
pub mod displays;
pub mod power;
pub mod log_cap;
pub mod prompt;
pub mod render;
pub mod screens;
pub mod shell;
pub mod ui;
pub mod state;
pub mod switcher;
#[cfg(feature = "udev")]
pub mod udev;
#[cfg(feature = "udev")]
pub mod access;
pub mod headless;

pub use state::{AnvilState, ClientState};
