//! Linux: SIGINT, SIGTERM and SIGHUP.

use super::STOP;
use std::sync::atomic::Ordering;

pub fn install() {
    // With the `termination` feature this covers SIGINT, SIGTERM and SIGHUP.
    if let Err(e) = ctrlc::set_handler(|| STOP.store(true, Ordering::SeqCst)) {
        eprintln!("warning: can't watch for stop signals: {e}");
    }
}
