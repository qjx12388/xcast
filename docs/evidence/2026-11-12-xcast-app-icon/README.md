# XCast application icon — 2026-11-12

XCast's bundle omitted both `CFBundleIconFile` and an icon resource. The application
icon cache fix could not supply artwork that the bundle did not contain.

The bundle now embeds an original dark blue tile with a cyan/teal X. Its ICNS has
all ten standard macOS representations, from 16 to 1024 pixels. The resource is
copied before signing in every bundle mode. Artwork can be regenerated using the
commands in [macOS release instructions](../../macos-release.md).

Validation:

- `regression-red.log`: the pre-fix bundle fails the missing icon declaration check.
- `release-build.log`: standalone Release build passed.
- `standalone-test.log`: copied-bundle acceptance passed, including decoding and
  checking all ten icon dimensions, isolated extension execution and GUI startup.
- `signature.log`: strict deep verification of the local ad-hoc signature passed.
- `registration.log`: registered only the rebuilt XCast bundle with LaunchServices.
- `native-icons.log`: both NSWorkspace's file icon and NSRunningApplication's icon
  show the teal mark. The two PNGs in this directory preserve those results.
- `result.json`: bundle path, hashes and running process at validation time.

The rebuilt bundle was launched from `target/release/bundle/XCast.app`; existing
user data was retained. No separate copy in `/Applications` was installed.

To repeat packaging and native checks from the repository root:

```sh
scripts/bundle-macos.sh --release --standalone
XCAST_ACCEPTANCE_APP="$PWD/target/release/bundle/XCast.app" python3 scripts/acceptance/standalone-bundle.py
swiftc scripts/acceptance/application-brand.swift -o /tmp/xcast-application-brand
# Use the PID of the running rebuilt bundle and an existing output directory:
/tmp/xcast-application-brand "$PWD/target/release/bundle/XCast.app" PID OUTPUT_DIRECTORY
```

Both system-returned icon images were visually inspected. The subsequent
[Dock/Finder acceptance](../2026-11-12-dock-finder/README.md) adds direct UI captures
of the running Dock icon and Finder icon, list and Get Info views. Clean-Mac
acceptance and notarization remain deferred; the current bundle uses a local
ad-hoc signature.
