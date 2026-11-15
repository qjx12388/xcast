# macOS ARM64 verification

Final-source checks used the fingerprints in [source-state.json](../source-state.json):

```sh
cargo test -p xcast-core --all-features
cargo build -p xcast-core --all-features
cargo test -p xcast-desktop
cargo build -p xcast-desktop --release
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-15-r4-arithmetic/macos/native
```

194 core tests and 339 desktop tests passed; core and release builds exited 0.
The first desktop run had one timeout in
`extension::tests::oauth_service_refresh_and_retry_through_sandboxed_worker`
(338 passed). Its [failed log](desktop-tests-first-failed.log) is retained.
The [isolated rerun](desktop-oauth-retry.log) and subsequent
[complete desktop rerun](desktop-tests.log) passed without source changes.
That timeout's cause has not been established. Logs retain existing warnings;
trailing whitespace and excess final blank lines were normalized.

The native harness exited 0 with 49 calculator cases and both exact `1Password`
routing and owned-fixture search checks. Its [result](native/result.json) records
the corpus and executable fingerprint. The harness used isolated data and owned
process groups/fixtures, then removed them. Saved AX rows belong only to the
expected owned entries; screenshots require every visible result to belong to
the test. Representative division and power/integer screenshots were visually
checked. The empty native-acceptance.log reflects a successful silent run.

Executable SHA-256: `3d2b58d935c8bbdbe13d6a042ae60be99c832b8ae49407769a1600e3c66edccf`.
Harness SHA-256: `d209c300bb0af1c94635c11709bb00aae1393b7c7cd2da46d22ad17e1ca92a5e`.

This verifies XCast displayed results and target routing. It does not certify
Raycast's broader corpus, native clipboard output, other locales or platforms.
Linux GUI and native Windows acceptance remain open.
