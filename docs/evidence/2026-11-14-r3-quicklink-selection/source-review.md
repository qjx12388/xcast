# Quicklink selection: independent source review

Reviewed 2026-11-14 against the in-progress core, desktop, and portable launcher changes. This is a source review, not a native Raycast comparison or a claim of platform acceptance.

No concrete defect was identified in the final reviewed changes. The review covered selection-token parsing and reference seams, preflight and input limits, literal handling and URL encoding of inserted selection text, desktop snapshot reuse through argument forms and shortcut dispatch, and the portable form's focus, multiline input, IME, and error paths. Desktop checks selection availability before clock and clipboard reads; the portable client requires explicitly entered text and does not read system selection. The core renderer enforces its size and intermediate-output limits, and inserted values are not reparsed as placeholders.

Remaining validation limits:

- Separate acceptance work exercised macOS Accessibility capture and snapshot behavior and Linux multiline URL delivery; see the accompanying README and macOS evidence. Source review alone does not establish those behaviors or real IME behavior across applications.
- Native Windows validation remains open. Portable selection is explicit input rather than automatic foreground selection.
- The Raycast reference documentation does not establish exact capture timing, absent-selection behavior, or every modifier and encoding interaction; these require direct comparison before claiming fidelity.
- Test and build outcomes are recorded separately by the implementation and acceptance owners; this review did not independently run them.
