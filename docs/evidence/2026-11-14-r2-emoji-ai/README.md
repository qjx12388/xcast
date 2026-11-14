# Emoji AI suggestions — partial R2

Historical first slice. The [native transition comparison](../2026-11-14-r2-emoji-ai-transitions/README.md)
supersedes the Tab-toggle, replacement-grid and AI-category-filter behavior below.

The [reference contract](../2026-11-14-r2-symbol-coverage/ai-next-reference.md)
records Raycast's documented no-match suggestions, Tab alternatives, loading,
keep-open stability and optional keyword saving. These are documentation-based
targets; provider output and undocumented Raycast runtime details are not an
equivalence claim.

Both XCast launchers now offer AI suggestions through the existing configured
provider. AI suggestions and saving AI search phrases are separate device-local
settings, both disabled by default. The UI discloses that enabling suggestions
sends searches to that provider. Local catalog search remains account-free and
usable with AI disabled or after provider failures. A provider may impose its
own account or billing requirements.

After opt-in, nonempty committed searches with no local matches request AI
suggestions; plain Tab requests alternatives for direct matches and returns to
local matches. Requests wait 250 ms for input to settle and coalesce pending
queries. IME composition does not dispatch requests. Each picker owns at most
one active provider request and one pending query; query/mode changes invalidate
old responses. Loading and provider failures are visible. A canceled blocking
HTTP request can delay the next request until its transport timeout (up to the
existing 90-second provider budget); cancellation does not guarantee that a
provider stops processing a query already sent.

The provider receives one search prompt and the existing shared system
prompt, without conversation history, attachments or tools. Output must be a
JSON array containing exact values from the bundled catalog. Non-catalog output
rejects the entire response; duplicates are removed, output is bounded to 8 KiB
and at most 24 results are displayed. Category filters apply to those results.
The model can return an empty set; AI does not expand the bundled inventory.

With phrase saving enabled, successful copy or paste appends the search phrase
to the accepted sequence's local custom keywords. Existing text is retained;
case/canonical-equivalent phrases already contained in it are not added again.
Existing 1,000-record / 512-character limits still apply and storage errors are
visible. Copy Unicode does not learn a phrase; failed paste does not learn one.
AI results remain stable after learning while the picker stays open. The preview
supports copy; target-app insertion remains a macOS workflow. The preview now
requires at least 620×760 pixels so its added controls leave room for the emoji
grid. Shorter displays may constrain that window.

## Validation

Core parser, preferences and worker tests cover bounds, invalid output, opt-in
migration, append/deduplication, canceled responses and pending-query coalescing.
Client tests cover composition gating, stable AI mode and category filtering.
The native scripts use disposable profiles and an isolated loopback provider:

```sh
python3 scripts/acceptance/emoji-ai-window.py
xvfb-run -a -s '-screen 0 1280x1024x24 -noreset' python3 scripts/acceptance/emoji-ai-linux.py target/release/xcast-launcher
```

Package verification passed: 97 core tests with AI enabled, 297 desktop tests,
63 launcher tests, desktop and launcher builds, and launcher Clippy with warnings
denied. The core also builds without its optional AI feature. Python syntax and
the final diff check passed.

The [macOS acceptance](macos.md) records a passing final release-binary run with
immediate local lookup, repeat keep-open paste, rejected output and failure
coverage. The [Linux acceptance](linux.md) records the ARM64 X11 run, including
exact skin-tone copy and saved phrase ownership. Binary hashes, sanitized results
and screenshots are retained alongside those notes. The Linux script is also
wired into the desktop CI workflow; a local container run does not establish that
GitHub Actions has executed it.

## Open gates

Native Windows validation remains open by the user's choice after GitHub Actions
billing blocked the Windows job. Linux checks use ARM64 Docker, virtual X11 and
software graphics; physical hardware, Wayland and a real IME are unverified.
The IME dispatch gate has source/unit coverage, not native input-method evidence.
External provider quality, Raycast account/default/provider behavior, exact
ranking and transitions, and remaining inventory/localization equivalence remain
open. This slice does not close R2, R8 or the wider parity roadmap.
