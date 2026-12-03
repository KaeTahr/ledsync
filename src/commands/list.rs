//! `ledsync list` — connected strips (with the raw info reply) and monitors.

use crate::capture;
use crate::error::Result;
use crate::session;

pub fn list() -> Result<()> {
    println!("Strips:");
    match session::open_all() {
        Ok(strips) => {
            for (i, s) in strips.iter().enumerate() {
                match s.info() {
                    Some(info) => {
                        let (a, b, c) = info.version;
                        println!(
                            "  [{i}] uuid {}  {} LEDs  firmware {a}.{b}.{c}  {}\"  brightness {}/255",
                            info.uuid, info.led_count, info.display_size, info.brightness
                        );
                    }
                    None => println!("  [{i}] no usable info reply"),
                }
                println!("      path {}", s.path());
                match s.info_reply() {
                    Ok(raw) => println!("      raw  {raw:02x?}"),
                    Err(e) => println!("      info request failed: {e}"),
                }
            }
        }
        Err(e) => println!("  {e}"),
    }
    println!("Monitors:");
    for (i, m) in capture::monitors()?.iter().enumerate() {
        let primary = if m.primary { "  (primary)" } else { "" };
        println!("  [{i}] {}  {}x{} at {},{}{primary}", m.name, m.w, m.h, m.x, m.y);
    }
    Ok(())
}
