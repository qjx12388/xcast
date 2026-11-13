# macOS accessibility and keyboard support

XCast publishes native macOS accessibility elements for the GPUI launcher and
its notification window. GPUI 0.2.2 does not supply this semantic tree itself.
The bridge supplies stable control identifiers, roles, editable values, UTF-16
text selections, masked passwords, numeric checkbox values, focused/selected
state, help and status announcements. Events are checked against the current
scene before entering the same host command paths used by the UI.

Launcher mode labels now use one shared `Launcher::mode_label`. The existing
150 ms main-loop cycle publishes launcher AX semantics independently of drawing.
Native snapshot comparison excludes layout: an unchanged semantics-only snapshot
keeps existing frames and hit frames, while a changed snapshot removes vanished
nodes and clears old geometry until the next render. A render snapshot always
resets and repopulates geometry. Notification snapshots retain their prior default
behavior.

The native assertion harness failed on the old implementation's retained-frame
check and passes with this change. A strict occluded-upgrade regression on the old
bundle also failed because AX remained stale for ten seconds after authenticated
readiness. The [preceding bundle regression](evidence/2026-11-10-upgrade-timeout/attempt-28.json)
passed the strict occluded upgrade, and the [native fixture](evidence/2026-11-10-upgrade-timeout/native-publication-regression.json)
records the geometry assertions. A same-batch AX focus/set fix passed a regression that first failed on the old
implementation; the real AX test reproduced the issue on the old bundle. After
unlocking, debug and the final bundle each passed ten pure AX focus/value batches,
including persisted field values. Final keyboard, template and human VoiceOver
acceptance remain pending. A
[parse-only microbenchmark](evidence/2026-11-10-upgrade-timeout/snapshot-parse-benchmark.md)
does not measure end-to-end 150 ms snapshot cost. These checks do not establish
complete accessibility coverage.

Layout callbacks supply each control's full navigation bounds and separately
clipped hit bounds. This keeps offscreen controls discoverable without letting
them intercept visible footer controls. Focusing form fields and interactive
Detail content scrolls them into view. Markdown links, individual table links,
metadata links and actionable tags have separate controls and targets, including
list item details and enabled Markdown previews. Closed ActionPanels do not
publish invisible action buttons; open the panel to discover actions.

## Keyboard use

- Type to search; arrows select results; Return runs the selected action.
- Command K opens/closes extension actions. Type to filter; arrows or Tab and
  Shift Tab select actions; Return invokes them; Escape closes the panel.
- Tab and Shift Tab traverse form fields, skipping descriptions and separators.
  Enabled Markdown preview links follow their text area in the traversal order.
  Space toggles a checkbox or opens a dropdown/file chooser. Option Return on
  an editable date opens its native calendar; Escape cancels native choosers.
- In Detail, Tab and Shift Tab traverse links and actionable metadata tags;
  Return or Space activates the focused control. List item details also include
  their controls in Tab traversal, with the search field in the cycle.
- Notes and argument forms support Tab and Shift Tab between their fields.
  Command Return saves a note or submits an argument form.
- Notification actions use Command Shift 1 and Command Shift 2. Notifications
  preserve launcher focus. Control Option combinations remain available to
  VoiceOver.

Local commands and all acceptance fixtures work without an account.

## Reproducing acceptance

Build with `scripts/bundle-macos.sh`, then run:

```sh
python3 scripts/acceptance/accessibility-window.py
# With VoiceOver already enabled and scripting allowed in VoiceOver Utility:
python3 scripts/acceptance/accessibility-window.py --voiceover
```

The harness compiles native Swift AX/input helpers, registers an isolated
extension in disposable storage, exercises the actual application and restores
the input source in cleanup. It captures only owned application windows. The
VoiceOver mode reads the real cursor, invokes real VoiceOver actions and retains
only fixture-specific cursor/spoken observations. It does not change VoiceOver
preferences. A matching last-spoken phrase is retained where available; a missing
phrase is not interpreted as successful speech. This is automated native
acceptance, not exhaustive human auditory review or accessibility certification.

The [dated evidence](evidence/2026-11-10-accessibility/README.md) lists accepted
flows and limitations. It does not establish complete Raycast behavior, all
third-party extension combinations, all macOS/VoiceOver versions, Braille,
Switch Control or a full human keyboard usability audit.
