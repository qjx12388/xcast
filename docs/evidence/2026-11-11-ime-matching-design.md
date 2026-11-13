# IME and combining-sequence matching — design options, 2026-11-11

This is a proposal only; no input-method support or acceptance is claimed.
`text_expander.swift` currently resets its token when the selected input source
is not a keyboard layout, and rejects multi-scalar or combining input because a
grapheme's deletion count is uncertain. Its event tap sees keyboard events,
which do not by themselves establish the final text committed by an IME.
The helper already checks Accessibility focus, role, secure input and exclusions;
its interactive path reads a field's value and UTF-16 selection range. The
launcher `accessibility.rs` publishes XCast's own UI semantics; it is not an
existing third-party marked-text reader.

## Option 1: correlate AX observations with the event tap

Explore polling the focused third-party element for any exposed marked-text and
selection information, alongside the event stream and committed field value.
Defer matching while composition is active; after a confirmed commit, derive a
bounded candidate from the actual field value at the caret. Compare a deliberate
Unicode normalization of both keyword and candidate, but retain the original
UTF-16 range for replacement. Before acting, recheck the same app, field, range,
value, permissions and Secure Input state; cancel on ambiguity or change. A
single owner must perform replacement once, and the original delimiter must not
be inserted again if the app has already committed it.

This retains the background-helper model and existing Accessibility/Input
Monitoring footprint, but adds asynchronous polling, state correlation and
latency. AX values, selection, and especially marked-text state are not
universally exposed or reliable; investigate which public attributes are
actually available before committing to this design. Polling can miss a short
composition or observe stale data, and there is no atomic read-and-replace
across applications. When reliable commit and replacement cannot be established,
skip expansion rather than guess a backspace count or risk duplicate insertion.
Polling text also increases sensitive-data exposure; retain only the minimum
bounded candidate in memory and preserve current secure-field and exclusion
guards.

## Option 2: Input Method Kit component

Explore a separate Input Method Kit (IMK) input source that owns its composition
and receives its own input and commit lifecycle. It could match after its own
composition is committed and insert once through that input source. Coordination
with the existing event tap would need an explicit single insertion owner so the
same delimiter or expansion cannot be processed twice. This does not imply
that an IMK component can observe or wrap the composition events of arbitrary
other selected input methods; coexistence and handoff need a feasibility study.

This requires a separately installed and user-selected input source with a
different signing, distribution and permission footprint, plus lifecycle and
input-method behavior absent from the helper today. It may provide more direct
composition state for its own input, at the cost of replacing or switching away
from the user's preferred IME, implementation complexity and potential input
latency. Exact permission requirements and interoperability remain to be tested.

## Decision and future validation

No option is selected. Prototype public AX support and IMK coexistence before
estimating either implementation. Any future acceptance must cover composition
commit and cancellation, decomposed and precomposed characters, multi-scalar
graphemes, selection edits, focus changes, rapid typing and delimiter replay in
representative native and custom editors. Verify no expansion during Secure
Input or in excluded and detected secure fields, and verify exactly one insertion
without lost input. Physical keyboards, marked IME and broader applications
remain unverified; the existing Secure Input guard must not be bypassed.
