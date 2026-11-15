# Linux Quicklink selection acceptance

Linux ARM64 container validation passed: `cargo test --locked --offline -p xcast-core -p xcast-launcher` (176 core, 36 launcher library and 61 launcher binary tests; four additional one-test lines are core subprocess checks), followed by a release launcher build. The tested binary SHA-256 is `5bb47495ea588a97658397b406a249e38fe9a5c078d1a1d21f7b29dfda011e40`. The source and harness hashes match before and after the run; see `source-before.sha256`, `source-after.sha256`, and `build-test.log`.

The harness uses a private Xvfb/Openbox display, a disposable SQLite profile and a stub `xdg-open`. It verifies that a selection-only form rejects an empty value, and that the literal multiline value `a&b\n{date}` opens exactly `https://example.test/?q=a%26b%0A%7Bdate%7D`. It also checks keyboard navigation, root and referenced selection, the prepared snapshot, unsupported clipboard errors and cancellation without opening a URL or recording usage. Screenshots and `acceptance.log` capture the passing run. No host GUI or clipboard was used.

An initial run exposed a missing newline: it opened `https://example.test/?q=a%26b%7Bdate%7D`. The key handler was corrected and the final run passed. The initial failing log was overwritten and is not available.

Reproduce from the repository root with the existing Docker images and volumes:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-quicklink-selection/linux:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/quicklink-selection-linux.py /target/release/xcast-launcher"'
```

This validates the exercised Linux container workflow. Selection is supplied explicitly in the form; native OS selection capture is not implemented. Native Windows validation remains open.
