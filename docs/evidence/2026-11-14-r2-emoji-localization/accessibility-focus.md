# Inline emoji accessibility focus regression

The original field-switch test could read the second field's existing popup immediately after requesting focus on the first field. A captured snapshot showed `field:0 focused=false`, `field:1 focused=true`, and suggestions present. The test now waits for the requested field to be focused as well as for suggestions.

The synchronized test then exposed a separate dropped focus request. In the instrumented failing run, selection and modal state stayed unchanged while an asynchronous extension view update changed the scene. The queued request was rejected:

```text
publish scene=14820134989834500211 selected=1 view_hash=7335657200705803055
publish scene=5404861400839035856 selected=1 view_hash=1756843806893672494
rejected action="focus" id="field:0" event_scene="14820134989834500211" current_scene=5404861400839035856 selected=1
```

Editable form focus requests now carry an identity for the target field and extension session. It survives field value updates but changes when the target's structure, position, title or session changes, and is unavailable while a modal is open. Other accessibility actions retain the strict scene check.

`cargo test -p xcast-desktop` passed 294 tests; the field identity test also passed after adding a sibling-value case. Two consecutive runs of `python3 scripts/acceptance/emoji-inline-window.py` passed, including the synchronized identical-token field switch. The same optimized binary also passed localization acceptance. SHA-256: `24ac808121531f6f960e581aa89ffeb81aa5c11d374ed4bbad30d55a71d2af9c`.
