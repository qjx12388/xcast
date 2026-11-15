# Quicklink selected-text placeholders

This partial R3 slice implements `{selection}` in Quicklink targets and their
prepared leaf snippet references. Local rendering and launching require no XCast
account. The [official-source reference](reference.md) establishes the placeholder,
general modifiers, default encoding and `raw` opt-out. Exact timing, absence and
encoding edge cases remain XCast policies pending native Raycast comparison.

## Behavior and boundaries

Root selection occurrences use existing UTF-8 URL-component encoding after their
modifier chain. A child reference renders plainly, applies the reference chain,
then receives the enclosing encoding unless the reference uses `raw`. Explicit
`percent-encode` remains an additional transform. Arguments, defaults, clipboard
and selection contents remain opaque data, even when they contain template syntax.
Selection tokens formed across reference boundaries fail validation. Snippet
copy/expansion leave selection syntax literal; AI templates keep their separate
triple-quote policy.

macOS reuses the foreground application's Accessibility text captured before
XCast activates. Argument forms retain their own copy, independent of later
hotkey captures. Empty selection, denied/inaccessible Accessibility or a capture
larger than 1 MiB yields unavailable context and no URL launch. The existing
capture adapter conflates those cases. It does not read the clipboard for
selection, but capture timing is not established as equivalent to Raycast.

The portable launcher prompts for explicit multiline selection text when required,
including targets without arguments. Selection is separate from the maximum of
three shared arguments. Enter adds a newline in that field; Ctrl+Enter opens;
Tab/Shift+Tab traverse fields; Cancel discards the form. It does not acquire
external system selection. This fallback is a functional limitation, not Windows
or Linux native selection parity.

Both clients reject missing/empty required selection and selection over 1 MiB
before reading clock/clipboard context. Context-independent argument, modifier,
reference and output validation also happens first. The core API permits an
explicit empty value; clients deliberately require nonempty selected text.
Rendered targets remain bounded to 1 MiB. Portable final targets retain HTTP(S)
validation and unsupported clipboard errors; macOS retains its broader OS-open
target rules and privacy-aware clipboard adapter. Extension process permission
boundaries are unchanged.

## Validation

On macOS, the core all-features suite passed 178 tests and its release build
passed. Desktop focused tests passed 19/19, the full serialized suite passed
334/334, and the desktop release build passed. The serialized scheduling retains
the previously recorded parallel OAuth-worker timeout limitation. Compiler
warnings remain in the retained logs.
Retained logs have trailing whitespace normalized.

On Linux, `cargo test --locked --offline -p xcast-core -p xcast-launcher`
passed 176 core, 36 launcher library and 61 launcher binary tests. The release
launcher build passed. The [isolated X11 acceptance](linux/README.md) checks an
empty-selection error, exact multiline URL bytes, arguments and leaf selection,
prepared snapshots, unsupported clipboard rejection and Cancel without launch
or usage changes. The first GUI run exposed missing newline insertion; the
focused field now inserts it explicitly. The final run passes, but the original
failure log was overwritten; the Linux notes record that limitation.

The [native macOS acceptance](macos/README.md) verifies once-encoded Unicode and
reserved characters, raw selection, literal arguments/defaults, a selection
snapshot surviving another global-hotkey capture, missing-selection rejection
and unchanged saved templates. It uses an owned AppKit editor/URL receiver and
isolated data, without changing the default browser or clipboard or loading a
URL. The original input source was restored. Earlier harness configuration and
cleanup failures are retained and explained alongside the final passing run.

The [independent source review](source-review.md) covers the connected renderers,
forms and context acquisition boundaries. Source/artifact/evidence manifests
identify the recorded state. Unrelated core formatting was restored after the
full macOS builds/tests; the focused selection test passed afterward. This
formatting-only restoration does not change behavior. Release builds are local
validation artifacts; this slice does not create a version tag or publish a
release.

## Open gates

Native Raycast capture timing, absence/error handling, encoding order, reference
semantics and modifier combinations remain unverified. Portable system selection
capture, the separate single-argument hotkey setting and Create Quicklink
selected-text autofill remain open. Browser/calculator context, rich content and
other R3 work are still incomplete; this does not establish full feature parity.

Windows native verification remains open by user choice after Actions billing
limits blocked it. Linux acceptance does not certify Windows. Broader target
applications, Wayland, real IME and assistive technology remain unverified.
