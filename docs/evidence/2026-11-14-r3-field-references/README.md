# Quicklink snippet field references acceptance

This partial R3 slice adds named leaf snippet references to both Quicklink clients. Both immediate opening and argument forms retain a prepared snapshot, share named arguments across child/root boundaries, and enforce three distinct inputs across the entire target. Local use requires no account. AI Command reference context and quoting are the next slice.

The [primary-source reference](reference.md) supports references and general modifiers across dynamic fields, but does not establish child evaluation, argument collection or encoding order. The installed Raycast 2.12.1.0 artifact was previously identified; a focused static investigation timed out starting Hopper and yielded no reference behavior. No native Raycast configuration, clipboard or UI probe was performed. These implementation choices remain provisional until native comparison.

## Rendering policy

Child content uses plain snippet rendering, then reference modifiers, then one automatic URL-component encoding of the whole reference. Outer `raw` bypasses that encoding; child `raw` does not. Explicit `percent-encode` adds another transform. Root arguments and supported context placeholders are encoded individually. Argument/default values remain literal and are never reparsed. Supported context includes date/time/day/datetime, UUID and, on macOS, privacy-aware clipboard reads. Missing/ambiguous names, nested references, malformed contexts and oversized output fail explicitly.

Input count, required/options validation, modifiers and context-free output limits are checked before native clock/clipboard reads, without generating UUIDs. Actual context-dependent output is validated after acquisition. Portable clipboard placeholders fail before clock acquisition or opening. Cancellation and failure preserve stored templates and usage; an opening failure retains the argument form.

Portable save/import validation uses an inert probe, without reference lookup or context acquisition. A missing reference may be saved but fails on execution. A static HTTP(S) target is required at save time, so a whole-target raw reference is rejected. The final rendered URL is validated before opening. macOS retains its existing broader OS-open target policy and argv-safe opener.

## Validation

| Platform | Automated tests | Release builds |
| --- | --- | --- |
| macOS ARM64 | Core all features: 171; launcher: 30 library + 57 binary; desktop: 329 | Core all features, launcher, desktop |
| Linux ARM64 | Core: 169; launcher: 36 library + 57 binary | Launcher |

macOS commands: `cargo test --locked -p xcast-core --all-features`, `cargo test --locked -p xcast-launcher`, `cargo test --locked -p xcast-desktop`, and corresponding `cargo build --release --locked -p <package>` commands (core also uses `--all-features`). Final desktop logs have `-final` in their names; core/launcher logs record the final sources. `macos/environment.txt` records the toolchain. Core subprocess timezone tests are not additional top-level tests. See [Linux commands/results](linux/README.md).

Linux GUI acceptance uses a private Docker/Xvfb/Openbox profile and a stub `xdg-open` that records exact NUL-delimited arguments. It opens no browser or live URL. Assertions cover a shared input, Unicode and special-character encoding, a child date and uppercase modifier, edits after preparation, raw references, cancellation, and missing/nested/clipboard/argument-limit failures. Save-time checks cover spaced reference names, date attributes, missing references and a rejected non-HTTP scheme. The four screenshots show the shared argument form, clipboard error, creation form and scheme error; exact output and side effects are asserted by the harness.

[Independent source review](source-review.md) found an oversized-input privacy issue; the fix adds context-free preflight before native access. Focused re-review confirmed the ordering, snapshot paths and encoding boundaries. Compiler warnings remain. A first desktop run timed out in an unrelated OAuth worker test; its retained log is superseded by a successful full retry and final validation after the preflight fix.

## Open gates

Native Raycast child evaluation, encoding/raw order, name matching, errors and platform/version differences remain unverified. Native macOS GUI opening and clipboard behavior were not exercised in this slice. Native Windows verification remains open by the user's explicit choice after GitHub Actions billing/spending limits blocked the job; Linux results do not certify Windows. Wayland and physical keyboard/assistive-technology behavior remain outside this acceptance. AI field references remain unimplemented. This is progress toward parity, not a claim of full fidelity.

No tag, release or packaging change was made in this slice. Local release executables are validation artifacts. Source, artifact and evidence checksum manifests identify the validated state; retained log trailing whitespace is normalized.
