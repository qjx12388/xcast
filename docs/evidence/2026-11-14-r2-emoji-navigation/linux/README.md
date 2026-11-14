# Linux ARM64 horizontal navigation acceptance

The release launcher passed the acceptance script with SHA-256 `79347c364fe5351626c00047786cb6af6321c3ba8186aed7a41703d403a06eb0`. The run used Docker on Linux ARM64, Xvfb, Openbox, software graphics, and a loopback AI provider. Ctrl+Alt+K replaces the default hotkey because this X11 environment consumes Ctrl+Alt+F12.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
mkdir -p /tmp/xcast-navigation-linux-evidence
set -o pipefail
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-navigation-linux-evidence:/evidence -w /work -e XCAST_EMOJI_TONE_EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/emoji-tone-ai-linux.py /target/release/xcast-launcher"' | tee /tmp/xcast-navigation-linux-evidence/acceptance.log
```

The test checks Left from the first AI result selects the last local result, Right returns to the first AI result, and Left and Right clamp at the global endpoints. It compares copied values across an eight-column row boundary and verifies that Left returns to the preceding result. The same run covers the earlier tone, AI provenance, and persistence checks. Screenshots show the section and row selections; `acceptance.log` records the hash and result.

This evidence does not cover physical GPUs, Wayland, native input methods, short displays, or Windows.
