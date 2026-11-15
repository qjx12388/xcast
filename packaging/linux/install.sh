#!/bin/sh
set -eu
# Run from the extracted portable package. No root privileges are needed.
package_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
data_dir=${XDG_DATA_HOME:-"$HOME/.local/share"}
case "$data_dir" in /*) ;; *) data_dir="$HOME/.local/share" ;; esac
bin_dir="$HOME/.local/bin"
mkdir -p "$bin_dir" "$data_dir/applications" "$data_dir/icons/hicolor/1024x1024/apps" "$data_dir/xcast/licenses"
tmp_bin= tmp_icon= tmp_desktop=
trap 'rm -f -- "$tmp_bin" "$tmp_icon" "$tmp_desktop"' EXIT
trap 'exit 1' HUP INT TERM
tmp_bin=$(mktemp "$bin_dir/.xcast-launcher.XXXXXX")
tmp_icon=$(mktemp "$data_dir/icons/hicolor/1024x1024/apps/.xcast-icon.XXXXXX")
tmp_desktop=$(mktemp "$data_dir/applications/.xcast-desktop.XXXXXX")
install -m 755 "$package_dir/xcast-launcher" "$tmp_bin"
install -m 644 "$package_dir/AppIcon.png" "$tmp_icon"
install -m 644 "$package_dir/CLDR-QUARTER-LICENSE.txt" "$data_dir/xcast/licenses/CLDR-QUARTER-LICENSE.txt"
# Quote the absolute path so desktop launches do not depend on the login PATH.
python3 - "$package_dir/cc.corrin.xcast.desktop" "$tmp_desktop" "$bin_dir/xcast-launcher" <<'PY'
from pathlib import Path
import sys
source, destination, executable = sys.argv[1:]
quoted = '"' + ''.join('\\' + c if c in '\\"`$' else '%%' if c == '%' else c for c in executable) + '"'
# Desktop strings are unescaped before the Exec command line is parsed.
quoted = quoted.replace('\\', '\\\\').replace('\n', '\\n').replace('\r', '\\r')
# GIO checks the executable before expanding %%; env keeps percent-containing paths as arguments.
desktop = Path(source).read_text()
if desktop.splitlines().count('Exec=xcast-launcher') != 1:
    raise SystemExit('Invalid XCast desktop entry')
Path(destination).write_text(desktop.replace('Exec=xcast-launcher', f'Exec=/usr/bin/env {quoted}'))
PY
chmod 644 "$tmp_desktop"
mv -f "$tmp_icon" "$data_dir/icons/hicolor/1024x1024/apps/cc.corrin.xcast.png"
mv -f "$tmp_desktop" "$data_dir/applications/cc.corrin.xcast.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database "$data_dir/applications"; fi
mv -f "$tmp_bin" "$bin_dir/xcast-launcher"
printf '%s\n' "Installed XCast. Open it from your application menu."
