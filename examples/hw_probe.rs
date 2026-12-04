//! Developer tool: send one controller command at a time to check hardware behaviour.
//! Not part of the ledsync program. Run with `cargo run --example hw_probe -- <cmd>`.
//!
//!   info                       re-read every strip's info (brightness level, firmware)
//!   bright LEVEL [N]           controller brightness 5–255
//!   effect animated|music K [N] built-in effect K (1–7)
//!   speed S [N]                animated effect speed 0–100
//!   fill R G B [N]             one colour (a normal frame)
//!
//! N = strip index from `ledsync list`; default all strips.

use ledsync::color::Rgb;
use ledsync::device::Strip;
use ledsync::error::{Error, Result};
use ledsync::protocol::{EffectNumber, EffectStyle};
use ledsync::session;

fn num<T: std::str::FromStr>(args: &[String], i: usize, what: &str) -> Result<T> {
    let raw = args.get(i).ok_or_else(|| Error::new(format!("missing {what}")))?;
    raw.parse().map_err(|_| Error::new(format!("bad {what}: {raw}")))
}

/// Run `f` on the selected strips (argument `i`, or all).
fn each(args: &[String], i: usize, mut f: impl FnMut(&mut Strip) -> Result<()>) -> Result<()> {
    let which = args.get(i).map(String::as_str);
    for (n, strip) in session::open_all()?.iter_mut().enumerate() {
        if which.is_none_or(|w| w == n.to_string()) {
            f(strip)?;
            println!("strip [{n}] done");
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") => {
            for (n, s) in session::open_all()?.iter().enumerate() {
                println!("[{n}] {:?}", s.info());
            }
            Ok(())
        }
        Some("bright") => {
            let level: u8 = num(&args, 1, "level")?;
            each(&args, 2, |s| s.set_brightness(level))
        }
        Some("effect") => {
            let style = match args.get(1).map(String::as_str) {
                Some("animated") => EffectStyle::Animated,
                Some("music") => EffectStyle::Music,
                _ => return Err(Error::new("style must be animated or music")),
            };
            let number = EffectNumber::try_from(num::<u8>(&args, 2, "effect number")?)?;
            each(&args, 3, |s| s.set_effect(style, number))
        }
        Some("speed") => {
            let speed: u8 = num(&args, 1, "speed")?;
            each(&args, 2, |s| s.set_effect_speed(speed))
        }
        Some("fill") => {
            let c = Rgb::new(num(&args, 1, "R")?, num(&args, 2, "G")?, num(&args, 3, "B")?);
            each(&args, 4, |s| {
                s.prepare();
                s.fill(c)
            })
        }
        _ => Err(Error::new("commands: info | bright | effect | speed | fill — see source")),
    }
}
