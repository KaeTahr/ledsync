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
/// Info-request tries when strips are first opened: twice, on the first run after a boot,
/// neither strip answered the first request (cause unknown). Reconnects use one try so a
/// silent strip can't stall the others' frames.
pub const STARTUP_INFO_TRIES: u32 = 3;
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
    /// Open the strip at `path` and read its info, asking up to `info_tries` times if no
    /// reply comes (failure to read info is not fatal).
    pub fn open(path: &str, info_tries: u32) -> Result<Strip> {
        let mut s = Strip {
            io: backend::open(path)?,
            seq: Seq::default(),
            path: path.to_string(),
            info: None,
            info_reply: Ok(Vec::new()),
            wire: WireMap::default(),
            rx: [0; 64],
        };
        s.info_reply = s.read_info(info_tries);
        s.info = s.info_reply.as_deref().ok().and_then(protocol::parse_info);
        Ok(s)
    }

    /// Ask for the info reply, up to `tries` times while none comes. A failure to talk to
    /// the device at all is returned at once.
    fn read_info(&mut self, tries: u32) -> Result<Vec<u8>> {
        let mut answer = self.request(action::READ_INFO, &[])?;
        for attempt in 2..=tries {
            if answer.is_ok() {
                break;
            }
            answer = self.request(action::READ_INFO, &[])?;
            if answer.is_ok() {
                eprintln!("note: {} answered on attempt {attempt}", self.path);
            }
        }
        answer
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
    /// `Err` means talking to the device failed; `Ok(Err)` means it didn't answer in time.
    fn request(&mut self, act: u8, payload: &[u8]) -> Result<Result<Vec<u8>>> {
        self.drain();
        let seq = self.seq.next_id();
        self.send(&protocol::command(seq, act, payload))?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let mut other: Option<Vec<u8>> = None; // last report that wasn't our reply
        while Instant::now() < deadline {
            let n = self.io.read_report(&mut self.rx, Duration::from_millis(50))?;
            if n >= 4 && &self.rx[..2] == b"RB" && self.rx[3] == seq {
                return Ok(Ok(self.rx[..n].to_vec()));
            }
            if n > 0 {
                other = Some(self.rx[..n].to_vec());
            }
        }
        let seen = other.map_or("nothing received".into(), |r| format!("last report {r:02x?}"));
        Ok(Err(Error::new(format!("no reply to command 0x{act:02x} (seq {seq}); {seen}"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip that ignores its first `deaf` requests, then answers info requests.
    /// With `gone`, every write fails, as for an unplugged strip.
    struct Flaky {
        deaf: usize,
        gone: bool,
        writes: std::rc::Rc<std::cell::Cell<usize>>,
        reply: Option<[u8; 64]>,
    }

    impl HidIo for Flaky {
        fn write_report(&mut self, r: &[u8; REPORT_LEN]) -> Result<()> {
            self.writes.set(self.writes.get() + 1);
            if self.gone {
                return Err(Error::new("hidraw write: No such device"));
            }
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

        fn read_report(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<usize> {
            match self.reply.take() {
                Some(r) => {
                    *buf = r;
                    Ok(64)
                }
                None => {
                    std::thread::sleep(timeout); // like a real device: wait, don't spin
                    Ok(0)
                }
            }
        }
    }

    /// A fake strip, and a counter of the reports written to it.
    fn strip(deaf: usize, gone: bool) -> (Strip, std::rc::Rc<std::cell::Cell<usize>>) {
        let writes = std::rc::Rc::default();
        let io = Flaky { deaf, gone, writes: std::rc::Rc::clone(&writes), reply: None };
        let s = Strip {
            io: Box::new(io),
            seq: Seq::default(),
            path: "test".into(),
            info: None,
            info_reply: Ok(Vec::new()),
            wire: WireMap::default(),
            rx: [0; 64],
        };
        (s, writes)
    }

    #[test]
    fn info_retries_only_while_no_reply_comes() {
        assert!(strip(0, false).0.read_info(1).is_ok());
        assert!(strip(1, false).0.read_info(2).is_ok());
        assert!(strip(1, false).0.read_info(1).is_err());
    }

    #[test]
    fn info_gives_up_at_once_when_the_strip_is_gone() {
        let (mut s, writes) = strip(0, true);
        assert!(s.read_info(3).is_err());
        assert_eq!(writes.get(), 1);
    }
}
