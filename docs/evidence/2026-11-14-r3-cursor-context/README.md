# Snippet cursor placement acceptance

This partial R3 slice adds a structural `{cursor}` marker to prepared snippets.
The shared renderer returns emitted text and a separate UTF-16 offset. macOS
keyword expansion uses that offset after checked AX insertion; both clients'
copy workflows remove the original marker. Local use requires no account.

The [public-source reference](reference.md) establishes positioning when pasted
or injected and one cursor per snippet. Copy output, references, modifiers,
offset units and failure behavior are not established by that documentation.
The policies below remain XCast decisions pending native Raycast comparison.

## Rendering and insertion policy

Only exact original `{cursor}` syntax is structural. One marker is allowed
across a root and its unmodified prepared leaf references. Argument, default and
clipboard values remain literal even when they contain `{cursor}`. Quicklink
and AI templates leave the token literal. Cursor modifiers remain unsupported
literal syntax under the existing unknown-token policy.

Duplicate markers, markers formed across reference boundaries and markers inside
modified references fail before native context acquisition. Existing argument
validation, reference snapshots and emitted-text size limits remain in force.
Copy emits plain text with the structural marker removed; it does not preserve
an instruction that can move another application's caret on a later paste.

The macOS helper accepts an optional integer UTF-16 offset and rejects booleans,
floats, negative or out-of-range values and positions splitting surrogate pairs.
Absent/null offsets preserve the previous insertion behavior. Before mutation it
checks writable attributes, exact saved UTF-16 text, selection, keyword and
delimiter suffix, target focus/app, configuration and security state. After
insertion it checks the complete expected text and requested caret position.
The trigger delimiter follows the rendered body; a cursor at the body's end
therefore precedes that delimiter. A completed insertion with unverifiable caret
placement emits a warning and leaves the inserted text intact.

The [independent source review](source-review.md) found a Unicode safety race:
Swift canonical string equality could accept changed NFC/NFD text with different
UTF-16 lengths while the saved selection stayed unchanged. Exact UTF-16
comparison and suffix revalidation now guard replacement. A deterministic
self-test covers that case; a physical concurrent-edit race was not reproduced.

## Validation

| Platform | Automated tests | Release builds |
| --- | --- | --- |
| macOS ARM64 | Core all features: 177; launcher: 30 library + 60 binary, serialized; desktop: 333, serialized, including 18 focused text-expansion tests | Core all features, launcher, desktop |
| Linux ARM64 | Core: 175; launcher: 36 library + 60 binary | Launcher |

macOS commands are `cargo test --locked -p xcast-core --all-features`,
`cargo test --locked -p xcast-launcher -- --test-threads=1`,
`cargo test --locked -p xcast-desktop -- --test-threads=1` and corresponding
`cargo build --release --locked -p <package>` commands (core also uses
`--all-features`). Logs are retained under `macos/`. Core timezone subprocess
checks are included in the top-level total rather than added again.

The initial launcher suite failed in the existing
`instance::unix::tests::full_queue_still_acknowledges` test while configuring
the activation request with `Invalid argument (os error 22)`; 29/30 library
tests passed. The full serialized rerun passed 30 library and 60 binary tests,
then the release build passed. The initial failure is retained and its cause
remains unresolved. Serial success does not certify reliable parallel execution.
The desktop suite also uses serialized scheduling following the previously
recorded OAuth-worker timeout; that parallel-execution limit remains open.

The [Linux GUI acceptance](linux/README.md) runs on private Xvfb/Openbox and an
isolated clipboard/profile. It checks exact copy bytes for root/leaf markers,
literal argument/default markers, prepared snapshots through database edits,
duplicate errors and modified-reference errors. Error paths preserve clipboard
bytes and usage records. It covers copy, not a rendered preview UI or caret
movement. No host clipboard or GUI was used for that run.

The [native macOS acceptance](macos/README.md) passes five cases in an owned
AppKit editor: beginning/middle/end placement around emoji and combining text,
an unmodified child reference and an argument containing literal `{cursor}`.
Each case asserts exact expanded contents, then inserts `Z` and asserts its
position. The harness uses isolated data, verifies focus and permissions,
temporarily selects ABC and restores the original input source, and stops its
owned processes. It does not use the user's clipboard. The launcher is returned
to inactive search mode, as required by its existing busy-state guard. Earlier
setup failures and the final passing run are retained under `macos/`.

The release-built helper's `--self-test` also passes, including
offset protocol checks and the exact-UTF-16 regression (`macos/helper-self-test.log`).
Source, artifact and evidence manifests identify the validated state. Retained
logs have trailing whitespace normalized. Compiler warnings remain.

## Open gates

Native Raycast output, copy/delimiter/reference policies, cursor modifiers,
launcher Paste to Active App and portable system-wide expansion remain open.
Native focus/value/selection race handling and post-insertion warning delivery
need dedicated GUI failure-path acceptance. Broader target-app, input-source,
assistive-technology and Wayland coverage remain unverified.

Native Windows verification remains open by the user's explicit choice after
Actions billing/spending limits blocked validation. Linux checks do not certify
Windows. Selection/browser/calculator context and rich content remain later R3
work; R3 and overall parity are incomplete. No tag, public release or packaging
change is part of this slice; release builds here are local validation artifacts.
