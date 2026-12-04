//! `ledsync stress` — a moving rainbow on every strip at the configured frame rate,
//! to check the controller keeps up with full per-LED frames before using `run`.

use super::frame_loop;
use crate::color::Rgb;
use crate::config::Config;
use crate::error::Result;
use crate::session;
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_secs(10);

/// Fully saturated colour for a hue in [0, 1).
#[allow(clippy::cast_possible_truncation)] // h·6 is in [0, 6); fract·255 in [0, 255)
fn hue(h: f32) -> Rgb {
    let x = (h.rem_euclid(1.0) * 6.0) as u32;
    let f = ((h.rem_euclid(1.0) * 6.0).fract() * 255.0) as u8;
    match x {
        0 => Rgb::new(255, f, 0),
        1 => Rgb::new(255 - f, 255, 0),
        2 => Rgb::new(0, 255, f),
        3 => Rgb::new(0, 255 - f, 255),
        4 => Rgb::new(f, 0, 255),
        _ => Rgb::new(255, 0, 255 - f),
    }
}

pub fn stress(path: &str) -> Result<()> {
    let config = Config::load(path)?;
    let mut strips = session::open_configured(&config)?;
    println!("rainbow on {} strip(s) at {} fps for {DURATION:?}…", strips.len(), config.fps);
    let (mut frames, mut slowest) = (0u32, Duration::ZERO);
    let result = frame_loop(config.fps, Some(DURATION), |elapsed| {
        let t0 = Instant::now();
        for c in &mut strips {
            let n = c.strip.led_count();
            let shift = elapsed.as_secs_f32() / 3.0;
            let leds: Vec<Rgb> = (0..n).map(|i| hue(i as f32 / n as f32 + shift)).collect();
            c.strip.send_leds(&leds)?;
        }
        frames += 1;
        slowest = slowest.max(t0.elapsed());
        Ok(())
    });
    session::turn_off(&mut strips);
    result?;
    let expected = config.fps as u64 * DURATION.as_secs();
    println!("sent {frames}/{expected} frames per strip; slowest frame took {slowest:?}");
    if (frames as u64) < expected * 9 / 10 {
        println!("warning: fell behind — the strip can't take full frames at this rate");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::hue;
    use crate::color::Rgb;

    #[test]
    fn hue_wheel_primaries() {
        assert_eq!(hue(0.0), Rgb::new(255, 0, 0));
        assert_eq!(hue(1.0 / 3.0), Rgb::new(0, 255, 0));
        assert_eq!(hue(2.0 / 3.0), Rgb::new(0, 0, 255));
    }
}
