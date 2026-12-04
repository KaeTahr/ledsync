//! Stop requests (Ctrl+C, closing the window, SIGTERM…) and a clean exit.
//!
//! Commands poll [`requested`] and turn the LEDs off before returning; `main` then calls
//! [`finished`]. On Windows, closing the console window kills the process as soon as the
//! handler returns, so the handler waits for [`finished`] (up to a few seconds) first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;
#[cfg(windows)]
pub use windows::END_SESSION_WINDOW_CLASS;

static STOP: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);
static INSTALL: Once = Once::new();

/// Start listening for stop requests (safe to call more than once).
pub fn install() {
    INSTALL.call_once(platform::install);
}

/// True once the user asked ledsync to stop.
pub fn requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Cleanup is done; a waiting close handler may now let the process end.
pub fn finished() {
    DONE.store(true, Ordering::SeqCst);
}
