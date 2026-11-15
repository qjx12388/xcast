# Raycast calculator function matrix reference

Captured 2026-11-15 on macOS arm64 using the installed Raycast 2.12.1.0 native calculator module, directly through the existing offline `probe.cjs`; this is engine output, not a GUI observation. The probe creates one `Calculator` with `{ locale: "en-US" }` by default, feeds each input line to `calculate`, and records the full parsed response or thrown error as JSONL. It does not load exchange rates or make application fetch requests. No GUI or clipboard was used.

Probe source SHA-256: `ef6120f2da6ed67f61bb827aa5f120d4c855926c0c9df99b83bb4b43eac62dd6`. Installed native module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. Neither proprietary source nor binaries are included. `inputs.txt` and `native.jsonl` retain each input and full response in the same order. Descriptions below are engine descriptions; errors are thrown messages.

The unspaced comma in `sin(1,2)` is parsed as part of a number here, not evidence of two-argument arity: `sin(1, 2)` errors. Unit behavior varies by function; do not generalize it from a single example. Infinity descriptions can correspond to a JSON null numeric value.

| Expression | Description or error |
| --- | --- |
| `sin(0)` | `0` |
| `sin(1)` | `0.8414709848` |
| `sin()` | `Error: Unrecognized expression near 'expression'` |
| `sin(1,2)` | `0.932039086` |
| `sin(1h)` | `0.8414709848` |
| `sin(0x1)` | `0.8414709848` |
| `cos(0)` | `1` |
| `tan(1)` | `1.5574077247` |
| `asin(1)` | `1.5707963268 rad` |
| `asin(-1)` | `-1.5707963268 rad` |
| `asin(1.1)` | `Error: The result is out of range` |
| `asin(0x1)` | `1.5707963268 rad` |
| `acos(1)` | `0 rad` |
| `acos(2)` | `Error: The result is out of range` |
| `atan(1)` | `0.7853981634 rad` |
| `atan(1,2)` | `0.8760580506 rad` |
| `atan2(1,2)` | `Error: Unrecognized expression near 'atan2'` |
| `sinh(1)` | `1.1752011936` |
| `cosh(1)` | `1.5430806348` |
| `tanh(1)` | `0.761594156` |
| `asinh(1)` | `0.881373587` |
| `acosh(1)` | `0` |
| `acosh(0)` | `Error: The result is out of range` |
| `atanh(0.5)` | `0.5493061443` |
| `atanh(1)` | `Error: The result is out of range` |
| `atanh(2)` | `Error: The result is out of range` |
| `exp(1)` | `2.7182818285` |
| `exp(0)` | `1` |
| `exp(1000)` | `Error: The result is out of range` |
| `ln(1)` | `0` |
| `ln(0)` | `Error: The result is out of range` |
| `ln(-1)` | `Error: The result is out of range` |
| `ln(1,2)` | `0.1823215568` |
| `log(100)` | `2` |
| `log(100,10)` | `2.0004340775` |
| `log10(100)` | `2` |
| `log2(8)` | `3` |
| `log2(0)` | `Error: The result is out of range` |
| `sqrt(4)` | `2` |
| `sqrt(-1)` | `Error: The result is out of range` |
| `cbrt(8)` | `2` |
| `cbrt(-8)` | `-2` |
| `cbrt(1h)` | `Error: Incompatible units` |
| `e` | `2.7182818285` |
| `e+0` | `2.7182818285` |
| `tau` | `6.2831853072` |
| `tau+0` | `6.2831853072` |
| `phi` | `1.6180339887` |
| `phi+0` | `1.6180339887` |
| `π` | `3.1415926536` |
| `π+0` | `3.1415926536` |
| `pi+0` | `3.1415926536` |
| `2pi` | `6.2831853072` |
| `2(pi)` | `6.2831853072` |
| `2sin(1)` | `1.6829419696` |
| `3!` | `6` |
| `0!` | `1` |
| `(-1)!` | `Error: Unrecognized expression near 'factorial of a negative number'` |
| `3.5!` | `11.6317283966` |
| `factorial(5)` | `Error: Unrecognized expression near 'factorial'` |
| `factorial(-1)` | `Error: Unrecognized expression near 'factorial'` |
| `factorial(1,2)` | `Error: Unrecognized expression near 'factorial'` |
| `sin(cos(1))` | `0.5143952585` |
| `sqrt(0x10)` | `4` |
| `log(1h)` | `0` |
| `exp(0x1)` | `2.7182818285` |
| `sin(1, 2)` | `Error: Unrecognized expression near 'expected token'` |
| `sin(1;2)` | `Error: Unrecognized expression near 'sin(1;2)'` |
| `sin(1,2,3)` | `Error: Unrecognized expression near 'number'` |
| `sin(1+2)` | `0.1411200081` |
| `ln(1, 2)` | `Error: Unrecognized expression near 'expected token'` |
| `log(100, 10)` | `Error: Unrecognized expression near 'expected token'` |
| `sin(90deg)` | `1` |
| `sin(1m)` | `0.8414709848` |
| `sin(1rad)` | `0.8414709848` |
| `asin(1h)` | `1.5707963268 rad` |
| `asin(0)` | `0 rad` |
| `asin()` | `Error: Unrecognized expression near 'expression'` |
| `atanh(-1)` | `Error: The result is out of range` |
| `acosh(-1)` | `Error: The result is out of range` |
| `log(-1)` | `Error: The result is out of range` |
| `log10(-1)` | `Error: The result is out of range` |
| `log2(-1)` | `Error: The result is out of range` |
| `cbrt()` | `Error: Unrecognized expression near 'expression'` |
| `cbrt(8, 27)` | `Error: Unrecognized expression near 'expected token'` |
| `exp(1h)` | `2.7182818285` |
| `sqrt(4m)` | `Error: Incompatible units` |
| `2e` | `Error: Unrecognized expression near 'trailing tokens'` |
| `2tau` | `12.5663706144` |
| `2phi` | `3.2360679775` |
| `2π` | `6.2831853072` |
| `pi pi` | `9.8696044011` |
| `(2)(3)` | `6` |
| `5!!` | `6.6895029134e198` |
| `171!` | `∞` |
| `0.5!` | `0.8862269255` |
| `(-0.5)!` | `Error: Unrecognized expression near 'factorial of a negative number'` |
| `3!+1` | `7` |

Additional angle, unit, and constant precision probes are retained in `angles-inputs.txt` and `angles-native.jsonl`, using the same direct binding and locale.
