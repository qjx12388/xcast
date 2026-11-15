# Linux cursor snippet copy acceptance

Linux ARM64 container validation passed: `cargo test --locked --offline -p xcast-core -p xcast-launcher` (175 core, 36 launcher library and 60 launcher binary tests; the four additional one-test lines in the log are core subprocess checks), followed by a release launcher build. The tested binary SHA-256 is `6632f3886b4b08a4c52a0f240698171d8e622f2e6bb93b8b57675bedd2be321d`. The listed source and harness hashes match before and after the run; see `source-before.sha256`, `source-after.sha256`, and `build-test.log`.

The harness uses a private Xvfb/Openbox display, X11 clipboard and disposable SQLite profile. It verifies exact clipboard bytes: root and referenced leaf cursor markers are removed, while literal `{cursor}` argument and default values remain. Editing the child in SQLite after preparing the form leaves the prepared snapshot unchanged; a subsequent preparation uses the edit. Duplicate cursor and cursor inside a modified reference display errors and leave both the exact sentinel clipboard bytes (including its trailing newline) and usage records unchanged. Screenshots show the root form and both errors; see `acceptance.log`. The portable form has no rendered preview UI, so this evidence covers copy behavior, not a visual preview or insertion-point movement. No host clipboard or GUI was used.

Reproduce from the repository root with the existing Docker images and volumes:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-cursor-context/linux:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/cursor-snippets-linux.py /target/release/xcast-launcher"'
```

This validates the exercised Linux container workflow, not native Windows or full Raycast fidelity. The Windows gate remains open.
