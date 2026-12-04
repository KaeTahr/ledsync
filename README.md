# ledsync

**Screen-synced bias lighting for Robobloq SyncLight monitor LED strips, without the
SyncLight app.**

Robobloq's backlight strips (USB `1A86:FE07`) ship with SyncLight, an Electron app that
only runs on Windows and uses several hundred megabytes of memory to colour a few dozen
LEDs. ledsync is a small, native replacement written in Rust. It's a single program of
about 0.6 MB for Windows and Linux (X11), and everything it does is set in one commented
settings file.

It covers what SyncLight's control panel does:

- **sync**: the LEDs follow the edges of the screen, with low latency;
- **effect**: the strip controller's own animated and microphone-driven music effects;
- **preset**: a named colour, or **color**, any RGB colour;
- **warm**: an even, warm yellowish light, mixed without blue so it shows no colour
  fringes;
- **brightness** for all of them.

How it stays light:
- It reads only the screen edges, straight from the graphics card (DXGI Desktop
  Duplication on Windows, MIT-SHM on X11).
- It sends one compact USB HID frame per update.

The protocol was worked out from SyncLight's own code, and the parts ledsync uses were
confirmed on real strips. [PROTOCOL.md](PROTOCOL.md) documents it for anyone building
their own tools.

ledsync is an independent project and isn't affiliated with or endorsed by Robobloq.

| Measured on Windows, 2 strips | SyncLight | ledsync (sync mode) |
|---|---|---|
| CPU (6-core desktop CPU) | ~4 % | ~1.3 % |
| RAM | ~400 MB (5 processes) | ~58 MB (1 process) |
| Install size | 249 MB (Electron) | 0.6 MB |

Rough comparison only: SyncLight was sampled while a game was running, ledsync while a video
played, each over a few seconds. The process starts 25 threads, so most of its RAM is
probably the Direct3D/GPU driver used for Windows screen capture. That's an inference, not
measured. Linux (X11) capture doesn't use Direct3D; its usage hasn't been measured yet.

## Everyday use on Windows

1. Quit SyncLight and turn off its start-with-Windows option. Two programs can't drive the
   strips at once.
2. Install, from the project folder:
   ```
   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
   ```
   This copies ledsync to `%USERPROFILE%\LED Sync` and adds two Desktop shortcuts:
   - **LED Sync** starts ledsync in a minimized window, doing what the settings say.
     **Close that window to stop it and turn the LEDs off.**
   - **LED Sync settings** opens the settings file in Notepad.
3. **To change what the strips do:** close the LED Sync window, edit and save the settings,
   then start LED Sync again. Settings are read once, at start.

Only one ledsync can run at a time. Starting a second one shows "already running". If the
settings file has a mistake, the LED Sync window stays open and names the setting. **The
window starts minimized, so if nothing seems to happen, open it from the taskbar to read
the message.**

After sleep, sign-out or anything odd, close LED Sync and start it again. Those cases
aren't tested yet.

Re-run the install script after changing the code. It never overwrites your settings.

## Settings (`ledsync.toml`)

The file explains every setting in comments. The main ones:

```toml
mode = "warm"             # "sync", "effect", "preset", "color", "warm" or "off"
brightness = 50           # percent, 1–100, all modes
preset = "orange"         # red orange yellow green cyan blue purple pink white
color = [255, 120, 0]     # [red, green, blue], each 0–255
warm = "soft"             # "yellow", "soft" or "amber"

[effect]
style = "animated"        # or "music" (reacts to sound via the strip's microphone)
number = 1                # 1–7, the same order as SyncLight's effect buttons
speed = 50                # 0 = slow … 100 = fast
```

Keys that belong at the top must come **before** `[effect]`. A key placed after a
`[section]` belongs to that section, and ledsync reports it as an error.

**Warm light** mixes only red and green. Blue is what shows up as cold or pinkish patches,
and every LED gets the same value, so the strip reads as one even glow. "soft" was chosen
on the real strips and keeps its hue when dimmed. "yellow" is lighter, "amber" more orange.

**Brightness** is set on the strip controller, which keeps the level. It applies to
colours sent after it. Effects only take it once they're running, so ledsync starts the
effect, sets the brightness, then sends the effect again.

Every colour sent is power-capped (r+g+b ≤ 255 per LED), as SyncLight does, so the
USB-powered strips stay within their power budget. This cap can't be turned off.

`ledsync init` writes the file for the connected strips. Strips are matched by UUID, which
stays the same across reboots and operating systems. `ledsync init FILE --upgrade` rewrites an
older file in the current format, keeping all values (the old file is saved as `.bak`).

