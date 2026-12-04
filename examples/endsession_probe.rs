//! Developer tool: pretend Windows is ending the session, to test the LEDs-off path
//! without rebooting. Not part of the ledsync program. Start sync (`ledsync start`), then
//! run `cargo run --example endsession_probe -- <cmd>`:
//!
//!   cancel   WM_ENDSESSION(FALSE), as when a shutdown is cancelled: sync keeps running
//!   end      WM_QUERYENDSESSION, then WM_ENDSESSION(TRUE): ledsync turns the LEDs off
//!
//! This checks how ledsync handles the messages, not that Windows delivers them: for
//! that, sign out or reboot with sync running.

#[cfg(windows)]
fn main() {
    use ledsync::END_SESSION_WINDOW_CLASS;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };

    let cmd = std::env::args().nth(1).unwrap_or_default();
    let class = HSTRING::from(END_SESSION_WINDOW_CLASS);
    // SAFETY: `class` is a valid wide string for the duration of the call.
    let Ok(hwnd) = (unsafe { FindWindowW(&class, None) }) else {
        eprintln!("no ledsync window found; is sync running?");
        std::process::exit(1);
    };
    let send = |msg, wparam| {
        // SAFETY: `hwnd` was just found; these messages carry plain integers.
        let reply = unsafe { SendMessageW(hwnd, msg, WPARAM(wparam), LPARAM(0)) };
        reply.0
    };
    match cmd.as_str() {
        "cancel" => {
            send(WM_ENDSESSION, 0);
            println!("sent WM_ENDSESSION(FALSE); sync should still be running");
        }
        "end" => {
            let allowed = send(WM_QUERYENDSESSION, 0);
            println!("WM_QUERYENDSESSION -> {allowed} (1 = allows shutdown)");
            send(WM_ENDSESSION, 1);
            println!("sent WM_ENDSESSION(TRUE); the LEDs should be off");
        }
        _ => {
            eprintln!("usage: endsession_probe cancel|end");
            std::process::exit(2);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("endsession_probe is Windows only");
}
