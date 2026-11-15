# Argument options source review

Reviewed shared parsing and rendering, desktop argument forms and accessibility dispatch, script and extension field construction, and portable validation and forms. No material source-review finding remains. Builds, tests and GUI acceptance are reported separately; this review did not exercise a host GUI, clipboard or Keychain.

## Findings resolved

- Portable choice control IDs initially used `String`, which failed GPUI compilation; both now use `SharedString`. Initial failures are retained in the automated test logs; the coordinating agent is rerunning the suites.
- The portable Quicklink editor's literal `probe` value failed option membership. It now uses the first available option when validating a template.
- Keyboard cycling could get stuck on duplicate values, including nonadjacent duplicates. Both forms now cycle distinct values in first-occurrence order while preserving the original options for display and parsing. Regression tests cover duplicates.
- Portable read-only inputs consumed Backspace and Delete before the key handler. Capture-phase action handlers now clear the focused choice while preserving normal input and composition handling. GUI verification is reported separately.
- Desktop accessibility metadata described choice fields as editable and omitted their options. It now marks them read-only, supplies keyboard guidance and exposes selectable option nodes.

## Reviewed behavior and limits

The shared parser trims comma-separated choices, rejects empty items, preserves order and duplicates, and requires an explicit nonempty value to match a choice. An empty value uses the existing default even when outside the choices. Both forms start without an automatic selection, select values rather than filter text, and retain form values on validation errors. Portable controls offer clearing by keyboard or pointer; desktop offers Backspace. Script and extension arguments continue to have no options.

The [public reference](reference.md) documents options syntax but does not establish native selection, defaults, parsing edge cases or accessibility behavior. These are XCast implementation choices, not verified Raycast behavior. Native Raycast and screen-reader interaction remain unverified. Native Windows verification remains open after the GitHub Actions billing/spending block, as requested.

## Reviewed source SHA-256

```text
efe3472571e1f26ec8cc056580a65dd46d8f3bab297127813c0b646793889727  crates/xcast-core/src/arguments.rs
a74ff695d3babf597c81b2c17f9dd6ca015189ac584677bdd070a770d890a454  crates/xcast-desktop/src/main.rs
7ce143b8bc4d2daba8a0670d7d265e51c20bb87db93e5b8672cebd772bf4c7d0  crates/xcast-desktop/src/accessibility.rs
a7e8e5fe2fea9763e6956d5a4b0344fcea2dcc985066126c7f5e1366c7eefce7  crates/xcast-desktop/src/script_commands.rs
552f1b78e8292782c68bb3985bbc75ad8a086d2109b5246169028884a68e88b9  crates/xcast-launcher/src/main.rs
48803aefe89d108cc9443c0e5d125f4ed9e133542a82c1cffd2c218ce5eb0d72  crates/xcast-launcher/src/lib.rs
```
