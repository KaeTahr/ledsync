//! One connected strip: the protocol on top of a platform-specific raw HID handle.
//!
//! [`Strip`] is the single place colours leave the program, so it applies the
//! output-side steps (power cap, wire order) to everything it sends.

use crate::color::{power_cap, Rgb, WireMap};
use crate::error::{Error, Result};
use crate::protocol::{self, Action, DeviceInfo, EffectStyle, InputReport, Seq};
use crate::protocol::{EffectNumber, BRIGHTNESS_RANGE};
use crate::protocol::{CHUNK, MAX_LEDS, REPORT_LEN};
use std::num::NonZeroU32;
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
/// Longest single wait for input while a reply is due.
const READ_SLICE: Duration = Duration::from_millis(50);
/// Info-request tries when strips are first opened: twice, on the first run after a boot,
/// neither strip answered the first request (cause unknown).
pub(crate) const STARTUP_INFO_TRIES: NonZeroU32 = NonZeroU32::new(3).unwrap();
/// Info-request tries when a strip is found again mid-run: one, so a silent strip can't
/// stall the other strips' frames.
pub(crate) const RECONNECT_INFO_TRIES: NonZeroU32 = NonZeroU32::MIN;
/// Pause between 0x86 commands on old firmware, as SyncLight does.
const SECTION_GAP: Duration = Duration::from_millis(20);
/// Pause after a setting command (effect, brightness, speed); SyncLight uses 20–80 ms.
const SETTING_GAP: Duration = Duration::from_millis(60);

/// How a request ended when talking to the device worked.
enum Reply {
    /// The reply carrying the request's sequence id.
    Answered(Vec<u8>),
    /// No reply in time; says what (if anything) arrived instead.
    Silent(Error),
}

/// Raw HID access: write one output report, read one input report.
trait HidIo {
    fn write_report(&mut self, report: &[u8; REPORT_LEN]) -> Result<()>;
    /// Bytes read, or 0 if nothing arrived within `timeout`.
    fn read_report(&mut self, buf: &mut InputReport, timeout: Duration) -> Result<usize>;
}

/// A read timeout in whole milliseconds as the OS calls take it, capped at `i32::MAX`.
fn timeout_ms(timeout: Duration) -> i32 {
    // Rounded up, so a wait under 1 ms doesn't turn into a busy poll; only zero stays zero.
    i32::try_from(timeout.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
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
    rx: InputReport,
    /// How long [`Strip::request`] waits for its reply.
    reply_timeout: Duration,
}

impl std::fmt::Debug for Strip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Strip")
            .field("path", &self.path)
            .field("info", &self.info)
            .field("wire", &self.wire)
            .finish_non_exhaustive()
    }
}

impl Strip {
    /// Open the strip at `path` and read its info, asking up to `info_tries` times if no
    /// reply comes (failure to read info is not fatal).
    pub fn open(path: &str, info_tries: NonZeroU32) -> Result<Strip> {
        Ok(Strip::with_io(backend::open(path)?, path, info_tries, REPLY_TIMEOUT))
    }

    /// [`Strip::open`] on an already opened device.
    fn with_io(
        io: Box<dyn HidIo>,
        path: &str,
        info_tries: NonZeroU32,
        reply_timeout: Duration,
    ) -> Strip {
        let mut s = Strip {
            io,
            seq: Seq::default(),
            path: path.to_string(),
            info: None,
            info_reply: Ok(Vec::new()),
            wire: WireMap::default(),
            rx: [0; CHUNK],
            reply_timeout,
        };
        s.info_reply = s.read_info(info_tries);
        s.info = s.info_reply.as_deref().ok().and_then(protocol::parse_info);
        s
    }

    /// Ask for the info reply, up to `tries` times while none comes. A failure to talk to
    /// the device at all is returned at once.
    fn read_info(&mut self, tries: NonZeroU32) -> Result<Vec<u8>> {
        let mut attempt = 1;
        loop {
            match self.request(Action::ReadInfo, &[])? {
                Reply::Answered(reply) => {
                    if attempt > 1 {
                        eprintln!("note: {} answered on attempt {attempt}", self.path);
                    }
                    return Ok(reply);
                }
                Reply::Silent(why) if attempt == tries.get() => return Err(why),
                Reply::Silent(_) => attempt += 1,
            }
        }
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
        // Best effort, like SyncLight: frames work whether or not the strip answers this,
        // and a dead strip shows up on the next frame anyway.
        let _ = self.request(Action::SetOpenUrl, &[0]);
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
        self.setting(Action::SetBrightness, &[level])
    }

    /// Start built-in effect `number` of `style`; it keeps running after we exit.
    pub fn set_effect(&mut self, style: EffectStyle, number: EffectNumber) -> Result<()> {
        self.setting(Action::SetLedEffect, &[style.code(), number.code()])
    }

    /// Speed of animated effects, 0 (slow) – 100 (fast). The controller's own scale runs
    /// the other way (higher = slower, checked on hardware), so it's flipped here.
    pub fn set_effect_speed(&mut self, speed: u8) -> Result<()> {
        self.setting(Action::SetEffectSpeed, &[100 - speed.min(100)])
    }

