# Linux AI Command reference acceptance

Linux ARM64 container testing passed on the current source: `cargo test --locked --offline -p xcast-core -p xcast-launcher` (172 core, 36 launcher library and 59 launcher binary tests; four extra single-test lines are core subprocess checks) and the release build. The binary SHA-256 is `1ac6b7d3efe69f8ec1417332296e6adc65a8496e7b4b8796ac46a6ff3c1e609d`. The tracked crate, workspace and lockfile source hashes before and after match; the harness hashes are appended. See `build-test.log`.

The private Xvfb/Openbox session used a temporary profile, seeded SQLite snippet and loopback-only synthetic OpenAI SSE provider. Preparation and preview made no requests or conversation history. The screenshot `invalidated.png` shows the stale-preview message after editing. The displayed prompt in `preview.png` contains the explicitly supplied selection, shared argument, referenced snippet snapshot, triple quoting and raw reference. The harness verifies that exact string in the provider request after changing the underlying snippet; retry sends the same prompt and ordinary chat retains braces literally. `clipboard-error.png` shows the unsupported clipboard error, with no additional request or history change. `requests.json` records the three synthetic requests; the profile is deleted after the run. The network guard blocks non-loopback IP connections. No host browser, clipboard, or settings were used.

Reproduce from the repository root with the existing Docker images and volumes:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-ai-field-references/linux:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/ai-field-references-linux.py /target/release/xcast-launcher"'
```

This proves the exercised Linux container workflow, not full Raycast parity. Native Windows verification remains open.
