# R3 plain snippet JSON interchange — 2026-11-14

Both clients now import the documented array of snippet names, plain text and
optional requested keywords, and export that same limited shape. This closes a
bounded interchange workflow, not R3 or full Raycast file compatibility. The
[first-party reference](reference.md) separates documented behavior from native
reference behavior that still needs observation. See the
[format and user workflow](../../snippet-json.md).

## Delivered behavior

- Import selects a file, displays the parsed entries for review, and requires
  explicit confirmation. Cancelling review does not save content. File and
  database work run in background workers; stale chooser/read callbacks are
  ignored, and navigation waits for confirmed writes to finish.
- The shared core validates the complete batch before a transaction. New
  identities preserve same-name entries; duplicate keywords remain requested
  but inactive. A late database failure rolls back entries, metadata and pending
  sync changes. Import does not enable global keyboard observation.
- Unicode, multiline bodies and literal placeholders survive interchange.
  Unknown fields and invalid values fail instead of being partially imported.
- Export discloses plaintext in the UI, refuses tagged snippets that this shape
  cannot represent, and creates a new file without overwriting an existing one.
  Unix output uses mode `0600`. Local enabled state, aliases, usage and team
  provenance are outside the format, which is not a backup.
- Both binaries expose `snippets import FILE` and `snippets export NEW_FILE`.
  These CLI commands run without a GUI or account; an explicit import command
  is the confirmation.

## Verification

Automated tests use synthetic fixtures and disposable profiles. No host macOS
GUI, clipboard or Keychain interaction was used. Package checks use development
builds; the Linux window check uses an optimized launcher build. No release was
packaged or published for this slice.

| Check | Result | Evidence |
| --- | --- | --- |
| macOS ARM64 core tests/build | 98 tests passed; build passed | [tests](automated/core-test.log), [build](automated/core-build.log) |
| macOS ARM64 native desktop tests/build | 313 tests passed; build passed | [tests](automated/desktop-test.log), [build](automated/desktop-build.log) |
| macOS ARM64 portable launcher tests/build | 29 library + 43 binary tests passed; build passed | [tests](automated/launcher-macos-test.log), [build](automated/launcher-macos-build.log) |
| Actual macOS CLI integration | Nine checks per binary passed | [script](automated/cli-interchange.py), [desktop](automated/desktop-cli.log), [launcher](automated/launcher-macos-cli.log) |
| Linux ARM64 core and launcher tests/build | 118 core + 35 launcher library + 43 launcher binary tests passed; builds passed | [tests](automated/launcher-linux-test.log), [build](automated/launcher-linux-build.log) |
| Actual Linux launcher CLI integration | Nine checks passed | [output](automated/launcher-linux-cli.log) |
| Isolated Linux X11 launcher window | Review, Escape cancel, Ctrl+Enter confirm, restart/search, invalid file, plaintext disclosure, export round-trip and tagged-export error passed | [script](../../../scripts/acceptance/snippet-json-linux.py), [result](automated/linux-gui-result.json), [output](automated/linux-gui-run.log) |

The CLI checks cover empty export, Unicode/multiline/literal values, inactive
keyword collisions, same-name preservation, schema errors, file bounds, rollback
after a late database failure, distinct identities on re-import, local expansion
settings, output permissions, existing-file refusal and tagged export refusal.

The window test runs in a disposable Xvfb/Openbox/DBus session. **Only the file
chooser response is simulated** through an XDG portal fixture; the launcher
window, keyboard input, review, confirmation, storage and export are real.
[Review](automated/linux-gui-review.png),
[cancelled review](automated/linux-gui-review-cancelled.png),
[confirmed import](automated/linux-gui-imported.png),
[search after restart](automated/linux-gui-search-imported.png),
[invalid input](automated/linux-gui-invalid.png),
[export disclosure](automated/linux-gui-disclosure.png) and
[tagged-export error](automated/linux-gui-tagged-export-error.png) screenshots
were inspected. The Unicode fixture rendered; its heart glyph was monochrome,
so these screenshots do not establish color-emoji fidelity. This acceptance
caught and verified a fix for keyboard focus after leaving the search field.

macOS checks use Rust 1.99.1. Linux package checks use the existing
`xcast-linux-test:1.99.1` image, offline Cargo caches and a separate target volume:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo test --locked --offline -p xcast-core -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-core -p xcast-launcher
```

See [package/CLI environment](automated/linux-checks.md) and
[window-test environment](automated/linux-gui-environment.md) for local image IDs,
commands and the distinct Linux build artifacts. [Source hashes](SOURCE_SHA256SUMS)
and [macOS artifact hashes](ARTIFACT_SHA256SUMS) identify the final source and
binaries independently of the commit containing this evidence. Verify source
and macOS artifact manifests from the repository root; verify the
[evidence manifest](SHA256SUMS) from this evidence directory.

## Remaining gates

Native macOS chooser/review interaction and native Windows verification remain
open. Windows stays open by user choice after GitHub Actions billing blocked
validation. No native Raycast import/export was performed for this slice.

The public import example does not establish exact Raycast validation, limits,
duplicate/merge behavior, export schema or rich/tag serialization. XCast's strict
schema, limits, atomicity, fresh identities and collision policy are explicit
local choices. Rich and tag-bearing files, `.rayconfig`, Quicklink files and
comprehensive backup/restore remain open. These results do not establish full
platform parity or close the wider roadmap.
