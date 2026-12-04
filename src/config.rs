//! The TOML config file (`ledsync.toml`) and how it maps onto the other modules.
//!
//! Unknown or misplaced keys are errors (`deny_unknown_fields`), so a typo can't be
//! silently ignored. The file is written from a commented template.

use crate::color::{self, Rgb, ScreenFilter, WireMap, PRESETS, WARM};
use crate::error::{Context, Error, Result};
use crate::layout::Layout;
use crate::protocol::{EffectNumber, EffectStyle, BRIGHTNESS_RANGE};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::path::Path;

pub const DEFAULT_PATH: &str = "ledsync.toml";
/// Frame rates `fps` may be set to.
const FPS_RANGE: RangeInclusive<u32> = 1..=60;
/// Percentages `brightness` may be set to.
const BRIGHTNESS_PERCENT: RangeInclusive<u8> = 1..=100;
const TEMPLATE: &str = include_str!("config_template.toml");
/// First words of a file written from the current template. `init --upgrade` leaves files
/// that start with it alone, so bump the format number whenever the template changes.
const FORMAT_MARKER: &str = "# ledsync settings (format 2)";

/// Whether settings text is already in the current format: its first line (after a
/// byte-order mark, which Windows editors may add) starts with [`FORMAT_MARKER`].
pub fn is_current_format(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').starts_with(FORMAT_MARKER)
}

/// What the strips do when ledsync starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Sync,
    Effect,
    Preset,
    Color,
    Warm,
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "defaults::mode")]
    pub mode: Mode,
    /// Percent, 1–100, for every mode (sent to the strip controller).
    #[serde(default = "defaults::brightness")]
    pub brightness: u8,
    #[serde(default = "defaults::preset")]
    pub preset: String,
    #[serde(default = "defaults::color")]
    pub color: [u8; 3],
    #[serde(default = "defaults::warm")]
    pub warm: String,
    /// Updates per second (1–60).
    #[serde(default = "defaults::fps")]
    pub fps: u32,
    /// SyncLight's "synchronization saturation" toggle.
    #[serde(default = "defaults::yes")]
    pub saturation_boost: bool,
    /// Colours this dark (every channel ≤ value) are sent as off.
    #[serde(default = "defaults::black_threshold")]
    pub black_threshold: u8,
    /// 0.0 = instant, up to 0.95 = slow fades.
    #[serde(default)]
    pub smoothing: f64,
    /// Movie mode: find the picture inside letterbox/pillarbox bars and sync to it.
    #[serde(default)]
    pub movie: bool,
    #[serde(default)]
    pub effect: EffectConfig,
    #[serde(default, rename = "strip")]
    pub strips: Vec<StripConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectConfig {
    #[serde(default = "defaults::style")]
    pub style: EffectStyle,
    #[serde(default = "defaults::number")]
    pub number: EffectNumber,
    /// 0 = slow … 100 = fast.
    #[serde(default = "defaults::speed")]
    pub speed: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripConfig {
    /// Strip UUID from `ledsync list` (stable across reboots and operating systems).
    pub uuid: Option<String>,
    /// Monitor name from `ledsync list`, a list index, or "primary".
    #[serde(default = "defaults::display")]
    pub display: String,
    pub left: u32,
    pub top: u32,
    pub right: u32,
    #[serde(default)]
    pub bottom: u32,
    /// The strip runs the other way round.
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub wire_map: WireMap,
    /// How far into the screen each LED looks (0.1 = 10 %).
    #[serde(default = "defaults::depth")]
    pub depth: f64,
}

mod defaults {
    use super::Mode;
    use crate::protocol::{EffectNumber, EffectStyle};

    pub fn mode() -> Mode {
        Mode::Sync
    }
    pub fn brightness() -> u8 {
        50
    }
    pub fn preset() -> String {
        "orange".into()
    }
    pub fn color() -> [u8; 3] {
        [255, 120, 0]
    }
    pub fn warm() -> String {
        "soft".into()
    }
    pub fn fps() -> u32 {
        30
    }
    pub fn yes() -> bool {
        true
    }
    pub fn black_threshold() -> u8 {
        20
    }
    pub fn style() -> EffectStyle {
        EffectStyle::Animated
    }
    pub fn number() -> EffectNumber {
        EffectNumber::FIRST
    }
    pub fn speed() -> u8 {
        50
    }
    pub fn display() -> String {
        "primary".into()
    }
    pub fn depth() -> f64 {
        0.1
    }
}

impl Default for EffectConfig {
    fn default() -> Self {
        EffectConfig {
            style: defaults::style(),
            number: defaults::number(),
            speed: defaults::speed(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        // Every field has a serde default, so an empty document is the default config.
        toml::from_str("").expect("defaults parse")
    }
}

/// The text of the config file at `path`.
pub fn read(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    let shown = path.display();
    if !path.exists() {
        return Err(Error::new(format!("{shown} not found — run `ledsync init` to create it")));
    }
    std::fs::read_to_string(path).context(shown)
}

/// Fail with `msg` unless `ok`.
fn check(ok: bool, msg: impl FnOnce() -> String) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::new(msg()))
    }
}

