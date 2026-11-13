# Local launcher gap completion — 2026-11-11

This pass completes a bounded set of daily-launcher and authoring gaps. It
does not establish Raycast parity. All acceptance uses isolated stores, and
the native flow uses AX actions without keyboard injection. Secure Input
remains enabled.

## Delivered behavior

- Cached search terms support Chinese full pinyin/initials, English word
  initials, multiword titles, subtitles and note text. Exact aliases/titles
  outrank prefix/substring and fuzzy matches; usage/favorites break ties.
  New root queries select and scroll to the first result.
- Arithmetic such as `2+3*4` creates a copyable result without `=` while plain
  numeric application names remain searchable.
- Root actions and Settings → Command Settings expose per-command alias and
  global shortcut configuration, including stale saved preferences. Aliases
  are local and case-insensitively unique. Command/launcher shortcuts update
  immediately; conflicts preserve the previous binding, and save failures
  roll registration back. Settings return preserves the parent filter.
- Local OAuth reserves the callback socket before creating its authorization
  URL, selecting an ephemeral port by default. Explicit occupied ports fail
  before browser launch. A reservation is session-owned, single-use, bounded
  to eight pending requests and expires after 120 seconds. The callback keeps
  state/PKCE/route checks and bounded HTTP-header reads. Docker-host OAuth
  remains denied.
- `node scripts/create-extension.mjs my-tools` creates a permission-free
  independent SDK React List extension and build/install instructions,
  validates the name and refuses to overwrite existing directories.

## Verification

```sh
cargo test -p xcast-core -p xcast-desktop
node --test extensions/bridge/*.test.mjs extensions/runtime/*.test.mjs scripts/create-extension.test.mjs
cargo build -p xcast-desktop
cargo build --release -p xcast-desktop
scripts/bundle-macos.sh --standalone
```

[Rust tests](rust-tests.log): **53 core + 247 desktop passed**.
[JavaScript tests](js-tests.log): **263 passed**.
[Debug build](debug-build.log), [release build](release-build.log) and
[standalone packaging](bundle.log) passed. Existing compiler/dependency
warnings remain. The standalone debug bundle supplies current Node, helpers
and bridge resources; its desktop executable was replaced in a staging copy
with the optimized release executable, then ad-hoc re-signed and verified
with `codesign --verify --deep --strict`. This avoids replacing the installed
bundle while preparing it. No production signing credentials were used.

The generated `gap-acceptance-tools` extension built as image
`xcast-gap-sdk:20261111`, passed authenticated discovery with zero declared
permissions, created a session and rendered “Your extension is ready”. See
[result](scaffold-docker.json) and [build log](scaffold-docker-build.log).
The owned container and generated source were removed after acceptance.

```sh
XCAST_ACCEPTANCE_BINARY="$PWD/target/gap-completion-release/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/interface-polish.py docs/evidence/2026-11-11-gap-completion/release-dark
XCAST_ACCEPTANCE_APPEARANCE=light \
XCAST_ACCEPTANCE_BINARY="$PWD/target/gap-completion-release/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/interface-polish.py docs/evidence/2026-11-11-gap-completion/release-light
```

Both sequential native runs passed: [dark result](release-dark/result.json),
[light result](release-light/result.json), [dark log](release-dark.log) and
[light log](release-light.log). Each contains 16 captures at 750 × 475 points;
all 32 pages were visually reviewed in [dark](release-dark/contact-sheet.jpg)
and [light](release-light/contact-sheet.jpg) contact sheets. The flow exercises
pinyin, arithmetic, alias persistence, command shortcut registration/removal,
launcher conflict rollback/immediate rebind/restart, settings filters,
favorites, note saving and extension List/Grid/Detail/Form controls.
An external Carbon registration probe checks shortcut ownership without
sending keystrokes. It does not establish physical hotkey activation.

During fixture development, AX form edits could be followed by actions before
their new values were published. The fixture now waits for the published value
and checks both query and selected result; it also checks the Calculator form
heading and persisted command ID. The product separately resets selection
when a root query changes. Initial failed fixture runs are not acceptance.

The [copied standalone check](standalone.log) passed deep strict signature
verification, bundled Node/bridge execution with restricted PATH, isolated
extension storage and a live GUI process.

## Release performance

```sh
python3 scripts/acceptance/varied-performance-fixture.py /tmp/xcast-gap-varied-20261111.sqlite
python3 scripts/acceptance/local-performance.py --gui --build-profile release \
  --binary "$PWD/target/gap-completion-release/XCast.app/Contents/MacOS/xcast-desktop" \
  --source-db /tmp/xcast-gap-varied-20261111.sqlite --entries 10000 --samples 20
```

The synthetic source has 10,000 entries across nine kinds, near duplicates
and title lengths of 20–107 characters. All source rows and both measurement
probes remained after the run. See [measurements](performance.json) and
[diagnostics](performance.log).

| Measurement | Samples | Median | P95 |
| --- | ---: | ---: | ---: |
| Fresh GUI process to accessible input | 20 | 302.74 ms | 325.09 ms |
| AX input set to expected result | 40 | 158.87 ms | 239.72 ms |

This is a synthetic corpus on the local Mac, with two unique probe queries,
warm OS caches and AX overhead. It is neither a ranking benchmark nor real
large-user-library, cold-cache or physical-keyboard latency acceptance.
Clipboard watching, selected-text capture and IP networking were disabled.

## Installation and remaining scope

[Installation](install.json) records old/new hashes, backup archive, rollback
bundle, running executable and native input/window checks. The installed path
is `target/release/bundle/XCast.app`; the staged app was moved there after
acceptance. The previous app was backed up before stopping and replacing it.
The user store was not replaced or cleared. No commit or push was performed.

Still open: physical keyboard/IME, human VoiceOver traversal, clean-Mac and
multi-version/display acceptance, notarization, independent external security
assessment, representative real libraries, full localization, cloud-service
and third-party integration breadth, and published SDK/catalog ecosystem.
Chinese matching uses the library's default pronunciation rather than
polyphonic disambiguation. OAuth providers must accept the selected redirect;
live-provider authorization was not tested in this pass. Native shortcut
activation was not injected. Historical unexplained sync/OAuth/expansion or
upgrade timing failures remain open where their cause is not established.
Extension code retains the documented container/host permission boundary;
this work adds no new OS or per-API sandbox guarantee.
