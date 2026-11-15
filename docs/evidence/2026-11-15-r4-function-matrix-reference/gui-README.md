# GUI function reference

Captured 2026-11-15 with Raycast 2.12.1.0, PID 887, using the existing `../2026-11-15-r4-fidelity-reference/ax-helper.swift` compiled locally. `gui-capture.py` set each query, waited 0.8 seconds, verified the AX text field, and retained all helper output in `gui-raw.jsonl`. Root Search was initially unavailable; the capture requested application activation once. All 13 queries were verified and Root Search was cleared in the finally block. No result was activated, and no clipboard or preferences were accessed. This is a direct wrapper capture, not an REA capture or an independently bound executable identity; AX output is limited to the helper's selected roles.

| Query | Calculator category | Display |
| --- | --- | --- |
| `tan(1)` | Tangent | `1.5574077247` |
| `asin(1)` | Expression | `1.5707963268 rad` |
| `acos(1)` | Expression | `0 rad` |
| `atan(1)` | Expression | `0.7853981634 rad` |
| `sinh(1)` | Expression | `1.1752011936` |
| `asinh(1)` | Expression | `0.881373587` |
| `exp(1)` | Expression | `2.7182818285` |
| `log2(8)` | Expression | `3` |
| `cbrt(-8)` | Expression | `-2` |
| `e+0` | Sum | `2.7182818285` |
| `tau+0` | Sum | `6.2831853072` |
| `phi+0` | Sum | `1.6180339887` |
| `π+0` | Sum | `3.1415926536` |
