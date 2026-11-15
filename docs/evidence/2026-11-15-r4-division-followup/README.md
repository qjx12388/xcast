# Continuous division and time powers

Thirty observations captured 2026-11-15 from installed Raycast 2.12.1.0 macOS ARM64, locale en-US, with the local `../2026-11-15-r4-engine-reference/probe.cjs`, without GUI, clipboard, or network. Native calculator module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`.

Nineteen of 20 observations match on the ordinary and `=` calculator routes. The cases cover continuous same-unit and mixed-unit division, grouped operands, division by time and higher time exponents. A completed dimensionless ratio divided by an ungrouped single quantity follows native's unit-bearing result, whereas grouping the third quantity changes the result. The grouped third operand `2 m² / 3 m² / (4 m²)` remains excluded. A second ten-case control set matches five cases and deliberately rejects five unsupported hour, compound-unit, grouped, or mixed-operation forms. This fixture does not establish complete dimensional grammar.

The six excluded controls remain open. Integrated macOS and Linux tests and builds passed; macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](../2026-11-15-r4-typed-power-arithmetic/validation/validation.json)); native Windows remains open.
