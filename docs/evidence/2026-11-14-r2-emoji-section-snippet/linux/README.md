# Linux ARM64 acceptance

On 2026-11-14 the release launcher was built in a Linux ARM64 container and
tested with software rendering under Xvfb and Openbox. The tested binary's
SHA-256 was `e659dd6fb393492bf8b1ba39218342055ebffce56a8a797aeab6dcc077fd87c4`.

Build:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
```

The acceptance image is `xcast-localized-acceptance:local` with Debian
bookworm's `openbox` package installed. Run with an isolated profile and
loopback AI fixture:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-emoji-section-linux-evidence:/evidence -w /work -e XCAST_EMOJI_SECTION_EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/emoji-section-snippet-linux.py /target/release/xcast-launcher"'
```

The [captured output](acceptance.log) passed local and AI section copying in
exact order with ASCII spaces, without usage or keyword changes. Each copy
dismissed the window, and the configured Ctrl+Alt+K hotkey reopened it. Draft
cancellation wrote no snippet and preserved local versus AI selection, checked
through subsequent keyword learning. Two same-name AI snippets were saved with
distinct IDs, neither overwrote the other, and both persisted after restart.
The [duplicate results](ai-duplicate.png), [local draft](local-snippet-draft.png)
and [AI draft](ai-snippet-draft.png) show the fixture's selections and values.

Bare Xvfb without a window manager cannot validate minimizing; an earlier run
without Openbox is superseded by this one. Ctrl+Alt+F12 was consumed by this
X11 environment, so the fixture configured and delivered Ctrl+Alt+K instead.
The speculative raw-window-handle workaround was removed before this build.
Physical GPU, Wayland, native IME,
short displays and native Windows are not verified by this run.
