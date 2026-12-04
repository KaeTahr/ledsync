//! Developer tool: print what movie mode's bar probes see on one monitor, row by row.
//! Not part of the ledsync program. Run with `cargo run --example bars_probe -- [DISPLAY]`
//! (default "primary") while a letterboxed/pillarboxed picture is on screen.

use ledsync::capture::{self, Regions};
use ledsync::color::Rgb;
use ledsync::error::Result;
use ledsync::layout::Rect;
use ledsync::letterbox;

fn main() -> Result<()> {
    let display = std::env::args().nth(1).unwrap_or_else(|| "primary".into());
    let mut cap = capture::open(&display)?;
    let (w, h) = cap.size();
    let (zones, bands) = letterbox::probes(w, h);
    let one_pixel = Rect { x: 0, y: 0, w: 1, h: 1 };
    cap.set_regions(Regions { zones: vec![one_pixel], bands: vec![one_pixel] });
    cap.set_probes(Regions { zones: zones.clone(), bands });
    let (mut one, mut samples) = ([Rgb::BLACK], vec![Rgb::BLACK; zones.len()]);
    // Wait for a real new frame (Windows returns "no change" for a static screen).
    while !cap.sample(&mut one, Some(&mut samples))? {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    println!("{display} {w}x{h}");
    let (rows, cells) = (letterbox::ROWS as usize, letterbox::CELLS as usize);
    for (e, edge) in letterbox::EDGES.iter().enumerate() {
        println!("-- {edge:?}: row = % from edge | zone | lit cells | brightest channel per cell");
        for r in 0..rows {
            let first = (e * rows + r) * cells;
            let cells = &samples[first..first + cells];
            let lit = cells.iter().filter(|&&c| letterbox::is_lit(c)).count();
            let peaks: Vec<u8> = cells.iter().map(|c| c.r.max(c.g).max(c.b)).collect();
            println!("{r:3} {:?} {lit} {peaks:?}", zones[first]);
        }
    }
    Ok(())
}
