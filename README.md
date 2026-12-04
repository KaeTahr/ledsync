# ledsync

Drive Robobloq SyncLight monitor LED strips (USB `1A86:FE07`) without SyncLight.

SyncLight is an Electron app. It runs on Windows only, spawns five processes and sits on
~400 MB of RAM to push colours to 54 LEDs. ledsync does the same job in one 600 KB Rust
binary, on Windows and Linux/X11.

```
$ ledsync list
Strips:
  [0] uuid fedcba9876543210  54 LEDs  firmware 1.9.4  24"  brightness 127/255
      ...
  [1] uuid 0123456789abcdef  54 LEDs  firmware 1.9.4  24"  brightness 114/255
      ...
Monitors:
  [0] \\.\DISPLAY1  1920x1080 at 0,0  (primary)
  [1] \\.\DISPLAY2  1920x1080 at 1920,0
```

What it does:

- screen sync (ambilight)
- the controller's built-in effects, animated and mic-reactive
- preset colours, arbitrary RGB, and a warm white
- brightness

Everything lives in one TOML file.

No vendor SDK. The HID protocol was pulled out of SyncLight's own JavaScript bundle and
checked against real hardware; it's written up in [PROTOCOL.md](PROTOCOL.md) if you want to
roll your own.

Not affiliated with Robobloq.

## Numbers

Windows, 2 strips, 6-core desktop CPU:

|          | SyncLight      | ledsync          |
|----------|----------------|------------------|
| CPU      | ~4 %           | ~1.3 %           |
| RAM      | ~400 MB        | ~58 MB           |
| on disk  | 249 MB         | 0.6 MB           |

Back-of-the-envelope. SyncLight was sampled during a game, ledsync during a video, a few
seconds each. Most of ledsync's RAM is likely the D3D driver behind DXGI capture (25
threads for an otherwise single-threaded program), but that isn't measured. Linux numbers TBD.

Why it's cheap:
- Only the screen edges get read, straight off the GPU (DXGI desktop duplication on
  Windows, MIT-SHM on X11).
- Each update is one HID frame per strip.
- No browser.

## Install (Windows)

Kill SyncLight first, and its autostart. Two programs fighting over the strips won't end
well.

```
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

This builds a release binary and drops it in `%USERPROFILE%\LED Sync`, with two desktop
shortcuts:

- `LED Sync` runs `ledsync start` in a minimized console. Close the window to stop it; the
  LEDs go dark.
- `LED Sync settings` opens `ledsync.toml` in Notepad.

To change mode: close it, edit, start it again. The config is read once, at startup.

It's single-instance, so a second launch tells you it's already running. A bad config
keeps the window open with the error. It starts minimized, so check the taskbar if
nothing seems to happen.

Re-running the installer upgrades the binary and leaves your config alone.

## Config

`ledsync.toml`, commented. The bits you'll touch:

```toml
mode = "warm"             # sync | effect | preset | color | warm | off
brightness = 50           # 1-100 %
preset = "orange"         # red orange yellow green cyan blue purple pink white
color = [255, 120, 0]     # r, g, b
warm = "soft"             # yellow | soft | amber
movie = false             # sync: follow the picture inside letterbox/pillarbox bars

[effect]
style = "animated"        # or "music" (uses the controller's mic)
number = 1                # 1-7, same order as SyncLight's buttons
speed = 50                # 0 slow .. 100 fast
```

Top-level keys go before `[effect]`. TOML puts anything after a table header into that
table, and ledsync rejects unknown keys instead of silently ignoring them.

Notes:

- Warm is red + green only. Blue is what makes cheap RGB strips look patchy and pinkish
  at low levels. Every LED gets the same value, so it reads as one even glow.
- Brightness is a level the controller stores. Frames sent after it get dimmed. Effects
  ignore a level set before they start, so ledsync sends effect, brightness, effect
  (SyncLight does the same dance).
- Every LED is capped at r+g+b ≤ 255, because the strips run off USB power. SyncLight
  does this too. There's no switch for it.
- `movie = true` finds the black bars of widescreen films (top/bottom) or 4:3 video
  (sides) and lays the LEDs around the actual picture, so the edges don't go dark.
  - Thin probe rows step in from each edge, five times a second.
  - Bars only count when opposite sides agree, so subtitles, player controls or a dark
    sky don't move anything.
  - A fade to black keeps the current bars, and a change has to hold for 0.5 s.
  - No frame averaging, unlike SyncLight's movie mode, so latency stays the same.
- `ledsync init` generates the file for whatever's plugged in. Strips are matched by
  UUID, so the file survives reboots and OS changes. `ledsync init FILE --upgrade`
  migrates an old file and keeps a numbered `.bak`. The installer does this for you when
  the format changes.

## Usage

```
ledsync start [FILE]          run whatever `mode` says (default)
ledsync run [FILE]            screen sync, ignore mode
ledsync list                  strips + monitors
ledsync init [FILE]           generate a config
ledsync init FILE --upgrade   migrate an old config
ledsync fill R G B [N|all]    solid colour
ledsync off                   lights out
ledsync test [FILE]           layout check: left red, top green, right blue, LED 1 white
ledsync stress [FILE]         10 s rainbow at full rate, to see if the strips keep up

