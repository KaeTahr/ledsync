//! Screen capture. Backends read only the edge bands they are given and average a
//! strided subset of pixels per LED zone.

use crate::color::Rgb;
use crate::error::Result;
use crate::layout::Rect;

#[cfg(windows)]
mod dxgi;
#[cfg(windows)]
use dxgi as backend;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
use x11 as backend;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

/// Zones (one per sampled colour) and the edge bands that contain them, in monitor
/// coordinates: one set of regions read together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    pub zones: Vec<Rect>,
    pub bands: Vec<Rect>,
}

pub trait Capture {
    /// Monitor size in pixels.
    fn size(&self) -> (u32, u32);
    /// The LED regions: one zone per LED.
    fn set_regions(&mut self, leds: Regions);
    /// A second set of regions (movie-mode bar probes), read only when asked.
    fn set_probes(&mut self, probes: Regions);
    /// Fill `out` with one colour per zone, and `probes` (if given) with one per probe
    /// zone. `Ok(false)` = no new frame; nothing is written.
    fn sample(&mut self, out: &mut [Rgb], probes: Option<&mut [Rgb]>) -> Result<bool>;
}

pub fn monitors() -> Result<Vec<Monitor>> {
    backend::monitors()
}

/// Start capturing the monitor named by `display` (see [`find_monitor`]).
pub fn open(display: &str) -> Result<Box<dyn Capture>> {
    backend::open(display)
}

/// Pick a monitor by exact name, list index, or "primary".
pub fn find_monitor(list: &[Monitor], want: &str) -> Option<Monitor> {
    let found = if want.eq_ignore_ascii_case("primary") {
        list.iter().find(|m| m.primary).or(list.first())
    } else if let Ok(i) = want.parse::<usize>() {
        list.get(i)
    } else {
        list.iter().find(|m| m.name.eq_ignore_ascii_case(want))
    };
    found.cloned()
}

/// Average colour of `r` in a 32-bit BGRx buffer, sampling at most ~16×16 pixels.
pub fn average_bgrx(buf: &[u8], stride: usize, r: Rect) -> Rgb {
    let (sx, sy) = ((r.w / 16).max(1) as usize, (r.h / 16).max(1) as usize);
    let (mut sum, mut n) = ([0u32; 3], 0u32);
    for y in (r.y..r.y + r.h).step_by(sy) {
        for x in (r.x..r.x + r.w).step_by(sx) {
            let i = y as usize * stride + x as usize * 4;
            if let Some(px) = buf.get(i..i + 3) {
                sum[0] += px[2] as u32;
                sum[1] += px[1] as u32;
                sum[2] += px[0] as u32;
                n += 1;
            }
        }
    }
    if n == 0 {
        return Rgb::BLACK;
    }
    #[allow(clippy::cast_possible_truncation)] // the mean of byte values fits in a byte
    let mean = |s: u32| (s / n) as u8;
    Rgb::new(mean(sum[0]), mean(sum[1]), mean(sum[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn average_of_solid_area() {
        // 4×2 image of B=10 G=20 R=30
        let buf: Vec<u8> = [10u8, 20, 30, 0].repeat(8);
        let c = average_bgrx(&buf, 16, Rect { x: 1, y: 0, w: 3, h: 2 });
        assert_eq!(c, Rgb::new(30, 20, 10));
    }

    #[test]
    fn find_monitor_by_name_index_or_primary() {
        let m =
            |name: &str, primary| Monitor { name: name.into(), x: 0, y: 0, w: 1, h: 1, primary };
        let list = vec![m("DP-1", false), m("HDMI-0", true)];
        assert_eq!(find_monitor(&list, "primary").unwrap().name, "HDMI-0");
        assert_eq!(find_monitor(&list, "0").unwrap().name, "DP-1");
        assert_eq!(find_monitor(&list, "hdmi-0").unwrap().name, "HDMI-0");
        assert!(find_monitor(&list, "DP-9").is_none());
    }
}
