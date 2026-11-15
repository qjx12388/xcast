Linux ARM64 container verification passed: 189 core, 36 launcher library, and 62 launcher binary tests. Four additional single-test lines are core subprocess checks. The release build passed. Its binary SHA-256 is `ff6a91542b2938c36d0df4c13e147936e9496b4312f71e68a8d70a7356b8eb76`. Source, manifest and acceptance script hashes are in [source-sha256.txt](source-sha256.txt); output is in [test-build.log](test-build.log).

No Linux GUI acceptance was run. Native Windows verification remains open.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target --entrypoint sh xcast-linux-test:1.99.1 -c 'mkdir -p /tmp/cargo; ln -s /usr/local/cargo/registry /tmp/cargo/registry; export CARGO_HOME=/tmp/cargo; cargo test --locked --offline -p xcast-core -p xcast-launcher && cargo build --release --locked --offline -p xcast-launcher && sha256sum /target/release/xcast-launcher'
```

The source fingerprints above were captured with the initial macOS acceptance
harness. After these Linux checks, only that harness's cleanup changed to stop
owned process groups before deleting temporary icon data. The final harness hash
is in [final-harness-sha256.txt](final-harness-sha256.txt). Product source and
Linux build inputs did not change.
