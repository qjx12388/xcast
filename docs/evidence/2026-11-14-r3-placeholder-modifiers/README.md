# Placeholder modifier acceptance

The Linux ARM64 release launcher passed isolated GUI acceptance under Xvfb/Openbox. Its SHA-256 is `c67cab8e9f91a8cc7fb071f58083dd881adfee2a8e0452db74e8ca08c680d373`; the acceptance script SHA-256 is `0af2e3653caf75c4a1fd01d26311978bb5df1d5b3fd4aac2544538448e5f9f20`. The acceptance log records all checks passing; its final X connection message occurs during Xvfb teardown. Final Linux tests passed (139 core, 36 launcher library, 47 launcher binary); final macOS tests passed (138 core, 321 desktop, 30 launcher library, 47 launcher binary). See `linux-final-test.log`, `macos-core-launcher-final-test.log` and `macos-desktop-test.log` in `automated/`. The final macOS development build of all three packages and Linux release launcher build passed (`macos-build.log`, `linux-final-build.log`). The final Linux rebuild after test-only additions produced a different hash and passed the acceptance rerun; the earlier run is retained as `linux-acceptance-initial.log`.

The test uses a disposable profile and X11 clipboard, with a stub `xdg-open` recording exact arguments and simulating failure or success. It checks snippet modifier chains, literal token-like input, defaults and options, date and UUID transforms, and exact output. For Quicklinks it checks different modifiers on repeated arguments, automatic and explicit percent encoding, raw output, failed opener retention, successful retry, one usage record and unchanged templates. Cancel, unknown and malformed suffixes, and a modified clipboard placeholder leave clipboard, opener calls and usage unchanged. Screenshots show the snippet form, failed opener with retained input and unsupported clipboard error.

```sh
mkdir -p docs/evidence/2026-11-14-r3-placeholder-modifiers/automated
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-placeholder-modifiers/automated:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/placeholder-modifiers-linux.py /target/release/xcast-launcher"' > docs/evidence/2026-11-14-r3-placeholder-modifiers/automated/linux-acceptance.log 2>&1
```

Modifier chains have a 1 MiB input and intermediate-result cap; ordinary copies without modifiers remain unchanged, and the existing final keyword expansion bound remains. This GUI run uses software graphics and does not verify Wayland, physical GPUs, native IME, native Windows, native macOS GUI or keyword insertion, or a real browser. It did not use the host GUI, clipboard or Keychain. The Windows validation gate remains open. These checks establish XCast behavior; [reference.md](reference.md) records Raycast documentation and unspecified behavior.

The independent [source review](source-review.md) found no actionable issue in
the final shared renderer and wrapper changes. The parent inspected all three
GUI screenshots. `source-sha256.txt` identifies the source and documentation;
`artifact-sha256.txt` records built binaries; `evidence-sha256.txt` covers this
evidence directory except itself. No development tag or release was created.

Text logs are normalized to LF with trailing whitespace removed for version control.
