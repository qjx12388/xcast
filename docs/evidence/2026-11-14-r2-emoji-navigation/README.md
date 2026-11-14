# Emoji navigation and tone-paste comparison — 2026-11-14

This bounded continuation of the [tone/copy comparison](../2026-11-14-r2-emoji-tone-keyboard/README.md)
uses installed Raycast 2.12.1.0 on macOS ARM64. The [reference captures and observations](reference/README.md)
include sanitized accessibility trees, window screenshots and a SHA-256 manifest.
They establish sampled workflows, not full catalog, model or platform equivalence.

## Reference and resulting behavior

- Paste with Skin Tone → Medium delivered `👍🏽` into a disposable editor after
  its focus was confirmed by typing `TEST`. The editor then contained `TEST👍🏽`;
  it was frontmost and Raycast exposed no window through accessibility two
  seconds later. The single owned clipboard write was checked and the original
  clipboard formats restored byte-for-byte. XCast's existing tone-paste path is
  now covered by native target-receipt acceptance.
- In an eight-column `rocket` layout with four local and eight AI items, Left
  from the first AI item selected the last local item; Right reversed it.
  Left at the first overall item and Right at the last stayed there. A local-only
  multirow `face` layout also crossed the row boundary in both directions.
  Both XCast clients now use adjacent-item horizontal navigation across rows
  and sections, clamping at the overall ends. Vertical movement is unchanged:
  the sampled reference preserved columns and clamped a destination with fewer
  columns to its final item.
- A second plain Tab was sent during visibly loading reference results. Loading
  remained visible before results settled. The placeholder had a selection-like
  outline; this is visual evidence, not an accessibility selected flag. XCast
  currently presents loading text; loading-tile presentation and interaction
  remain open. These captures cannot establish request cancellation, queuing,
  restarting or provider behavior.

## Verification

- Desktop: 304 tests and release build passed. Focused assertions cover both
  horizontal directions across rows/sections and the overall endpoints.
- Launcher: 68 tests, build and strict Clippy passed. Tests include row and
  section crossings, endpoints and an empty result set. Vertical branches were
  preserved. Independent source review found no material issues.
- [macOS native acceptance](macos/README.md): the full 17-request loopback suite
  passed on release SHA-256 `983be3a77d1ec14d1585a77d024a66b5faea3b283358d072f781c037cf6ab421`.
  It verifies horizontal navigation, Medium-tone target receipt, dismissal,
  exact-once variant usage and learning, unchanged default tone, and prior
  copy/paste/focus/persistence regressions. The original clipboard was restored
  and verified.
- [Linux ARM64 native acceptance](linux/README.md): release SHA-256
  `79347c364fe5351626c00047786cb6af6321c3ba8186aed7a41703d403a06eb0`
  passes horizontal navigation across rows/sections and both endpoints, plus
  the existing tone, duplicate provenance, pending AI completion and restart
  persistence checks under virtual X11.

## Open gates

Native Windows validation remains open by user choice after GitHub Actions
billing blocked execution. Linux evidence uses Xvfb/Openbox and software graphics,
not Wayland, physical GPU/input or accessibility acceptance. The reference probes
cover eight-column examples; other widths, modifier behavior, loading-tile
interaction, exact keep-open visibility, successful snippet-save return and
richer editor fidelity remain open. Loopback responses verify application
behavior without establishing model or ranking fidelity. Earlier evidence keeps
its original limits; this record supersedes only the paste-tone and sampled
navigation gaps it directly checks.
