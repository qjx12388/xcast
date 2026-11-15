# Quicklink argument acceptance

The Linux ARM64 release launcher passed isolated GUI acceptance under Xvfb/Openbox. Its SHA-256 is `e1e9c5cf8255c9f680445dd15d723945beced5f9d9b2bc203fae8155b0d11307`. Linux package tests passed: 133 core, 36 launcher library and 45 launcher binary tests; the release build passed. See `automated/linux-test.log` and `automated/linux-build.log`.

macOS package tests passed: 132 core, 319 desktop, 30 launcher library and 45 launcher binary tests. The development build of all three packages passed; existing compiler warnings are retained in the logs. These checks did not invoke the host GUI, clipboard or Keychain.

```sh
cargo test --locked -p xcast-core -p xcast-desktop -p xcast-launcher
cargo build --locked -p xcast-core -p xcast-desktop -p xcast-launcher
```

See `automated/macos-test.log` and `automated/macos-build.log`. `SOURCE_SHA256SUMS` hashes reviewed source and the acceptance script; `ARTIFACT_SHA256SUMS` records macOS development binaries and the Linux release binary. `SHA256SUMS` hashes the retained evidence.

The test uses a disposable profile and a stub `xdg-open` that records its exact NUL-delimited arguments and simulates failure or success. No browser, network, host clipboard or host GUI is used. It checks required-field validation, repeated named input, component encoding of reserved characters, percent signs and token-like text, and a Unicode default. A failed open retains the fields and does not record usage; retry sends the same encoded URL, records one use and leaves the stored template unchanged. Cancel, four distinct arguments, malformed syntax, an invalid literal URL and unsupported Open With each cause no open or usage change. Screenshots show the form, required error, opener error with retained input and unsupported application error.

```sh
mkdir -p docs/evidence/2026-11-14-r3-quicklink-arguments/automated
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-quicklink-arguments/automated:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/quicklink-arguments-linux.py /target/release/xcast-launcher"' > docs/evidence/2026-11-14-r3-quicklink-arguments/automated/linux-acceptance.log 2>&1
```

SHA-256 at acceptance:

- `scripts/acceptance/quicklink-arguments-linux.py`: `4970a5db35c3b1481cd6345d460a0346c311e0c3bb0d1e7211f79a8c5794eebf`
- `automated/linux-acceptance.log`: `9859b6a717d22142371d2438d5ec3dbb2cabe7f58b06ee0e00cf9ebbf8a2f175`
- `automated/launcher.log`: `5b5a14a9c5cc1dca0763c0632b05eafafa8d9ac7ed3fb81c6f223a48ef6402c6`
- `automated/arguments.png`: `8021f9aa3250770d9d38aad2a8d8ad5f5ac3a0611bd5e8ec8d9b879a78d287f5`
- `automated/required.png`: `5e7e11d6bd3981b97a2848e6bb4129938c64cb398468105bb306304e3434bbca`
- `automated/open-failed.png`: `cedf742dada7c182370339245515466cbe51adc3d564c0b5c386003953699f0b`
- `automated/unsupported-application.png`: `53d0aee12251f98c166e1d15c7009ee203895e5d62fe430b02fc4ea327c4d478`

This run covers Linux ARM64 with software graphics, not Wayland, native IME, physical GPUs or native Windows. Native macOS GUI acceptance was not run. The Windows validation gate remains open. The tests establish XCast behavior; [reference.md](reference.md) documents the available Raycast reference separately.
