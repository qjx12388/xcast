# Quicklink JSON interchange — 2026-11-14

This slice adds account-free **Import Quicklinks** and **Export Quicklinks** to
both desktop clients, plus matching CLI commands. It implements the
[documented JSON import fields](reference.md), literal target preservation,
exact name/target duplicate skipping, reviewed confirmation and atomic batch
writes. Export preserves optional icon/application strings in a new unencrypted
file, refusing tagged entries and custom subtitles. See the
[format and platform boundaries](../../quicklink-json.md).

The imported target becomes its display subtitle, matching ordinary desktop
creation. An exact target-derived subtitle is redundant and does not block
export. Custom subtitles cannot round-trip in this schema and fail export.
Import never opens a target or fetches an icon. Imported metadata remains
local: private sync/team sharing do not gain icon/application transfer.

## Verification

The package tests, CLI checks and isolated Linux GUI acceptance use synthetic
content and disposable profiles. No host macOS GUI, clipboard or Keychain access
is part of these checks. Development binaries are used for package/CLI checks;
the Linux window check uses an optimized launcher build.

| Check | Result | Evidence |
| --- | --- | --- |
| macOS ARM64 core | 105 tests passed; build passed | [tests](automated/core-macos-test.log), [build](automated/core-macos-build.log) |
| macOS ARM64 desktop | 316 tests passed; build passed | [tests](automated/desktop-macos-test.log), [build](automated/desktop-macos-build.log) |
| macOS ARM64 portable launcher | 29 library + 44 binary tests passed; build passed | [tests](automated/launcher-macos-test.log), [build](automated/launcher-macos-build.log) |
| Final macOS build after subtitle correction | Core and both clients passed | [output](automated/final-macos-build.log) |
| Linux ARM64 core and launcher | 125 core + 35 launcher library + 44 launcher binary tests passed; builds passed | [tests](automated/launcher-linux-test.log), [debug build](automated/launcher-linux-build.log), [optimized build](automated/linux-gui-build.log) |
| Actual macOS CLI integration | 12 checks per client passed | [output](automated/cli-macos.log) |
| Actual Linux CLI integration | 12 checks passed | [output](automated/cli-linux.log) |
| Isolated Linux X11 launcher window | Review/cancel, keyboard confirm, duplicate skipping, restart/search, invalid input, export disclosure/round-trip and tagged-export refusal passed | [result](automated/linux-gui-result.json), [output](automated/linux-gui-run.log), [environment](automated/linux-gui-environment.md) |

The [CLI script](../../../scripts/acceptance/quicklink-json-cli.py) covers empty
export, Unicode/templates/paths/deeplinks, optional metadata, exact duplicates,
in-batch first-wins handling, output permissions, existing-file refusal,
malformed/oversized input, late database rollback, derived subtitles and refusal
to discard tags or custom subtitles. It does not launch any imported target.

The [window script](../../../scripts/acceptance/quicklink-json-linux.py) drives
the real launcher under disposable Xvfb/Openbox. Only the chooser response is
simulated through a portal fixture. The review, cancel, confirmation, import,
restart/search, error and export-disclosure screenshots were inspected. Names
including `雪`, literal templates and optional metadata were visible. No imported
targets were opened. The screenshots establish this workflow in that Linux
environment, not native chooser interaction or complete visual fidelity.

An initial portable macOS test run hit an intermittent activation-socket
`EINVAL` in `instance::unix::tests::full_queue_still_acknowledges`; the rerun
passed. The [failed attempt](automated/launcher-macos-test-first-attempt.log)
is retained, so this slice does not establish that the unrelated socket test
is free from intermittent failures.

See [source review](review.md), [package and CLI commands](automated/environment.md),
[source hashes](SOURCE_SHA256SUMS) and [macOS artifact hashes](ARTIFACT_SHA256SUMS).
Verify the source and macOS artifact manifests from the repository root, and
the [evidence manifest](SHA256SUMS) from this directory. Linux artifact hashes
are recorded in the environment and window-test evidence.

## Review findings resolved

- Ordinary desktop Quicklinks use their target as a subtitle. Export now accepts
  this redundant value while rejecting a custom subtitle; import restores the
  derived subtitle so the target remains visible in search.
- Desktop launch validates imported targets and applications before invoking
  `/usr/bin/open`, rejecting option-like dash-prefixed values. Headless tests
  verify rejection without launching an application. Portable launch rejects an
  unsupported preferred application rather than silently ignoring it.

## Open gates

This does not close R3 or establish complete Raycast parity. Exact native
matching/normalization, malformed-input behavior, export serialization and
application/icon resolution remain unverified. Preset library and active-tab
autofill workflows remain open. Arbitrary paths, deeplinks and full placeholders
are preserved by transfer but may not launch in XCast; each client retains its
existing launch restrictions.

The Linux file chooser response is simulated; native chooser appearance and
interaction are not established. macOS native import/export GUI, screen-reader
acceptance and Windows native checks remain open. The user chose to leave the
Windows gate open after GitHub Actions was blocked by billing/spending limits.
No release/tag is created for this development slice; publication is GitHub only.
