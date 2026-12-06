# macOS release signing

For the current local-only scope, run `scripts/bundle-macos.sh` (or `--release`).
These modes use ad-hoc signing by default and need no Apple Developer membership,
Developer ID certificate or notarization. They depend on this checkout and Node
on PATH for extensions. The Docker sharing service also needs no Apple account;
see [self-hosting](self-hosting.md). The [0.1.0 packages](releases/0.1.0.md) use
standalone ad-hoc signing; they are not notarized Developer ID releases.

For a local optimized bundle with Node, the bridge and native helpers embedded,
use `scripts/bundle-macos.sh --release --standalone`. This combines the two flags
and defaults to ad-hoc signing when no local `"XCast Local Dev"` identity is
present, without notarization. Supply `XCAST_NODE_PATH` and, when needed,
`XCAST_NODE_LICENSE_PATH` as described below.

## Persistent local signing (optional)

Ad-hoc signing (`-`) generates a fresh CDHash on every rebuild, which causes
macOS TCC to invalidate granted permissions (Accessibility, Input Monitoring,
Full Disk Access, Screen Recording) after rebuilding `XCast.app`. To preserve
macOS permissions across local development rebuilds without an Apple Developer
account, run:

```sh
scripts/setup-local-codesign.sh
```

This creates a local-only self-signed Code Signing certificate named
`"XCast Local Dev"` in your macOS login keychain (never committed to Git and
intended strictly for this machine — not for external distribution or
notarization). Non-`--production` runs of `scripts/bundle-macos.sh` automatically
detect and sign with `"XCast Local Dev"` when a unique valid identity is present,
or fall back cleanly to ad-hoc signing (`-`) otherwise. You can customize or
override this behavior with `XCAST_LOCAL_CODESIGN_IDENTITY`, set a specific
signing identity in `XCAST_CODESIGN_IDENTITY`, or pass
`XCAST_CODESIGN_IDENTITY=-` to force ad-hoc signing. `--production` continues to
require a `Developer ID Application: ...` identity and Apple notarization.

The optional `--production` mode below supports distribution outside the Mac App
Store. An Apple Account email alone is not a Developer ID certificate.

Every bundle includes the original XCast application icon, declared by
`CFBundleIconFile` and copied from `packaging/macos/AppIcon.icns` before signing.
It includes 16, 32, 128, 256 and 512-point representations at both 1x and 2x.
The standalone acceptance checks the declaration, packaged resource and every
decoded representation. To regenerate the artwork and its PNG preview locally:

```sh
swiftc scripts/generate-app-icon.swift -o /tmp/xcast-generate-app-icon
/tmp/xcast-generate-app-icon /tmp/XCast.iconset
iconutil -c icns -o packaging/macos/AppIcon.icns /tmp/XCast.iconset
cp /tmp/XCast.iconset/icon_512x512@2x.png packaging/macos/AppIcon.png
```

For native Dock/Finder acceptance on an unlocked local Mac with Accessibility
and screen capture already authorized, run:

```sh
python3 scripts/acceptance/system-window.py --output output/system-window
```

This checks the running Dock icon, Finder icon/list/Get Info views, native menus,
and close/minimize/hide/reopen behavior with isolated data. It temporarily stops
the original app, restores its running/visibility state, and leaves Dock pins
unchanged. See [local acceptance evidence](evidence/2026-11-12-dock-finder/README.md).

Production distribution requires an Apple Developer ID Application certificate and
its private key in the macOS keychain, plus Apple notarization credentials stored
in a `notarytool` keychain profile. The signing identity must be valid for the
intended Apple Developer team and must match the app's bundle identifier. This
machine must also have Xcode command-line tools, Rust, npm, and a portable
Node.js 22.15 or newer binary for every architecture in the Rust executable.
The Node binary must only link Apple system libraries. Supply the matching Node
license file; the official Node distribution contains `LICENSE`.

Create a notarization keychain profile with `xcrun notarytool store-credentials`
using an Apple-supported App Store Connect API key or Apple ID credentials.
Keep the private signing key and notarization credentials out of this repository.
Then run:

```sh
export XCAST_CODESIGN_IDENTITY='Developer ID Application: Name (TEAMID)'
export XCAST_NOTARY_PROFILE='your-notary-keychain-profile'
export XCAST_NODE_PATH='/absolute/path/to/node'
export XCAST_NODE_LICENSE_PATH='/absolute/path/to/Node-LICENSE'
scripts/bundle-macos.sh --production
```

The script builds the release app, packages the extension bridge and its locked
npm dependencies, and embeds Node and the four native helpers. It signs the helpers
and signs Node with the JIT entitlement, then
signs the app with hardened runtime and a secure timestamp. It submits an archive
for notarization, requires an accepted result, staples the ticket, checks
Gatekeeper and the signature, and produces `target/release/bundle/XCast.app` and
`target/release/bundle/XCast.zip`. The output path follows Cargo's configured
target directory. A failed run leaves the previous bundle in place until the
new app has passed those checks. Network access is required for npm, timestamping,
and notarization. The notarization profile may also be configured to use a
non-default keychain with `notarytool`'s normal keychain configuration.

The normal `scripts/bundle-macos.sh` and `--release` modes remain development
bundles; they do not claim production notarization. Review the Node distribution
and bundled npm licenses for the intended distribution. Extension execution
still uses the restricted worker and host-mediated actions described in
`docs/compatibility.md`; code signing does not make extensions trustworthy.

## Clean-Mac acceptance still required

Use a separate Mac or clean VM with macOS 14 or newer and the bundle's CPU
architecture. Do not install this checkout, Rust or Node. Record the app version,
executable SHA-256, macOS version and architecture with the results.

1. Copy the standalone app to Applications and open it from Finder. For a public
   release, test the downloaded, quarantined, notarized artifact and Gatekeeper
   flow; manually opening an ad-hoc local build does not establish that result.
2. With IP networking unavailable and no account signed in, search applications,
   create/edit/reopen a local note and use a snippet. Restart the app and verify
   that the local entries remain. Test requested permissions separately.
3. Confirm a bundled extension runs without Node on PATH. Docker extensions
   additionally require a working Docker engine and an explicitly configured
   runtime connection; follow [the independent extension guide](docker-extensions.md).
4. If production updates are configured, test the downloaded signed update from
   the production HTTPS feed, installation/relaunch and preservation of local
   entries. Record failures without bypassing signature verification.

The local static preflight and copied-bundle tests do not close this checklist.
