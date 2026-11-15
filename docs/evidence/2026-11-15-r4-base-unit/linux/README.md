Linux ARM64 container verification passed: 201 core, 36 launcher library, and 62 launcher binary tests. Four additional single-test lines are core subprocess checks. The release build passed; its binary SHA-256 is `b75eab4fb244f6f2e9b3cce3c629b9318b8ef44c3b64f87a1dc1b8ef13b3785e`. All core source files, launcher main source, lockfile and relevant manifests were hashed [before](source-before-sha256.txt) and [after](source-after-sha256.txt); the ledgers matched. Full output is in [test-build.log](test-build.log).

The container ran Debian GNU/Linux 12 on aarch64, using rustc 1.99.1 (58cf8f9c3 2026-10-13) and cargo 1.99.1 (5f94df478 2026-08-27). Image `xcast-linux-test:1.99.1` had ID `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3`. No Linux GUI acceptance was run. Native Windows verification remains open.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
```
