//! Bytes on the wire for the Robobloq SyncLight strip (see PROTOCOL.md). Pure — no I/O.

use crate::color::Rgb;

pub const VID: u16 = 0x1A86;
pub const PID: u16 = 0xFE07;
pub const MANUFACTURER: &str = "ROBOBLOQ";
/// Payload bytes per HID report; a 0x00 report ID goes in front.
pub const CHUNK: usize = 64;
pub const REPORT_LEN: usize = CHUNK + 1;
/// LED indices are one byte, 1-based.
pub const MAX_LEDS: usize = 255;

/// Command codes this program is allowed to send. Deliberately excludes 0x81
/// (writeDeviceInfo) and 0x95 (setLampsAmount): those change persistent settings.
pub mod action {
    pub const SYNC_SCREEN: u8 = 0x80;
    pub const READ_INFO: u8 = 0x82;
    pub const SET_SECTION: u8 = 0x86;
    pub const SET_OPEN_URL: u8 = 0x93;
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
pub fn command(seq: u8, action: u8, payload: &[u8]) -> Vec<u8> {
    let len = 6 + payload.len();
    assert!(len <= 255, "RB command too long");
    let mut m = Vec::with_capacity(len);
    m.extend_from_slice(&[b'R', b'B', len as u8, seq, action]);
    m.extend_from_slice(payload);
    finish(m)
}

/// Whole-strip frame (firmware > 1.0.2): `S C len16 seq 0x80 groups… checksum`.
pub fn sync_frame(seq: u8, groups: &[Group]) -> Vec<u8> {
    let len = 7 + 5 * groups.len();
    let mut m = Vec::with_capacity(len);
    m.extend_from_slice(b"SC");
    m.extend_from_slice(&(len as u16).to_be_bytes());
    m.extend_from_slice(&[seq, action::SYNC_SCREEN]);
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
            command(seq.next_id(), action::SET_SECTION, &payload)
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
    for (i, &color) in leds.iter().take(MAX_LEDS).enumerate() {
        let idx = (i + 1) as u8;
        match out.last_mut() {
            Some(g) if g.color == color => g.last = idx,
            _ => out.push(Group {
                first: idx,
                last: idx,
                color,
            }),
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

/// Parse a READ_INFO reply. Offsets come from SyncLight; byte 4 is not checked
/// because whether the device echoes the action there is unverified.
pub fn parse_info(reply: &[u8]) -> Option<DeviceInfo> {
    if reply.len() < 24 || &reply[0..2] != b"RB" {
        return None;
    }
    Some(DeviceInfo {
        id: hex(&reply[5..8]),
        display_size: reply[8],
        led_count: reply[11],
        uuid: hex(&reply[12..20]),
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
        let m = command(2, action::READ_INFO, &[]);
        let sum = (b'R' as u32 + b'B' as u32 + 6 + 2 + 0x82) as u8;
        assert_eq!(m, vec![b'R', b'B', 6, 2, 0x82, sum]);
    }

    #[test]
    fn sync_frame_layout() {
        let g = [Group {
            first: 1,
            last: 54,
            color: Rgb::new(10, 20, 30),
        }];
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
        assert_eq!(msgs[2][4], action::SET_SECTION);
    }

    #[test]
    fn parse_info_reply() {
        let mut r = vec![0u8; 64];
        r[..2].copy_from_slice(b"RB");
        r[5..8].copy_from_slice(&[0x00, 0x05, 0x01]);
        r[8] = 24;
        r[11] = 54;
        r[12..20].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
        r[21..24].copy_from_slice(&[1, 0, 5]);
        let i = parse_info(&r).unwrap();
        assert_eq!(
            (i.id.as_str(), i.uuid.as_str(), i.led_count),
            ("000501", "0123456789abcdef", 54)
        );
        assert!(i.supports_sync_frame());
        assert!(parse_info(&r[..10]).is_none());
    }
}
