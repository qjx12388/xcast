# Snippet UUID placeholder — partial R3

## Delivered behavior

macOS keyword expansion now renders the exact `{uuid}` token in both paths:
the Swift helper for ordinary bodies and the core renderer for interactive
argument/clipboard bodies. Each occurrence generates a fresh uppercase UUID v4,
including subsequent expansions. Argument values/defaults and clipboard contents
remain literal. Existing 16,384 UTF-16-unit output limits, secure-input refusal,
target validation and cancellation paths remain in place. No dependencies,
storage schemas, sync formats or extension permissions changed.

The [primary-source excerpt](reference.md) documents the UUID token and shows
an uppercase example. UUID v4 and independent values per occurrence are XCast
implementation choices; Raycast runtime casing, UUID version and repeated-token
identity have not been observed. This slice does not establish exact fidelity
for those details.

## Verification

Retained [logs](checks/) and [source/binary hashes](verification.json) record:

- Core: 99 tests passed; development build passed. The UUID test also passed
  after formatting and the added version assertion.
- Desktop: 306 tests passed; development and optimized release builds passed.
- Swift helper: compilation and its existing `--self-test` passed with the new
  UUID checks. This invokes the renderer directly, not native typed insertion.
- Independent source review: no material findings in the UUID renderers,
  connected callers or workflow matrix.

The UUID checks cover parseable uppercase v4 values, distinct occurrences and
subsequent renders, literal argument/default/clipboard values, malformed tokens,
and exact output limits: 455 UUIDs plus two emoji produce 16,384 UTF-16 units;
one additional unit is rejected. Single-token expansion at the same boundary is
also checked. Swift covers direct-render semantics; argument/clipboard literal
checks run through the Rust renderer. Existing full desktop tests cover the
host protocol; no new native insertion result is claimed.

Builds retain pre-existing deprecation and future-incompatibility warnings;
they are not evidence of a warning-free build.

## Open gates and next work

macOS Secure Keyboard Entry remains active, owned by SecurityAgent, so no UUID
GUI acceptance was attempted. Native insertion and the final macOS snippet-editor
suite remain open. Windows native validation remains open by explicit user
choice after GitHub Actions billing/spending limits blocked execution.

UUID rendering is restricted to macOS keyword expansion. Ordinary snippet
launch/copy and Quicklink targets do not evaluate it, and the Windows/Linux
preview still copies snippet bodies literally. See the complete
[placeholder/format matrix](../../text-expansion.md#placeholder-and-format-support-matrix--2026-11-14).

Rich snippets remain plain strings across storage, copy, sharing and sync.
Next reference work must establish formatting, save/reopen, clipboard
representations and rich/plain insertion before selecting a versioned rich
representation. Tags/icons, nested snippets, cursor/selection, modifiers and
broader context placeholders remain open. This closes neither R3 nor full
Raycast parity. No release or tag was created for this slice.
