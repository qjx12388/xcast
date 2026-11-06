#!/bin/bash
# Minimal development bundle; distribution/notarization belongs to Phase D.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/.." && pwd)"
build_profile=debug
build_flags=(--profile dev)
case "${1:-}" in
  '') ;;
  --release) build_profile=release; build_flags=(--release) ;;
  *) echo 'Usage: scripts/bundle-macos.sh [--release]' >&2; exit 2 ;;
esac
if [[ "$(uname -s)" != Darwin ]]; then
  echo 'The desktop bundle requires macOS.' >&2
  exit 1
fi
cd "$project_dir"
cargo build -p xcast-desktop "${build_flags[@]}"
build_dir="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/$build_profile"
bundle_dir="$build_dir/bundle"
mkdir -p "$bundle_dir"
staging_dir="$(mktemp -d "$bundle_dir/.xcast.XXXXXX")"
trap 'rm -rf "$staging_dir"' EXIT
app_dir="$staging_dir/XCast.app"
mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
cp "$build_dir/xcast-desktop" "$app_dir/Contents/MacOS/xcast-desktop"
cp packaging/macos/Info.plist "$app_dir/Contents/Info.plist"
printf APPLXCST > "$app_dir/Contents/PkgInfo"
/usr/bin/plutil -lint "$app_dir/Contents/Info.plist"
/usr/bin/codesign --force --sign "${XCAST_CODESIGN_IDENTITY:--}" --timestamp=none "$app_dir"
/usr/bin/codesign --verify --deep --strict --verbose=2 "$app_dir"
# Replace only the generated development bundle at this fixed build location.
if [[ -e "$bundle_dir/XCast.app" ]]; then
  rm -rf "$bundle_dir/XCast.app"
fi
mv "$app_dir" "$bundle_dir/XCast.app"
printf 'Development bundle: %s\n' "$bundle_dir/XCast.app"
