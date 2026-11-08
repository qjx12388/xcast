# Separate read-only review

The plan-required reviewer inspected the intended Rust and acceptance-script
diffs after removal of `WHEEL_PROBE`, plus the retained panel measurements.
No definite new bug was found. The submenu and scrolled-row vertical text bounds
match the reference at 396–405; horizontal differences are within the unchanged
asserted tolerances.

The shared shortcut badges have footer callers beyond the panel sample. Empty
and separator-only menu-section combinations beyond the retained Raycast
fixture remain unverified. Sampled parity does not establish complete Phase B.
The reviewer did not operate the GUI, edit files or independently rerun tests.

A follow-up reviewed the 100 ms pause after asynchronous synthetic wheel posting.
It preserves the event and assertion semantics and introduces no retry. The
comment allows time for delivery without guaranteeing it. The 24/24 diagnostic
result supports an observed improvement; it does not prove why macOS dropped
some prior events. The final uninstrumented trial results are reported separately.

A further read-only review covered moving top padding into the existing scroll
viewport and the new top-fragment assertion. No definite bug was found; direct
child indexes and their callers remain intact. The assertion proves bright-pixel
presence and vertical extent in one fixed fixture, not row identity or general
wheel/keyboard behavior. Full native ActionPanel regression is recorded separately.
No GUI, edits or tests were performed by the reviewer.
