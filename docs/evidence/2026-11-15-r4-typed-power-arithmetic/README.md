# Typed dimensional power arithmetic

Captured offline 2026-11-15 against the installed Raycast 2.12.1.0 macOS ARM64 calculator module, en-US locale, with `../2026-11-15-r4-engine-reference/probe.cjs`. Module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. Inputs and unmodified results are checksummed in `SHA256SUMS`.

All 29 records match on plain and explicit `=` routes. The tested cases cover powered multiplication, area addition, mixed-scale conversions, terminal plus, dimensionless powered ratios, mismatched units, zero division and power bounds. Area addition is deliberately bounded, and this evidence does not establish arbitrary dimensional grammar or output parity. Engine observations do not establish GUI or copied-value behavior; no clipboard was accessed.

Integrated macOS and Linux tests and builds passed; macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](validation/validation.json)); native Windows remains open.
