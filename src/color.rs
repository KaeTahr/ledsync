//! Colours and every transformation applied to them.
//!
//! Screen side (used by `run` only): [`ScreenFilter`], [`Smoother`].
//! Output side (applied by the device to *everything* it sends): [`power_cap`], [`WireMap`].

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl From<[u8; 3]> for Rgb {
    fn from([r, g, b]: [u8; 3]) -> Self {
        Rgb::new(r, g, b)
    }
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }

    fn channels(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    /// The brightest of the three channels.
    pub fn max_channel(self) -> u8 {
        self.r.max(self.g).max(self.b)
    }
}

/// What SyncLight does to sampled screen colours before sending them.
#[derive(Clone, Debug)]
pub struct ScreenFilter {
    /// SyncLight's "synchronization saturation": HSL saturation × 3.
    pub saturation_boost: bool,
    /// Colours with every channel ≤ this are treated as black.
    pub black_threshold: u8,
}

impl ScreenFilter {
    pub fn apply(&self, c: Rgb) -> Rgb {
        if c.channels().iter().all(|&v| v <= self.black_threshold) {
            Rgb::BLACK
        } else if self.saturation_boost {
            scale_saturation(c, 3.0)
        } else {
            c
        }
    }
}

/// Exponential smoothing per LED: 0.0 = instant, closer to 1.0 = slower fades.
#[derive(Debug)]
pub struct Smoother {
    factor: f32,
    state: Vec<[f32; 3]>,
}

impl Smoother {
    pub fn new(factor: f32, leds: usize) -> Self {
        Smoother { factor: factor.clamp(0.0, 0.95), state: vec![[0.0; 3]; leds] }
    }

    pub fn apply(&mut self, input: &[Rgb], out: &mut Vec<Rgb>) {
        let k = self.factor;
        out.clear();
        for (s, c) in self.state.iter_mut().zip(input) {
            for (v, target) in s.iter_mut().zip(c.channels()) {
                *v = *v * k + target as f32 * (1.0 - k);
            }
            // Each value is a weighted mean of bytes, so it stays within 0–255.
            #[allow(clippy::cast_possible_truncation)]
            out.push(Rgb::new(s[0].round() as u8, s[1].round() as u8, s[2].round() as u8));
        }
    }
}

/// Named colours for `mode = "preset"`, at full strength (brightness and the power cap
/// are applied later, on the strip).
pub const PRESETS: &[(&str, Rgb)] = &[
    ("red", Rgb::new(255, 0, 0)),
    ("orange", Rgb::new(255, 100, 0)),
    ("yellow", Rgb::new(255, 190, 0)),
    ("green", Rgb::new(0, 255, 0)),
    ("cyan", Rgb::new(0, 255, 255)),
    ("blue", Rgb::new(0, 0, 255)),
    ("purple", Rgb::new(150, 0, 255)),
    ("pink", Rgb::new(255, 40, 120)),
    ("white", Rgb::new(255, 255, 255)),
];

/// Warm lights for `mode = "warm"`: red + green only, never blue (blue is what shows up as
/// cold or pinkish patches), so every LED gives the same even warm glow. "soft" was picked
/// on the real strips; it keeps its hue when dimmed.
pub const WARM: &[(&str, Rgb)] = &[
    ("yellow", Rgb::new(255, 180, 0)),
    ("soft", Rgb::new(255, 150, 0)),
    ("amber", Rgb::new(255, 110, 0)),
];

/// Find `name` (case-insensitive) in one of the tables above.
pub fn lookup(table: &[(&str, Rgb)], name: &str) -> Option<Rgb> {
    table.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, c)| c)
}

/// The names in a table, for error messages: "red, orange, …".
pub fn names(table: &[(&str, Rgb)]) -> String {
    table.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
}

/// Scale a colour down so r+g+b ≤ 255 — keeps the USB-powered strip within its power budget.
pub(crate) fn power_cap(c: Rgb) -> Rgb {
    let sum: u32 = c.channels().iter().map(|&v| v as u32).sum();
    if sum <= 255 {
        return c;
    }
    #[allow(clippy::cast_possible_truncation)] // v ≤ sum, so v·255/sum ≤ 255
    let scale = |v: u8| (v as u32 * 255 / sum) as u8;
    Rgb::new(scale(c.r), scale(c.g), scale(c.b))
}

