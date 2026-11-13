# Standalone bundle static preflight — 2026-11-10

After the subsequent standalone rebuild, rechecked the existing `target/debug/bundle/XCast.app` without rebuilding or launching it. The inspected desktop executable SHA-256 was `147718a75e07a78c03e14d367320aa13faab38d1647db64d1eb2bfc859b637de`; the Info.plist SHA-256 was `196fd4e8c9eb9c5cd23eb136be45bd9f78df61324c94ea69b6550d52c78653b4`. These identify the inspected files, not the complete bundle or its correspondence to the current source tree.

- `codesign --verify --deep --strict --verbose=2` succeeded, including the nested Node executable and all four helpers.
- Info.plist declares executable `xcast-desktop`, identifier `dev.xcast.XCast`, package type `APPL`, short version `0.1.0`, build `1`, and minimum macOS `14.0`. URL schemes are `xcast` and `dev.xcast.xcast`.
- `lipo -archs` reported `arm64` for the desktop executable, Node, and the text-expander, clipboard-watcher, window-management and app-registry helpers. This bundle is not an Intel or universal build.
- `otool -L` showed only `/usr/lib/` and `/System/Library/` dependencies for Node, all four helpers, and the desktop executable. This is a static linkage inspection, not proof of runtime portability.
- The bundled Node license, bridge worker and bridge lockfile were present and nonempty. `npm ls --omit=dev --all` against the bundled bridge exited successfully and reported the installed production dependency tree.

This check did not run the app, test extensions or permissions, verify a downloaded quarantine/Gatekeeper flow, or establish operation on a clean Mac. It did not verify Developer ID signing, notarization, or a production release. The results apply to the bundle inspected above; subsequent rebuilding or changes require rechecking.
