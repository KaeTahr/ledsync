//! Stop requests (Ctrl+C, closing the window, SIGTERM…) and a clean exit.
//!
//! Commands poll [`requested`] and turn the LEDs off before returning; `main` then calls
//! [`finished`]. On Windows, the process can be killed as soon as a close or
//! end-of-session handler returns, so both the console handler and the hidden
//! end-session window (shutdown, restart, sign-out) wait for [`finished`] (up to a few
//! seconds) first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(windows)]
use windows as backend;
#[cfg(windows)]
pub use windows::END_SESSION_WINDOW_CLASS;

static STOP: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);
static INSTALL: Once = Once::new();

/// Start listening for stop requests (safe to call more than once).
pub fn install() {
    INSTALL.call_once(backend::install);
}

/// True once the user asked ledsync to stop.
pub fn requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Cleanup is done; a waiting close handler may now let the process end.
pub fn finished() {
    DONE.store(true, Ordering::SeqCst);
}

/// Ask the running command to stop (called from the platform handlers).
fn request_stop() {
    STOP.store(true, Ordering::SeqCst);
}
