#!/bin/bash
# Development bundles auto-use a local "XCast Local Dev" identity if present (else ad-hoc); production requires Developer ID.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/.." && pwd)"
build_profile=debug
build_flags=(--profile dev)
production=false
standalone=false
runtime_shaders=false
for option in "$@"; do
case "$option" in
  --release) build_profile=release; build_flags=(--release) ;;
  --standalone) standalone=true ;;
  --runtime-shaders) runtime_shaders=true ;;
  --production) production=true; standalone=true; build_profile=release; build_flags=(--release) ;;
  *) echo 'Usage: scripts/bundle-macos.sh [--release] [--standalone] [--runtime-shaders] [--production]' >&2; exit 2 ;;
esac
done
if $runtime_shaders; then
  build_flags+=(--features gpui/runtime_shaders)
fi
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
fi

match_codesign_hashes() {
  local target="$1"
  if [[ "$target" =~ ^[0-9A-Fa-f]{40}$ ]]; then
    MATCH_TARGET="$target" /usr/bin/awk '
      BEGIN { t = toupper(ENVIRON["MATCH_TARGET"]) }
      toupper($2) == t { print $2 }
    '
  else
    MATCH_SUFFIX=" \"$target\"" /usr/bin/awk '
      BEGIN { s = ENVIRON["MATCH_SUFFIX"]; slen = length(s) }
      toupper($2) ~ /^[0-9A-F]+$/ && length($2) == 40 && length($0) >= slen && substr($0, length($0) - slen + 1) == s { print $2 }
    '
  fi
}

count_nonempty_lines() {
  /usr/bin/awk 'NF { c++ } END { print c + 0 }'
}

if $production; then
  sign_identity="$XCAST_CODESIGN_IDENTITY"
  signing_summary="Developer ID ($sign_identity)"
elif [[ -n "${XCAST_CODESIGN_IDENTITY:-}" ]]; then
  if [[ "$XCAST_CODESIGN_IDENTITY" == "-" ]]; then
    sign_identity="-"
    signing_summary="ad-hoc (-)"
  else
    identities="$(/usr/bin/security find-identity -v -p codesigning 2>/dev/null || true)"
    matched_hashes="$(printf '%s\n' "$identities" | match_codesign_hashes "$XCAST_CODESIGN_IDENTITY")"
    match_count="$(printf '%s\n' "$matched_hashes" | count_nonempty_lines)"
    if [[ "$match_count" -eq 0 ]]; then
      echo "The requested code-signing identity is not available in the keychain: $XCAST_CODESIGN_IDENTITY" >&2
      exit 1
    elif [[ "$match_count" -gt 1 ]]; then
      echo "Multiple valid code-signing identities match \"$XCAST_CODESIGN_IDENTITY\"; remove duplicates in Keychain Access or pass a 40-character SHA-1 hash in XCAST_CODESIGN_IDENTITY." >&2
      exit 1
    fi
    sign_identity="$matched_hashes"
    signing_summary="configured identity ($XCAST_CODESIGN_IDENTITY, $sign_identity)"
  fi
else
  local_identity="${XCAST_LOCAL_CODESIGN_IDENTITY:-XCast Local Dev}"
  identities="$(/usr/bin/security find-identity -v -p codesigning 2>/dev/null || true)"
  matched_hashes="$(printf '%s\n' "$identities" | match_codesign_hashes "$local_identity")"
  match_count="$(printf '%s\n' "$matched_hashes" | count_nonempty_lines)"
  if [[ "$match_count" -eq 1 ]]; then
    sign_identity="$matched_hashes"
    signing_summary="local identity ($local_identity, $sign_identity)"
  elif [[ "$match_count" -gt 1 ]]; then
    echo "Multiple valid \"$local_identity\" identities found in keychain; remove duplicates in Keychain Access or set XCAST_CODESIGN_IDENTITY to a specific 40-character SHA-1 hash." >&2
    exit 1
  else
    sign_identity="-"
    signing_summary="ad-hoc (-)"
    echo "Note: No valid \"$local_identity\" code-signing identity found; using ad-hoc signing (-). Run scripts/setup-local-codesign.sh once to preserve macOS TCC permissions across local rebuilds." >&2
  fi
fi
if $standalone; then
  node_path="${XCAST_NODE_PATH:-$(command -v node || true)}"
  if [[ ! -x "$node_path" ]] || ! "$node_path" -e 'let [a,b]=process.versions.node.split(".").map(Number); process.exit(a>22 || (a===22 && b>=15) ? 0 : 1)' ; then
    echo 'A standalone bundle requires Node.js 22.15 or newer; set XCAST_NODE_PATH.' >&2; exit 1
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
if $standalone; then
  if ! cargo build -p xcast-desktop "${build_flags[@]}" --message-format=json > "$build_messages"; then
    /usr/bin/python3 -c 'import json,sys; [sys.stderr.write(e["message"].get("rendered") or "") for e in map(json.loads, open(sys.argv[1])) if e.get("reason") == "compiler-message" and e["message"]["level"] == "error"]' "$build_messages"
    exit 1
  fi
  package_id="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json,sys; print(next(p["id"] for p in json.load(sys.stdin)["packages"] if p["name"] == "xcast-desktop"))')"
  helper_dir="$(/usr/bin/python3 -c 'import json,sys; events=(json.loads(line) for line in open(sys.argv[1])); print(next(e["out_dir"] for e in events if e.get("reason") == "build-script-executed" and e.get("package_id") == sys.argv[2]))' "$build_messages" "$package_id")"
