//! Bytes on the wire for the Robobloq SyncLight strip (see PROTOCOL.md). Pure — no I/O.

use crate::color::Rgb;
use crate::error::Error;

pub const VID: u16 = 0x1A86;
pub const PID: u16 = 0xFE07;
pub const MANUFACTURER: &str = "ROBOBLOQ";
/// Payload bytes per HID report; a 0x00 report ID goes in front.
pub const CHUNK: usize = 64;
pub const REPORT_LEN: usize = CHUNK + 1;
/// One HID input report as read from the strip (no report ID).
pub type InputReport = [u8; CHUNK];
/// LED indices are one byte, 1-based.
pub const MAX_LEDS: usize = 255;

/// The commands this program can send. There is deliberately no way to express 0x81
/// (writeDeviceInfo) or 0x95 (setLampsAmount): those change the strip's configuration.
/// SetBrightness changes a level the controller keeps (and reports in its info reply),
/// but it's harmless and reversible: sending it again sets it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SyncScreen,
    ReadInfo,
    SetLedEffect,
    SetSection,
    SetBrightness,
    SetEffectSpeed,
    SetOpenUrl,
}

impl Action {
    /// The command byte on the wire.
    pub(crate) fn code(self) -> u8 {
        match self {
            Action::SyncScreen => 0x80,
            Action::ReadInfo => 0x82,
            Action::SetLedEffect => 0x85,
            Action::SetSection => 0x86,
            Action::SetBrightness => 0x87,
            Action::SetEffectSpeed => 0x8A,
            Action::SetOpenUrl => 0x93,
        }
    }
}

/// Brightness levels the controller accepts (SyncLight never goes below 5).
pub const BRIGHTNESS_RANGE: std::ops::RangeInclusive<u8> = 5..=255;
/// Built-in effects per style, numbered 0..EFFECTS on the wire.
pub const EFFECTS: u8 = 7;

/// A built-in effect, 1–[`EFFECTS`] as users count them (0-based on the wire).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct EffectNumber(u8);

impl EffectNumber {
    pub const FIRST: EffectNumber = EffectNumber(1);

    /// Effect index byte sent with [`Action::SetLedEffect`].
    pub(crate) fn code(self) -> u8 {
        self.0 - 1
    }
}

impl TryFrom<u8> for EffectNumber {
    type Error = Error;

    fn try_from(n: u8) -> Result<Self, Error> {
        if (1..=EFFECTS).contains(&n) {
            Ok(EffectNumber(n))
        } else {
            Err(Error::new(format!("effect number {n} must be 1–{EFFECTS}")))
        }
    }
}

impl From<EffectNumber> for u8 {
    fn from(n: EffectNumber) -> u8 {
        n.0
    }
}

/// The controller's two families of built-in effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectStyle {
    /// Animated colour effects (SyncLight's "dynamic" buttons).
    Animated,
    /// Effects driven by the controller's microphone (SyncLight's "controller rhythm").
    Music,
}

impl EffectStyle {
    /// Effect type byte sent with [`Action::SetLedEffect`].
    pub(crate) fn code(self) -> u8 {
        match self {
            EffectStyle::Animated => 2,
            EffectStyle::Music => 3,
        }
    }
}

/// Paint LEDs `first..=last` (1-based) one colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub first: u8,
    pub last: u8,
    pub color: Rgb,
}

/// Message sequence counter, same rule as SyncLight: 2, 3, …, 254, 1, 2, …
#[derive(Debug)]
pub struct Seq(u8);

impl Default for Seq {
    fn default() -> Self {
        Seq(1)
    }
}

impl Seq {
    pub fn next_id(&mut self) -> u8 {
        self.0 = if self.0 >= 254 { 1 } else { self.0 + 1 };
        self.0
    }
}

pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

fn push_groups(out: &mut Vec<u8>, groups: &[Group]) {
    for g in groups {
        out.extend_from_slice(&[g.first, g.color.r, g.color.g, g.color.b, g.last]);
    }
}

fn finish(mut m: Vec<u8>) -> Vec<u8> {
    m.push(checksum(&m));
    m
}

/// Short "RB" command: `R B len seq action payload… checksum`.
///
/// # Panics
///
/// If the payload is longer than 249 bytes (the whole command must fit a one-byte length).
pub fn command(seq: u8, action: Action, payload: &[u8]) -> Vec<u8> {
    let len = u8::try_from(6 + payload.len()).expect("RB command too long");
    let mut m = Vec::with_capacity(len.into());
    m.extend_from_slice(&[b'R', b'B', len, seq, action.code()]);
    m.extend_from_slice(payload);
    finish(m)
}

/// Whole-strip frame (firmware > 1.0.2): `S C len16 seq 0x80 groups… checksum`.
///
/// # Panics
///
/// If the frame would be longer than a 16-bit length allows (over 13105 groups; a strip
/// has at most [`MAX_LEDS`]).
pub fn sync_frame(seq: u8, groups: &[Group]) -> Vec<u8> {
    let len = 7 + 5 * groups.len();
    let mut m = Vec::with_capacity(len);
    m.extend_from_slice(b"SC");
    m.extend_from_slice(&u16::try_from(len).expect("sync frame too long").to_be_bytes());
    m.extend_from_slice(&[seq, Action::SyncScreen.code()]);
    push_groups(&mut m, groups);
    finish(m)
}

