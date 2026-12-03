# ledsync

Lightweight screen sync for **Robobloq SyncLight** monitor LED strips (USB `1A86:FE07`).
It replaces the SyncLight app with one small native program that runs on Linux (X11) and Windows.

It reads only the edges of the screen and sends each LED the colour of the screen area
next to it. The protocol was taken from SyncLight's own code; see [PROTOCOL.md](PROTOCOL.md).

| Measured on Windows, 2 strips | SyncLight | ledsync |
|---|---|---|
| CPU (6-core desktop CPU) | ~4 % | ~1.3 % |
| RAM | ~400 MB (5 processes) | ~58 MB (1 process) |
| Install size | 249 MB (Electron) | 0.6 MB |

On Windows most of the RAM is the Direct3D/GPU driver used for screen capture. The X11
backend doesn't use it.

## Commands

```
ledsync list                 strips (uuid, LED count, firmware) and monitors
ledsync init [FILE]          write a starter config (default ledsync.toml)
ledsync fill R G B [N|all]   one colour on strip N or all strips
ledsync off                  all strips off
ledsync test [FILE]          edge pattern: left red, top green, right blue, LED #1 white
ledsync stress [FILE]        10 s rainbow at full frame rate (checks the strips keep up)
ledsync run [FILE]           screen sync (the default)

--secs N                     stop `test` / `run` after N seconds instead of Ctrl+C
```

SyncLight must be closed while ledsync runs, because both programs would drive the strips.

## Configuration (`ledsync.toml`)

`ledsync init` writes this for the connected strips. Strips are matched by UUID, which stays
the same across reboots and operating systems.

```toml
fps = 30                 # updates per second (1–60)
saturation_boost = true  # SyncLight's "synchronization saturation" (saturation × 3)
black_threshold = 20     # colours this dark are sent as off
smoothing = 0.0          # 0 = instant … 0.95 = slow fades

[[strip]]
uuid = "fedcba9876543210"
display = '\\.\DISPLAY1' # monitor name from `ledsync list` (Linux: e.g. "DP-1"), index, or "primary"
left = 14                # LEDs per edge; the strip starts bottom-left and runs clockwise
top = 26
right = 14
bottom = 0
reverse = false          # strip runs anticlockwise instead
wire_map = "RGB"         # LED colour order
depth = 0.1              # how far into the screen each LED samples (10 %)
```

Every colour sent is power-capped (r+g+b ≤ 255 per LED), as SyncLight does, so the
USB-powered strips stay within their power budget. This cap can't be turned off.

## Linux setup

1. **Get the code there:** copy this folder (USB stick or cloud drive), or push the git repo
   somewhere and clone it. `ledsync.toml` is not in git, so copy it separately if you want
   to keep your tuned settings.
2. **Install Rust:** use the official installer from <https://rustup.rs>, then
   `cargo build --release`. The program is `target/release/ledsync`.
3. **Allow access to the strips without root.** Create `/etc/udev/rules.d/70-ledsync.rules`
   containing:
   ```
   SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="fe07", TAG+="uaccess"
   ```
   then run `sudo udevadm control --reload && sudo udevadm trigger`, and unplug and replug
   the strips. The file name must sort before `73-…` for `uaccess` to apply.
4. **Configure:** run `ledsync list` to get the RandR monitor names (e.g. `DP-1`,
   `HDMI-0`). Use your Windows `ledsync.toml` and change only each strip's `display`, or run
   `ledsync init`. Then check the layout with `ledsync test`.
5. **Start on login (optional)** with a `~/.config/autostart/ledsync.desktop` entry:
   ```
   [Desktop Entry]
   Type=Application
   Name=ledsync
   Exec=/path/to/ledsync run /path/to/ledsync.toml
   ```

Capture uses X11 MIT-SHM shared memory and reads only the edge bands. On Wayland sessions it
only sees XWayland windows, so use an X11 session.

## Development

```
.\gate.ps1     # fmt check, clippy (Windows + Linux target), tests — run before every commit
```

Layout: `protocol` (bytes on the wire), `color` (filters and power cap), `layout` (LED zones),
`config`, `device` (strip I/O: Windows hidapi / Linux hidraw), `capture` (DXGI / X11),
`session` (strip discovery shared by commands), `commands/` (one file per command).
