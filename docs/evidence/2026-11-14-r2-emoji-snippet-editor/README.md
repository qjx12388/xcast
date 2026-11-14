# Snippet name, content and keyword editor — partial R2/R3

## Reference contract

The [retained Raycast 2.12.1.0 macOS ARM64 probe](reference/README.md)
establishes a successful Save as Snippet round trip for a synthetic local
`thumbs up` selection. Cmd+Return returned to the same emoji query and category,
with the emoji selected and query focused/selected. Exact-name search found the
saved record. Editing focused its body. The reference editor shows body on the
left and name/icon, keyword and tags on the right, with formatting controls.

A second synthetic record retained a unique keyword and two typed lines through
save/reopen. Its AX representation contains two newline characters for a single
typed Return; this does not establish its stored paragraph format. Empty
name/body, a spaced keyword and a one-character keyword produced no message on
blur, but none was submitted. Save validation equivalence is therefore unknown.
Both records were individually identified, deleted and verified absent. The
complete clipboard stayed unchanged and its private backups were removed.

## XCast implementation

Both clients expose name, multiline content and keyword in one editor using
existing input/form components. Creation selects/focuses the name; editing
focuses content. Tab/Shift-Tab traverse fields, Cmd/Ctrl-Return saves and Escape
cancels. Plain Return in content inserts a newline. Emoji drafts retain their
query/category/source return state and captured AI provenance. Every new snippet
receives an independent ID; edits retain the existing ID.

`Store::upsert_snippet_with_keyword` writes the entry, sync tracking and keyword
inside one SQLite transaction. Validation/uniqueness failures roll back all
writes and leave the editor values available for correction. Duplicate keywords
produce a readable error. Empty keywords remove the association; changing one
preserves the expansion-enabled state. No schema migration or dependency was
added. Editing and storage require no account. Windows/Linux persist keywords;
system-wide expansion remains macOS-only.

The current XCast keyword validation remains 2–64 visible, non-whitespace
characters, with existing nonempty/parsible expansion validation and the 16,384
UTF-16-unit expansion limit. These are XCast rules pending submitted-invalid-value
reference evidence. The preview retains its existing allowance for empty snippet
content when there is no keyword; macOS retains its nonblank-content requirement.

## Verification

- Core: `cargo test -p xcast-core --features ai` — 98 passed; build passed.
  The new transaction test covers failed new/existing saves, invalid/duplicate
  keywords, sync-version rollback, successful keyword changes/removal and
  preservation of the expansion-enabled state.
- Desktop: `cargo test -p xcast-desktop` — 306 passed; release build passed.
  Final executable SHA-256:
  `08a34ead56cfa5f431329331506ce8c2faeea85f077c5410ebcfe178ef396669`.
  [Native macOS acceptance remains open](macos/README.md): Secure Keyboard Entry
  in SecurityAgent stopped the final run at preflight, before clipboard access.
  Earlier nonfinal observations and their failures are recorded separately and
  do not count as final-build acceptance.
- Preview: `cargo test -p xcast-launcher` — 69 passed; package build and strict
  Clippy passed. Keyword translations cover Simplified Chinese, Traditional
  Chinese and Japanese; the shared JSON catalog validates.
- [Final Linux ARM64 native suite](linux/README.md) passed under Docker/Xvfb/
  Openbox/software graphics. Executable SHA-256:
  `3b2f843958d8d88b2ced07ab90be04f47447210bd7922f16d463dc35e849b448`.
  It covers multiline and keyword saves, invalid/duplicate rejection with no
  partial entry, focused-body editing, restart persistence and prior emoji
  regressions. Retained screenshots show both rejection messages and editors.
- Independent source review covered core transactions and both clients' field
  handling, focus, failure retention and emoji return paths.

## Remaining fidelity and platform gates

This slice does not close tags, icons, rich formatting, the reference two-pane
layout, paragraph serialization, exact submitted-value validation or all
source/category return combinations. The bounded reference comparison does not
establish keyboard traversal or keyword expansion behavior. Final-build macOS native acceptance is also open as described above. Native Windows
validation remains open by the user's choice after GitHub Actions billing blocked
execution. Linux acceptance is XCast workflow validation because Raycast has no
identified Linux client. Broader Raycast parity and the R1 release gates remain
open; no new tag or release is created by this slice.
