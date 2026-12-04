//! One connected strip: the protocol on top of a platform-specific raw HID handle.
//!
//! [`Strip`] is the single place colours leave the program, so it applies the
//! output-side steps (power cap, wire order) to everything it sends.

use crate::color::{power_cap, Rgb, WireMap};
use crate::error::{Error, Result};
use crate::protocol::{self, action, DeviceInfo, EffectStyle, Seq, MAX_LEDS, REPORT_LEN};
use crate::protocol::{BRIGHTNESS_RANGE, EFFECTS};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;

const REPLY_TIMEOUT: Duration = Duration::from_millis(500);
/// Tries for the info request before a strip counts as unreadable.
const INFO_ATTEMPTS: u32 = 3;
/// Pause between 0x86 commands on old firmware, as SyncLight does.
const SECTION_GAP: Duration = Duration::from_millis(20);
/// Pause after a setting command (effect, brightness, speed); SyncLight uses 20–80 ms.
const SETTING_GAP: Duration = Duration::from_millis(60);

/// Raw HID access: write one output report, read one input report.
trait HidIo {
    fn write_report(&mut self, report: &[u8; REPORT_LEN]) -> Result<()>;
    /// Bytes read, or 0 if nothing arrived within `timeout`.
    fn read_report(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<usize>;
}

/// Device paths of every connected strip.
pub fn list_paths() -> Result<Vec<String>> {
    backend::list_paths()
}

pub struct Strip {
    io: Box<dyn HidIo>,
    seq: Seq,
    path: String,
    info: Option<DeviceInfo>,
    /// The info reply exactly as received, or why none was usable.
    info_reply: Result<Vec<u8>>,
    wire: WireMap,
    rx: [u8; 64],
}

impl Strip {
    /// Open the strip at `path` and read its info (failure to read info is not fatal).
    pub fn open(path: &str) -> Result<Strip> {
        let mut s = Strip {
            io: backend::open(path)?,
            seq: Seq::default(),
            path: path.to_string(),
            info: None,
            info_reply: Ok(Vec::new()),
            wire: WireMap::default(),
            rx: [0; 64],
        };
        s.info_reply = s.read_info();
        s.info = s.info_reply.as_deref().ok().and_then(protocol::parse_info);
        Ok(s)
    }

