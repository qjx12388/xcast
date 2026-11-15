Linux ARM64 container verification passed: 192 core, 36 launcher library, and 62 launcher binary tests. Four additional single-test lines are core subprocess checks. The release build passed. Its binary SHA-256 is `648483d73b28a87ed81c9c79b8e0e57fb94b50c411a4013fe50346ddf56c2c50`. Source, manifest and acceptance script hashes are in [source-sha256.txt](source-sha256.txt); output is in [test-build.log](test-build.log). The search source hash was unchanged from immediately before the run.

No Linux GUI acceptance was run. Native Windows verification remains open.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
```
