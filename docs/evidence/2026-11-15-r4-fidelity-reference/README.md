# Raycast calculator fidelity reference

Captured 2026-11-15 on macOS arm64 with Raycast 2.12.1.0 (executable SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`), locale en-US. GUI captures used a PID-aware accessibility helper selecting Raycast PID 887. The wrapper set and verified each exact query, waited 0.8 seconds, read filtered static text, and cleared Root Search; it sometimes requested Raycast activation when Root Search was unavailable. No result was activated. Clipboard behavior and GUI locale differences were not observed.

REA captured wrapper output, not an atomic binding to the Raycast executable or the raw accessibility tree. Display and category are observed static text; “No match observed” means no Calculator row was observed, not proof of a general boundary. The units-bases capture exited 1 after 41 verified queries when `sum(-274C,0C)` could not be verified; it cleared Root Search, and follow-up captured that and the remaining cases. Other captures exited 0. See the JSON for process sampling and other capture limitations.

The engine captures invoke the installed native calculator binding directly, outside the GUI. Their descriptions and errors are engine observations and do not independently establish GUI behavior. Full responses, including numeric results and metadata, are in the JSON.

## Functions

Evidence: `ev_8518549cd10be71c71d1b6eb6fb3dbef40fb68387823c12cb2024146df227483`; script: `functions-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `floor(9007199254740991)` | Floor | `9.0071992547P` |
| `floor(9007199254740992)` | Floor | `9.0071992547P` |
| `floor(9007199254740993)` | Floor | `9.0071992547P` |
| `floor(9007199254740993)-9007199254740993` | Floor | `-3` |
| `floor(9007199254740995)-9007199254740995` | Floor | `5` |
| `ceil(9007199254740993)-9007199254740993` | Ceiling | `-3` |
| `floor(999999999999999.9)-999999999999999` | Floor | `0` |
| `ceil(999999999999999.1)-999999999999999` | Ceiling | `1` |
| `floor(123456789012345.9)` | Floor | `123.4567890123T` |
| `ceil(123456789012345.1)` | Ceiling | `123.4567890123T` |
| `floor(-1.000000000000001)` | Floor | `-2` |
| `ceil(-1.000000000000001)` | Ceiling | `-1` |
| `sqrt(2)` | Square Root | `1.4142135624` |
| `sqrt(9999999999999999999999999999)` | Square Root | `100T` |
| `sqrt(9007199254740993)` | Square Root | `94,906,265.6242516` |
| `sqrt(4)*sqrt(4)` | Square Root | `4` |
| `2^0.5` | Power | `1.4142135624` |
| `9^0.5` | Power | `3` |
| `2^53` | Power | `9.0071992547P` |
| `2^96` | Power | `7.9228162514e28` |
| `pi` | — | `No match observed` |
| `pi+0` | Sum | `3.1415926536` |
| `pi*1e16` | Product | `31.4159265359P` |
| `sin(pi)` | Sine | `0` |
| `cos(pi)` | Cosine | `-1` |
| `sin(1e20)` | Sine | `-0.6452512853` |
| `cos(1e20)` | Cosine | `0.7639704044` |
| `log(1e28)` | Logarithmic | `28` |
| `ln(1e28)` | Expression | `64.4723826038` |
| `average(0x10,0x20)` | Expression | `0x18` |
| `avg(0x10,0x20)` | Expression | `0x18` |
| `gcd(0x10,0x18)` | Expression | `0x8` |
| `floor(0x10)` | Floor | `16` |
| `ceil(0x10)` | Ceiling | `16` |
| `round(0x10)` | Expression | `0x10` |
| `abs(0x10)` | Expression | `0x10` |
| `min(0x10,0x20)` | Expression | `0x10` |
| `max(0x10,0x20)` | Expression | `0x20` |
| `sum(0x10,0x20)` | Expression | `0x30` |
| `average(0x10,16)` | Expression | `0x10` |
| `average(16,0x10)` | Expression | `16` |
| `gcd(0x10,8)` | Expression | `0x8` |
| `floor(0x10)+0` | Floor | `16` |
| `ceil(0x10)+0` | Ceiling | `16` |

## Units Bases

Evidence: `ev_6dfeb8590bc3034ed0c9e233740d1377488cf64d67b1857956e0f41332f4984a`; script: `units-bases-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `floor(12345678901234567)-12345678901234567` | Floor | `33` |
| `floor(1234567890123456)-1234567890123456` | Floor | `4` |
| `ceil(-9007199254740993)+9007199254740993` | Ceiling | `3` |
| `floor(9999999999999999)-9999999999999999` | Floor | `1` |
| `average(0x4,2)` | Expression | `0x3` |
| `average(2,0x4)` | Expression | `3` |
| `gcd(0x6,4)` | Expression | `0x2` |
| `gcd(6,0x4)` | Expression | `2` |
| `floor(0xF/2)` | Floor | `7` |
| `ceil(0xF/2)` | Ceiling | `8` |
| `floor(0xF)` | Floor | `15` |
| `ceil(0xF)` | Ceiling | `15` |
| `0x1<<96` | Expression | `0x1000000000000000000000000` |
| `(0x1<<96)+0` | — | `No match observed` |
| `abs(0x1<<96)` | — | `No match observed` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF+1` | — | `No match observed` |
| `-0xFFFFFFFFFFFFFFFFFFFFFFFF-1` | — | `No match observed` |
| `0x1+.5` | Sum | `1.5` |
| `0x1+1e-1` | Sum | `1.1` |
| `0x1+1e+1` | Sum | `0xB` |
| `0XFF+1` | Sum | `0x100` |
| `0xFF+1 to hex` | Sum | `0x100` |
| `0x1<<-1` | Expression | `0x1` |
| `0x1<<128` | — | `No match observed` |
| `0x1&1.5` | — | `No match observed` |
| `0x4^.5` | Power | `2` |
| `0x4^0.5` | Power | `2` |
| `1 m to ft` | Meters | `3.280839895 feet` |
| `1 m to feet` | Meters | `3.280839895 feet` |
| `1 m to foot` | Meters | `3.280839895 feet` |
| `1 ft to inch` | Feet | `12 inches` |
| `1 km to m` | Kilometers | `1,000 m` |
| `10000 m to m` | Meters | `10,000 m` |
| `10000 m to ft` | Meters | `32,808.3989501312 feet` |
| `1 kg to g` | Kilograms | `1,000 g` |
| `1 l to ml` | Liters | `1,000 mL` |
| `1 C to F` | Celsius | `33.8 °F` |
| `1 C to K` | Celsius | `274.15 K` |
| `-274 C to K` | Celsius | `-0.85 K` |
| `-1 K to C` | Kelvin | `-274.15 °C` |
| `10000 m is what % of 1 m` | Percentage | `1,000,000%` |

## Followup

Evidence: `ev_8d773b44f8390ccd60bc3a0693a913592cb839f8331f78b1e834a7078fe904f6`; script: `followup-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `sqrt(9007199254740993)-94906265.6242516` | Square Root | `0` |
| `sin(1)*1e15-841470984807897` | Sine | `0` |
| `pi*1e15-3141592653589790` | Expression | `3.2384626434` |
| `(2^0.5)*1e15-1414213562373100` | Expression | `0` |
| `average(0x1,2)` | Expression | `1.5` |
| `round(0x1/2,1)` | Rounding | `0.5` |
| `round(0x1,1)` | Rounding | `0x1` |
| `sum(0x1,0.5)` | Expression | `1.5` |
| `floor(0x10)+0x1` | Floor | `0x11` |
| `0x8<<-1` | Expression | `0x8` |
| `0x8>>-1` | Expression | `0x8` |
| `0x8<<-2` | Expression | `0x8` |
| `0x8>>-2` | Expression | `0x8` |
| `0x8<<-1000` | Expression | `0x8` |
| `0x1+.5 to hex` | — | `No match observed` |
| `0x1+.5 to decimal` | Sum | `1.5` |
| `0B10+1` | Sum | `0b11` |
| `0O10+1` | Sum | `0o11` |
| `0x9^0.5` | Power | `3` |
| `0x4^-0.5` | Power | `0.5` |
| `0x2^0.5` | Power | `1.4142135624` |
| `0x4^1.5` | Power | `8` |
| `sum(-274C,0C)` | Expression | `-274 °C` |
| `min(-274C,0C)` | Expression | `-274 °C` |
| `max(-274C,0C)` | Expression | `0 °C` |
| `avg(-274C,0C)` | Expression | `-137 °C` |
| `round(-274C)` | Expression | `-274 °C` |
| `floor(-274C)` | Floor | `-274` |
| `ceil(-274C)` | Ceiling | `-274` |
| `abs(-274C)` | Expression | `274 °C` |
| `sum(-1K,1K)` | Expression | `0` |
| `min(-1K,0K)` | Expression | `-1,000` |
| `-273.1500000001 C to K` | Celsius | `-1e-10 K` |
| `1m to km` | Meters | `0.001 km` |
| `1 hour to min` | Hours | `60 min` |
| `1000000 m to m` | Meters | `1,000,000 m` |
| `1 ft to m` | Feet | `0.3048 m` |

## Engine

Evidence: `ev_148b72cf2ffbf536fdbc525466bdefa524a1a12cfb29f2ff27423fd050e9edd8`; script: `engine-capture.py`.

| Expression | Engine description or error |
| --- | --- |
| `12 inches in ft` | `1 foot` |
| `1 ft to ft` | `1 foot` |
| `1 inch to inch` | `1 inch` |
| `1 m to meter` | `1 m` |
| `1 l to milliliter` | `1,000 mL` |
| `avg(1,2,3)` | `2` |
| `avg(1)` | `Error: Unrecognized expression near 'avg'` |
| `avg(1h,30min)` | `0.75 hours` |
| `pi*1e27-3141592653589793238462643383` | `0.3` |
| `pi*1e28-31415926535897932384626433832` | `1` |
| `sin(pi)` | `0` |
| `pi*1e15-3141592653589790` | `3.2384626434` |
| `sum(-274C,0C)` | `-274 °C` |
| `1 m to ft` | `3.280839895 feet` |

## Power

Evidence: `ev_4b64cfe4fcd3f15227547d633d15b1101d0cc018907a02cf4212d5f322a01dae`; script: `power-capture.py`.

| Expression | Engine description or error |
| --- | --- |
| `0x2^0.5*100000000000000` | `141.4213562373T` |
| `0x2^0.5-1.4142135623731` | `0` |
| `(0x2^0.5)*1000000000000000` | `1.4142135624P` |
| `0x10^0.1` | `1.3195079108` |
| `(0x10^0.1)*100000000000000` | `131.9507910773T` |
| `0x0^-0.5` | `∞` |

## Intermediate

Evidence: `ev_ea16534c60ffb41e0061230d1a37d42ddf0b3cdc76f1dacff9496940da36293a`; script: `intermediate-capture.py`.

| Expression | Engine description or error |
| --- | --- |
| `(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)-1` | `Error: The result is out of range` |
| `(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)/2` | `Error: The result is out of range` |
| `(0x1<<96)-1` | `Error: The result is out of range` |
| `(0x1<<96)&0xFF` | `Error: Unrecognized expression near 'operand'` |
| `(0x1<<96)>>1` | `Error: Unrecognized expression near 'operand'` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF+0.4` | `0xFFFFFFFFFFFFFFFFFFFFFFFF` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF+0.5` | `Error: The result is out of range` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF*2/2` | `Error: The result is out of range` |
| `0x1000000000000000000000000-1` | `Error: The result is out of range` |

## Additional direct binding probes

`modulo-native.jsonl` and `units-native.jsonl` contain subsequent direct binding responses, including errors and metadata. These were run directly through `docs/evidence/2026-11-15-r4-engine-reference/probe.cjs`, outside REA and the GUI.
