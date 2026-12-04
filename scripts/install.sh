#!/usr/bin/env bash
# Install ledsync for everyday use on Linux:
#   - builds the release program and copies it to ~/.local/bin
#   - puts a config in ~/.config/ledsync (never overwrites your edits; upgrades its format)
#   - adds app-menu launchers "LED Sync" (runs in a terminal) and "LED Sync settings"
#
# Run from anywhere:  scripts/install.sh
# Re-run it after changing the code to update the installed program.
# Needs the udev rule from the README so your user can reach the strips.

set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"

repo=$(cd "$(dirname "$0")/.." && pwd)
bin_dir="$HOME/.local/bin"
exe="$bin_dir/ledsync"
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/ledsync"
config="$config_dir/ledsync.toml"
apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
# Keep in step with FORMAT_MARKER in src/config.rs.
format_marker='# ledsync settings (format 2)'

if pgrep -u "$(id -u)" -x ledsync >/dev/null; then
    echo 'ledsync is running - close the LED Sync window first, then run this again.' >&2
    exit 1
fi

echo 'Building...'
(cd "$repo" && cargo build --release --quiet)

# Copy next to the old binary, then rename over it: the swap is atomic, so there is never
# a half-written program in place.
mkdir -p "$bin_dir"
tmp=$(mktemp "$bin_dir/.ledsync.XXXXXX")
trap 'rm -f "$tmp"' EXIT
cp "$repo/target/release/ledsync" "$tmp"
chmod 755 "$tmp"
mv -f "$tmp" "$exe"

# Config: keep the installed one (your edits); seed it the first time from the repo copy if
# there is one, else by detecting the strips.
mkdir -p "$config_dir"
if [[ ! -e $config ]]; then
    if [[ -e $repo/ledsync.toml ]]; then
        cp "$repo/ledsync.toml" "$config"
    else
        (cd "$config_dir" && "$exe" init "$config") # needs the strips connected
    fi
fi
# Bring an older-format file up to the current commented format (adds new settings, keeps
# your values, makes a numbered .bak). Files already in the current format are left alone.
# A file saved by a Windows editor may start with a byte-order mark; look past it.
first_line=$(head -n 1 "$config")
first_line=${first_line#$'\xef\xbb\xbf'}
if [[ $first_line != "$format_marker"* ]]; then
    "$exe" init "$config" --upgrade
fi

# .desktop Exec lines don't expand ~ or $HOME, so every path is written out in full.
mkdir -p "$apps_dir"
cat >"$apps_dir/ledsync.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=LED Sync
Comment=Start ledsync with the mode from LED Sync settings; close the window to stop
Exec="$exe" start --pause-on-error "$config"
Path=$config_dir
Terminal=true
Icon=preferences-desktop-display
Categories=Utility;
EOF
cat >"$apps_dir/ledsync-settings.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=LED Sync settings
Comment=Edit ledsync settings (mode, brightness, colours, effects)
Exec=xdg-open "$config"
Terminal=false
Icon=accessories-text-editor
Categories=Utility;
EOF

echo
echo "Installed $exe"
echo "Settings:  $config"
echo 'App menu:  "LED Sync" (start) and "LED Sync settings" (edit the config).'
echo 'To change mode: close the LED Sync window, edit settings, start LED Sync again.'
if command -v xdg-mime >/dev/null && [[ -z $(xdg-mime query default application/toml) ]]; then
    echo
    echo 'No app is set to open .toml files, so "LED Sync settings" may open the wrong one.'
    echo 'Pick an editor:  xdg-mime default <editor>.desktop application/toml'
    echo '(Editors are listed in /usr/share/applications as <name>.desktop.)'
fi
