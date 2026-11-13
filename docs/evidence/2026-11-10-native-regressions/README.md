# Native regression checks — 2026-11-10

Tests used the local debug bundle with an isolated temporary data directory for
each script and inherited `XCAST_*` environment variables removed. The desktop
binary SHA-256 was `147718a75e07a78c03e14d367320aa13faab38d1647db64d1eb2bfc859b637de`.
These checks do not establish release signing or clean-machine behavior.

| Check | Result | Scope |
| --- | --- | --- |
| `local-offline.py --gui` | Pass | Local operations, search and recovery after a failed Docker connection with IP networking denied. Updated an outdated expected error message before rerunning. |
| `script-arguments.py` | Pass | Secure field semantics, dropdown, cancellation and confirmed script execution. |
| `script-inline-refresh.py` | Pass | Inline script output refreshed in the accessibility tree after approximately 10 seconds. |
| `ime-window.py` | Pass | Simplified Chinese Pinyin composition and commit in search, action panel and form, including cancellation and dispatch guards. |
| `accessibility-window.py` | Pass | Native accessibility and keyboard interactions; default run without VoiceOver. |
| `text-expansion.py` | Pass on complete retest | The first run timed out on an 8192-emoji expansion; a complete rerun passed all 14 checks, followed by five successful repetitions of the maximum-body case. |

The environment did not deliver the HID synthetic input used by the initial
text-expansion control. The keyboard fixture was explicitly switched to
`--session-tap` for text expansion, script-argument typing and IME keycodes;
the successful unobserved control confirms delivery in that fixture. These are
synthetic session events, not a physical keyboard or HID acceptance result.
Other keyboard actions use System Events; the inline and offline checks use AX.

In the initial failing expansion case, the editor output file was empty at the
end of the 15-second wait. Intermediate output and helper liveness were not
recorded. The launcher log was empty; helper stderr was suppressed, so no
inference about its internal status can be made from that log. The same binary
and script subsequently passed a short-body check, the full retest and five
maximum-body repetitions without a product or script logic change. The cause
of the initial timeout remains unknown. Temporary test artifacts remain private
and are not reproduced here. The input source was restored by cleanup.
