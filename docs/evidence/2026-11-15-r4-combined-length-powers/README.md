# Combined length-power reference

Nineteen observations captured 2026-11-15 from installed Raycast 2.12.1.0 macOS ARM64, locale en-US, using `../2026-11-15-r4-engine-reference/probe.cjs` without GUI, clipboard, or network. Native calculator module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. Full responses and inputs are retained in order.

The fixture checks both normal and `=` search routes: 17 of 19 observations match. Two are explicitly excluded: `2 m² / 3 m² / 4 m²` (continuous division) and `1 m³ / (1 s * 1 s * 1 s * 1 s)` (fourth-power time rendering). Coverage includes area and volume factors, cm² and ft², mixed labels, negative coefficients, denominator powers, and multi-digit superscripts; it does not establish complete dimensional grammar.

The earlier six-case precision fixture now matches 6/6, including `m⁹`; integrated macOS and Linux tests and builds passed; GUI acceptance passed 326 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 326 PNG and 388 JSON artifacts ([validation](../2026-11-15-r4-composition-followup/validation/validation.json)). Native Windows verification remains open.
