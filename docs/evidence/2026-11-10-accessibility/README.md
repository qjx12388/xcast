# Native accessibility acceptance — 2026-11-10

All **12 checks passed** against the rebuilt ad-hoc signed development bundle on
this arm64 Mac, macOS 27.2. The run used disposable local data and required no
XCast account. It exercised the native application, not a browser simulation.

```sh
scripts/bundle-macos.sh
python3 scripts/acceptance/accessibility-window.py --voiceover
```

[result.json](result.json) records the assertions; [acceptance.txt](acceptance.txt)
retains the successful run summary. The harness restored the original input
source and terminated its application in cleanup; no owned launcher or harness
process remained afterward. Only fixture AX trees, owned-window screenshots and
fixture-specific VoiceOver observations were copied here. Runtime databases,
extension storage, helper executables and user data were excluded.

| Accepted flow | Evidence |
| --- | --- |
| Form roles, validation help, descriptions, masked passwords, numeric checkbox state, native bounds and hit testing | [form.json](form.json), [form.png](form.png) |
| Real VoiceOver forward/reverse traversal, checkbox actions, dropdown selection and native date/file chooser opening/cancellation | [voiceover.json](voiceover.json), [dropdown.json](dropdown.json), [date-chooser.png](date-chooser.png) |
| AX editing; Tab/Shift Tab skipping decorations; keyboard checkbox toggle | [result.json](result.json) |
| Action filtering, keyboard/AX notification actions and retained launcher focus | [toast.json](toast.json), [toast.png](toast.png) |
| List arrow selection, search focus and Tab into selected-item details; grid semantics | [list.json](list.json), [grid.json](grid.json) |
| Separate Markdown/table/metadata links and actionable tags; forward/reverse traversal, scroll into viewport, hit testing, keyboard and VoiceOver tag callbacks | [detail-controls.json](detail-controls.json), [detail-controls.png](detail-controls.png) |
| Markdown preview link keyboard traversal and VoiceOver focus | [preview.json](preview.json), [preview.png](preview.png) |
| Long content, loading and empty-state semantics | [detail.json](detail.json), [empty.json](empty.json) |
| Notification teardown and Back without terminating the app | [result.json](result.json) |
| Local note editing/saving and argument form traversal with keyboard and VoiceOver | [arguments.json](arguments.json), [arguments.png](arguments.png), [result.json](result.json) |

The VoiceOver run retained **37 cursor observations**, including **28 matching
last-spoken phrases**. It invoked actual VoiceOver actions and checked resulting
fixture state. Missing spoken phrases are not counted as successful speech.
Passwords remained masked in both AX and retained VoiceOver observations.

During acceptance, a real focus bug was fixed: Tab after VoiceOver focused a
list row now uses the current keyboard traversal position when that row is not
itself a Tab stop, reaching the selected detail link. The harness also waits for
the native dropdown tree after resetting its value, because extension storage
can update before the host renders the new scene. Control lookups accept both
labels and stable identifiers.

This is automated native acceptance, not exhaustive human auditory review or
accessibility certification. It does not cover every extension/control combination,
all macOS/VoiceOver versions, Braille, Switch Control or a complete human keyboard
usability audit. Native external link launch and file/date acceptance beyond the
recorded cancellation flows were not exercised by this fixture.