## Commands

```
ledsync start [FILE]         do what `mode` says (the default; used by the shortcut)
ledsync run [FILE]           screen sync, whatever the mode
ledsync list                 strips (uuid, LED count, firmware, brightness) and monitors
ledsync init [FILE]          write a settings file for the connected strips
ledsync init FILE --upgrade  rewrite an older settings file in the current format
ledsync fill R G B [N|all]   one colour on strip N or all strips
ledsync off                  all strips off
ledsync test [FILE]          edge pattern: left red, top green, right blue, LED #1 white
ledsync stress [FILE]        10 s rainbow at full frame rate (checks the strips keep up)

--secs N                     stop `start` / `run` / `test` after N seconds
--pause-on-error             on an error, wait for Enter before closing (for shortcuts)
```

**The strips hold their last state when nothing drives them** (colours, and effects keep
running). ledsync turns them off when it stops normally: closing its window, Ctrl+C or
`--secs`, and on Linux also SIGTERM/SIGHUP (logout, closing the terminal). After
anything else, run `ledsync off`.

## Linux setup

1. **Get the code there:** copy this folder (USB stick or cloud drive), or push the git repo
   somewhere and clone it. The settings file isn't in git, so copy it separately to keep
   your settings. On Windows it's `%USERPROFILE%\LED Sync\ledsync.toml`.
2. **Install Rust:** use the official installer from <https://rustup.rs>. You also need a C
   linker (`build-essential` on Debian/Ubuntu, `base-devel` on Arch, `gcc` on Fedora).
   Then run `cargo build --release`. The program is `target/release/ledsync`.
3. **Allow access to the strips without root.** Create `/etc/udev/rules.d/70-ledsync.rules`
   containing:
   ```
   SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="fe07", TAG+="uaccess"
   ```
   then run `sudo udevadm control --reload && sudo udevadm trigger`, and unplug and replug
   the strips. The file name must sort before `73-…` for `uaccess` to apply.
4. **Configure:** run `ledsync list` to get the RandR monitor names (e.g. `DP-1`,
   `HDMI-0`). Use your Windows settings file and change only each strip's `display`, or run
   `ledsync init`. Then check the layout with `ledsync test`.
5. **Launcher / start on login (optional):** add a `.desktop` file in
   `~/.local/share/applications/` (launcher) or `~/.config/autostart/` (login):
   ```
   [Desktop Entry]
   Type=Application
   Name=LED Sync
   Exec=/path/to/ledsync start /path/to/ledsync.toml
   Terminal=true
   ```
   With `Terminal=true`, closing that terminal stops ledsync and turns the LEDs off.

Capture uses X11 MIT-SHM shared memory and reads only the edge bands. On Wayland sessions it
only sees XWayland windows, so use an X11 session.

## Status

Tested on hardware (Windows 11, 2 strips, firmware 1.9.4):
- `list`, `fill`, `off`, `init`, `stress`, `test` and `run`;
- through the shortcut: sync, warm, and animated effect 1 (speed 50 and 100, brightness
  50 % and 15 %); closing the window turns the LEDs off in each;
- music effect 1 reacts to sound (sent with the probe tool, not yet through `start`);
- warm "yellow", "soft" and "amber" compared on the strips; "soft" dimmed to 15 % keeps
  its hue;
- a second instance is refused, and a settings typo keeps the window open with the error.

Effects 2–7, presets and `mode = "color"` use the same commands as the tested paths, but
haven't been looked at individually.

Not yet exercised:
- all Linux code (type-checked and linted only);
- Windows sign-out, shutdown or sleep while ledsync runs (the LEDs may keep their last state);
- reconnecting after a strip is unplugged during `run`;
- the old-firmware (≤ 1.0.2) path;
- `smoothing` above 0;
- cleanup on SIGTERM/SIGHUP.

## Development

```
.\gate.ps1     # fmt check, clippy (Windows + Linux target), tests — run before every commit
cargo run --example hw_probe -- info   # send single controller commands (see its source)
```

Layout: `protocol` (bytes on the wire), `color` (filters, presets, warm, power cap),
`layout` (LED zones), `config` (+ `config_template.toml`), `device` (strip I/O: Windows
hidapi / Linux hidraw), `capture` (DXGI / X11), `session` (strip discovery, brightness,
single instance), `shutdown` (stop requests), `commands/` (one file per command).

## License

ledsync is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. See [LICENSE](LICENSE).
