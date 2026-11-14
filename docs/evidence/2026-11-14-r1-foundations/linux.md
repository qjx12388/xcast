# Linux X11 acceptance — 2026-11-14

Built the current working tree in an ARM64 Linux container with the local Rust 1.99.1 toolchain and cached dependencies:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -v xcast-linux-target:/target -w /work -e CARGO_TARGET_DIR=/target -e PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-launcher
```

Result: passed. Ran the built binary under Xvfb with software rendering:

```sh
docker run --init --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -w /work -e LIBGL_ALWAYS_SOFTWARE=1 -e WGPU_BACKEND=vulkan xcast-icon-acceptance:local xvfb-run -a -s '-screen 0 1280x800x24' python3 scripts/acceptance/cross-platform-linux.py /target/debug/xcast-launcher
```

Result (re-run with `--init`, which allows Xvfb readiness signaling to work normally):

```text
PASS: X11 command shortcut conflict/create/use/edit/restart/clear and alias preservation
PASS: X11 alias create/search/edit/cancel/clear
PASS: X11 delete releases shortcut, reassign and restart
PASS: native application icon rendered in the real X11 window
PASS: nonblank rendered content/X11 create/save/search/favorite/restart/edit/delete confirmation/calculator clipboard/native application launch/hotkey input
PASS: per-user Linux installer and GIO launch with spaces, $, %, backslash and quotes in HOME
```

This is an isolated Linux container and virtual X11 display, not a physical desktop, Wayland, or Windows test. The shortcut acceptance used Ctrl+Alt+K and Ctrl+Alt+J; earlier attempts using F8/F9 did not generate events in Xvfb, so function-key shortcuts remain unverified. Catalog reorder and removal are covered by launcher unit tests rather than this acceptance run.
