# Linux ARM64 acceptance

On 2026-11-14 the final release launcher was built in the local ARM64 Linux
container and tested under virtual X11 with software graphics. Its SHA-256 was
`2b4ccf2d70ff710fe0ec227850539349c8f1a55cf3596dd84de147be19a04298`.

Build:

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target -v xcast-linux-cargo:/usr/local/cargo -v xcast-linux-rustup:/usr/local/rustup -w /work -e CARGO_TARGET_DIR=/target xcast-linux-test:1.99.1 cargo build --release --locked --offline -p xcast-launcher
```

Acceptance (with an isolated loopback AI fixture):

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v /tmp/xcast-emoji-ai-linux-evidence:/evidence -w /work -e XCAST_EMOJI_AI_SCREENSHOT=/evidence/transition.png -e XCAST_EMOJI_AI_CATEGORY_BEFORE=/evidence/category-before.png -e XCAST_EMOJI_AI_CATEGORY_AFTER=/evidence/category-after.png --entrypoint sh xcast-localized-acceptance:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" python3 -u scripts/acceptance/emoji-ai-linux.py /target/release/xcast-launcher'
```

The [captured output](acceptance.log) passed opt-in, local and AI results,
refresh and retry, stale cancellation, duplicate provenance, exact copying,
skin tone and keyword persistence checks. The category test also verifies no
extra request and copies both AI items in order after changing category. The
[before](category-before.png) and [after](category-after.png) screenshots show
local result counts changing from 31 to 2 while the fixture's 👍 and 🚀 AI
results remain ordered. The [transition capture](transition.png) shows another
fixture state. These are XCast observations, not Raycast model equivalence.

Physical GPUs, Wayland, native IME, short displays and native Windows remain
unverified by this run.
