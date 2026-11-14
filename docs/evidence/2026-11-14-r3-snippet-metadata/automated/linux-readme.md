# Linux ARM64 headless checks

Final-source tests and development builds passed in the existing `xcast-linux-test:1.99.1` Linux ARM64 image (image ID `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3`). The tests ran 112 core, 35 launcher library, 43 launcher binary, and 11 server tests. Both commands reported the existing future-incompatibility warning for `proc-macro-error2 v2.0.1`.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo test --locked --offline -p xcast-core -p xcast-server -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-core -p xcast-server -p xcast-launcher
```

Outputs are in `linux-core-server-launcher-test.log` and `linux-core-server-launcher-build.log`. The core test `conflicts_preserve_same_keyword_without_stealing_registration` edits tags through `upsert_content_document` and verifies the deferred keyword and complete document remain intact. It does not separately assert a body edit.

Relevant final-source SHA-256 values:

- `Cargo.lock`: `2d4825a99c3412e95a8e89cbfe1f41ef7ace7d4cd73d4a4610ac3a1218ff1642`
- `crates/xcast-core/src/content.rs`: `dac761f9e85c0f2d39f987655216ff64da576d6fad744897692c3aadac5567b5`
- `crates/xcast-core/src/sharing.rs`: `aaa3ecbcd72044a832f7347394d4b45e98719bc766575cbaed8c0b695b276042`
- `crates/xcast-core/src/text_expansion.rs`: `4657a8adf5e7243cd60f31742956fbb6aadcf608702f969ceafb878ba13c1a3c`
- `crates/xcast-launcher/src/main.rs`: `b470b6388fd99468b00e44c853962c7c961d50f6d5648226386f49d31c780f9f`
- `crates/xcast-server/src/sharing.rs`: `09da52e5b5769f80964747b6ac5e54313f56116137c6c084bd58e07e89dbe381`

An earlier combined test including `xcast-desktop` failed at the image's missing `pango.pc` (`linux-test.log`). The desktop host is macOS native; the Linux launcher does not expose the native sharing or sync UI. These headless checks do not exercise a GUI, clipboard, Keychain, or native Windows.
