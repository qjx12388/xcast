# Compound alias observations

Captured offline on 2026-11-15 from the Raycast 2.12.1.0 macOS arm64 calculator engine with locale en-US using the local engine probe. These records are engine results; they do not validate GUI or clipboard behavior. `xcast.tsv` records the plain and explicit search routes after the change. All 16 sampled expressions match on both routes.

The sampled `ft²`, `ft2`, `square feet`, `ft/s`, and `feet/second` expressions participate in scalar and compound arithmetic. `km/hour` and `kilometers/hour` literals display as `km/h`; a derived `10 km / 2 h` result displays `km/hour`. Previously captured `per hour` conversions retain `km/hour`. The earlier compound-addition corpus improves from 55/64 to 63/64, with its malformed trailing-plus expression still unsupported; the formatter corpus improves from 49/62 to 61/62, with ordinary `0.0000001 m * 1` formatting still different. These finite observations do not establish general dimensional grammar parity.
