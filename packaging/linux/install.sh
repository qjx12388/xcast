#!/bin/sh
set -eu
# Run from the extracted portable package. No root privileges are needed.
package_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
data_dir=${XDG_DATA_HOME:-"$HOME/.local/share"}
case "$data_dir" in /*) ;; *) data_dir="$HOME/.local/share" ;; esac
bin_dir="$HOME/.local/bin"
mkdir -p "$bin_dir" "$data_dir/applications" "$data_dir/icons/hicolor/1024x1024/apps"
install -m 755 "$package_dir/xcast-launcher" "$bin_dir/xcast-launcher"
install -m 644 "$package_dir/AppIcon.png" "$data_dir/icons/hicolor/1024x1024/apps/cc.corrin.xcast.png"
# Quote the absolute path so desktop launches do not depend on the login PATH.
python3 - "$package_dir/cc.corrin.xcast.desktop" "$data_dir/applications/cc.corrin.xcast.desktop" "$bin_dir/xcast-launcher" <<'PY'
from pathlib import Path
import sys
source, destination, executable = sys.argv[1:]
quoted = '"' + ''.join('\\' + c if c in '\\"`$' else '%%' if c == '%' else c for c in executable) + '"'
# Desktop strings are unescaped before the Exec command line is parsed.
quoted = quoted.replace('\\', '\\\\').replace('\n', '\\n').replace('\r', '\\r')
# GIO checks the executable before expanding %%; env keeps percent-containing paths as arguments.
Path(destination).write_text(Path(source).read_text().replace('Exec=xcast-launcher', f'Exec=/usr/bin/env {quoted}'))
PY
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database "$data_dir/applications"; fi
printf '%s\n' "Installed XCast. Open it from your application menu."
