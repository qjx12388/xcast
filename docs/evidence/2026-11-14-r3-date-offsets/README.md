# Date and time offsets acceptance

The final Linux ARM64 release launcher passed isolated Xvfb/Openbox GUI acceptance with a private profile and X11 clipboard, using `TZ=UTC`. The launcher SHA-256 was `9d14d95f2b71e5e75b7f75e891c9a2981252b3d9a6995a2e2f0762f3bc18e338`; the acceptance script SHA-256 was `991cc1e24ace08dd4b5c449f7a39b3b803e07a5c5b8878f002519d4c2015c712`.

The GUI checks exercised a referenced child offset under a modifier, a literal offset token in an argument default, and preservation of the saved parent template. They checked sequential month/year offsets, multiple time terms, an unquoted day offset, and an unsupported attribute preserved literally. Cancellation and malformed, duplicate, over-limit, or unclosed quoted offsets preserved clipboard and usage. An unsupported nested attribute containing `{clipboard}`, and a separate clipboard placeholder, were rejected without copying or recording usage. Screenshots show the argument form and error messages. Expected clock results include every second between activation and copy, to allow for clock ticks. The GUI run did not exercise a month-end boundary; core fixtures cover month-end clamping.

The implementation uses sequential wall-clock arithmetic for signed `m`, `h`, `d`, `M`, and `y` terms, with at most 32 terms and magnitudes no greater than 1,000,000. Unsupported attributes without nested braces remain literal; unsupported nested date attributes fail before context is accessed.

Final Linux tests passed: 146 core, 36 launcher library, and 51 launcher binary tests; the release build passed. Final macOS tests passed: 145 core with all features (126 default), 30 launcher library, 51 launcher binary, and 324 desktop tests; the release builds passed. The final results are in `automated/final-*` and `automated/desktop-final-*`; earlier intermediate runs and lock errors are retained for context.

```sh
docker run --rm -v "$PWD:/work:ro" -v xcast-linux-target:/target:ro -v "$PWD/docs/evidence/2026-11-14-r3-date-offsets/automated:/evidence" -w /work -e EVIDENCE=/evidence --entrypoint sh xcast-localized-acceptance-wm:local -c 'sha256sum /target/release/xcast-launcher; xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" sh -c "openbox >/tmp/openbox.log 2>&1 & python3 -u scripts/acceptance/date-offsets-linux.py /target/release/xcast-launcher"' > docs/evidence/2026-11-14-r3-date-offsets/automated/linux-acceptance.log 2>&1
```

This does not establish native Raycast equivalence, DST or timezone behavior, locale or custom format parity, `{day}` or `{datetime}` support, native macOS GUI or keyword insertion, or native Windows behavior. The Windows validation gate remains open.
