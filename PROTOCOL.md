# Robobloq SyncLight LED strip — USB protocol

Extracted from SyncLight's own code (`resources/app.asar` → `.webpack/main/index.js`,
webpack modules 5786 / 51545 / 60895 / 72299 / 90337 / 51800).

**Verified on hardware** (2 strips, firmware 1.9.4, 54 LEDs, Windows 11):
- the readDeviceInfo reply layout below, including the action echoed at byte 4
  (example: `52 42 19 02 82 00 05 01 18 01 00 36 fe dc ba 98 76 54 32 10 7f 01 09 04`);
- "SC" frames with 54 single-LED groups at 30 fps on both strips at once (298/300 frames in 10 s);
- the strip **holds the last frame** after the sender stops or exits.

- **0x87 setBrightness `[level 5–255]`**: the controller stores the level and reports it at
  byte 20 of the info reply (it read back exactly after setting it). It applies to frames
  sent **after** it (a frame already showing doesn't change). Effects ignore a level set
  *before* they start. To dim an effect, start it, send 0x87, then send the effect again
  (SyncLight's order).
- **0x85 setLedEffect `[type, index]`**: type 2 = animated effects, type 3 = music effects
  using the controller's microphone (reacts to sound); index 0–6. The effect keeps running
  after the sending program exits. A normal frame takes over from a running effect.
- **0x8A setDynamicSpeed `[0–100]`**: works, but the scale is reversed: higher is
  **slower**. ledsync's config uses 100 = fast and sends `100 − speed`.
- Replies to these setting commands aren't needed; ledsync pauses ~60 ms after each, as
  SyncLight does.

**Verified on Linux too** (same strips, raw `/dev/hidrawN`):
- Each strip shows up as two hidraw nodes, one per USB interface. Interface 0 is the
  vendor-defined one used here: 64-byte input and output reports, no report IDs.
  Interface 1 is a keyboard-class HID interface and isn't used.
- Writes are 65 bytes, with report number `0x00` first; the kernel strips it. Replies are
  plain 64-byte reads.
- Twice, on the first run after a boot, neither strip answered the first readDeviceInfo
  request. Every later request was answered. The cause is unknown; ledsync retries it.

Not exercised: the 0x86 path for firmware ≤ 1.0.2.

## Device

| Field        | Value                              |
|--------------|------------------------------------|
| USB VID:PID  | `1A86:FE07` (6790:65031)           |
| Manufacturer | `ROBOBLOQ`                         |
| Interface    | HID, interface **0**               |

## Transport

- Every message is split into **64-byte chunks**. Each chunk is sent as a HID output
  report with **report ID `0x00`** in front (so 65 bytes go to `write()` / `/dev/hidrawN`).
- Device replies arrive as input reports starting with `"RB"` or `"SC"`.
  Byte 3 of a reply echoes the request's sequence ID.
- Sequence ID: a counter starting at 2, incremented per message, wraps to 1 at 255.
- Checksum: **sum of all preceding bytes of the message, mod 256**, stored in the last byte.

## Message formats

### Short commands ("RB" header)

```
0  'R' (0x52)
1  'B' (0x42)
2  total length (u8, including checksum)
3  sequence ID
4  action
5… payload
N-1 checksum
```

| Action          | Code | Payload                         |
|-----------------|------|---------------------------------|
ledsync only sends 0x80, 0x82, 0x85, 0x86, 0x87, 0x8A and 0x93. 0x87 changes a level the
controller keeps, but sending it again sets it back. 0x81 and 0x95 write the strip's
configuration and are never sent.

| setSyncScreen*  | 0x80 | (uses "SC" header, see below)   |
| writeDeviceInfo | 0x81 | u16BE, u8, u8, 0x01, u16BE      |
| readDeviceInfo  | 0x82 | —                               |
| readDeviceUUID  | 0x83 | —                               |
| setLedEffect    | 0x85 | effect u8, arg u8               |
| setSectionLED   | 0x86 | 5-byte LED groups (see below)   |
| setBrightness   | 0x87 | u8                              |
| setAutoOff      | 0x89 | u8, u8                          |
| setDynamicSpeed | 0x8A | u8                              |
| setOpenUrl      | 0x93 | u8 (SyncLight sends 0 after connect) |
| setLampsAmount  | 0x95 | u8                              |
| setWhiteBright  | 0x96 | u8, u8                          |
| turnOffLight    | 0x97 | —                               |

**readDeviceInfo reply:** bytes 5–7 device id, 8 display size, 11 LED count,
12–19 UUID, 21–23 firmware version (major.minor.patch).

### Screen sync frame ("SC" header) — firmware > 1.0.2

```
0  'S' (0x53)
1  'C' (0x43)
2  total length, u16 big-endian (including checksum)
4  sequence ID
5  0x80
6… 5-byte LED groups
N-1 checksum
```

### LED group (used by both 0x80 and 0x86)

```
[ first_led, r, g, b, last_led ]   // LED indices are 1-based and inclusive
```

Each group paints LEDs `first_led..=last_led` one colour. A frame is a list of groups that
walks around the screen edge (left → top → right [→ bottom]), e.g. 254 LEDs split into
zones of a few LEDs each.

### Older firmware (≤ 1.0.2)

No "SC" frame: send the groups as `setSectionLED` (0x86) messages of at most 55 bytes
(11 groups) each, with ~20 ms between them.
