//! Windows: the console control handler.

use super::{DONE, STOP};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::BOOL;
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
};

/// Windows ends the process ~5 s after a close or end-of-session event; stay under that.
const GRACE: Duration = Duration::from_millis(4500);

/// Ask the command loop to stop, then hold off Windows until the LEDs are off (or
/// [`GRACE`] runs out): once a handler returns, Windows may end the process at any time.
fn stop_and_wait_for_cleanup() {
    STOP.store(true, Ordering::SeqCst);
    wait_until(&DONE, GRACE);
}

/// Wait until `flag` is set or `limit` has passed; true if the flag was set in time.
fn wait_until(flag: &AtomicBool, limit: Duration) -> bool {
    let start = Instant::now();
    while !flag.load(Ordering::SeqCst) {
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

unsafe extern "system" fn handler(event: u32) -> BOOL {
    if matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
        stop_and_wait_for_cleanup();
    } else {
        // Ctrl+C / Ctrl+Break: the process keeps running, so no need to wait.
        STOP.store(true, Ordering::SeqCst);
    }
    true.into()
}

pub fn install() {
    // SAFETY: `handler` is a valid handler routine for the life of the process.
    if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(handler), true) } {
        eprintln!("warning: can't watch for the window closing: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn wait_returns_as_soon_as_the_flag_is_set() {
        let flag = Arc::new(AtomicBool::new(false));
        let setter = Arc::clone(&flag);
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            setter.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        assert!(wait_until(&flag, Duration::from_secs(10)));
        assert!(start.elapsed() < Duration::from_secs(5));
        t.join().unwrap();
    }

    #[test]
    fn wait_gives_up_after_the_limit() {
        let flag = AtomicBool::new(false);
        let start = Instant::now();
        assert!(!wait_until(&flag, Duration::from_millis(100)));
        assert!(start.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn wait_is_immediate_when_already_set() {
        assert!(wait_until(&AtomicBool::new(true), Duration::ZERO));
    }
}
