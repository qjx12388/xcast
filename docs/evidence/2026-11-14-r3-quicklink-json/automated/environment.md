# Package and CLI verification environment

Run from the repository root. macOS ARM64 uses Rust 1.99.1 and development
binaries. The final core run includes the target-derived subtitle correction;
desktop and launcher package tests preceded that core correction, with all
three packages rebuilt and actual CLI checks rerun afterward.

```sh
cargo test --locked --offline -p xcast-core
cargo test --locked --offline -p xcast-desktop
cargo test --locked --offline -p xcast-launcher
cargo build --locked --offline -p xcast-core -p xcast-desktop -p xcast-launcher
python3 scripts/acceptance/quicklink-json-cli.py target/debug/xcast-desktop target/debug/xcast-launcher
```

Linux ARM64 uses these local images (neither has a repository digest):

- `xcast-linux-test:1.99.1`: `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3`
- `xcast-localized-acceptance-wm:local`: `sha256:538f2fb10ce8f1589c11b636e12d8f0db47e1b76a6b288051e5de4bea28efb14`

The pre-populated Cargo/Rustup volumes are local prerequisites. Tests and builds
use a separate target volume; CLI checks mount the repository and binary
read-only and create a disposable container-local profile.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo test --locked --offline -p xcast-core -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-core -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -w /work --entrypoint python3 xcast-localized-acceptance-wm:local scripts/acceptance/quicklink-json-cli.py /target/debug/xcast-launcher
```

Final Linux launcher SHA-256 values:

```text
f17abad278b07e1840108099a6066a666d10cba6c60f3ff6678e1a27cc699fee  /target/debug/xcast-launcher
04d4a572b4585194cbb08184929e87bf69c82525ea7c97b0a10c98fb8cacee87  /target/release/xcast-launcher
```
