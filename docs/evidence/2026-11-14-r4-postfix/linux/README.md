Linux ARM64 container verification passed: 190 core, 36 launcher library, and 62 launcher binary tests. Four additional single-test lines are core subprocess checks. The release build passed. Its binary SHA-256 is `994f3696962de047f7c3c73314f64cafbc5e6abc3db07fa5e3fe6a2311c1404d`. Source, manifest and acceptance script hashes are in [source-sha256.txt](source-sha256.txt); output is in [test-build.log](test-build.log).

No Linux GUI or native copy acceptance was run. Native Windows verification remains open.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
```
