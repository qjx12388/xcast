# macOS ARM64 verification

Checks use the final [source fingerprints](../source-state.json), with matching [before](source-before.json) and [after](source-after.json) ledgers:

```sh
cargo test -p xcast-core --all-features
cargo build -p xcast-core --all-features
cargo test -p xcast-desktop
cargo build -p xcast-desktop --release
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-15-r4-base-unit/macos/native
```

203 core tests and 339 desktop tests passed. Core and desktop release builds exited 0. Logs retain existing warnings; trailing whitespace and extra final blank lines were normalized. Compiler and host versions are recorded in [environment.json](environment.json).

Native acceptance passed 93/93 calculator cases and both exact `1Password` routing and owned-fixture search checks, with exit 0. Mixed-base, nested-duration and compound-duration screenshots were visually inspected. The success log is empty. Results and the executable fingerprint are recorded in [result.json](native/result.json). The harness uses isolated data, an owned application fixture, an owned backdrop and process groups, then removes its fixtures. Only expected owned AX rows are retained, and window captures require every visible result to be owned. Shared search/copy targets, permission-gated AI and reopened history are also covered by core regression tests.

Executable SHA-256: `b5edd171f5c1099e594aafcd5580a8abf2fa98a9ea65071c2c1b2f07ce828c20`.
Harness SHA-256: `4e4fa0df9b4dfb0287a9852fc8ef6fc7e1f4381951bf978d8a32698eef7c5fc6`.

This verifies XCast display and shared target values. It does not establish Raycast clipboard output, other locales or complete math grammar. See the [slice limits](../README.md); Linux GUI and native Windows acceptance remain open.
