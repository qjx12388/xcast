# macOS ARM64 precision verification

All checks passed against the source fingerprints in [source-state.json](../source-state.json). The [before](source-before.json) and [after](source-after.json) fingerprints match. Environment details are retained in [environment.json](environment.json).

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo test --locked -p xcast-core --all-features` | 206 passed | [log](core-test.log) |
| `cargo build --locked -p xcast-core --all-features` | Passed | [log](core-build.log) |
| `cargo test --locked -p xcast-desktop` | 339 passed | [log](desktop-test.log) |
| `cargo build --locked -p xcast-desktop --release` | Passed, existing warnings retained | [log](desktop-release.log) |
| Native acceptance on the release executable | 111 positive cases, seven rejection boundaries, exact 1Password and owned application-fixture routing passed | [result](native/result.json), [exit status](native-acceptance.exit) |

Native acceptance ran with `python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-15-r4-precision/macos/native`. Its stdout log is empty on success; the structured result, filtered accessibility records and 111 screenshots are retained. The harness used an isolated database and owned fixture/backdrop, then cleaned up its processes and fixtures. Scientific notation, suffix carry and maximum-boundary rounding screenshots were also visually inspected.

The tested executable SHA-256 is `f98d10a1cb96a06c8c9ceb3488f0b460f7bb7623737a8ce43289369d784bf888`, matching `native/result.json`. The acceptance harness SHA-256 is `76534e1076f801ac32cac58e8879f9313c5c067d7acae8714a79153dda65184f`, matching the frozen source state. [SHA256SUMS](SHA256SUMS) covers the retained evidence.

This acceptance checks XCast behavior against the explicit expected cases; Raycast observations are retained [separately](../../2026-11-15-r4-precision-reference/README.md). Native clipboard output, other locales, unmeasured numeric behavior and native Windows remain open; see the [slice limits](../README.md#limits-and-open-gates).
