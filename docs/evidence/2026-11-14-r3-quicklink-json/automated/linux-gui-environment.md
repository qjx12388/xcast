# Isolated Linux Quicklink JSON acceptance

The final run used release binary SHA-256 `04d4a572b4585194cbb08184929e87bf69c82525ea7c97b0a10c98fb8cacee87` and launcher source SHA-256 `d586243b0774f04236539a748810cee2230b0900bab31cae5f1ff66c5da24bba`. The local images have no repository digest: `xcast-linux-test:1.99.1` has image ID `sha256:ad06c8853e7e5e6e20c57fd43440eba0f39b6d259741ff697a4e55ffac0eb0d3`, and `xcast-localized-acceptance-wm:local` has ID `sha256:538f2fb10ce8f1589c11b636e12d8f0db47e1b76a6b288051e5de4bea28efb14`.

From the repository root, build with pre-populated offline Cargo and Rustup volumes:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target \
  -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup \
  -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 \
  cargo build --release --locked --offline -p xcast-launcher
```

Run the acceptance with the repository and binary mounted read-only and the evidence directory writable:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro \
  -v "$PWD/docs/evidence/2026-11-14-r3-quicklink-json/automated:/evidence" \
  -w /work -e XCAST_QUICKLINK_JSON_EVIDENCE=/evidence \
  --entrypoint sh xcast-localized-acceptance-wm:local \
  -c 'dbus-run-session -- xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/quicklink-json-linux.py /target/release/xcast-launcher"' \
  > docs/evidence/2026-11-14-r3-quicklink-json/automated/linux-gui-run.log 2>&1
```

The script uses a temporary profile and synthetic fixtures. Its disposable D-Bus portal supplies file paths; **native file chooser appearance and interaction were not tested**. XCast's review, keyboard cancel and confirmation, import, restart, search and export ran in a real X11 window. No links were opened. The screenshot review shows all fixture fields, including Unicode, and the duplicate-skipping status and tagged-export error are visible. See `linux-gui-result.json`, the run log and screenshots for evidence.
