# macOS AI browser context acceptance

The controlled bridge run passed against the release desktop executable SHA-256 `d0a0c8b7c80b8b31b311942ac48f43dea4c6b60092b2bbf72989269c7c8a2930`. The real XCast AI form prepared a command containing default Markdown, text, HTML and a selector, a repeated default placeholder and an argument containing literal `{browser-tab}`. Preparation issued no bridge or provider request. Preview issued one batch with four distinct specifications and no provider request. After the synthetic bridge source changed, Send issued one request to the owned loopback provider containing the frozen preview and literal argument, with no second browser capture. See `stub/acceptance.log`, `stub/bridge-requests.json`, `stub/requests.json`, `stub/preview.json` and `stub/preview.png`. These are controlled synthetic browser results, not evidence that Chromium extracted the page.

The run used a disposable data directory, a temporary unique Keychain service and account, an isolated loopback provider, and owned processes. It did not change the input source. The script terminates its own process groups and deletes the one Keychain history item it created. The fixture API key is a non-secret local test value. No personal browser profile or clipboard was used.

Reproduce the passing run from the repository root:

```sh
python3 -m py_compile scripts/acceptance/ai-browser-context-macos.py
python3 -u scripts/acceptance/ai-browser-context-macos.py target/release/xcast-desktop --stub --output docs/evidence/2026-11-14-r3-browser-context/macos/stub
```

Seven diagnostic attempts using an isolated Chromium profile did not establish live browser acceptance. Attempt 1 reached Preview and timed out with `Resource temporarily unavailable`; its browser and launcher logs were empty. Attempt 2 had a logging-wrapper syntax error introduced by the harness. Attempts 3 and 4 traced a valid native-messaging request through the host to the worker; the tab was still loading with an empty URL and script execution did not return. Attempts 5 and 6 waited for the page to load before Preview, but the owned fixture server recorded no GET. Attempt 7 used Chromium 1217 and did not start the native host. Attempts 1–7 used the earlier executable SHA-256 `ac238e91839312489a5f31497197d1109ca214569886939a68792d5676f42003`. Their logs and failure snapshots are retained as `*-attempt-N.*`. An additional run against the final executable was interrupted before the readiness timeout; see `final-chromium/acceptance.log`.

Early Chromium runs emitted background DNS attempts; later runs used no-proxy, disabled-background-networking and hostname-blocking flags. No external AI provider was configured or sent a prompt. The live Chromium extraction, selector errors and oversized-page behavior remain unverified by this GUI acceptance. Native Windows validation remains open.

Failure accessibility snapshots omit unrelated launcher catalog rows; the number removed is recorded in each affected snapshot. Request, status and fixture-readiness evidence is retained.
