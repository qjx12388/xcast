# Phase B deferred work (2026-11-08)

The user explicitly requested: “Skip whatever is unfinished in Phase B for now;
just make a note of it and start the next phase.” This supersedes the roadmap's
earlier strict Phase B completion gate. Phase B is **deferred, not complete**.
The subsequent **Phase B3 — Extension Store** is implemented and has native
acceptance. See the [current continuation status](continuation-plan.md). Delivery
remains local commits only; no push or Actions run is authorized.

## Remaining acceptance

- Complete visual parity: materials/blur, exact font metrics, spacing/footer,
  Metadata/accessories, ActionPanel, DatePicker and List/Grid combinations at
  arbitrary sizes. Current comparisons establish only the recorded samples.
  Numeric text entry plus a native calendar remains the chosen DatePicker behavior.
- Untested MenuBarExtra visual combinations beyond the recorded samples.
  Separator-only sections are now accepted against actual Raycast, including
  leading, trailing and adjacent separators; see the
  [2026-11-09 evidence](evidence/2026-11-09-domain-completion/README.md).
  Accepted empty-section, separator-placement and callback cases retain their
  own scope.
- Real native filesystem operations with non-UTF-8 filenames. `/Volumes/test`
  (Journaled HFS+) percent-encodes invalid bytes in actual entries, so it cannot
  satisfy this acceptance. Earlier OrbStack list/stat and clipboard-byte checks
  passed, but native read/create/rename failed, unlink did not delete, and Trash
  rejected. Linux oracle success does not close native macOS acceptance.
- Arbitrary cross-screen spanning rectangles and display configurations beyond
  the accepted shared-Space `(-400,100) 600×300` sample and physical two-display
  cases. Private cross-Space movement has only the recorded macOS 27.2 coverage;
  other OS versions and fallback behavior remain bounded by those limits.
- Synthetic-wheel delivery root cause and physical trackpad reliability. The
  helper's 100ms post lifetime passed 48/48 first-event trials; it is a measured
  mitigation, not proof of the underlying cause or physical-device reliability.

## Retained evidence

The [latest visual/USB archive](evidence/2026-11-08-phase-b-metadata-usb/README.md)
retains measurements, failed attempts, wheel investigation, native captures,
159/159 desktop tests and separate review. Ten serial native batches used the
pre-top-clipping bundle; the final bundle then passed focused panel comparison,
full ActionPanel and real system Pinyin suites. These results remain valid at
their recorded scope and need not be repeated to begin Store work.

The connected REA service runs Linux/arm64 and could not open the Mac's installed
Raycast binary. No REA-derived native rendering conclusion is claimed.

Resuming these items requires their missing evidence, not a renamed status.
Store implementation does not change extension runtime permissions, filesystem
behavior, window management, or the above acceptance claims.
