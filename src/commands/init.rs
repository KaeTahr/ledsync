//! `ledsync init` — write a commented config for the connected strips, or with
//! `--upgrade` rewrite an existing config in the current commented format.

use crate::capture;
use crate::config::{Config, StripConfig};
use crate::error::{Context, Result};
use crate::layout::default_split;
use crate::session;

/// Strip i is assigned to monitor i; `ledsync test` shows whether that guess is right.
pub fn init(path: &str) -> Result<()> {
    let strips = session::open_all()?;
    let monitors = capture::monitors()?;
    let mut config = Config::default();
    for (i, strip) in strips.iter().enumerate() {
        let monitor = monitors.get(i).or(monitors.first());
        let aspect = monitor.map_or(16.0 / 9.0, |m| m.w as f32 / m.h as f32);
        let display = monitor.map_or_else(|| "primary".to_string(), |m| m.name.clone());
        #[allow(clippy::cast_possible_truncation)] // a strip has at most MAX_LEDS (255)
        let split = default_split(strip.led_count() as u32, aspect);
        config.strips.push(StripConfig::new(strip.uuid().map(str::to_string), display, split));
    }
    config.save(path, false)?;
    println!(
        "wrote {path} with {} strip(s). Next: `ledsync test` to check the layout.",
        config.strips.len()
    );
    Ok(())
}

/// First unused backup name: `<path>.bak`, then `<path>.bak2`, `<path>.bak3`, …
fn backup_name(path: &str) -> String {
    let candidate = |n: u32| match n {
        1 => format!("{path}.bak"),
        n => format!("{path}.bak{n}"),
    };
    (1..).map(candidate).find(|p| !std::path::Path::new(p).exists()).expect("unbounded")
}

/// Rewrite `path` in the current commented format, keeping every setting and strip.
/// Works without the strips connected. The old file is kept as a new numbered backup,
/// so earlier backups are never overwritten.
pub fn upgrade(path: &str) -> Result<()> {
    let config = Config::load(path)?;
    let backup = backup_name(path);
    std::fs::copy(path, &backup).context(format!("backing up to {backup}"))?;
    config.save(path, true)?;
    println!("upgraded {path} (old version saved as {backup})");
    Ok(())
}
