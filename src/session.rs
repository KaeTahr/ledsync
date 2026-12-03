//! Finding strips and preparing them the way the config says — shared by all commands.

use crate::config::{Config, StripConfig};
use crate::device::{self, Strip};
use crate::error::{Error, Result};

/// A connected strip together with the config entry it was matched to.
pub struct Configured {
    pub cfg: StripConfig,
    pub strip: Strip,
}

/// Open every connected strip, in a stable order (the indices `ledsync list` shows).
pub fn open_all() -> Result<Vec<Strip>> {
    let mut strips = Vec::new();
    for path in device::list_paths()? {
        match Strip::open(&path) {
            Ok(s) => strips.push(s),
            Err(e) => eprintln!("warning: {e}"),
        }
    }
    if strips.is_empty() {
        return Err(Error::new(
            "no SyncLight strip found — is it plugged in, and is SyncLight closed? (it locks the strips)",
        ));
    }
    Ok(strips)
}

/// Remove the strip with this UUID (or, with no UUID, the first one) from `pool`.
fn take(pool: &mut Vec<Strip>, uuid: Option<&str>) -> Option<Strip> {
    let idx = match uuid {
        Some(u) => pool.iter().position(|s| s.uuid() == Some(u))?,
        None if !pool.is_empty() => 0,
        None => return None,
    };
    Some(pool.remove(idx))
}

/// Apply a config entry to a strip and send the connect handshake.
fn configure(mut strip: Strip, cfg: &StripConfig) -> Result<Strip> {
    strip.set_wire_map(cfg.wire_map()?);
    strip.prepare();
    let configured = cfg.layout().led_count() as usize;
    if strip.info().is_some() && configured != strip.led_count() {
        eprintln!(
            "warning: config gives strip {} {configured} LEDs but it reports {}",
            cfg.name(),
            strip.led_count()
        );
    }
    Ok(strip)
}

/// Every strip named in the config that is connected, ready to use.
pub fn open_configured(config: &Config) -> Result<Vec<Configured>> {
    let mut pool = open_all()?;
    let mut out = Vec::new();
    for cfg in &config.strips {
        match take(&mut pool, cfg.uuid.as_deref()) {
            Some(strip) => out.push(Configured { strip: configure(strip, cfg)?, cfg: cfg.clone() }),
            None => eprintln!("warning: strip {} is not connected", cfg.name()),
        }
    }
    if out.is_empty() {
        return Err(Error::new("none of the strips in the config is connected"));
    }
    Ok(out)
}

/// Find a configured strip again after it dropped off (unplugged, USB reset).
pub fn reconnect(cfg: &StripConfig) -> Option<Strip> {
    let mut pool = open_all().ok()?;
    configure(take(&mut pool, cfg.uuid.as_deref())?, cfg).ok()
}

/// Best-effort: turn every strip off (used when a command ends).
pub fn turn_off(strips: &mut [Configured]) {
    for c in strips {
        let _ = c.strip.off();
    }
}
