# Linux ARM64 snippet editor acceptance

The complete emoji and snippet acceptance script passed against the release launcher with SHA-256 `3b2f843958d8d88b2ced07ab90be04f47447210bd7922f16d463dc35e849b448`. The isolated run used Linux ARM64 Docker, Xvfb, Openbox, software graphics, and a loopback AI fixture. Ctrl+Alt+K is used because this X11 environment consumes Ctrl+Alt+F12.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
mkdir -p /tmp/xcast-snippet-linux-evidence
set -o pipefail
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-snippet-linux-evidence:/evidence -w /work -e XCAST_EMOJI_TONE_EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/emoji-tone-ai-linux.py /target/release/xcast-launcher"' | tee /tmp/xcast-snippet-linux-evidence/acceptance.log
```

The test creates a snippet from the picker using the selected name, Tabs through multiline content and keyword, and verifies the saved database values. It rejects an invalid and a duplicate keyword while retaining the draft and creating no partial entry. It reopens the saved snippet, replaces the initially focused body, saves, and checks the unchanged keyword and edited content after restart. Screenshots show the create and edit forms and both rejection messages. The same run covers the prior tone, AI source, loading, horizontal navigation, and persistence regressions.

This run does not cover physical GPUs, Wayland, native input methods, short displays, or Windows. It does not establish full Raycast fidelity.
