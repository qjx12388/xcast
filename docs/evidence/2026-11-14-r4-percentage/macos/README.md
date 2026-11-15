# macOS verification

183 core tests with all features and 339 serialized desktop tests passed. Core
and desktop release builds passed. Existing compiler warnings remain in the
logs. These commands ran against the source identified in
[source-sha256.txt](source-sha256.txt); the release executable is identified in
[binary-sha256.txt](binary-sha256.txt).

```sh
cargo test --locked -p xcast-core --all-features
cargo test --locked -p xcast-desktop -- --test-threads=1
cargo build --release --locked -p xcast-core -p xcast-desktop
```

The core count includes a small number of subprocess locale/time-zone checks
whose individual single-test summaries also appear in the log. The desktop
suite runs serially to avoid the known parallel OAuth timing interference.
