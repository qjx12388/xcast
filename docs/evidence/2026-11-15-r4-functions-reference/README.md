# Native Raycast functions and number bases reference

On 2026-11-15 local time, Raycast for macOS reported version `2.12.1.0`. The separately measured SHA-256 of `/Applications/Raycast.app/Contents/MacOS/Raycast` was `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`; global AppleLocale readback was `en_US`. These observations do not establish every effective calculator locale or independently bind the running process to that executable.

[REA process evidence](evidence.json), ID `ev_9171b0574d7d5fd81f802916165a6d51cca155b26839b9a54e02a94b5e2d7d92`, retains filtered output from the [wrapper](capture.py). It dynamically selected the unique installed Raycast process (PID 887), sent each input through the compiled [AX helper](ax-helper.swift), verified the exact query in Root Search, waited 0.8 seconds, and extracted calculator fields. The helper is compiled to `/tmp/xcast-functions-ax` before running. The wrapper cleared the query and exited 0. All 17 raw, rendered, and normalized frames were retained; process sampling was interrupted at shutdown. REA captured helper output, not the raw AX tree; filesystem effects, network activity and inherited environment were not observed. No results were activated, clipboard content accessed or settings changed.

| Input | Category | Displayed result |
| --- | --- | --- |
| `sqrt(4)` | Square Root | `2` |
| `sqrt(1/4)` | Square Root | `0.5` |
| `abs(-3)` | Expression | `3` |
| `round(1.5)` | Expression | `2` |
| `floor(1.9)` | Floor | `1` |
| `ceil(1.1)` | Ceiling | `2` |
| `sin(0)` | Sine | `0` |
| `cos(0)` | Cosine | `1` |
| `log(100)` | Logarithmic | `2` |
| `ln(1)` | Expression | `0` |
| `min(1,2)` | Expression | `1` |
| `max(1,2)` | Expression | `2` |
| `sum(1,2,3)` | Expression | `6` |
| `average(1,2,3)` | Expression | `2` |
| `255 to hex` | Expression | `0xFF` |
| `0xff to decimal` | Expression | `255` |

These bounded observations establish only the displayed results for the exact inputs in this session; they do not establish general grammar, rounding, copied output, error behavior or other locales.

## Rounding, composition and bases follow-up

[REA evidence](followup-evidence.json), ID `ev_45b185d3f09e78dd7a024b0a5c12c1815ae3231249248e6674bc9959deab82ab`, used the same verified-field method and environment with the [follow-up wrapper](followup-capture.py). All 23 raw, rendered and normalized frames were retained; the wrapper cleared the query and exited 0. Process sampling was interrupted at shutdown; other limitations above also apply.

| Input | Category | Displayed result |
| --- | --- | --- |
| `round(23.456,1)` | Rounding | `23.5` |
| `round(123.456,-1)` | Rounding | `120` |
| `round(-1.5)` | Expression | `-2` |
| `round(1.005,2)` | Rounding | `1.01` |
| `round(2.5)` | Expression | `3` |
| `abs(-3)+sqrt(4)` | Expression | `5` |
| `sum(1,2,3)*2` | Expression | `12` |
| `min(3,5)` | Expression | `3` |
| `gcd(48,18)` | Expression | `6` |
| `sum(1)` | — | No calculator match observed |
| `sum()` | — | No calculator match observed |
| `min(1)` | Expression | `1` |
| `average(1)` | — | No calculator match observed |
| `sin(pi/2)` | Sine | `1` |
| `sin(90)` | Sine | `0.8939966636` |
| `log(0)` | — | No calculator match observed |
| `sqrt(-1)` | — | No calculator match observed |
| `255 to base 7` | Expression | `513` |
| `255 to binary` | Expression | `0b11111111` |
| `255 to octal` | Expression | `0o377` |
| `-255 to hex` | Expression | `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF01` |
| `0xFF+1` | Sum | `0x100` |

No match applies only to the exact query and session; it does not establish a general rejection rule.

## Explicit base conversion boundaries

[REA evidence](bases-evidence.json), ID `ev_dcd126d975f32d028a0da6142390f9f06c73e732668a794e3c25153dfd9ab34b`, used the same verified-field method and environment with the [base wrapper](bases-capture.py). All 16 raw, rendered and normalized frames were retained; the wrapper cleared the query and exited 0. Process sampling was interrupted at shutdown; other limitations above also apply.

| Input | Category | Displayed result |
| --- | --- | --- |
| `10000 to decimal` | Expression | `10,000` |
| `0xffff to decimal` | Expression | `65,535` |
| `0b1010 to decimal` | Expression | `10` |
| `0o377 to decimal` | Expression | `255` |
| `255 to base 16` | Expression | `0xFF` |
| `255 to base 2` | Expression | `0b11111111` |
| `35 to base 36` | Expression | `Z` |
| `0 to base 2` | Expression | `0b0` |
| `-15 to base 16` | Expression | `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF1` |
| `-15 to binary` | Expression | `0b11111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111110001` |
| `10 to base 1` | — | No calculator match observed |
| `10 to base 37` | — | No calculator match observed |
| `1.5 to hex` | — | No calculator match observed |
| `340282366920938463463374607431768211455 to hex` | — | No calculator match observed |
| `340282366920938463463374607431768211456 to hex` | — | No calculator match observed |

No match applies only to the exact query and session; it does not prove the cause or a general input boundary.
