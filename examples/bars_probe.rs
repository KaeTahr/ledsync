//! Developer tool: print what movie mode's bar probes see on one monitor, row by row.
//! Not part of the ledsync program. Run with `cargo run --example bars_probe -- [DISPLAY]`
//! (default "primary") while a letterboxed/pillarboxed picture is on screen.

use ledsync::capture;
use ledsync::color::Rgb;
use ledsync::error::Result;
use ledsync::layout::Rect;
use ledsync::letterbox;

const ROWS: usize = 25;
const CELLS: usize = 8;

fn main() -> Result<()> {
    let display = std::env::args().nth(1).unwrap_or_else(|| "primary".into());
    let mut cap = capture::open(&display)?;
    let (w, h) = cap.size();
    let (zones, bands) = letterbox::probes(w, h);
    cap.set_regions(vec![Rect { x: 0, y: 0, w: 1, h: 1 }], vec![Rect::screen(w, h)]);
    cap.set_probes(zones.clone(), bands);
    let (mut one, mut samples) = ([Rgb::BLACK], vec![Rgb::BLACK; zones.len()]);
    // Wait for a real new frame (Windows returns "no change" for a static screen).
    while !cap.sample(&mut one, Some(&mut samples))? {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    println!("{display} {w}x{h}");
    for (e, name) in ["top", "bottom", "left", "right"].iter().enumerate() {
        println!("-- {name}: row = % from edge | zone | lit cells | brightest channel per cell");
        for r in 0..ROWS {
            let first = (e * ROWS + r) * CELLS;
            let cells = &samples[first..first + CELLS];
            let lit = cells.iter().filter(|c| c.r.max(c.g).max(c.b) > 16).count();
            let peaks: Vec<u8> = cells.iter().map(|c| c.r.max(c.g).max(c.b)).collect();
            println!("{r:3} {:?} {lit} {peaks:?}", zones[first]);
        }
    }
    Ok(())
}
