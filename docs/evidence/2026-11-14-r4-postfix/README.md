# R4 postfix and mixed percentages — partial parity

Root Search and the opt-in AI calculate tool now share the bounded exact parser
for numeric percentage phrases as well as money/split expressions. Local use is
account-free and offline. The extension process/permission boundary is unchanged.

The [Raycast macOS 2.12.1.0 reference](../2026-11-14-r4-postfix-reference/README.md)
contains 71 displayed observations across three successful read-only captures,
including repeated inputs. It preserves one unsuccessful attempt separately.
These observations establish this corpus, not every expression or platform.
Native Raycast copied values remain unverified.

| Query | XCast result |
| --- | --- |
| `200+10%` | `220` |
| `200+10%*2` | `200.2` |
| `(200+10%)*2` | `440` |
| `200+10%+10%` | `242` |
| `100+10%-2` | `108` |
| `10 % -3` | `-2.9` |
| `10%2` | `0` |
| `(10%)` | `10%` |
| `10%/2` | `5%` |
| `10%*2%` | `0.2%` |
| `10%/2%` | `5` |
| `10%+2%` | `12%` |
| `$200+10%` | `$220.00` |
| `10% of 2+3` | `0.5` |
| `200+10% of 80` | `17,600` |
| `200+10% off 80` | `272` |
| `2*10% off $80` | `0.25%` |
| `(2*10)% off 60` | `48` |
| `2/10% off 60` | `33.3333333333%` |
| `200+10% vat in 80` | `207.2727272727` |

The parser carries percentage and monetary result types. Direct rates on the
right of addition/subtraction are relative to a numeric amount; two percentage
values add/subtract as percentages. Multiplication/division retain the measured
percentage types. Parentheses preserve result types. Postfix `%` binds above
integer powers; a following numeric/grouped operand remains binary remainder.
A following sign instead starts addition/subtraction. Repeating `%` preserves a
percentage. Bare signed/unsigned `10%`, including explicit `=10%`, stays available
for application search rather than becoming a calculator result.

`of` consumes the whole left result and whole right amount. Direct percentage
`off`/tip/VAT/decrease phrases bind above addition and consume the right amount.
A computed numeric expression followed by `off` becomes the observed percent
ratio. This covers the earlier mixed-discount anomaly without an input-specific
rewrite. The old literal-only numeric percentage helper was deleted. Ordinary
arithmetic and ratio routing remain separate; `1/8` and `2^3^2` are still known
ordinary-arithmetic differences, next in the roadmap.

Exact rational intermediates and prior work limits remain: 512 UTF-8 bytes,
256 tokens, depth 32, 4096-bit numerators/denominators, bounded decimal exponents
and prechecked integer powers. Undefined VAT, zero divisors, mixed currencies
and unsupported monetary dimensions fail. Numeric percentage output checks the
finite floating-point range, then rounds the exact result once to 10 decimal
places (half away from zero), strips fractional zeros and groups with ICU en-US.
This matches the sampled repeating decimals. Magnitudes below `1e-9` retain the
prior floating-point formatter; broader precision and locale rules remain open.
Currency rounding and standalone numeric split formatting are unchanged.

Tests cover search priority/fallback/zero limits, explicit history persistence,
AI permission gates and formatted result strings. Read-only review caught a
currency marker from a percentage ratio contaminating later numeric output;
formatting now respects the final monetary type, with a regression case.

| Platform | Verification |
| --- | --- |
| macOS ARM64 | 192 core tests with all features, core build, 339 desktop tests and release build passed; 40 native calculator cases plus application-search guards passed; details in [macOS evidence](macos/README.md) |
| Linux ARM64 container | 190 core, 36 launcher library and 62 launcher binary tests and release build passed; [Linux evidence](linux/README.md) |
| Windows | Native verification remains open by explicit user choice after GitHub Actions billing restrictions |

[Source and macOS binary fingerprints](source-state.json) bind this evidence to
the changed source after the previous delivered commit. Platform folders retain
logs, commands and binary fingerprints; SHA256SUMS covers the evidence files.
No Linux GUI or native copied-output acceptance was run. Native Windows,
uncaptured mixed grammar, arbitrary precision, locale, currency rates, richer
math/units, dates and online answers remain open. This does not close R4 or
claim full Raycast parity.
