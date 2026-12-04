//! Windows: the console control handler.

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