/// Older firmware: the same groups as 0x86 commands of at most 11 groups (55 bytes) each.
pub fn section_commands(seq: &mut Seq, groups: &[Group]) -> Vec<Vec<u8>> {
    groups
        .chunks(11)
        .map(|chunk| {
            let mut payload = Vec::with_capacity(chunk.len() * 5);
            push_groups(&mut payload, chunk);
            command(seq.next_id(), Action::SetSection, &payload)
        })
        .collect()
}

/// Split a message into zero-padded HID output reports, each starting with report ID 0.
pub fn reports(msg: &[u8]) -> impl Iterator<Item = [u8; REPORT_LEN]> + '_ {
    msg.chunks(CHUNK).map(|chunk| {
        let mut r = [0u8; REPORT_LEN];
        r[1..=chunk.len()].copy_from_slice(chunk);
        r
    })
}

/// Per-LED colours (strip order) → groups, merging runs of the same colour.
pub fn groups_from_leds(leds: &[Rgb]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    // LED numbers are 1-based bytes, so at most MAX_LEDS (255) LEDs are sent.
    for (idx, &color) in (1..=u8::MAX).zip(leds) {
        match out.last_mut() {
            Some(g) if g.color == color => g.last = idx,
            _ => out.push(Group { first: idx, last: idx, color }),
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub display_size: u8,
    pub led_count: u8,
    pub uuid: String,
    /// Stored SET_BRIGHTNESS level. Inferred from matching SyncLight's saved sliders
    /// (0.5 → 127, 0.45 → 114); confirmed by the hardware probe.
    pub brightness: u8,
    pub version: (u8, u8, u8),
}

impl DeviceInfo {
    pub fn supports_sync_frame(&self) -> bool {
        self.version > (1, 0, 2)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Parse a READ_INFO reply (offsets from SyncLight, checked on firmware 1.9.4).
pub fn parse_info(reply: &[u8]) -> Option<DeviceInfo> {
    if reply.len() < 24 || &reply[0..2] != b"RB" {
        return None;
    }
    Some(DeviceInfo {
        id: hex(&reply[5..8]),
        display_size: reply[8],
        led_count: reply[11],
        uuid: hex(&reply[12..20]),
        brightness: reply[20],
        version: (reply[21], reply[22], reply[23]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seq_matches_synclight() {
        let mut s = Seq::default();
        assert_eq!(s.next_id(), 2);
        let last = (0..252).map(|_| s.next_id()).last().unwrap();
        assert_eq!(last, 254);
        assert_eq!(s.next_id(), 1);
        assert_eq!(s.next_id(), 2);
    }

    #[test]
    fn command_layout() {
        let m = command(2, Action::ReadInfo, &[]);
        let sum = b'R'.wrapping_add(b'B').wrapping_add(6 + 2 + 0x82);
        assert_eq!(m, vec![b'R', b'B', 6, 2, 0x82, sum]);
    }

    #[test]
    fn sync_frame_layout() {
        let g = [Group { first: 1, last: 54, color: Rgb::new(10, 20, 30) }];
        let m = sync_frame(5, &g);
        assert_eq!(&m[..11], &[b'S', b'C', 0, 12, 5, 0x80, 1, 10, 20, 30, 54]);
        assert_eq!(m[11], checksum(&m[..11]));
    }

    #[test]
    fn reports_are_prefixed_and_padded() {
        let msg: Vec<u8> = (0..100u8).collect();
        let r: Vec<_> = reports(&msg).collect();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0][0], r[0][1], r[0][64]), (0, 0, 63));
        assert_eq!((r[1][1], r[1][36], r[1][37]), (64, 99, 0));
    }

    #[test]
    fn groups_merge_runs() {
        let (a, b) = (Rgb::new(1, 2, 3), Rgb::new(9, 9, 9));
        let g = groups_from_leds(&[a, a, b, a]);
        let spans: Vec<_> = g.iter().map(|g| (g.first, g.last)).collect();
        assert_eq!(spans, vec![(1, 2), (3, 3), (4, 4)]);
    }

    #[test]
    fn section_commands_split_by_eleven() {
        let leds: Vec<Rgb> = (0..30).map(|i| Rgb::new(i, 0, 0)).collect();
        let msgs = section_commands(&mut Seq::default(), &groups_from_leds(&leds));
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].len(), 6 + 55);
        assert_eq!(msgs[2][4], 0x86);
    }

    #[test]
    fn parse_info_reply() {
        // Real reply from one of the strips (firmware 1.9.4), padded like the HID report.
        let mut r = vec![
            0x52, 0x42, 0x19, 0x02, 0x82, 0x00, 0x05, 0x01, 0x18, 0x01, 0x00, 0x36, 0x01, 0x23,
            0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x72, 0x01, 0x09, 0x04,
        ];
        r.resize(64, 0);
        let i = parse_info(&r).unwrap();
        assert_eq!(
            (i.id.as_str(), i.uuid.as_str(), i.led_count, i.display_size),
            ("000501", "0123456789abcdef", 54, 24)
        );
        assert_eq!((i.brightness, i.version), (0x72, (1, 9, 4)));
        assert!(i.supports_sync_frame());
        assert!(parse_info(&r[..10]).is_none());
    }

    #[test]
    fn effect_numbers_are_one_to_seven_and_zero_based_on_the_wire() {
        assert_eq!(EffectNumber::try_from(1).unwrap().code(), 0);
        assert_eq!(EffectNumber::try_from(7).unwrap().code(), 6);
        assert!(EffectNumber::try_from(0).is_err());
        assert!(EffectNumber::try_from(8).is_err());
    }

    #[test]
    fn effect_style_codes() {
        assert_eq!((EffectStyle::Animated.code(), EffectStyle::Music.code()), (2, 3));
    }
}
