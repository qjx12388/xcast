# macOS ARM64 verification

The current source passed 186 xcast-core tests with all features and 339
xcast-desktop tests, and built both packages in release mode. Logs:
[core](core-test.log), [desktop](desktop-test.log), [build](release-build.log).

```sh
cargo test --locked -p xcast-core --all-features
cargo test --locked -p xcast-desktop -- --test-threads=1
cargo build --release --locked -p xcast-core -p xcast-desktop
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-14-r4-ratio/macos/native
```

The native acceptance passed all 15 calculator result cases plus the
`1Password` application-search fixture guard. [Result](native/result.json)
records the executable SHA-256, which matches [binary-sha256.txt](binary-sha256.txt).
[Source fingerprints](source-sha256.txt) cover the touched shared sources,
converter, manifests, lockfile and acceptance harness. Ratio and grouping window
images were visually inspected; they show `12.5%` and `1,250%` with their queries.

Acceptance used isolated application data, an owned temporary application
fixture and a backdrop. Only owned result AX rows/window images were retained;
the normal startup metadata scan still ran. The fixture and owned processes
were cleaned up. No calculator result was activated or clipboard value checked.
Build warnings are retained in the log. Logs have trailing whitespace and extra
final blank lines normalized, without removing output lines.
