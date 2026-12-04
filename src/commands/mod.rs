//! One file per CLI command, plus the frame loop they share.

mod fill;
mod init;
mod list;
mod run;
mod start;
mod stress;
mod test;

pub use fill::{fill, off};
pub use init::{init, upgrade};
pub use list::list;
pub use run::run;
pub use start::start;
pub use stress::stress;
pub use test::test;

use crate::error::Result;
use crate::shutdown;
use std::time::{Duration, Instant};

/// Call `tick` `fps` times a second until a stop request (Ctrl+C, window closed, …),
/// `limit` elapses, or `tick` fails. `tick` gets the time since the loop started.
/// Callers turn the LEDs off afterwards.
pub(crate) fn frame_loop(
    fps: u32,
    limit: Option<Duration>,
    mut tick: impl FnMut(Duration) -> Result<()>,
) -> Result<()> {
    shutdown::install();
    // `fps` comes from a validated config or a constant; max(1) only rules out ÷0.
    let frame = Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
    let start = Instant::now();
    while !shutdown::requested() && limit.is_none_or(|l| start.elapsed() < l) {
        let t0 = Instant::now();
        tick(start.elapsed())?;
        if let Some(rest) = frame.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    Ok(())
}