else
  cargo build -p xcast-desktop "${build_flags[@]}"
fi
build_dir="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/$build_profile"
bundle_dir="$build_dir/bundle"
mkdir -p "$bundle_dir"
staging_dir="$(mktemp -d "$bundle_dir/.xcast.XXXXXX")"
sparkle_dir=''
trap 'rm -rf "$staging_dir"; if [[ -n "$sparkle_dir" ]]; then rm -rf "$sparkle_dir"; fi; rm -f "$build_messages"' EXIT
app_dir="$staging_dir/XCast.app"
mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
cp "$build_dir/xcast-desktop" "$app_dir/Contents/MacOS/xcast-desktop"
cp packaging/macos/Info.plist "$app_dir/Contents/Info.plist"
cp packaging/macos/AppIcon.icns "$app_dir/Contents/Resources/AppIcon.icns"
cp LICENSE "$app_dir/Contents/Resources/XCast-LICENSE"
cp crates/xcast-core/data/CLDR-QUARTER-LICENSE.txt "$app_dir/Contents/Resources/CLDR-QUARTER-LICENSE.txt"
updates="$(python3 scripts/configure-updates.py "$app_dir/Contents/Info.plist")"
signing=(--force --sign "$sign_identity")
if $production; then
  signing+=(--options runtime --timestamp)
else
  signing+=(--timestamp=none)
fi
if [[ "$updates" == configured ]]; then
  sparkle_dir="$(scripts/sparkle.sh)"
  mkdir -p "$app_dir/Contents/Frameworks"
  cp -R "$sparkle_dir/Sparkle.framework" "$app_dir/Contents/Frameworks/"
  framework="$app_dir/Contents/Frameworks/Sparkle.framework"
  # XCast is not sandboxed and does not use Sparkle's optional XPC services.
  rm -rf "$framework/Versions/B/XPCServices" "$framework/XPCServices"
  for component in "$framework/Versions/B/Autoupdate" "$framework/Versions/B/Updater.app" "$framework"; do
    /usr/bin/codesign "${signing[@]}" "$component"
  done
  cp "$sparkle_dir/LICENSE" "$app_dir/Contents/Resources/Sparkle-LICENSE"
fi
printf APPLXCST > "$app_dir/Contents/PkgInfo"
/usr/bin/plutil -lint "$app_dir/Contents/Info.plist"
if $standalone; then
  for helper in xcast-text-expander xcast-clipboard-watcher xcast-window-management xcast-app-registry xcast-native-apple; do
    helper_path="$helper_dir/$helper"
    if /usr/bin/otool -L "$helper_path" | /usr/bin/tail -n +2 | /usr/bin/awk '{print $1}' | /usr/bin/grep -Ev '^(/usr/lib/|/System/Library/)' >/dev/null; then
      echo "The helper $helper links non-system libraries and is not portable." >&2; exit 1
    fi
    for arch in $(/usr/bin/lipo -archs "$app_dir/Contents/MacOS/xcast-desktop"); do
      /usr/bin/lipo "$helper_path" -verify_arch "$arch" || { echo "$helper lacks required architecture: $arch" >&2; exit 1; }
    done
    cp "$helper_path" "$app_dir/Contents/MacOS/$helper"
    /usr/bin/codesign "${signing[@]}" "$app_dir/Contents/MacOS/$helper"
  done
  for arch in $(/usr/bin/lipo -archs "$app_dir/Contents/MacOS/xcast-desktop"); do
    /usr/bin/lipo "$node_path" -verify_arch "$arch" || { echo "Node.js lacks required architecture: $arch" >&2; exit 1; }
  done
  cp "$node_path" "$app_dir/Contents/MacOS/node"
  bridge_dir="$app_dir/Contents/Resources/bridge"
  mkdir -p "$bridge_dir"
  cp extensions/bridge/*.mjs extensions/bridge/package.json extensions/bridge/package-lock.json "$bridge_dir/"
  cp -R extensions/bridge/icons "$bridge_dir/icons"
  npm ci --prefix "$bridge_dir" --omit=dev --ignore-scripts --no-audit --no-fund
  cp "$node_license" "$app_dir/Contents/Resources/Node-LICENSE"
  /usr/bin/codesign "${signing[@]}" --entitlements packaging/macos/node-entitlements.plist "$app_dir/Contents/MacOS/node"
  /usr/bin/codesign "${signing[@]}" "$app_dir"
else
  /usr/bin/codesign "${signing[@]}" "$app_dir"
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
  if $standalone; then
    printf 'Standalone bundle: %s\n' "$bundle_dir/XCast.app"
  else
    printf 'Development bundle: %s\n' "$bundle_dir/XCast.app"
  fi
  printf 'Signing: %s\n' "$signing_summary"
fi
