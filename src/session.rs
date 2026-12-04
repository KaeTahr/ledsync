//! Finding strips and preparing them the way the config says — shared by all commands.
//!
//! Also makes sure only one ledsync drives the strips at a time: the first one to open
//! them holds a lock file until it exits. Only [`open_all`] is public (developer tools
//! use it); it takes the lock too.

use crate::config::{Config, StripConfig};
use crate::device::{self, Strip};
use crate::error::{Context, Error, Result};
use std::fs::{File, OpenOptions, TryLockError};
use std::num::NonZeroU32;
use std::sync::OnceLock;

/// A connected strip together with the config entry it was matched to.
#[derive(Debug)]
pub(crate) struct Configured {
    pub(crate) cfg: StripConfig,
    pub(crate) strip: Strip,
}

/// Held (and locked) for the rest of the process once the strips are claimed.
static LOCK: OnceLock<File> = OnceLock::new();

/// Make sure no other ledsync is driving the strips; idempotent within one process.
fn claim() -> Result<()> {
    if LOCK.get().is_some() {
        return Ok(());
    }
    let path = std::env::temp_dir().join("ledsync.lock");
    // No truncation: the file stays empty, and another instance may hold it locked.
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
    let file = file.context(path.display())?;
    match file.try_lock() {
        Ok(()) => {
            let _ = LOCK.set(file);
            Ok(())
        }
        Err(TryLockError::WouldBlock) => {
            Err(Error::new("ledsync is already running — close the LED Sync window first"))
        }
        Err(TryLockError::Error(e)) => Err(e).context(path.display()),
    }
}

/// Open every connected strip, in a stable order (the indices `ledsync list` shows).
pub fn open_all() -> Result<Vec<Strip>> {
    open_strips(device::STARTUP_INFO_TRIES)
}

/// [`open_all`], asking each strip for its info up to `info_tries` times.
fn open_strips(info_tries: NonZeroU32) -> Result<Vec<Strip>> {
    claim()?;
    let mut strips = Vec::new();
    for path in device::list_paths()? {
        match Strip::open(&path, info_tries) {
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

/// Apply a config entry to a strip: handshake, wire order, controller brightness.
/// Brightness must be set before frames are sent — it only applies to later frames.
fn configure(mut strip: Strip, cfg: &StripConfig, brightness: u8) -> Result<Strip> {
    strip.set_wire_map(cfg.wire_map()?);
    strip.prepare();
    strip.set_brightness(brightness)?;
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
pub(crate) fn open_configured(config: &Config) -> Result<Vec<Configured>> {
    let mut pool = open_all()?;
    let brightness = config.controller_brightness();
    let mut out = Vec::new();
    for cfg in &config.strips {
        match take(&mut pool, cfg.uuid.as_deref()) {
            Some(strip) => {
                out.push(Configured { strip: configure(strip, cfg, brightness)?, cfg: cfg.clone() })
            }
            None => eprintln!("warning: strip {} is not connected", cfg.name()),
        }
    }
    if out.is_empty() {
        return Err(Error::new("none of the strips in the config is connected"));
    }
    Ok(out)
}

/// Find a configured strip again after it dropped off (unplugged, USB reset).
pub(crate) fn reconnect(config: &Config, cfg: &StripConfig) -> Option<Strip> {
    let mut pool = open_strips(device::RECONNECT_INFO_TRIES).ok()?;
    configure(take(&mut pool, cfg.uuid.as_deref())?, cfg, config.controller_brightness()).ok()
}

/// Best-effort: turn every strip off (used when a command ends).
pub(crate) fn turn_off<'a>(strips: impl IntoIterator<Item = &'a mut Configured>) {
    for c in strips {
        let _ = c.strip.off();
    }
}
