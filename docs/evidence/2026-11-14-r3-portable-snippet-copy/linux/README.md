# Linux ARM64 portable snippet copy

The isolated X11 acceptance and `xcast-launcher` package tests passed. The launcher release binary SHA-256 is `34427c63e55fd7f87a32912fc284052e7089c8919b84ce95df4ff991f3ba2d9d`. The package test ran 35 library and 43 binary tests; release build passed. Cargo reported the existing future-incompatibility warning for `proc-macro-error2 v2.0.1`.

Relevant source SHA-256 values at the run:

- `crates/xcast-launcher/src/main.rs`: `25008311fc0b421f82db36ea5c5618fe4232b48b3efc6ba159fb16ec89000c8d`
- `crates/xcast-launcher/src/snippet.rs`: `3ae99de225bbbfeb0d145f9e2732c5de134dd1b6bb23d2ad2a6f7edac01ae5ae`
- `crates/xcast-core/src/arguments.rs`: `49057e27b7e493e2c797eb696db938c0b2ebbfc4e9b5e3b1de072886132fd31a`
- `Cargo.lock`: `2d4825a99c3412e95a8e89cbfe1f41ef7ace7d4cd73d4a4610ac3a1218ff1642`
- `acceptance.py`: `652dcf322f1cc1da4591617da3f23876ff15e1ba7864f78a37568eef5698a4d3`

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo test --locked --offline -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
mkdir -p /tmp/xcast-r3-linux
set -o pipefail
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-r3-linux:/evidence -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u docs/evidence/2026-11-14-r3-portable-snippet-copy/linux/acceptance.py /target/release/xcast-launcher"' | tee /tmp/xcast-r3-linux/acceptance.log
```

The GUI test verifies a required argument, repeated named argument, default, Tab and Shift+Tab, Enter and Ctrl+Enter, cancel and reopening, and a second instance activating the prompt while retaining input focus. It checks literal insertion of `{clipboard}`, date and time expansion presence, UUID format, a 20,000-character plain copy, and no clipboard or usage change for required-field failure, malformed syntax, and an original unsupported `{clipboard}` token. The screenshot fixtures and clipboard contents are synthetic; the temporary profile and X11 clipboard are isolated in the container. No host clipboard or macOS GUI is used.

The acceptance script does not assert that stored database templates remain unchanged. `package-test.log` and `release-build.log` capture the final-source test and release build. The refreshed prompt screenshot shows Tab / Shift+Tab, Enter Copy, and Esc Cancel in the footer.

This covers Linux ARM64 under Xvfb/Openbox with software graphics, not physical GPUs, Wayland, native IME, short displays, or native Windows. Original clipboard placeholder expansion remains unsupported; the Windows native verification gate remains open.
