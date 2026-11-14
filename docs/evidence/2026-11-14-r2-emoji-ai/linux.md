# Linux emoji AI acceptance — 2026-11-14

The release launcher was built and exercised on ARM64 Linux in local Docker containers, with Xvfb/X11 and software rendering. The provider was a temporary loopback OpenAI-compatible SSE mock; the profile and its data were temporary. No external provider or account was used. The screenshot contains the synthetic query `xcastautomatic`; visual inspection confirms that the rocket glyph is visible in the results grid.

The final release build succeeded using Rust 1.99.1 and cached dependencies:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
```

The final acceptance invocation was:

```sh
mkdir -p /tmp/xcast-emoji-ai-linux-evidence
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-emoji-ai-linux-evidence:/evidence -w /work -e XCAST_EMOJI_AI_SCREENSHOT=/evidence/picker.png -e XCAST_EMOJI_AI_MIN_SCREENSHOT=/evidence/picker-min.png --entrypoint sh xcast-localized-acceptance:local -c 'sha256sum /target/release/xcast-launcher | tee /evidence/binary.sha256; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" python3 scripts/acceptance/emoji-ai-linux.py /target/release/xcast-launcher'
```

The acceptance container image ID was `sha256:131a03f25639f3b07eb44887ef484121fa07d693677ef8782ad784d12cd6cfd0`. The [binary hash](linux-binary.sha256), [recorded terminal output](linux-output.txt), and [sanitized screenshot](linux-picker.png) and [620×760 screenshot](linux-picker-min.png) are retained here. The output file reproduces the final captured terminal output; it was not collected by shell redirection. An earlier run failed with an X11 connection error on launcher restart; the final run passed with Xvfb's `-noreset` option.

The harness verified no provider request with AI disabled; no-match requests; Tab switching between local and AI results; stale response rejection; local search after a provider failure; exact clipboard copies; keyword save disabled and enabled; keyword preservation and deduplication across restart; Unicode-copy exclusion; and saving the original AI query for the exact copied skin-tone variant. Request assertions check that tools and attachment/chat history are absent.

Preferences are seeded only while the launcher is stopped. At 620×760, visual inspection shows the rocket glyph and controls. Displays shorter than 760 pixels have not been validated and may not fit the minimum window height. The test does not exercise the visible preference toggle buttons or assert the rendered error message. It does not establish native Windows, Wayland, physical GPU, or other architecture behavior.

The complete existing cross-platform Linux acceptance also passed on the same release binary after updating the Copy Unicode click for the 620×760 layout. The [button screenshot](linux-unicode-button.png) shows the click target. It verified the button copied `U+24` and recorded the original symbol's use, then completed the named-symbol, launcher, and per-user installer checks. Exact invocation:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-emoji-ai-linux-evidence:/evidence -w /work -e XCAST_UNICODE_BUTTON_SCREENSHOT=/evidence/unicode-button.png --entrypoint sh xcast-localized-acceptance:local -c 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" python3 -u scripts/acceptance/cross-platform-linux.py /target/release/xcast-launcher'
```

The run exited successfully, with the final output `PASS: per-user Linux installer and GIO launch with spaces, $, %, backslash and quotes in HOME`.
