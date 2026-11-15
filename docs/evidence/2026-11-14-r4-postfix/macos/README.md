# macOS ARM64 verification

All commands ran against the source fingerprints in [source-state.json](../source-state.json):

```sh
cargo test -p xcast-core --all-features
cargo build -p xcast-core --all-features
cargo test -p xcast-desktop
cargo build -p xcast-desktop --release
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-14-r4-postfix/macos/native
```

192 core tests with all features and 339 desktop tests passed; core and release
builds exited 0. Build logs retain the existing compiler/dependency warnings.
The native harness passed 40 calculator cases plus exact `1Password` routing and
owned-fixture search checks with exit 0. Its [result](native/result.json) records
all inputs, expected displays and the tested executable hash. Each saved AX row
belongs to the owned expected result; screenshots were captured only when all
visible results belonged to that test. The harness used isolated data, an owned
application fixture and owned process groups. No owned process or temporary
directory remained after cleanup. The empty native-acceptance.log reflects a
successful silent run.

Executable SHA-256: `e544b5edc3bfb2426fc09f6728ddb7a308225b39955b9f1154c0ee56a8eab0f7`.
Harness SHA-256: `4f33230b32561ff8b7e31dae6906420eae99235cafefb10a935e28e2c98aac2c`.

These native checks verify displayed entries/targets. Neither XCast nor Raycast
clipboard content was accessed by this harness; native copied-output fidelity
remains open. Linux GUI and native Windows are not covered here.