impl Config {
    /// Read and validate the config at `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Config> {
        let path = path.as_ref();
        Config::parse(&read(path)?).context(path.display())
    }

    pub fn parse(text: &str) -> Result<Config> {
        let config: Config = toml::from_str(text).map_err(|e| Error::new(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Range and name checks, with messages that name the setting.
    pub fn validate(&self) -> Result<()> {
        check(BRIGHTNESS_PERCENT.contains(&self.brightness), || {
            let (lo, hi) = (BRIGHTNESS_PERCENT.start(), BRIGHTNESS_PERCENT.end());
            format!("brightness = {} must be {lo}–{hi}", self.brightness)
        })?;
        check(FPS_RANGE.contains(&self.fps), || {
            format!("fps = {} must be {}–{}", self.fps, FPS_RANGE.start(), FPS_RANGE.end())
        })?;
        check((0.0..=0.95).contains(&self.smoothing), || {
            format!("smoothing = {} must be 0–0.95", self.smoothing)
        })?;
        check(self.effect.speed <= 100, || {
            format!("[effect] speed = {} must be 0–100", self.effect.speed)
        })?;
        check(color::lookup(PRESETS, &self.preset).is_some(), || {
            format!("preset = \"{}\" must be one of: {}", self.preset, color::names(PRESETS))
        })?;
        check(color::lookup(WARM, &self.warm).is_some(), || {
            format!("warm = \"{}\" must be one of: {}", self.warm, color::names(WARM))
        })
    }

    /// `brightness` (1–100 %) as the controller's 5–255 level.
    #[allow(clippy::cast_possible_truncation)] // at most (100·255 + 50) / 100 = 255
    pub fn controller_brightness(&self) -> u8 {
        let percent = u32::from(self.brightness.min(*BRIGHTNESS_PERCENT.end()));
        ((percent * 255 + 50) / 100).max(u32::from(*BRIGHTNESS_RANGE.start())) as u8
    }

    /// The single colour for the preset / color / warm modes.
    pub fn static_color(&self) -> Option<Rgb> {
        match self.mode {
            Mode::Preset => color::lookup(PRESETS, &self.preset),
            Mode::Color => Some(Rgb::from(self.color)),
            Mode::Warm => color::lookup(WARM, &self.warm),
            Mode::Sync | Mode::Effect | Mode::Off => None,
        }
    }

    pub fn screen_filter(&self) -> ScreenFilter {
        ScreenFilter {
            saturation_boost: self.saturation_boost,
            black_threshold: self.black_threshold,
        }
    }

    /// The whole file as commented TOML: the template filled with this config's values,
    /// then the strip sections.
    pub fn to_commented_toml(&self) -> Result<String> {
        fn val<T: Serialize>(v: &T) -> Result<String> {
            Ok(toml::Value::try_from(v).context("serialising config")?.to_string())
        }
        let e = &self.effect;
        let mut text = TEMPLATE.to_string();
        for (key, value) in [
            ("mode", val(&self.mode)?),
            ("brightness", val(&self.brightness)?),
            ("preset", val(&self.preset)?),
            ("color", val(&self.color)?),
            ("warm", val(&self.warm)?),
            ("fps", val(&self.fps)?),
            ("saturation_boost", val(&self.saturation_boost)?),
            ("black_threshold", val(&self.black_threshold)?),
            ("smoothing", val(&self.smoothing)?),
            ("movie", val(&self.movie)?),
            ("effect_style", val(&e.style)?),
            ("effect_number", val(&e.number)?),
            ("effect_speed", val(&e.speed)?),
        ] {
            text = text.replace(&format!("{{{key}}}"), &value);
        }
        #[derive(Serialize)]
        struct Strips<'a> {
            strip: &'a [StripConfig],
        }
        // No strips: write no strip sections at all. (`strip = []` would land inside the
        // [effect] table above and make the file unloadable.)
        if self.strips.is_empty() {
            return Ok(text);
        }
        let strips =
            toml::to_string(&Strips { strip: &self.strips }).context("serialising strips")?;
        Ok(format!("{text}\n{strips}"))
    }

    /// Write the commented file. Refuses to overwrite unless `overwrite`.
    pub fn save(&self, path: impl AsRef<Path>, overwrite: bool) -> Result<()> {
        let path = path.as_ref();
        if !overwrite && path.exists() {
            let shown = path.display();
            return Err(Error::new(format!("{shown} already exists — not overwriting")));
        }
        std::fs::write(path, self.to_commented_toml()?).context(path.display())
    }
}

impl StripConfig {
    pub fn new(uuid: Option<String>, display: String, (left, top, right): (u32, u32, u32)) -> Self {
        StripConfig {
            uuid,
            display,
            left,
            top,
            right,
            bottom: 0,
            reverse: false,
            wire_map: WireMap::default(),
            depth: defaults::depth(),
        }
    }

    pub fn layout(&self) -> Layout {
        Layout {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
            reverse: self.reverse,
            #[allow(clippy::cast_possible_truncation)] // a fraction; f32 is plenty
            depth: self.depth as f32,
        }
    }

    /// Short label for messages.
    pub fn name(&self) -> &str {
        self.uuid.as_deref().unwrap_or("(any strip)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIP: &str = "[[strip]]\nuuid = \"fedcba9876543210\"\nleft = 14\ntop = 26\nright = 14\n";

    #[test]
    fn old_format_file_gets_new_defaults() {
        let c = Config::parse(&format!("fps = 25\n{STRIP}")).unwrap();
        assert_eq!((c.fps, c.mode, c.brightness), (25, Mode::Sync, 50));
        assert_eq!(c.effect, EffectConfig::default());
        let s = &c.strips[0];
        assert_eq!((s.display.as_str(), s.wire_map, s.bottom), ("primary", WireMap::default(), 0));
        assert_eq!(s.layout().led_count(), 54);
    }

    #[test]
    fn commented_file_round_trips_and_keeps_strips() {
        let mut c = Config::parse(&format!("mode = \"warm\"\nsmoothing = 0.3\n{STRIP}")).unwrap();
        c.effect.style = EffectStyle::Music;
        let text = c.to_commented_toml().unwrap();
        assert!(text.contains("# What the strips do"));
        assert_eq!(Config::parse(&text).unwrap(), c);
    }

    #[test]
    fn misplaced_key_is_an_error() {
        // `preset` after [effect] belongs to the effect table, which has no such key.
        let err = Config::parse("[effect]\nnumber = 2\npreset = \"red\"\n").unwrap_err();
        assert!(err.to_string().contains("preset"), "{err}");
    }

    #[test]
    fn invalid_values_name_the_setting() {
        for (text, needle) in [
            ("brightness = 0", "brightness"),
            ("preset = \"beige\"", "preset"),
            ("warm = \"hot\"", "warm"),
            ("[effect]\nnumber = 8", "number"),
            ("[effect]\nstyle = \"disco\"", "style"),
            ("mode = \"party\"", "mode"),
        ] {
            let err = Config::parse(text).unwrap_err().to_string();
            assert!(err.contains(needle), "{text} → {err}");
        }
    }

    #[test]
    fn static_colors_and_brightness() {
        let mut c = Config::default();
        assert_eq!(c.static_color(), None);
        c.mode = Mode::Warm;
        assert_eq!(c.static_color(), Some(Rgb::new(255, 150, 0)));
        c.mode = Mode::Color;
        assert_eq!(c.static_color(), Some(Rgb::new(255, 120, 0)));
        assert_eq!(c.controller_brightness(), 128);
        c.brightness = 1;
        assert_eq!(c.controller_brightness(), 5);
        c.brightness = 100;
        assert_eq!(c.controller_brightness(), 255);
    }

    #[test]
    fn written_file_starts_with_the_format_marker_and_keeps_movie() {
        let mut c = Config::default();
        assert!(!c.movie);
        c.movie = true;
        let text = c.to_commented_toml().unwrap();
        assert!(text.starts_with(FORMAT_MARKER));
        assert!(Config::parse(&text).unwrap().movie);
    }

    #[test]
    fn current_format_is_recognised_by_its_first_line_even_after_a_bom() {
        let current = Config::default().to_commented_toml().unwrap();
        assert!(is_current_format(&current));
        assert!(is_current_format(&format!("\u{feff}{current}")));
        assert!(!is_current_format("# ledsync settings (format 1)\nfps = 30\n"));
        assert!(!is_current_format(&format!("fps = 30\n{current}")));
    }

    #[test]
    fn template_lists_every_colour_name() {
        for (name, _) in PRESETS.iter().chain(WARM) {
            assert!(TEMPLATE.contains(name), "template doesn't mention {name}");
        }
    }

    #[test]
    fn bad_wire_map_is_reported() {
        let err = Config::parse(&format!("{STRIP}wire_map = \"XYZ\"\n")).unwrap_err();
        assert!(err.to_string().contains("XYZ"), "{err}");
    }
}
