//! `ledsync test` — light each edge a different colour to check the layout.

use super::frame_loop;
use crate::color::Rgb;
use crate::config::Config;
use crate::error::Result;
use crate::layout::{Edge, Layout};
use crate::session;
use std::time::Duration;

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

/// Show the pattern until Ctrl+C or `limit`, resending once a second in case the
/// strip falls back to its own effect when frames stop.
pub fn test(path: &str, limit: Option<Duration>) -> Result<()> {
    let config = Config::load(path)?;
    let mut strips = session::open_configured(&config)?;
    let patterns: Vec<Vec<Rgb>> = strips.iter().map(|c| pattern(&c.cfg.layout())).collect();
    for c in &strips {
        println!("strip {} (monitor {}): showing pattern", c.cfg.name(), c.cfg.display);
    }
    println!("Expected: left red, top green, right blue, bottom white; LED #1 white.");
    println!("Press Ctrl+C to finish.");
    let result = frame_loop(1, limit, |_| {
        strips.iter_mut().zip(&patterns).try_for_each(|(c, p)| c.strip.send_leds(p))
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
