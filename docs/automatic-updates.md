# Automatic updates on macOS

XCast embeds [Sparkle 2.10.1](https://sparkle-project.org/) only when an update
feed and Ed25519 public key are supplied at build time. Ordinary local bundles
need neither a feed nor an Apple account. The **Automatic Updates** launcher
command opens a native dialog for manual checks and enabling/disabling automatic
checks, downloads and installation. Settings persist in Sparkle's per-bundle user
defaults. The default is off; enabled checks run daily while XCast is running.
Sparkle controls installation and relaunch; it never replaces the local data
directory. Automatic installation normally waits for quitting the application.
Manual installation offers **Install and Relaunch**.

The framework release is pinned by SHA-256 in `scripts/sparkle.sh`. Only the
archive is cached at `target/Sparkle-2.10.1.tar.xz`. Every invocation copies it
into a private directory, verifies that snapshot, and extracts it there. A bad
cache fails closed; remove the archive to download it again. The old extracted
`target/sparkle-2.10.1` cache is ignored. Callers must remove the returned
temporary directory after use; bundling and native acceptance do this on exit.
Bundle configuration requires both a base64 32-byte
public key and an HTTPS feed URL. HTTP is allowed only for loopback testing.
Both the feed and update archive must carry valid EdDSA signatures. Archive
verification is required before extraction. No runtime environment override of
the embedded feed/key is provided. Release notes are covered by Sparkle's signed
feed policy. Do not publish unsigned edits to the generated feed.

## Preparing a feed

Keep the signing key outside the repository and never pass it in arguments.
The upstream tool can keep it in Keychain (separate from Apple signing):

```sh
sparkle_dir="$(scripts/sparkle.sh)"
trap 'rm -rf "$sparkle_dir"' EXIT
"$sparkle_dir/bin/generate_keys" --account xcast-updates
export XCAST_UPDATE_PUBLIC_KEY='PUBLIC_KEY_FROM_GENERATE_KEYS'
export XCAST_UPDATE_FEED_URL='https://your-host.example/xcast/appcast.xml'
export XCAST_BUILD_VERSION=2
scripts/bundle-macos.sh --release
```

Increment `XCAST_BUILD_VERSION` for every published build. The marketing version
is `CFBundleShortVersionString` in `packaging/macos/Info.plist`. To distribute
outside this local environment, use `--production` with the signing/notarization
setup in [macos-release.md](macos-release.md). Ad-hoc bundles still depend on the
checkout and Node on PATH for extension execution.

Prepare archives in an owned directory and generate the signed feed:

```sh
mkdir -p target/update-feed
ditto -c -k --keepParent target/release/bundle/XCast.app target/update-feed/XCast-2.zip
"$sparkle_dir/bin/generate_appcast" --account xcast-updates \
  --download-url-prefix 'https://your-host.example/xcast/' target/update-feed
```

Publish the archive and generated `appcast.xml` together. The generator detects
the signed-feed requirement from the archived app. A file-based signing key can
instead be supplied with upstream `--ed-key-file /private/path`; protect it with
mode `0600`. Keep the same signing key for successive local builds. Key rotation
under verification-before-extraction has additional Developer ID/disk-image
requirements; follow Sparkle's documentation before rotating it.

For local verification use a feed such as
`http://127.0.0.1:8766/appcast.xml`, build with that URL, and serve the owned feed
directory with `python3 -m http.server 8766 --bind 127.0.0.1 --directory target/update-feed`.
This independent static server does not change the Docker API or database.

## Checks

`python3 scripts/acceptance/update-config.py` checks malformed keys, partial
configuration, URL policy, version validation, signed-feed enforcement and
default-off settings. `python3 scripts/acceptance/test-sparkle-cache.py` checks
poisoned extracted caches, archive reuse and corruption, rejected downloads,
failure cleanup, and concurrent cold/warm cache use with an offline fixture.
Native acceptance must also exercise the real updater in
a disposable bundle, including altered feed/archive rejection, failure
recovery, preference persistence, and installation/relaunch. Public hosting,
notarized distribution and clean-Mac behavior require separate acceptance.
