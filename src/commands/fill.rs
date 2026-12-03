//! `ledsync fill R G B [N|all]` and `ledsync off` — no config needed.

use crate::color::Rgb;
use crate::error::{Error, Result};
use crate::session;

pub fn fill(args: &[String]) -> Result<()> {
    let [r, g, b] = match args {
        [r, g, b, ..] => [r, g, b].map(|s| s.parse::<u8>()),
        _ => return Err(Error::new("usage: ledsync fill R G B [N|all]")),
    };
    let color = Rgb::new(
        r.map_err(|_| "R must be 0-255")?,
        g.map_err(|_| "G must be 0-255")?,
        b.map_err(|_| "B must be 0-255")?,
    );
    set_all(color, args.get(3).map_or("all", String::as_str))
}

pub fn off() -> Result<()> {
    set_all(Rgb::BLACK, "all")
}

fn set_all(color: Rgb, which: &str) -> Result<()> {
    let mut strips = session::open_all()?;
    let mut hit = false;
    for (i, strip) in strips.iter_mut().enumerate() {
        if which == "all" || which == i.to_string() {
            strip.prepare();
            strip.fill(color)?;
            println!("strip [{i}] set to {} {} {}", color.r, color.g, color.b);
            hit = true;
        }
    }
    if !hit {
        return Err(Error::new(format!("no strip [{which}] — see `ledsync list`")));
    }
    Ok(())
}
