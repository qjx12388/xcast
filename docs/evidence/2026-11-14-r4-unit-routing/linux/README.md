Linux ARM64 container verification passed: 179 core, 36 launcher library, and 62 launcher binary tests. Four additional single-test lines are core subprocess checks. The release build passed. Its binary SHA-256 is `def66035db01700658a94fd6258385bf04bcb80bcf093ebe807dcaa2e014b133`. Relevant source and manifest hashes are in [source-sha256.txt](source-sha256.txt); output is in [test-build.log](test-build.log).

The core tests exercise `1 mi to km` through calculator routing. No Linux GUI acceptance was run. Native Windows verification remains open.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
```
