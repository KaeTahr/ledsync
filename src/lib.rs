//! ledsync — screen sync for Robobloq SyncLight LED strips.
//!
//! Data flow for `run`: capture (screen edges) → layout zones → colour filter →
//! device (power cap, wire order, USB HID).

pub mod capture;
pub mod color;
pub mod commands;
pub mod config;
pub mod device;
pub mod error;
pub mod layout;
pub mod letterbox;
pub mod protocol;
pub mod session;
pub mod shutdown;
