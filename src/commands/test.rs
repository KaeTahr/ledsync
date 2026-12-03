//! `ledsync test` — light each edge a different colour to check the layout.

use super::frame_loop;
use crate::color::Rgb;
use crate::config::Config;
use crate::error::Result;
use crate::layout::{Edge, Layout};
use crate::session;

const MARKER: Rgb = Rgb::new(80, 80, 80);

/// Left red, top green, right blue, bottom white; LED #1 white marks the start.
fn pattern(layout: &Layout) -> Vec<Rgb> {
    let mut leds: Vec<Rgb> = layout
        .edges()
        .into_iter()
        .map(|e| match e {
            Edge::Left => Rgb::new(120, 0, 0),
            Edge::Top => Rgb::new(0, 120, 0),
            Edge::Right => Rgb::new(0, 0, 120),
            Edge::Bottom => Rgb::new(70, 70, 70),
        })
        .collect();
    if let Some(first) = leds.first_mut() {
        *first = MARKER;
    }
    leds
}

pub fn test(path: &str) -> Result<()> {
    let config = Config::load(path)?;
    let mut strips = session::open_configured(&config)?;
    for c in &mut strips {
        c.strip.send_leds(&pattern(&c.cfg.layout()))?;
        println!("strip {} (monitor {}): pattern shown", c.cfg.name(), c.cfg.display);
    }
    println!("Expected: left red, top green, right blue, bottom white; LED #1 white.");
    println!("Press Ctrl+C to finish.");
    // Keep draining replies while the pattern is on.
    let result = frame_loop(10, None, |_| {
        strips.iter_mut().for_each(|c| c.strip.drain());
        Ok(())
    });
    session::turn_off(&mut strips);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_marks_start_and_edges() {
        let layout = Layout { left: 2, top: 3, right: 2, bottom: 0, reverse: false, depth: 0.1 };
        let p = pattern(&layout);
        assert_eq!(p.len(), 7);
        assert_eq!(p[0], MARKER);
        assert_eq!(p[1], Rgb::new(120, 0, 0));
        assert_eq!(p[2], Rgb::new(0, 120, 0));
        assert_eq!(p[6], Rgb::new(0, 0, 120));
    }
}
