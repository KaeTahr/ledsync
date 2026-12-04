//! Stop requests (Ctrl+C, closing the window, SIGTERM…) and a clean exit.
//!
//! Commands poll [`requested`] and turn the LEDs off before returning; `main` then calls
//! [`finished`]. On Windows, closing the console window kills the process as soon as the
//! handler returns, so the handler waits for [`finished`] (up to a few seconds) first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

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

#[cfg(windows)]
mod platform {
    use super::{DONE, STOP};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::System::Console::{
        SetConsoleCtrlHandler, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
    };

    /// Windows ends the process ~5 s after a close event; stay under that.
    const CLOSE_GRACE: Duration = Duration::from_millis(4500);

    unsafe extern "system" fn handler(event: u32) -> BOOL {
        STOP.store(true, Ordering::SeqCst);
        if matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
            // Returning lets Windows kill the process, so wait for the LEDs-off cleanup.
            let start = Instant::now();
            while !DONE.load(Ordering::SeqCst) && start.elapsed() < CLOSE_GRACE {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        true.into()
    }

    pub fn install() {
        // SAFETY: `handler` is a valid handler routine for the life of the process.
        if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(handler), true) } {
            eprintln!("warning: can't watch for the window closing: {e}");
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::STOP;
    use std::sync::atomic::Ordering;

    pub fn install() {
        // With the `termination` feature this covers SIGINT, SIGTERM and SIGHUP.
        if let Err(e) = ctrlc::set_handler(|| STOP.store(true, Ordering::SeqCst)) {
            eprintln!("warning: can't watch for stop signals: {e}");
        }
    }
}
