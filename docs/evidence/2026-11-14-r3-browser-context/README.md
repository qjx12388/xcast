# AI browser tab context

This partial R3 slice connects AI Command browser placeholders to the macOS
Chromium bridge. The [official reference](../2026-11-14-r3-context-research.md)
documents default Markdown, text, HTML and selector attributes. The
[installed Raycast inspection](../2026-11-14-r3-context-native-reference.md)
identifies version 2.12.1.0 but establishes no new runtime semantics. This slice
does not establish exact Raycast extraction or timing fidelity.

## Behavior and boundaries

`{browser-tab}` defaults to Markdown. Quoted `format="markdown"`, `format="text"`,
`format="html"` and `selector="..."` attributes accept the existing modifier
chains and `raw` opt-out. Default output uses the AI renderer's triple quotes.
Browser metadata, captured page content and supplied arguments remain opaque;
placeholder-looking text inside them does not trigger another context read or
snippet lookup. Prepared leaf snippet references retain their existing snapshot
and modifier behavior. Other snippet and Quicklink workflows keep browser syntax
literal.

Preparation reads no browser page. Preview validates arguments, template metadata,
request count and context-independent output before acquisition. Distinct browser
requests are deduplicated and sent as one batch, with one active tab in the
last-focused browser window selected once and one content-script injection. The
batch allows 1–128 requests and at most 40,000 aggregate UTF-8 content bytes.
The desktop also validates reply shape, count and byte size; existing rendered
instruction and final AI prompt limits still apply. Repeated placeholders and
modifiers can increase rendered size and fail those limits.

Missing bridge, protected pages, invalid selectors and malformed or oversized
replies fail Preview. All selectors resolve before extraction begins; missing
matches yield empty strings. Other context providers may already have been read
when a selector fails at browser execution time. A failed refresh clears any
previous preview. Preview sends no provider request; Send uses the saved prompt
without recapturing the page. Local preparation and preview need no XCast account.

The portable launcher explicitly rejects browser placeholders after preflight
and before clock or clipboard reads. It does not emulate browser capture with
manually entered text. The existing SDK single-content route remains available;
Markdown now also supports a selected subtree. Native Messaging replies stay
bound to the originating port after disconnect/reconnect. The native host keeps
socket input as bytes until a complete frame is available, preserving Unicode
split across reads and enforcing its 1 MiB frame bound in bytes.
Transport and protocol failures close the affected bridge connection; a late
reply cannot become the next request's response. Valid browser error replies
keep the connection usable, and an older disconnected client cannot clear its
replacement.

The connector has `tabs`, `scripting` and `<all_urls>` permissions. Installed
untrusted extensions can request browser DOM through the host while connected,
without per-extension approval. The AI Preview/Send boundary does not restrict
those separate extension requests. DOM-to-Markdown conversion remains a small
heuristic rather than an established Raycast-equivalent reader.

## Validation

On macOS, the core all-features suite passed 180 tests and its release build
passed. The final desktop serialized suite passed 339 tests and its release build
passed. Browser worker/native-host tests passed 6/6. Serialized desktop scheduling retains
the previously recorded parallel OAuth-worker timeout limitation; warnings are
retained in the logs. Log trailing whitespace and final blank lines are normalized.
On [Linux ARM64](linux/README.md), 178 core, 36 launcher
library and 62 launcher binary tests passed, as did the launcher release build.
Linux GUI acceptance was not repeated for the explicit browser rejection guard.

The native macOS AI workflow passed with a controlled Unix-socket bridge:
preparation made no browser request, Preview sent one batch for four distinct
specifications, no provider POST preceded Send, and Send retained the preview
after the synthetic capture source changed. The screenshot, accessibility tree
and fixture-only requests are retained under `macos/stub/`. This verifies the
native AI UI and bridge protocol, not Chromium extraction. Live Chromium attempts
did not pass: the owned fixture tab remained loading or the Native Messaging host
did not start. The [macOS notes](macos/README.md) distinguish those failed attempts
from the controlled pass; live browser acceptance remains open.

The [independent source review](source-review.md) records the
parser and preflight issues found and fixed before final validation. Source,
artifact and evidence manifests identify the retained state. Release binaries
are local validation artifacts; this slice creates no version tag or release.

## Open gates

Native Raycast extraction, selectors, focus routing, capture timing, error
policies and modifiers remain unverified. Other Chromium-family browsers,
multi-browser routing, Safari and portable native capture remain open. Calculator
input semantics and rich content are separate unfinished R3 work.

Windows native validation remains open by user choice after GitHub Actions
billing limits blocked it. Linux checks do not certify Windows. Full feature
parity has not been achieved.
