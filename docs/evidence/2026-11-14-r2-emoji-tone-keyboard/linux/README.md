# Linux ARM64 emoji tone and AI acceptance

The acceptance script passed against the release launcher with SHA-256 `7beb14d7a05c438b941a509169442683c29af894111678fb6cd4c41d60b43aa1`. The run used an isolated Linux ARM64 Docker environment, Xvfb, Openbox, software graphics, and a loopback AI fixture. The test uses Ctrl+Alt+K because this X11 environment consumes Ctrl+Alt+F12.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher

docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-tone-linux-evidence:/evidence -w /work -e XCAST_EMOJI_TONE_EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/emoji-tone-ai-linux.py /target/release/xcast-launcher"'
```

The script checks that a pending AI request completes while tone variants are open, and that canceling the variant view preserves results without another request. It checks that canceling restores the selected local or AI duplicate and that copying learns the query only for the AI result. It also checks exact copying and learning for an explicit AI tone, AI result order (👍, 👍🏻, 🚀), selecting a medium tone without changing the default or requesting AI again, and persistence of learned keywords and the default after restart.

The PNG files show the loading state, restored AI and local selections, and the variant choice. `acceptance.log` records the binary hash and pass result. This run does not establish behavior on physical GPUs, Wayland, native input methods, short displays, or Windows, nor does it establish fidelity to Raycast.
