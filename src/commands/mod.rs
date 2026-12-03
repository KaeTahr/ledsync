//! One file per CLI command, plus the frame loop they share.

mod fill;
mod init;
mod list;
mod run;
mod stress;
mod test;

pub use fill::{fill, off};
pub use init::{init, upgrade};
pub use list::list;
pub use run::run;
pub use stress::stress;
pub use test::test;

use crate::error::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Call `tick` `fps` times a second until Ctrl+C, `limit` elapses, or `tick` fails.
/// `tick` gets the time since the loop started.
pub(crate) fn frame_loop(
    fps: u32,
    limit: Option<Duration>,
    mut tick: impl FnMut(Duration) -> Result<()>,
) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    // Fails only if a handler is already set, which a single command never does.
    let _ = ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst));

    let frame = Duration::from_secs_f64(1.0 / fps.clamp(1, 60) as f64);
    let start = Instant::now();
    while !stop.load(Ordering::SeqCst) && limit.is_none_or(|l| start.elapsed() < l) {
        let t0 = Instant::now();
        tick(start.elapsed())?;
        if let Some(rest) = frame.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    Ok(())
}
