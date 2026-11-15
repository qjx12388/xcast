# macOS native Root Search acceptance

On 2026-11-14, the release executable `target/release/xcast-desktop` (SHA-256 `70fb6df02e2b3cd19cda545e571d951658af265482ac1ead557c9e9968b85e05`) passed the Root Search checks in `result.json`. Run from the repository root:

```sh
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-14-r4-unit-routing/macos/native
```

The AX records and screenshots show the four conversion results and arithmetic result. The exact query `1Password` returned the uniquely named owned application fixture without a calculator result; its filtered AX record is `1password-exact.json`. Searching the full fixture name also returned the fixture. Screenshots for the application searches were omitted because other results were present.

The test used a temporary XCast data directory, file-search root and icon cache, and a temporary uniquely named application in `~/Applications`, removed after the test. The app's normal startup scan did read application metadata from its usual roots. Only the owned fixture's AX rows were retained; launcher logs were discarded. Screenshots were restricted to the owned launcher and an owned backdrop and captured only when all displayed search entries were the expected result. No application was launched and no clipboard action was performed. The test stopped its launcher and backdrop processes.

These checks cover the listed macOS cases only; they do not establish Windows behavior or comprehensive conversion parity.