--secs N                      exit after N seconds
--pause-on-error              wait for Enter on error (for shortcuts)
```

The strips keep their last state when nothing is driving them; a running effect keeps
running. ledsync blanks them on a clean exit: window closed, Ctrl+C, `--secs`, or
SIGTERM/SIGHUP on Linux. If it dies any other way, run `ledsync off`.

## Linux

```sh
# needs rustup + a C linker (build-essential / base-devel / gcc)
cargo build --release

# let your user at the hidraw nodes, then replug the strips
echo 'SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="fe07", TAG+="uaccess"' \
  | sudo tee /etc/udev/rules.d/70-ledsync.rules
sudo udevadm control --reload && sudo udevadm trigger

./target/release/ledsync list    # RandR names: DP-1, HDMI-0, ...
./target/release/ledsync init
./target/release/ledsync test
```

The rule file has to sort before `73-*` or `uaccess` won't apply. Moving from Windows?
Copy your `ledsync.toml` over and change each strip's `display` to its RandR name.

For a launcher, put this in `~/.local/share/applications/` (or `~/.config/autostart/`):

```ini
[Desktop Entry]
Type=Application
Name=LED Sync
Exec=/path/to/ledsync start /path/to/ledsync.toml
Terminal=true
```

Closing that terminal sends SIGHUP, and ledsync blanks the LEDs on the way out.

X11 only. Under Wayland you'd only capture XWayland windows.

## Status

Verified on Windows 11 with 2 strips on firmware 1.9.4:

- `list`, `fill`, `off`, `init`, `stress`, `test` and `run` all work.
- Sync, warm and animated effect 1 work through the shortcut, with speed and brightness.
  Closing the window blanks the LEDs.
- Music effects react to sound.
- Warm stays the same hue down to 15 %.
- A second instance is refused, and a config typo is reported.
- Movie mode finds 2.39:1 letterbox and 4:3 pillarbox bars on a test page within about
  0.6 s, follows switches between them, and holds steady on a dark desktop.

Untested:

- Effects 2-7, the presets one by one, `mode = "color"` (same code paths as the tested
  ones)
- anything on Linux (it compiles and passes clippy, that's it)
- sleep, sign-out or shutdown while running
- yanking a strip mid-`run`
- firmware ≤ 1.0.2
- `smoothing > 0`
- movie mode on real films (subtitles and player controls are only unit-tested)

## Hacking

```
.\gate.ps1                                # fmt + clippy (win & linux targets) + tests
cargo run --example hw_probe -- info      # poke the controller one command at a time
cargo run --example bars_probe            # what movie mode's bar probes see, row by row
```

```
src/
  protocol.rs     wire format, no I/O
  color.rs        filters, presets, warm, power cap
  layout.rs       LED zones around the screen (or the picture inside bars)
  letterbox.rs    movie mode's bar detector
  config.rs       TOML + config_template.toml
  device/         HID: hidapi on Windows, raw hidraw on Linux
  capture/        DXGI / X11 edge sampling
  session.rs      strip discovery, brightness, single-instance lock
  shutdown.rs     stop signals
  commands/       one file per subcommand
```

## Roadmap

Next up: pause/resume with sleep and lock, self-healing after replug or wake, and gamma
colour presets. After that: start at login, per-strip brightness and a tray icon, then
Wayland capture. Details in [ROADMAP.md](ROADMAP.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
