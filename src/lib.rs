//! ledsync — screen sync for Robobloq SyncLight LED strips.
//!
//! Data flow for `run`: capture (screen edges) → layout zones → colour filter →
//! device (power cap, wire order, USB HID).

#![warn(missing_debug_implementations)]

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("ledsync supports Windows and Linux only (device, capture and shutdown backends)");

pub mod capture;
pub mod cli;
pub mod color;
pub(crate) mod commands;
pub mod config;
pub mod device;
pub mod error;
pub mod layout;
pub mod letterbox;
pub mod protocol;
pub mod session;
pub(crate) mod shutdown;

/// Class name of the hidden window that watches for shutdown and sign-out (for probes).
#[cfg(windows)]
pub use shutdown::END_SESSION_WINDOW_CLASS;
