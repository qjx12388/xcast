# macOS ARM64 verification

Final-source checks used [source fingerprints](../source-state.json):

```sh
cargo test -p xcast-core --all-features
cargo build -p xcast-core --all-features
cargo test -p xcast-desktop
cargo build -p xcast-desktop --release
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-15-r4-functions/macos/native
```

200 core tests and 339 desktop tests passed; core and release builds exited 0.
Logs retain existing warnings; trailing whitespace and excess final blank lines
were normalized. The native harness exited 0 with 70 calculator cases, exact
`1Password` application routing and owned-fixture search checks. Its [result](native/result.json)
records the corpus and executable fingerprint. The harness used isolated data,
owned fixtures and process groups, then removed them. Retained AX rows belong to
the expected owned entries, and screenshots require every visible result to be
owned. Rounding, list arithmetic and hexadecimal screenshots were visually checked.
The empty native-acceptance log reflects a successful silent run.

Executable SHA-256: `da626616daa8dbbda27a1f6ed2221b53d90c8d6f68ed1bbae6333a49d34f4bee`.
Harness SHA-256: `db3e3de9264ef26818ca2fabfc5d2bcfbdece53306095390de40dd22536d19a7`.

This verifies XCast displayed entries and shared copy/tool target values. It does
not establish native Raycast clipboard output, other locales or complete grammar.
Linux GUI and native Windows acceptance remain open.
