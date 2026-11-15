# Browser context source review

Reviewed the AI browser-tab implementation across core parsing and rendering, desktop preview, portable launcher, browser worker, and existing SDK call boundaries. This was a source review; the reviewer did not independently run tests or exercise a live browser.

## Findings addressed during review

- Quicklink selection detection initially interpreted browser placeholder syntax. AI-specific parsing now keeps browser placeholders literal in Quicklinks while retaining selection seam checks.
- Browser selector metadata initially exposed argument, reference, and context syntax to other scanners. AI-specific preparation and probes now mask browser tokens, and reference names are skipped during masking. Tests cover quoted braces, escaped quotes, browser-like reference names, and context probes.
- The worker's 128-request limit was initially enforced after desktop context acquisition. Core preflight now rejects more than 128 distinct browser requests before capture.

No additional concrete defects were identified in the reviewed changes. The worker resolves all selectors before extracting content, uses one active tab per batch, bounds returned content, and retains the existing single-content SDK validation path. Desktop clears stale previews before preparation and sends the stored preview; the portable launcher rejects browser capture explicitly.

## Open verification

Live Chromium extraction, native Raycast behavior and fidelity, and native Windows validation were outside this source review. A selector can fail at browser execution time; other context providers may already have been read, but the failed preview is not sent. DOM extraction and Markdown conversion remain approximations until compared with native behavior.

## Native host byte framing follow-up

Reviewed the native host's socket-to-browser buffering change and its Unix-socket child-process regression test. Buffering bytes through the newline avoids corrupting UTF-8 characters split across socket chunks; the test exercises that split and also checks the reverse native-messaging direction. No concrete defect was found in the change. The reviewer did not independently rerun the test. The native GUI timeout remains under investigation and is not evidence of a product defect or a successful live validation.

## Browser bridge protocol follow-up

Reviewed the bridge's handling of browser responses and connection cleanup. A valid browser error remains a request-level failure, while transport, framing, JSON, response ID, and response-shape errors terminate the connection. The client ID guard prevents an older connection from clearing a replacement. The added Unix-socket test covers a browser error followed by an ID mismatch and disconnection. No concrete defect was identified in this source review; the reviewer did not independently rerun tests. Live Chromium verification remains open.
