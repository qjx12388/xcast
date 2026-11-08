# Phase B: header, footer and Grid styles (2026-11-07)

Superseded for native regression by the [2026-11-08 unlocked final-bundle
acceptance](../2026-11-08-phase-b-unlocked/README.md). The pending statements below
record the historical locked-console checkpoint.

This is an implementation checkpoint with **native visual acceptance pending**.
No new screenshot is presented as proof that the final bundle renders correctly.

## Changes and checks

- List/Grid/Form back buttons embed the existing chevron SVG and center it
  vertically, replacing the font glyph. The 30-point pointer target and existing
  navigation handler are retained; no runtime asset path is required.
- Extension footer primary labels use light neutral text; Actions uses muted
  neutral text. Duplicate separator/button horizontal padding is removed.
- Unselected Grid borders match the tile fill; the selected border is neutral.
  Border width and card geometry remain unchanged.
- The visual harness converts embedded ICC profiles to sRGB before normalization
  and comparison. Fixed synthetic List/Grid regions compare chevron bounds,
  footer left edge and label brightness/chroma, plus selected/unselected Grid
  border contrast/chroma with the unchanged retained Raycast reference.

[Desktop tests](desktop-tests.log): **158 passed**. [Build/ad-hoc development
bundle](bundle.log), fmt, diff whitespace check, [clippy](clippy.log) (existing
warnings), Python syntax and [ActionPanel static fixture](action-static.log) pass.
The [pixel negative control](metrics-negative.json) compares the reference with
itself successfully and independently detects all seven old-image differences.
It is a check of the acceptance measurements, not of the new rendered bundle.
[Independent read-only review](review.txt) found no definite interaction issue;
these small sampled regions do not establish whole-page parity.

## Native acceptance blocked by screen lock

The [first attempt](visual-locked-first.log) and [retry](visual-locked-retry.log)
failed before capturing the fixture: System Events exposed zero windows for the
owned process although Core Graphics returned its window. A separate owned
AppKit fixture could not be inspected either. A subsequent read-only `ioreg`
query confirmed `CGSSessionScreenIsLocked=Yes` and the console session present.
Owned XCast diagnostic captures remained at the initial launcher frame even
after the extension event had applied. No private desktop captures are archived.
The temporary AX-wait experiment was removed after identifying the lock.

After unlocking, run the final-bundle visual and full ActionPanel suites serially,
inspect the new screenshots and metrics, and archive their results here before
claiming native acceptance. Final-bundle click/shortcut/IME/navigation and rendered
pixel regression are still unverified in this increment. Earlier accepted results
retain only their original bundle/configuration scope.

Materials, exact font metrics, full Metadata/MenuBarExtra combinations and full
visual parity remain open. Shared-Space spanning retains its
[recorded acceptance](../2026-11-07-phase-b-shared-spaces/README.md); native real
non-UTF-8 file operations retain their filesystem limitation. No new filesystem,
host permission, service or dependency was added. Phase B is incomplete;
Store/C/D and GitHub Actions were not started. Delivery is local only.
