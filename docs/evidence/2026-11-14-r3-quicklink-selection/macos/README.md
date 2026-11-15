# macOS Quicklink selection acceptance

On 2026-11-14, run from the repository root:

```sh
python3 scripts/acceptance/quicklink-selection-macos.py target/release/xcast-desktop
```

The final run is `xcast-quicklink-selection-macos-run3.log`; the desktop binary SHA-256 was `ff0fc683fbbeec7ae4541ad4fc5aecbf4ef008938f7e541d373f8d9b69f472f1`. The test used a temporary data directory, an owned AppKit editor and an owned AppKit URL receiver. Quicklink application metadata directed `/usr/bin/open -a` to that receiver, which records the Apple Event URL without loading it; the default browser and clipboard were not changed. Accessibility was trusted and Secure Input was off. The test temporarily selected ABC and restored the initial Chinese input source.

The receiver observed:

- `雪 &/%😀` encoded once as `%E9%9B%AA%20%26%2F%25%F0%9F%98%80`.
- A raw selection delivered as `a&b=2`.
- The original Unicode selection after a different selection was captured through the global hotkey while the argument form remained open. A typed literal `A &/%{selection}` and default `default & value` were encoded as data.
- No URL when the selection was missing; all original templates remained saved.

Run 1 passed the immediate and raw cases, then timed out because the harness had not configured the macOS hotkey settings. It also captured the input source after activating the fixture; the previously known Chinese source was restored before run 2. Run 2 passed every behavior assertion but checked the asynchronously restored input source too soon; it subsequently returned to the Chinese source. The final run waits for restoration. The owned receiver processes left by the early cleanup failures were explicitly stopped. macOS logged temporary fixture sandbox-extension diagnostics, but the final assertions passed.
