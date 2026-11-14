# macOS emoji AI transition acceptance

On 2026-11-14 the native acceptance passed against the final desktop release
binary, SHA-256
`8863127d811748581fda2d4915d8728554548ecbb81deea39d93769d57f9ce5d`.

```sh
python3 scripts/acceptance/emoji-ai-window.py
```

The run used an unlocked macOS desktop, a disposable profile and an isolated
loopback OpenAI SSE fixture. The [sanitized result](result.json) records twelve
requests and passing opt-in, loading, simultaneous sections, repeated-Tab
refresh, failure/retry, stale-result suppression, duplicate provenance,
keyword append/deduplication, immediate local lookup and restart persistence.
Category changes preserved AI values/order without another request. A response
completed with the action menu open; after closing it, the original local
selection remained active. Two keep-open pastes succeeded in a disposable editor;
a missing target failed visibly without learning its query. The original
clipboard was restored and verified.

The [loading](loading.png) and [AI results](ai-results.png) captures show the
no-local-match case. The [completed action menu](action-menu-completed.png)
shows both sections and the unchanged local source. Some newer Unicode symbols
in that capture render as missing-glyph boxes with this Mac's available fonts;
exact-sequence catalog coverage does not prove glyph rendering parity.

Two harness assumptions were corrected before this passing run: query reset
must wait for the empty input and cleared AI state together, and macOS AX hides
background result rows while the action menu is open. The test waits for visible
completion status, then checks rows and selection after closing the menu.
No profile, provider configuration or clipboard backup is retained here.
This fixture run does not prove Raycast model equivalence, native IME behavior,
skin-tone-specific keyword saving or reference clipboard/paste execution.
