# Hour powers: native engine reference

Captured offline on 2026-11-15 against installed Raycast 2.12.1.0 macOS ARM64 calculator module, en-US locale, with `../2026-11-15-r4-engine-reference/probe.cjs`. Native module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. Inputs and unmodified responses contain 73 observations covering h/hour/hours, powers -2 through 4, zero, signs, grouping, and destinations seconds, minutes and hours. Checksums are in `SHA256SUMS`.

The native engine displays `2 h ^ 1` as `7,200 s`, `2 h ^ -1` as `0.0001388889 Hz`, and `2 h ^ 2` as `4 hr²`. It displays `2 h ^ -1 to min` as `120 min`, converting the original quantity rather than the reciprocal. All 73 records are compared on normal and explicit `=` routes. Higher exponents, other destination types and general grammar remain outside this evidence. These are engine observations, not GUI or copied-value verification; the clipboard was not accessed.

All 73 cases match both routes, including the three previously excluded hour-precedence cases. Integrated macOS and Linux tests and builds passed; GUI acceptance passed 326 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 326 PNG and 388 JSON artifacts ([validation](../2026-11-15-r4-composition-followup/validation/validation.json)); native Windows remains open.
