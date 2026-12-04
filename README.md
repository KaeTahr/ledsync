# ledsync

Drives Robobloq SyncLight monitor LED strips (USB `1A86:FE07`) without SyncLight. One
700 KB Rust binary, Windows and Linux/X11. Not affiliated with Robobloq.

```
$ ledsync list
Strips:
  [0] uuid fedcba9876543210  54 LEDs  firmware 1.9.4  24"  brightness 127/255
  [1] uuid 0123456789abcdef  54 LEDs  firmware 1.9.4  24"  brightness 114/255
Monitors:
  [0] \\.\DISPLAY1  1920x1080 at 0,0  (primary)
  [1] \\.\DISPLAY2  1920x1080 at 1920,0
```

- screen sync, with letterbox/pillarbox detection
- the controller's effects, animated and mic-reactive
- presets, any RGB, warm white
- brightness

Protocol: [PROTOCOL.md](PROTOCOL.md), lifted from SyncLight's JS bundle.

## Numbers

Windows, 2 strips, 6-core desktop:

|         | SyncLight | ledsync |
|---------|-----------|---------|
| CPU     | ~4 %      | ~1.3 %  |
| RAM     | ~400 MB   | ~58 MB  |
| on disk | 249 MB    | 0.7 MB  |

X11, same box: 0.6 % of one core, 6.4 MB.

Only the screen edges are read, straight off the GPU (DXGI duplication / MIT-SHM). One
HID frame per strip per update.

## Install

Kill SyncLight and its autostart first.

**Windows**

```
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

Installs to `%USERPROFILE%\LED Sync` with two desktop shortcuts: `LED Sync` (runs
`ledsync start`; close the window to stop) and `LED Sync settings`.

**Linux** (rustup + a C linker)

```sh
echo 'SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="fe07", TAG+="uaccess"' \
  | sudo tee /etc/udev/rules.d/70-ledsync.rules
sudo udevadm control --reload && sudo udevadm trigger
scripts/install.sh
```

The rule must sort before `73-*`. Binary goes to `~/.local/bin`, config to
`~/.config/ledsync/ledsync.toml`, plus two app-menu entries. X11 only. A config from
Windows works once each `display` is changed to its RandR name (`ledsync list`).

Re-running either installer upgrades the binary and keeps your config.

## Config

One TOML file, read at startup. `ledsync init` writes it for whatever's plugged in;
strips are matched by UUID.

```toml
mode = "warm"             # sync | effect | preset | color | warm | off
brightness = 50           # 1-100 %
preset = "orange"         # red orange yellow green cyan blue purple pink white
color = [255, 120, 0]     # r, g, b
warm = "soft"             # yellow | soft | amber
movie = false             # sync: follow the picture inside black bars

[effect]
style = "animated"        # or "music" (controller's mic)
number = 1                # 1-7, SyncLight's button order
speed = 50                # 0 slow .. 100 fast
```

Top-level keys go before `[effect]`. Unknown keys are errors. Every LED is capped at
r+g+b ≤ 255 (USB power).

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
ledsync stress [FILE]         10 s rainbow at full rate

--secs N                      exit after N seconds
--pause-on-error              wait for Enter on error
```

Strips keep their last state when nothing drives them. ledsync blanks them on any clean
exit, shutdown and reboot included. Otherwise: `ledsync off`.

## Hacking

```
.\gate.ps1  /  ./gate.sh                    # fmt + clippy (win + linux) + tests
cargo run --example hw_probe -- info        # one controller command at a time
cargo run --example bars_probe              # what movie mode's probes see
cargo run --example endsession_probe -- end # fake a Windows shutdown
```

```
src/
  protocol.rs     wire format, no I/O
  color.rs        filters, presets, warm, power cap
  layout.rs       LED zones around the screen
  letterbox.rs    bar detector
  config.rs       TOML + config_template.toml
  device/         HID: hidapi (Windows), hidraw (Linux)
  capture/        DXGI / X11 edge sampling
  session.rs      strip discovery, brightness, single-instance lock
  shutdown/       stop signals; end-session window on Windows
  commands/       one file per subcommand
```

Roadmap: [ROADMAP.md](ROADMAP.md).

## License

GPL-3.0-or-later.
