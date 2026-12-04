//! Windows: the console control handler, plus a hidden window for the end of the session.
//!
//! The console handler covers Ctrl+C and closing the window. Windows stops sending it
//! CTRL_SHUTDOWN_EVENT / CTRL_LOGOFF_EVENT once a process has loaded user32.dll (ours
//! has: capture and HID pull it in), and sends WM_QUERYENDSESSION / WM_ENDSESSION to the
//! process's top-level windows instead. So ledsync keeps one hidden top-level window
//! (message-only windows don't get those broadcasts) on its own thread.

use super::{DONE, STOP};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
};

/// Window class of the hidden end-of-session window (`examples/endsession_probe` finds
/// it by this name).
pub const END_SESSION_WINDOW_CLASS: &str = "ledsync-end-session";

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

/// What the hidden window does with a message.
#[derive(Debug, PartialEq, Eq)]
enum EndSession {
    /// WM_QUERYENDSESSION: never veto; cleanup waits for WM_ENDSESSION.
    Allow,
    /// WM_ENDSESSION, session really ending: stop and wait for the LEDs to go off.
    StopAndWait,
    /// WM_ENDSESSION, shutdown cancelled: carry on syncing.
    Ignore,
    /// WM_CLOSE (e.g. `taskkill` without /f): stop like Ctrl+C. Default handling would
    /// destroy the window and quietly stop watching for shutdown.
    Stop,
    /// Anything else: default handling.
    Default,
}

fn on_message(msg: u32, wparam: usize) -> EndSession {
    match msg {
        WM_QUERYENDSESSION => EndSession::Allow,
        WM_ENDSESSION if wparam != 0 => EndSession::StopAndWait,
        WM_ENDSESSION => EndSession::Ignore,
        WM_CLOSE => EndSession::Stop,
        _ => EndSession::Default,
    }
}

/// Window procedure: nothing in here may panic (release builds abort on panic, which
/// would leave the LEDs on), so it only stores flags and waits.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match on_message(msg, wparam.0) {
        EndSession::Allow => LRESULT(1),
        EndSession::StopAndWait => {
            stop_and_wait_for_cleanup();
            LRESULT(0)
        }
        EndSession::Ignore => LRESULT(0),
        EndSession::Stop => {
            STOP.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        // SAFETY: forwarding the window procedure's own arguments unchanged.
        EndSession::Default => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Create the hidden window and pump its messages until the process ends.
fn run_end_session_window() -> windows::core::Result<()> {
    let class = HSTRING::from(END_SESSION_WINDOW_CLASS);
    // SAFETY: None asks for the handle of the running exe, which outlives this thread.
    let instance = unsafe { GetModuleHandleW(None) }?.into();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `wc` and the class name it points to live until the call returns; the
    // class is registered once, by this one thread.
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(windows::core::Error::from_win32());
    }
    // A top-level window (no parent, not HWND_MESSAGE) that is never shown; dwExStyle 0
    // as Microsoft's SetConsoleCtrlHandler notes suggest.
    // SAFETY: the class was registered above; all pointers are valid for the call.
    let _hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(class.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            instance,
            None,
        )
    }?;
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid out-parameter; GetMessageW returns 0 on WM_QUIT and -1 on
    // error, both of which end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was just filled in by GetMessageW.
        unsafe { DispatchMessageW(&msg) };
    }
    Ok(())
}

pub fn install() {
    // SAFETY: `handler` is a valid handler routine for the life of the process.
    if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(handler), true) } {
        eprintln!("warning: can't watch for the window closing: {e}");
    }
    let spawned = std::thread::Builder::new().name("end-session".into()).spawn(|| {
        if let Err(e) = run_end_session_window() {
            eprintln!("warning: can't watch for shutdown or sign-out: {e}");
        }
    });
    if let Err(e) = spawned {
        eprintln!("warning: can't watch for shutdown or sign-out: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use windows::Win32::UI::WindowsAndMessaging::WM_PAINT;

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

    #[test]
    fn query_end_session_is_always_allowed() {
        assert_eq!(on_message(WM_QUERYENDSESSION, 0), EndSession::Allow);
    }

    #[test]
    fn end_session_stops_only_when_the_session_really_ends() {
        assert_eq!(on_message(WM_ENDSESSION, 1), EndSession::StopAndWait);
        assert_eq!(on_message(WM_ENDSESSION, 0), EndSession::Ignore);
    }

    #[test]
    fn close_stops_without_destroying_the_window() {
        assert_eq!(on_message(WM_CLOSE, 0), EndSession::Stop);
    }

    #[test]
    fn other_messages_get_default_handling() {
        assert_eq!(on_message(WM_PAINT, 0), EndSession::Default);
    }
}