    /// Send a setting command. Like SyncLight, don't require a reply; just pause so the
    /// controller can apply it before the next command.
    fn setting(&mut self, act: Action, payload: &[u8]) -> Result<()> {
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
    /// `Err` means talking to the device failed.
    fn request(&mut self, act: Action, payload: &[u8]) -> Result<Reply> {
        self.drain();
        let seq = self.seq.next_id();
        self.send(&protocol::command(seq, act, payload))?;
        let deadline = Instant::now() + self.reply_timeout;
        let mut other: Option<Vec<u8>> = None; // last report that wasn't our reply
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let n = self.io.read_report(&mut self.rx, left.min(READ_SLICE))?;
            if n >= 4 && &self.rx[..2] == b"RB" && self.rx[3] == seq {
                return Ok(Reply::Answered(self.rx[..n].to_vec()));
            }
            if n > 0 {
                other = Some(self.rx[..n].to_vec());
            }
        }
        let seen = other.map_or("nothing received".into(), |r| format!("last report {r:02x?}"));
        Ok(Reply::Silent(Error::new(format!(
            "no reply to command 0x{:02x} (seq {seq}); {seen}",
            act.code()
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A fake strip: silent for its first `silent` requests, then answering; or unplugged,
    /// failing every write. Counts the reports written to it.
    struct Fake {
        silent: usize,
        unplugged: bool,
        writes: Rc<Cell<usize>>,
        reply: Option<InputReport>,
    }

    impl Fake {
        fn answering() -> Self {
            Fake::silent_for(0)
        }

        fn silent_for(silent: usize) -> Self {
            Fake { silent, unplugged: false, writes: Rc::default(), reply: None }
        }

        fn unplugged() -> Self {
            Fake { unplugged: true, ..Fake::answering() }
        }

        /// Open a strip on this fake with `tries` info requests; also returns the write count.
        fn open(self, tries: u32) -> (Strip, Rc<Cell<usize>>) {
            let writes = Rc::clone(&self.writes);
            let tries = NonZeroU32::new(tries).expect("at least one try");
            let quick = Duration::from_millis(1);
            (Strip::with_io(Box::new(self), "test", tries, quick), writes)
        }
    }

    impl HidIo for Fake {
        fn write_report(&mut self, r: &[u8; REPORT_LEN]) -> Result<()> {
            self.writes.set(self.writes.get() + 1);
            if self.unplugged {
                return Err(Error::new("hidraw write: No such device"));
            }
            if self.silent > 0 {
                self.silent -= 1;
                return Ok(());
            }
            // r[0] is the report number; the "RB len seq" message follows. Echo the seq.
            let seq = r[4];
            let mut reply = [0u8; CHUNK];
            let msg = protocol::command(seq, Action::ReadInfo, &[]);
            reply[..msg.len()].copy_from_slice(&msg);
            self.reply = Some(reply);
            Ok(())
        }

        fn read_report(&mut self, buf: &mut InputReport, timeout: Duration) -> Result<usize> {
            match self.reply.take() {
                Some(r) => {
                    *buf = r;
                    Ok(r.len())
                }
                None => {
                    std::thread::sleep(timeout); // like a real device: wait, don't spin
                    Ok(0)
                }
            }
        }
    }

    #[test]
    fn a_strip_that_answers_gives_its_info_after_one_request() {
        let (s, writes) = Fake::answering().open(3);
        assert!(s.info_reply().is_ok());
        assert_eq!(writes.get(), 1);
    }

    #[test]
    fn a_silent_strip_is_asked_again_up_to_the_try_count() {
        let (s, writes) = Fake::silent_for(1).open(2);
        assert!(s.info_reply().is_ok());
        assert_eq!(writes.get(), 2);
        let (s, _) = Fake::silent_for(1).open(1);
        let err = s.info_reply().unwrap_err().to_string();
        assert!(err.contains("no reply"), "{err}");
    }

    #[test]
    fn an_unplugged_strip_is_not_asked_again() {
        let (s, writes) = Fake::unplugged().open(3);
        assert!(s.info_reply().is_err());
        assert_eq!(writes.get(), 1);
    }

    #[test]
    fn silent_tries_end_when_the_reply_timeout_does() {
        let t0 = Instant::now();
        let (s, writes) = Fake::silent_for(3).open(3);
        assert!(s.info_reply().is_err());
        assert_eq!(writes.get(), 3);
        // Far below 3 × REPLY_TIMEOUT, with room for coarse OS sleeps (Windows ~15.6 ms).
        assert!(t0.elapsed() < Duration::from_millis(400), "took {:?}", t0.elapsed());
    }

    #[test]
    fn timeouts_round_up_to_whole_milliseconds() {
        assert_eq!(timeout_ms(Duration::ZERO), 0);
        assert_eq!(timeout_ms(Duration::from_nanos(1)), 1);
        assert_eq!(timeout_ms(Duration::from_millis(1)), 1);
        assert_eq!(timeout_ms(Duration::from_micros(1500)), 2);
        assert_eq!(timeout_ms(Duration::MAX), i32::MAX);
    }
}
