# Linux textual quarter validation

Validated on Linux ARM64 in the existing `xcast-linux-test:1.99.1` Docker image with private profile directories, Xvfb, Openbox and an isolated X11 clipboard. The host GUI and clipboard were not used. Rust and Cargo versions are at the start of `build-test.log`.

The read-only source mount used persistent Cargo, Rustup and target volumes. A temporary Cargo configuration pointed at the existing registry cache; missing entries were populated from official crates.io before the offline run (`cache-fetch.log`). Final commands were:

```sh
cargo test --locked --offline -p xcast-core -p xcast-launcher
cargo build --release --locked --offline -p xcast-launcher
python3 scripts/acceptance/linux-installer.py
```

Core passed 161 tests; launcher passed 36 library and 52 binary tests. The release build and installer recovery/notice checks passed. `source-before.sha256` and `source-after.sha256` match for the recorded runtime sources, quarter data, generator, acceptance harness and lockfile; packaging/docs are outside that comparison. Final parent manifests also record the finished packaging changes.

Each locale run executed `scripts/acceptance/date-quarters-linux.py /target/release/xcast-launcher` with its own `ACCEPTANCE_LOCALE` and `EVIDENCE` directory inside Xvfb/Openbox. All runs used `TZ=UTC`, `LC_ALL=C.UTF-8`, and `LANGUAGE` as recorded in their logs (`C` intentionally exercises the `en-US` fallback). The UI remains English; the language override selects the formatter locale. Each run passed all four textual widths, reference/modifier rendering, literal arguments/defaults, both offset attribute orders, quoted literals, saved-template preservation, cancellation and invalid-width clipboard/usage preservation. Each includes argument-form and invalid-quarter screenshots.

The tested binary SHA-256, recorded at the start of each locale log, is `4786104b0032653a1ca4b0c52c76b6787204ee741fa28598f128856dc3e89d7a`. All final commands exited successfully. The French log includes an X server shutdown message after its PASS lines; it is teardown output.

These tests establish XCast's scoped Linux behavior. They do not establish native Raycast equivalence, native Windows behavior, native macOS insertion, Wayland, hardware input or assistive-technology acceptance. The Windows gate remains open by user choice.
