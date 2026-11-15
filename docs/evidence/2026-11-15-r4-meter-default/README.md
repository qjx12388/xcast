# Meter default conversion reference

Subset of the offline Raycast 2.12.1.0 macOS arm64 calculator corpus, using `Calculator({ locale })` with no application preferences, localeProfile, OS settings or rates supplied. The 35 rows per locale cover measured meter aliases, signs, magnitudes, compound literal, parentheses, arithmetic, functions, and explicit conversions. Five locale options agree on target unit; labels and number formatting may differ. Preference and OS dependence are unverified.

Captured with `CALCULATOR_LOCALE=<locale> node docs/evidence/2026-11-15-r4-engine-reference/probe.cjs`, input from the full 157-expression reference set. Probe SHA-256: ef6120f2da6ed67f61bb827aa5f120d4c855926c0c9df99b83bb4b43eac62dd6; calculator addon SHA-256: a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11.

Scope is deliberately limited to m/meter/meters as first unit and optional cm as second; British metre aliases and other compounds remain unimplemented. This fixture records engine response descriptions. The XCast macOS GUI and macOS/Linux automated validation passed as recorded in [validation.json](validation/validation.json). Clipboard was not accessed; native copy fidelity and native Windows verification remain open.
