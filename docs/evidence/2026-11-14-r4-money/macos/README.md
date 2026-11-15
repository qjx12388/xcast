# macOS ARM64 verification

The final source passed 191 xcast-core tests with all features, a core build,
339 xcast-desktop tests, and the core/desktop release build. Logs:
[core](core-test.log), [desktop](desktop-test.log), [release](release-build.log).

```sh
cargo test --locked -p xcast-core --all-features
cargo build --locked -p xcast-core --all-features
cargo test --locked -p xcast-desktop -- --test-threads=1
cargo build --release --locked -p xcast-core -p xcast-desktop
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-14-r4-money/macos/native
```

[Executable SHA-256](binary-sha256.txt) and [source fingerprints](source-sha256.txt)
identify the build inputs and final executable. Native acceptance is recorded in
its own result file and images. No calculator result was activated or clipboard
value checked. Build warnings remain in the logs.

The corrected native run passed all 23 calculator cases and the `1Password`
application-search guard with exit 0. [Result](native/result.json), owned-window
screenshots and an empty [console log](native-run.log) are retained. The final
binary hash matched; no owned launcher process or temporary directory remained.
Visual inspection confirmed the exact large currency amount, JPY rounding and
split precedence in `money-exact.png`, `money-jpy.png` and
`money-split-precedence.png`.

The first run passed its assertions but exited 1 during icon-cache cleanup. Its
[artifacts and failure note](native-initial/cleanup-note.md) are preserved. Only
the harness cleanup changed afterward: private process groups ensure icon helper
children stop before temporary data is deleted. The final source fingerprint
includes this corrected harness; the initial harness hash is in the failure note.
Product source and the release executable did not change between the two runs.
