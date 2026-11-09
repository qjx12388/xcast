#!/bin/bash
# Development bundles are ad-hoc signed by default; production requires Developer ID.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/.." && pwd)"
build_profile=debug
build_flags=(--profile dev)
production=false
case "${1:-}" in
  '') ;;
  --release) build_profile=release; build_flags=(--release) ;;
  --production) production=true; build_profile=release; build_flags=(--release) ;;
  *) echo 'Usage: scripts/bundle-macos.sh [--release|--production]' >&2; exit 2 ;;
esac
if [[ "$(uname -s)" != Darwin ]]; then
  echo 'The desktop bundle requires macOS.' >&2
  exit 1
fi
if $production; then
  : "${XCAST_CODESIGN_IDENTITY:?Set XCAST_CODESIGN_IDENTITY to a Developer ID Application identity}"
  : "${XCAST_NOTARY_PROFILE:?Set XCAST_NOTARY_PROFILE to a notarytool keychain profile}"
  case "$XCAST_CODESIGN_IDENTITY" in
    'Developer ID Application: '*) ;;
    *) echo 'Production requires a Developer ID Application identity.' >&2; exit 1 ;;
  esac
  if ! /usr/bin/security find-identity -v -p codesigning | /usr/bin/grep -Fq -- "\"$XCAST_CODESIGN_IDENTITY\""; then
    echo 'The requested Developer ID Application identity is not available in the keychain.' >&2
    exit 1
  fi
  node_path="${XCAST_NODE_PATH:-$(command -v node || true)}"
  if [[ ! -x "$node_path" ]] || ! "$node_path" -e 'let [a,b]=process.versions.node.split(".").map(Number); process.exit(a>22 || (a===22 && b>=15) ? 0 : 1)' ; then
    echo 'Production requires Node.js 22.15 or newer; set XCAST_NODE_PATH.' >&2; exit 1
  fi
  node_license="${XCAST_NODE_LICENSE_PATH:-$(dirname "$(dirname "$node_path")")/LICENSE}"
  if [[ ! -f "$node_license" ]]; then
    echo 'Set XCAST_NODE_LICENSE_PATH to the license for the bundled Node.js binary.' >&2; exit 1
  fi
  if /usr/bin/otool -L "$node_path" | /usr/bin/tail -n +2 | /usr/bin/awk '{print $1}' | /usr/bin/grep -Ev '^(/usr/lib/|/System/Library/)' >/dev/null; then
    echo 'The selected Node.js binary links non-system libraries and is not portable.' >&2; exit 1
  fi
fi
cd "$project_dir"
build_messages="$(mktemp)"
trap 'rm -f "$build_messages"' EXIT
if $production; then
  cargo build -p xcast-desktop "${build_flags[@]}" --message-format=json > "$build_messages"
  package_id="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json,sys; print(next(p["id"] for p in json.load(sys.stdin)["packages"] if p["name"] == "xcast-desktop"))')"
  helper_dir="$(/usr/bin/python3 -c 'import json,sys; events=(json.loads(line) for line in open(sys.argv[1])); print(next(e["out_dir"] for e in events if e.get("reason") == "build-script-executed" and e.get("package_id") == sys.argv[2]))' "$build_messages" "$package_id")"
else
  cargo build -p xcast-desktop "${build_flags[@]}"
