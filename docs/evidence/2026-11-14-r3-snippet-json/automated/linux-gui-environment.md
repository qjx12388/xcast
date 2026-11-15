# Isolated Linux snippet JSON acceptance

Run from the repository root. The final run used these local Docker image IDs (neither image has a repository digest):

- `xcast-linux-test:1.99.1`: `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3`
- `xcast-localized-acceptance-wm:local`: `sha256:538f2fb10ce8f1589c11b636e12d8f0db47e1b76a6b288051e5de4bea28efb14`

Build the release launcher offline using the pre-populated Cargo and Rustup volumes:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target \
  -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup \
  -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 \
  cargo build --release --locked --offline -p xcast-launcher \
  > docs/evidence/2026-11-14-r3-snippet-json/automated/linux-gui-build.log 2>&1
```

Run under a disposable D-Bus session, Xvfb display and Openbox window manager:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro \
  -v "$PWD/docs/evidence/2026-11-14-r3-snippet-json/automated:/evidence" \
  -w /work -e XCAST_SNIPPET_JSON_EVIDENCE=/evidence \
  --entrypoint sh xcast-localized-acceptance-wm:local \
  -c 'dbus-run-session -- xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/snippet-json-linux.py /target/release/xcast-launcher"' \
  > docs/evidence/2026-11-14-r3-snippet-json/automated/linux-gui-run.log 2>&1
```

The repository and built binary are read-only in the GUI container; only the evidence directory is mounted writable. The script creates a temporary profile, synthetic fixtures and a small D-Bus portal stub. The stub supplies selected paths, so **native chooser appearance and interaction were not tested**. Review, cancellation, keyboard confirmation, import, restart, search and export were exercised in XCast itself. The visual evidence shows the fixture heart as a monochrome glyph.

The final binary SHA-256 was `651913f3e0145bba7b35e68b46d4fbc393be4827efa6854245868d918cf02635`; the launcher source hash recorded before and checked after the run was `efd37ebc7eb7e74f9215de0b6528f0ba2d2e857be42c81e8c9995e48cc82e75a`. See `linux-gui-result.json`, logs and screenshots for results. Image IDs and pre-populated volumes are local prerequisites; rebuilding images or dependencies may produce a different binary.