    /// Ask for the info reply, retrying when none comes: twice, on the first run after a
    /// boot, neither strip answered the first request (cause unknown).
    fn read_info(&mut self) -> Result<Vec<u8>> {
        let mut result = self.request(action::READ_INFO, &[]);
        for attempt in 2..=INFO_ATTEMPTS {
            if result.is_ok() {
                break;
            }
            result = self.request(action::READ_INFO, &[]);
            if result.is_ok() {
                eprintln!("note: {} answered on attempt {attempt}", self.path);
            }
        }
        result
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn info(&self) -> Option<&DeviceInfo> {
        self.info.as_ref()
    }

    /// The info reply exactly as received, or the error explaining why there is none.
    pub fn info_reply(&self) -> std::result::Result<&[u8], &Error> {
        self.info_reply.as_deref()
    }

    pub fn uuid(&self) -> Option<&str> {
        self.info.as_ref().map(|i| i.uuid.as_str())
    }

    /// LED count the strip reports, or the protocol maximum if unknown.
    pub fn led_count(&self) -> usize {
        self.info.as_ref().map_or(MAX_LEDS, |i| i.led_count as usize)
    }

    pub fn set_wire_map(&mut self, wire: WireMap) {
        self.wire = wire;
    }

    /// The handshake SyncLight sends after connecting.
    pub fn prepare(&mut self) {
        let _ = self.request(action::SET_OPEN_URL, &[0]);
    }

    /// Send one colour per LED, in strip order.
    pub fn send_leds(&mut self, leds: &[Rgb]) -> Result<()> {
        let out: Vec<Rgb> = leds.iter().map(|&c| self.wire.apply(power_cap(c))).collect();
        let groups = protocol::groups_from_leds(&out);
        if self.info.as_ref().is_none_or(DeviceInfo::supports_sync_frame) {
            let frame = protocol::sync_frame(self.seq.next_id(), &groups);
            self.send(&frame)?;
        } else {
            for cmd in protocol::section_commands(&mut self.seq, &groups) {
                self.send(&cmd)?;
                std::thread::sleep(SECTION_GAP);
            }
        }
        self.drain();
        Ok(())
    }

    pub fn fill(&mut self, c: Rgb) -> Result<()> {
        self.send_leds(&vec![c; self.led_count()])
    }

    pub fn off(&mut self) -> Result<()> {
        self.fill(Rgb::BLACK)
    }

    /// Set the controller's brightness level (clamped to 5–255). The controller keeps it.
    pub fn set_brightness(&mut self, level: u8) -> Result<()> {
        let level = level.clamp(*BRIGHTNESS_RANGE.start(), *BRIGHTNESS_RANGE.end());
        self.setting(action::SET_BRIGHTNESS, &[level])
    }

    /// Start built-in effect `number` (1–7) of `style`; it keeps running after we exit.
    pub fn set_effect(&mut self, style: EffectStyle, number: u8) -> Result<()> {
        if !(1..=EFFECTS).contains(&number) {
            return Err(Error::new(format!("effect number {number} is not 1–{EFFECTS}")));
        }
        self.setting(action::SET_LED_EFFECT, &[style.code(), number - 1])
    }

    /// Speed of animated effects, 0 (slow) – 100 (fast). The controller's own scale runs
    /// the other way (higher = slower, checked on hardware), so it's flipped here.
    pub fn set_effect_speed(&mut self, speed: u8) -> Result<()> {
        self.setting(action::SET_EFFECT_SPEED, &[100 - speed.min(100)])
    }

    /// Send a setting command. Like SyncLight, don't require a reply; just pause so the
    /// controller can apply it before the next command.
    fn setting(&mut self, act: u8, payload: &[u8]) -> Result<()> {
        self.drain();
        let seq = self.seq.next_id();
        self.send(&protocol::command(seq, act, payload))?;
        std::thread::sleep(SETTING_GAP);
        self.drain();
        Ok(())
    }

    /// Discard pending input reports so the device's queue never fills up.
    pub fn drain(&mut self) {
        while matches!(self.io.read_report(&mut self.rx, Duration::ZERO), Ok(n) if n > 0) {}
    }

    fn send(&mut self, msg: &[u8]) -> Result<()> {
        protocol::reports(msg).try_for_each(|r| self.io.write_report(&r))
    }

    /// Send an "RB" command and wait for the reply carrying the same sequence id.
    fn request(&mut self, act: u8, payload: &[u8]) -> Result<Vec<u8>> {
        self.drain();
        let seq = self.seq.next_id();
        self.send(&protocol::command(seq, act, payload))?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let mut other: Option<Vec<u8>> = None; // last report that wasn't our reply
        while Instant::now() < deadline {
            let n = self.io.read_report(&mut self.rx, Duration::from_millis(50))?;
            if n >= 4 && &self.rx[..2] == b"RB" && self.rx[3] == seq {
                return Ok(self.rx[..n].to_vec());
            }
            if n > 0 {
                other = Some(self.rx[..n].to_vec());
            }
        }
        let seen = other.map_or("nothing received".into(), |r| format!("last report {r:02x?}"));
        Err(Error::new(format!("no reply to command 0x{act:02x} (seq {seq}); {seen}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip that ignores its first `deaf` requests, then answers info requests.
    struct Flaky {
        deaf: usize,
        reply: Option<[u8; 64]>,
    }

    impl HidIo for Flaky {
        fn write_report(&mut self, r: &[u8; REPORT_LEN]) -> Result<()> {
            if self.deaf > 0 {
                self.deaf -= 1;
                return Ok(());
            }
            // r[0] is the report number; the message starts after it. Echo the sequence id.
            let mut reply = [0u8; 64];
            reply[..5].copy_from_slice(&[b'R', b'B', 0x19, r[4], action::READ_INFO]);
            self.reply = Some(reply);
            Ok(())
        }

        fn read_report(&mut self, buf: &mut [u8; 64], _: Duration) -> Result<usize> {
            Ok(self.reply.take().map_or(0, |r| {
                *buf = r;
                64
            }))
        }
    }

    fn strip(deaf: usize) -> Strip {
        Strip {
            io: Box::new(Flaky { deaf, reply: None }),
            seq: Seq::default(),
            path: "test".into(),
            info: None,
            info_reply: Ok(Vec::new()),
            wire: WireMap::default(),
            rx: [0; 64],
        }
    }

    #[test]
    fn info_retries_until_a_reply() {
        assert!(strip(0).read_info().is_ok());
        assert!(strip(2).read_info().is_ok());
        assert!(strip(3).read_info().is_err());
    }
}