fi
build_dir="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/$build_profile"
bundle_dir="$build_dir/bundle"
mkdir -p "$bundle_dir"
staging_dir="$(mktemp -d "$bundle_dir/.xcast.XXXXXX")"
trap 'rm -rf "$staging_dir"; rm -f "$build_messages"' EXIT
app_dir="$staging_dir/XCast.app"
mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
cp "$build_dir/xcast-desktop" "$app_dir/Contents/MacOS/xcast-desktop"
cp packaging/macos/Info.plist "$app_dir/Contents/Info.plist"
printf APPLXCST > "$app_dir/Contents/PkgInfo"
/usr/bin/plutil -lint "$app_dir/Contents/Info.plist"
if $production; then
  for helper in xcast-text-expander xcast-clipboard-watcher xcast-window-management xcast-app-registry; do
    helper_path="$helper_dir/$helper"
    if /usr/bin/otool -L "$helper_path" | /usr/bin/tail -n +2 | /usr/bin/awk '{print $1}' | /usr/bin/grep -Ev '^(/usr/lib/|/System/Library/)' >/dev/null; then
      echo "The helper $helper links non-system libraries and is not portable." >&2; exit 1
    fi
    for arch in $(/usr/bin/lipo -archs "$app_dir/Contents/MacOS/xcast-desktop"); do
      /usr/bin/lipo -verify_arch "$arch" "$helper_path" || { echo "$helper lacks required architecture: $arch" >&2; exit 1; }
    done
    cp "$helper_path" "$app_dir/Contents/MacOS/$helper"
    /usr/bin/codesign --force --sign "$XCAST_CODESIGN_IDENTITY" --options runtime --timestamp "$app_dir/Contents/MacOS/$helper"
  done
  for arch in $(/usr/bin/lipo -archs "$app_dir/Contents/MacOS/xcast-desktop"); do
    /usr/bin/lipo -verify_arch "$arch" "$node_path" || { echo "Node.js lacks required architecture: $arch" >&2; exit 1; }
  done
  cp "$node_path" "$app_dir/Contents/MacOS/node"
  bridge_dir="$app_dir/Contents/Resources/bridge"
  mkdir -p "$bridge_dir"
  cp extensions/bridge/*.mjs extensions/bridge/package.json extensions/bridge/package-lock.json "$bridge_dir/"
  cp -R extensions/bridge/icons "$bridge_dir/icons"
  npm ci --prefix "$bridge_dir" --omit=dev --ignore-scripts --no-audit --no-fund
  cp "$node_license" "$app_dir/Contents/Resources/Node-LICENSE"
  /usr/bin/codesign --force --sign "$XCAST_CODESIGN_IDENTITY" --options runtime --timestamp --entitlements packaging/macos/node-entitlements.plist "$app_dir/Contents/MacOS/node"
  /usr/bin/codesign --force --sign "$XCAST_CODESIGN_IDENTITY" --options runtime --timestamp "$app_dir"
else
  /usr/bin/codesign --force --sign "${XCAST_CODESIGN_IDENTITY:--}" --timestamp=none "$app_dir"
fi
/usr/bin/codesign --verify --deep --strict --verbose=2 "$app_dir"
if $production; then
  /usr/bin/ditto -c -k --keepParent "$app_dir" "$staging_dir/notary.zip"
  /usr/bin/xcrun notarytool submit "$staging_dir/notary.zip" --keychain-profile "$XCAST_NOTARY_PROFILE" --wait --output-format json > "$staging_dir/notary-result.json"
  /usr/bin/python3 -c 'import json,sys; result=json.load(open(sys.argv[1])); print("Notarization:", result.get("status", "unknown"), result.get("id", "")); sys.exit(result.get("status") != "Accepted")' "$staging_dir/notary-result.json"
  /usr/bin/xcrun stapler staple "$app_dir"
  /usr/bin/xcrun stapler validate "$app_dir"
  /usr/sbin/spctl --assess --type execute --verbose=2 "$app_dir"
  /usr/bin/codesign --verify --deep --strict --verbose=2 "$app_dir"
  /usr/bin/ditto -c -k --keepParent "$app_dir" "$staging_dir/XCast.zip"
fi
# Replace only the generated development bundle at this fixed build location.
if [[ -e "$bundle_dir/XCast.app" ]]; then
  rm -rf "$bundle_dir/XCast.app"
fi
mv "$app_dir" "$bundle_dir/XCast.app"
if $production; then
  mv -f "$staging_dir/XCast.zip" "$bundle_dir/XCast.zip"
  printf 'Notarized bundle: %s\nDistribution archive: %s\n' "$bundle_dir/XCast.app" "$bundle_dir/XCast.zip"
else
  printf 'Development bundle: %s\n' "$bundle_dir/XCast.app"
fi
