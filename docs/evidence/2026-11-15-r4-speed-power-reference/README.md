# Speed power reference

Captured with `node docs/evidence/2026-11-15-r4-engine-reference/probe.cjs < inputs.txt > native.jsonl` against the installed Raycast 2.12.1.0 native calculator module on macOS arm64, en-US. Module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. These are engine observations, not GUI validation. The inputs include supported and unsupported controls.

Thirteen selected controls match both routes; the remaining reference corpus is not claimed. Integrated macOS and Linux tests and builds passed; macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](../2026-11-15-r4-typed-power-arithmetic/validation/validation.json)); native Windows remains open.
