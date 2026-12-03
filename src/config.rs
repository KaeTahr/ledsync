//! The TOML config file (`ledsync.toml`) and how it maps onto the other modules.

use crate::color::{ScreenFilter, WireMap};
use crate::error::{Context, Error, Result};
use crate::layout::Layout;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_PATH: &str = "ledsync.toml";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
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
    pub smoothing: f32,
    #[serde(default, rename = "strip")]
    pub strips: Vec<StripConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default = "defaults::wire_map")]
    pub wire_map: String,
    /// How far into the screen each LED looks (0.1 = 10 %).
    #[serde(default = "defaults::depth")]
    pub depth: f32,
}

mod defaults {
    pub fn fps() -> u32 {
        30
    }
    pub fn yes() -> bool {
        true
    }
    pub fn black_threshold() -> u8 {
        20
    }
    pub fn display() -> String {
        "primary".into()
    }
    pub fn wire_map() -> String {
        "RGB".into()
    }
    pub fn depth() -> f32 {
        0.1
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            fps: defaults::fps(),
            saturation_boost: true,
            black_threshold: defaults::black_threshold(),
            smoothing: 0.0,
            strips: Vec::new(),
        }
    }
}

impl Config {
    pub fn load(path: &str) -> Result<Config> {
        if !Path::new(path).exists() {
            return Err(Error::new(format!(
                "{path} not found — run `ledsync init` to create it"
            )));
        }
        let text = std::fs::read_to_string(path).context(path)?;
        toml::from_str(&text).context(path)
    }

    /// Write the config, refusing to overwrite an existing file.
    pub fn save_new(&self, path: &str) -> Result<()> {
        if Path::new(path).exists() {
            return Err(Error::new(format!(
                "{path} already exists — not overwriting"
            )));
        }
        let text = toml::to_string_pretty(self).context("serialising config")?;
        std::fs::write(path, text).context(path)
    }

    pub fn screen_filter(&self) -> ScreenFilter {
        ScreenFilter {
            saturation_boost: self.saturation_boost,
            black_threshold: self.black_threshold,
        }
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
            wire_map: defaults::wire_map(),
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
            depth: self.depth,
        }
    }

    pub fn wire_map(&self) -> Result<WireMap> {
        WireMap::parse(&self.wire_map)
    }

    /// Short label for messages.
    pub fn name(&self) -> &str {
        self.uuid.as_deref().unwrap_or("(any strip)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_file_gets_defaults() {
        let c: Config = toml::from_str(
            "[[strip]]\nuuid = \"fedcba9876543210\"\nleft = 14\ntop = 26\nright = 14\n",
        )
        .unwrap();
        assert_eq!(c.fps, 30);
        assert!(c.saturation_boost);
        let s = &c.strips[0];
        assert_eq!(
            (s.display.as_str(), s.wire_map.as_str(), s.bottom),
            ("primary", "RGB", 0)
        );
        assert_eq!(s.layout().led_count(), 54);
    }

    #[test]
    fn round_trips_through_toml() {
        let c = Config {
            strips: vec![StripConfig::new(
                Some("ab".into()),
                "DP-1".into(),
                (14, 26, 14),
            )],
            ..Config::default()
        };
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn bad_wire_map_is_reported() {
        let mut s = StripConfig::new(None, "0".into(), (1, 1, 1));
        s.wire_map = "XYZ".into();
        assert!(s.wire_map().is_err());
    }
}
