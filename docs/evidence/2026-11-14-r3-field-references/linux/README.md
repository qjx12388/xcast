# Linux Quicklink reference acceptance

In the Linux ARM64 `xcast-linux-test:1.99.1` image, rustc 1.99.1 and Cargo 1.99.1 passed `cargo test --locked --offline -p xcast-core -p xcast-launcher` (169 core, 36 launcher library, 57 launcher binary tests), followed by `cargo build --release --locked --offline -p xcast-launcher`. Four additional one-test lines are subprocess checks within the core suite. The release binary SHA-256 is `0047202757ef43f4b589118e9c399ce7682f0464319c992eb659234b5810ae8b`. The source/data/script/lockfile hashes in `source-before.sha256` and `source-after.sha256` match. Full output is in `build-test.log` and `acceptance.log`.

The `xcast-localized-acceptance-wm:local` Xvfb/Openbox run used temporary app data and a stub `xdg-open`; no browser or host clipboard was accessed. It checked URL encoding of Unicode and special characters, a shared argument and UTC date within a referenced child, reference modifiers and `raw`, a prepared snapshot after editing the child, unchanged saved target, cancellation, missing and nested references, unsupported clipboard and argument limit errors. It created a Quicklink with spaced reference/date attributes, verified a missing reference saves but fails on execution, and checked non-HTTP scheme rejection. Screenshots include the argument form, clipboard error, editor and invalid scheme. Clipboard and scheme screenshots were inspected and show the expected errors.

Reproduction (from the repository root, with the existing Docker images and volumes):

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher'
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-field-references/linux:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/quicklink-references-linux.py /target/release/xcast-launcher"'
```

These checks establish XCast behavior on this Linux container, not Raycast equivalence or native Windows behavior. Windows verification remains open.
