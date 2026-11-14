# Raycast UUID snippet preview probe

Reference: Raycast 2.12.1.0, macOS arm64; executable SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`.

A synthetic snippet named `XCast UUID probe 20261114 1502` had literal body `{uuid}/{uuid}`, no keyword and no tags. The edit capture verifies the literal body. In the exact-name search preview, both occurrences displayed the same lowercase value, `96b0c78a-1bfe-4334-9af5-11e53450087d`. This establishes only the shown preview, not the output of copying or pasting, nor whether values change between invocations.

An attempted Cmd+Return did not change the pasteboard. The action shortcut was not independently confirmed; no copy result was obtained. Secure Event Input was disabled at preflight. The full original pasteboard snapshot and two stable post-attempt snapshots had identical items and change count, so no restoration was needed. The synthetic snippet was deleted after verifying its exact name in the deletion context; exact-name search then showed `No Snippets Found`.

PNG files contain only the Raycast window and synthetic data. JSON files contain filtered accessibility fields for the synthetic snippet. A follow-up should invoke the explicitly identified Copy to Clipboard action, establish pasteboard ownership, and repeat the action to evaluate freshness.

## Follow-up attempt

A follow-up to invoke Copy explicitly was stopped when `loginwindow` appeared as the frontmost process. No authentication prompt was touched, and no new synthetic snippet was saved. The clipboard changed after the private pre-probe backup; the current clipboard was preserved and the private backup retained. No clipboard content or unrelated dialog screenshot is included in this evidence. Copy output and repeated-invocation behavior remain unverified.
