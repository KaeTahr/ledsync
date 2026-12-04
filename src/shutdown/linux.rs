//! Linux: SIGINT, SIGTERM and SIGHUP (ctrlc with its `termination` feature).

pub fn install() {
    if let Err(e) = ctrlc::set_handler(super::request_stop) {
        eprintln!("warning: can't watch for stop signals: {e}");
    }
}
