# Native usability — 2026-11-11

This pass addresses navigation, discoverability and controls that looked clickable
but did not work reliably. It uses the existing GPUI renderer and local settings;
local features still work without an account. No dependencies or extension
permissions were added.

## Changed behavior

- Back restores the root query and selected entry by ID, so ranking changes do
  not select an unrelated result. Clipboard History and file search have a visible
  back button. The button shares Escape's navigation path.
- Command Settings preserves its search filter and selected row after opening,
  saving or cancelling command preferences. Programmatic input restoration no
  longer resets selection as if the user had typed a new query.
- Settings search matches all query words across titles, descriptions and explicit
  multilingual keywords, including `深色`, `熱鍵`, `ホットキー` and `copy paste`.
- Extension primary actions have their own mouse handler, separate from Actions.
  AX submission executes the action while a textarea is focused. Views without
  actions, and action filters with no matches, expose no unavailable primary action.
- The Actions panel is eight points above the 44-point footer. Its search input
  cannot cover footer buttons, and footer clicks do not trigger an outside-close
  followed by a reopen. Mouse tests cover open/close/reopen and primary execution
  while the panel is open.
- Account and billing use readable, translated summaries and allowlisted fields.
  Teams show roles without internal UUIDs. Billing reads actual entitlements and
  monthly usage from the local server. Long metadata values truncate within their
  column and retain their full text in tooltips and AX.

## Verification

- `cargo build -p xcast-desktop` and standalone Release packaging passed.
- `cargo test -p xcast-desktop`: **257 passed, 0 failed**. Focused tests cover
  multiword/multilingual filtering and reset, account field allowlisting, and
  billing summaries with complete or missing data.
- The extended native [fixture](../../../scripts/acceptance/interface-polish.py)
  passed sequentially in dark and light appearance, with 17 captures each. It
  checks navigation context, settings aliases, application search, command alias
  and shortcut persistence/conflicts, favorites, note saving, empty results,
  extension List/Grid/Detail/Form, action selection and mouse/AX submission.
- The optimized standalone executable passed a rerun of the same fixture, including the
  additional mouse primary-action check with the Actions panel open.
- The [account fixture](../../../scripts/acceptance/account-usability.py) checks
  native account/team/billing presentation against the real local Compose API
  and PostgreSQL. It creates its own account and team, verifies no token or
  internal UUID is displayed, checks Free / No subscription / 0 of 20 usage,
  then deletes only those fixtures. User credentials and records are not used.
- Key screenshots were visually inspected. This caught both the footer overlap
  and long-email clipping, which AX-only assertions did not detect.
- `git diff --check` passed. Existing compiler/dependency warnings remain.

| Surface | Dark | Light |
| --- | --- | --- |
| Settings | [Capture](dark/settings.png) | [Capture](light/settings.png) |
| Search | [Capture](dark/root.png) | [Capture](light/root.png) |
| Actions above footer | [Capture](dark/actions.png) | [Capture](light/actions.png) |
| Submitted form | [Capture](dark/form-submitted.png) | [Capture](light/form-submitted.png) |

Account captures: [account](account/account.png), [billing](account/billing.png).
Each capture has a sibling AX JSON snapshot. Machine-readable results are in
[dark](dark/result.json), [light](light/result.json),
[final Release](release/result.json) and [account](account/result.json).
The dark/light debug runs precede the final shared metadata-truncation correction;
the account and final Release runs validate that correction.

Logs: [debug build](build.log), [package tests](tests.log),
[Release packaging](release-build.log), [dark native](dark-native.log),
[light native](light-native.log), [Release native](release-native.log),
[account native result](account/result.json).
The first Release run timed out reopening Calculator command preferences after
mouse Back ([failed log](release-native-first-failed.log)); an identical full rerun
passed. A [minimized diagnostic](navigation-repro.py) also failed once waiting for
mouse Back ([failed log](navigation-first-failed.log)), then passed 25 consecutive
rounds without added probes ([log](navigation-retry.log)). Five rounds with
before/after state probes passed ([log](navigation-probed.log)). The initial
failures were unresolved at this checkpoint; successful reruns alone did not establish a fix.
A subsequent [timing investigation](../2026-11-11-navigation-timing/README.md)
reproduced and fixed two AX publication races in this flow, with old/new Release
regression evidence; the initial failure has no complete event trace.

Replacement and running-process checks are recorded in [install.json](install.json).

## Limits

These checks use native mouse events and AX actions/value updates. They do not
establish physical-keyboard shortcuts, IME composition or human VoiceOver traversal.
A synthetic key event did not reliably move selection in this environment; the
selection-restoration check uses AX focus instead and makes no keyboard claim.
The fixture checks the fixed 750 × 475-point window and representative pages,
not every view, screen scale, animation or system configuration. Linguistic
proofreading and real-user workflow studies remain open. This is a scoped usability
improvement, not full Raycast parity. The Release app is ad-hoc signed and is not
notarized; extension runtime/security boundaries are unchanged.
