# macOS action-filter accessibility — 2026-11-14

The action panel uses a separate text input from root search and extension
forms. Its native accessibility node previously overwrote that input's selected
text range with the underlying input's range. Opening actions from a Detail view
also defaulted accessibility focus to the heading, despite keyboard focus moving
to the filter. Toggling the panel now clears stale explicit accessibility focus;
subsequent explicit focus requests remain supported.

The regression uses an isolated, account-free profile and a local extension
fixture. It opens the command through normal launcher search and native AX
actions, so it works with release builds without a debug startup hook.

```sh
cargo build --locked --release -p xcast-desktop
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/accessibility-window.py
```

Before the fix, the native check failed at `action filter text selection`:
setting the `Notify` filter's selected range to `[1, 3]` still reported `[0, 0]`.
Evidence: `/tmp/xcast-accessibility-skurqgvk/failure.json`.

After the fix, all 12 fixture checks passed, including native selected-range
read/write, deleting selected filter text without changing the form input, and
opening/filtering/closing/reopening actions from Detail using both keyboard and
AX actions. The existing form, list/grid/detail, links, toast, local Notes and
argument-field checks also passed. [Retained result](accessibility.json); original evidence:
`/private/tmp/xcast-accessibility-d788eeyj/result.json` and its snapshots
(final repeat, including selected-range and both Detail-action snapshots).

This is native accessibility automation on the macOS host, not a human VoiceOver
session or Windows/Linux accessibility certification. The fixture uses the
legacy local extension bridge to exercise shared native UI; it does not certify
Docker extension or arbitrary Raycast-package compatibility. The harness
temporarily selects the ABC input source and restores the original in `finally`.
