# Linux ARM64 loading tile acceptance

The release launcher passed the delayed-provider acceptance script with SHA-256 `b9d58e5193d347358558d5c994521fa2798d8883f6cf63928f9bb13f3b3a1366`. It ran under Linux ARM64 Docker, Xvfb, Openbox, and software graphics, with a loopback AI fixture. Ctrl+Alt+K is used because this X11 environment consumes Ctrl+Alt+F12.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
mkdir -p /tmp/xcast-loading-linux-evidence
set -o pipefail
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-loading-linux-evidence:/evidence -w /work -e XCAST_EMOJI_TONE_EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/emoji-tone-ai-linux.py /target/release/xcast-launcher"' | tee /tmp/xcast-loading-linux-evidence/acceptance.log
```

With a delayed request, the test checks repeated Tab and Enter/Ctrl+Enter do not copy, change launch counts, or learn keywords while the tile is selected. Left reaches the last local result, Right returns to the tile, and Up reaches the preceding local row. Completion selects the first AI result even after navigating locally. A query with no local results checks the inert tile and subsequent first AI selection. The script also retains tone, source, horizontal navigation, and restart checks. Screenshots show the loading selection, navigation, and no-local state.

The run did not independently force a catalog refresh while loading. It does not cover physical GPUs, Wayland, native input methods, short displays, or Windows.
