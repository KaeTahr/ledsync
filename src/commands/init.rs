//! `ledsync init` — write a commented config for the connected strips, or with
//! `--upgrade` rewrite an existing config in the current commented format.

use crate::capture;
use crate::config::{self, Config, StripConfig};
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
/// so earlier backups are never overwritten. A file already in the current format is
/// checked but left as it is (the installers call this every time).
pub fn upgrade(path: &str) -> Result<()> {
    let text = config::read(path)?;
    let config = Config::parse(&text).context(path)?;
    if config::is_current_format(&text) {
        println!("{path} is already in the current format; left as it is");
        return Ok(());
    }
    let backup = backup_name(path);
    std::fs::copy(path, &backup).context(format!("backing up to {backup}"))?;
    config.save(path, true)?;
    println!("upgraded {path} (old version saved as {backup})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// A config file in its own scratch directory, removed when dropped.
    struct Scratch {
        dir: std::path::PathBuf,
        file: String,
    }

    impl Scratch {
        fn new(name: &str, text: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("ledsync-upgrade-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("ledsync.toml").to_string_lossy().into_owned();
            std::fs::write(&file, text).unwrap();
            Scratch { dir, file }
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.file).unwrap()
        }

        fn has_backup(&self) -> bool {
            Path::new(&format!("{}.bak", self.file)).exists()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn current() -> String {
        Config::default().to_commented_toml().unwrap()
    }

    #[test]
    fn a_current_file_is_left_as_it_is() {
        let s = Scratch::new("current", &current());
        upgrade(&s.file).unwrap();
        assert_eq!(s.text(), current());
        assert!(!s.has_backup());
    }

    #[test]
    fn a_current_file_with_a_typo_is_reported_and_left_as_it_is() {
        let broken = current().replace("fps = 30", "fps = 0");
        let s = Scratch::new("typo", &broken);
        let err = upgrade(&s.file).unwrap_err().to_string();
        assert!(err.contains("fps = 0"), "{err}");
        assert_eq!(s.text(), broken);
        assert!(!s.has_backup());
    }

    #[test]
    fn an_old_file_is_upgraded_with_a_backup() {
        let s = Scratch::new("old", "fps = 25\n");
        upgrade(&s.file).unwrap();
        assert!(config::is_current_format(&s.text()));
        assert!(s.text().contains("fps = 25"));
        assert!(s.has_backup());
    }
}