/// Byte order the strip's LEDs expect, e.g. "RGB" or "GRB". Read from and written to the
/// settings file as that text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WireMap([usize; 3]);

impl TryFrom<String> for WireMap {
    type Error = Error;

    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<WireMap> for String {
    fn from(w: WireMap) -> String {
        w.0.iter().map(|&i| ['R', 'G', 'B'][i]).collect()
    }
}

impl Default for WireMap {
    fn default() -> Self {
        WireMap([0, 1, 2])
    }
}

impl std::str::FromStr for WireMap {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let bad = || Error::new(format!("wire_map '{s}' must be a permutation of RGB"));
        let mut order = [0usize; 3];
        let mut seen = [false; 3];
        let chars: Vec<char> = s.to_ascii_uppercase().chars().collect();
        if chars.len() != 3 {
            return Err(bad());
        }
        for (slot, ch) in order.iter_mut().zip(chars) {
            let i = "RGB".find(ch).ok_or_else(bad)?;
            if std::mem::replace(&mut seen[i], true) {
                return Err(bad());
            }
            *slot = i;
        }
        Ok(WireMap(order))
    }
}

impl WireMap {
    pub fn apply(self, c: Rgb) -> Rgb {
        let ch = c.channels();
        Rgb::new(ch[self.0[0]], ch[self.0[1]], ch[self.0[2]])
    }
}

/// Same HSL round-trip SyncLight uses, with saturation multiplied by `factor` (capped at 1).
fn scale_saturation(c: Rgb, factor: f32) -> Rgb {
    let [r, g, b] = c.channels().map(|v| v as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max == min {
        return c; // grey: no hue to boost
    }
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;

    let s = (s * factor).min(1.0);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue_to_rgb = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    #[allow(clippy::cast_possible_truncation)] // clamped to 0–255 first
    let to_u8 = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgb::new(
        to_u8(hue_to_rgb(h + 1.0 / 3.0)),
        to_u8(hue_to_rgb(h)),
        to_u8(hue_to_rgb(h - 1.0 / 3.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILTER: ScreenFilter = ScreenFilter { saturation_boost: true, black_threshold: 20 };

    #[test]
    fn near_black_becomes_black() {
        assert_eq!(FILTER.apply(Rgb::new(20, 10, 5)), Rgb::BLACK);
    }

    #[test]
    fn saturation_boost_spreads_channels_and_keeps_grey() {
        let c = FILTER.apply(Rgb::new(150, 120, 100));
        assert!(c.r > 150 && c.b < 100);
        assert_eq!(FILTER.apply(Rgb::new(90, 90, 90)), Rgb::new(90, 90, 90));
    }

    #[test]
    fn power_cap_limits_sum() {
        assert_eq!(power_cap(Rgb::new(255, 255, 255)), Rgb::new(85, 85, 85));
        assert_eq!(power_cap(Rgb::new(100, 100, 55)), Rgb::new(100, 100, 55));
    }

    #[test]
    fn wire_map_reorders() {
        let grb = "grb".parse::<WireMap>().unwrap();
        assert_eq!(grb.apply(Rgb::new(1, 2, 3)), Rgb::new(2, 1, 3));
        assert_eq!(WireMap::default().apply(Rgb::new(1, 2, 3)), Rgb::new(1, 2, 3));
        assert!("RRB".parse::<WireMap>().is_err());
        assert!("RGBX".parse::<WireMap>().is_err());
        assert_eq!(String::from(grb), "GRB");
    }

    #[test]
    fn warm_lights_have_no_blue() {
        assert!(WARM.iter().all(|(_, c)| c.b == 0));
    }

    #[test]
    fn lookup_is_case_insensitive() {
        assert_eq!(lookup(WARM, "Soft"), Some(Rgb::new(255, 150, 0)));
        assert_eq!(lookup(PRESETS, "RED"), Some(Rgb::new(255, 0, 0)));
        assert_eq!(lookup(PRESETS, "beige"), None);
        assert_eq!(names(WARM), "yellow, soft, amber");
    }

    #[test]
    fn smoother_moves_toward_target() {
        let mut s = Smoother::new(0.5, 1);
        let mut out = Vec::new();
        s.apply(&[Rgb::new(200, 0, 0)], &mut out);
        assert_eq!(out[0], Rgb::new(100, 0, 0));
        s.apply(&[Rgb::new(200, 0, 0)], &mut out);
        assert_eq!(out[0], Rgb::new(150, 0, 0));
    }
}
