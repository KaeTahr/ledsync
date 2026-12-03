//! `ledsync start` (the default, used by the shortcut) — do whatever `mode` the config says.
//!
//! Every mode except "off" keeps running until stopped, so closing the window always
//! turns the LEDs off.

use super::{frame_loop, run};
use crate::config::{Config, Mode};
use crate::error::Result;
use crate::session::{self, Configured};
use std::time::Duration;

/// How often the idle loop checks for a stop request.
const IDLE_FPS: u32 = 4;

pub fn start(path: &str, limit: Option<Duration>) -> Result<()> {
    let config = Config::load(path)?;
    match config.mode {
        Mode::Sync => run::sync(&config, limit),
        Mode::Off => {
            let mut strips = session::open_configured(&config)?;
            session::turn_off(&mut strips);
            println!("LEDs off");
            Ok(())
        }
        Mode::Effect | Mode::Preset | Mode::Color | Mode::Warm => {
            let mut strips = session::open_configured(&config)?;
            let result = show(&config, &mut strips)
                .and_then(|()| frame_loop(IDLE_FPS, limit, |_| idle(&mut strips)));
            session::turn_off(&mut strips);
            println!("stopped, LEDs off");
            result
        }
    }
}

/// Put the configured effect or colour on every strip (brightness is already set).
fn show(config: &Config, strips: &mut [Configured]) -> Result<()> {
    for c in strips.iter_mut() {
        match config.static_color() {
            Some(color) => c.strip.fill(color)?,
            None => {
                // Effects only take brightness sent while they run, followed by the effect
                // again (SyncLight's order; checked on hardware).
                let e = &config.effect;
                c.strip.set_effect_speed(e.speed)?;
                c.strip.set_effect(e.style, e.number)?;
                c.strip.set_brightness(config.controller_brightness())?;
                c.strip.set_effect(e.style, e.number)?;
            }
        }
    }
    println!(
        "showing {:?} at {} % brightness — close this window or press Ctrl+C to turn off",
        config.mode, config.brightness
    );
    Ok(())
}

/// Nothing to stream: just keep the strips' reply queues empty.
fn idle(strips: &mut [Configured]) -> Result<()> {
    strips.iter_mut().for_each(|c| c.strip.drain());
    Ok(())
}
