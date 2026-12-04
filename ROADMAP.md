# Roadmap

Planned, not started. Order matters: the first phase fixes known weak spots, later phases
add convenience. Each item gets its own plan before any code.

## Phase 1: robustness

### Pause and resume with the PC
The LEDs should follow the computer: fade out when the display sleeps, the session locks
or the machine suspends, and come back on wake. Today they just freeze on the last frame.

- Windows: listen for power and session notifications (display off, lock, suspend/resume).
- Linux: logind `PrepareForSleep` and session lock signals over D-Bus; DPMS on X11.
- Fade instead of cutting to black. On resume, re-send brightness and the current mode.
- Configurable: `pause_on_sleep = true` (default on).

### Self-healing
Recover without user action when the strip is replugged, when the PC wakes, or when the
controller falls back to its own rainbow mode.

- Make the existing reconnect path (untested so far) part of normal operation: detect
  write failures and device removal, re-open by UUID, re-apply mode and brightness.
- Static and effect modes idle today. Have them re-send their state periodically or
  after a reconnect, since the controller can forget it.
- Test plan: unplug/replug during `run` and `start`, sleep/wake, a USB hub power cycle.

### Gamma and colour presets
Averaged screen colours look washed out on LEDs: mid-tones come out too bright and pale.
Replace the single on/off saturation boost with:

- `gamma` and `saturation` values, plus presets: `natural` (1.0 / 1.0), `vivid` (default),
  `intense`.
- The existing `saturation_boost` keeps working and maps onto a preset.
- Pure colour maths in `color.rs`, unit-tested; check the presets on real strips.

## Phase 2: convenience

### Start at login
- Windows: the installer offers a Startup-folder shortcut (`start --pause-on-error`,
  minimized).
- Linux: an `~/.config/autostart/` entry from the Linux installer.
- Off by default; removing it is part of uninstalling.

### Per-strip brightness
`brightness` stays as the global default; any `[[strip]]` can override it. SyncLight
kept brightness per strip too.

### Tray icon
A small tray/menu-bar icon: stop, switch mode, open settings, quit.

- Keep it optional and light. Check the size and dependency cost before committing
  to it, since a minimal binary is part of the point.
- Closing via the tray must turn the LEDs off, like closing the window does today.

## Last

### Wayland capture (Linux)
Screen sync on Wayland desktops through the xdg-desktop-portal ScreenCast interface and
PipeWire, next to the existing X11 capture. Movie mode needs the probe pass there too.
Only matters once the Linux machine moves off X11.

## Not planned
Ideas left out on purpose, so they don't keep coming back:
- music sync from PC audio (the strip's own mic effects cover it);
- scenes, schedules, phone remote, game telemetry, plugins;
- other LED brands (Adalight, WLED, OpenRGB), until someone asks.
