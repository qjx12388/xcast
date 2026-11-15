# Linux ARM64 package and CLI checks

The existing `xcast-linux-test:1.99.1` image was `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3` (ARM64). The tests passed: 118 core, 35 launcher library and 43 launcher binary. The development build passed. Cargo reported the existing future-incompatibility warning for `proc-macro-error2 v2.0.1`.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo test --locked --offline -p xcast-core -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-core -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -w /work --entrypoint python3 xcast-localized-acceptance-wm:local docs/evidence/2026-11-14-r3-snippet-json/automated/cli-interchange.py /target/debug/xcast-launcher
```

The CLI container image was `sha256:538f2fb10ce8f1589c11b636e12d8f0db47e1b76a6b288051e5de4bea28efb14` (ARM64). All nine CLI checks passed using a temporary profile. Outputs are in `launcher-linux-test.log`, `launcher-linux-build.log`, and `launcher-linux-cli.log`. These checks did not use the host GUI or clipboard.

Final `crates/xcast-launcher/src/main.rs` SHA-256: `efd37ebc7eb7e74f9215de0b6528f0ba2d2e857be42c81e8c9995e48cc82e75a`. Linux development launcher binary SHA-256: `dce88a971f0436217a41098dfb76dc9802f9b1a084e31a0f6467d21eb6b82e98`. macOS development launcher binary SHA-256: `b4f56d659d580c5524350f12a7306257421b92f4d0813dcf72874b95bb4bd437`.
