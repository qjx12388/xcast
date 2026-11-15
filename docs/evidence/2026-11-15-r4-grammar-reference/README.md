# Raycast calculator grammar reference

Captured 2026-11-15 on macOS arm64 using Raycast 2.12.1.0 native calculator binding through `../2026-11-15-r4-engine-reference/probe.cjs` (SHA-256 `ef6120f2da6ed67f61bb827aa5f120d4c855926c0c9df99b83bb4b43eac62dd6`); native module SHA-256 `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`. The probe constructs `Calculator({ locale: "en-US" })`, reads one input per line and records parsed responses or errors. This is direct engine output, not GUI evidence. No clipboard or GUI was used. JSONL retains full tokens and metadata. Commas behave differently in aggregations and unary functions; do not assume a uniform parsing rule from their spelling.

| Expression | Engine description or error |
| --- | --- |
| `2pi^2` | `39.4784176044` |
| `2/pi` | `0.6366197724` |
| `2/3pi` | `2.0943951024` |
| `2(3+4)^2` | `196` |
| `-2pi^2` | `39.4784176044` |
| `2sqrt(4)^2` | `16` |
| `pi pi` | `9.8696044011` |
| `2e` | `Error: Unrecognized expression near 'trailing tokens'` |
| `2 e` | `Error: Unrecognized expression near 'trailing tokens'` |
| `2e+1` | `20` |
| `3!^2` | `36` |
| `2^3!` | `64` |
| `-3!` | `-6` |
| `(-3)!` | `Error: Unrecognized expression near 'factorial of a negative number'` |
| `3!!` | `720` |
| `0.1!` | `0.9513507699` |
| `1.5!` | `1.3293403882` |
| `10.5!` | `11,899,423.0839622` |
| `100.5!` | `9.3675679196e158` |
| `170!` | `7.2574156153e306` |
| `171!` | `∞` |
| `1000!` | `∞` |
| `1e-10!` | `0.9999999999` |
| `(-1e-10)!` | `Error: Unrecognized expression near 'factorial of a negative number'` |
| `2.000000000000001!` | `2` |
| `sum(1,2)` | `3` |
| `sum(1, 2)` | `3` |
| `sum(1,2,3)` | `6` |
| `sum(1, 2, 3)` | `6` |
| `sum(1,000,2)` | `3` |
| `sum(1,000, 2)` | `3` |
| `sin(1,2)` | `0.932039086` |
| `sin(1, 2)` | `Error: Unrecognized expression near 'expected token'` |
| `sin(1,234)` | `0.6019276548` |
| `sin(1,234,567)` | `0.3644521748` |
| `sin(1,234.5)` | `0.1453956505` |
| `max(1,2)` | `2` |
| `max(1, 2)` | `2` |
| `max(1,000, 2)` | `2` |
| `1,234+1` | `1,235` |
| `1,2+1` | `2.2` |
| `1,234,567+1` | `1,234,568` |
| `3pi^2` | `88.8264396098` |
| `(-2)pi^2` | `39.4784176044` |
| `-2*pi^2` | `-19.7392088022` |
| `2/3(pi)` | `2.0943951024` |
| `2pi/3` | `2.0943951024` |
| `pi2` | `Error: Unrecognized expression near 'pi2'` |
| `pi(2)` | `6.2831853072` |
| `(2)pi` | `6.2831853072` |
| `pi sin(1)` | `2.6435590641` |
| `1,23+1` | `2.23` |
| `12,34+1` | `13.34` |
| `1,234,56+1` | `Error: Unrecognized expression near 'number'` |
| `sin(1,23)` | `0.9424888019` |
| `sin(1,234,56)` | `Error: Unrecognized expression near 'number'` |
| `min(1,234)` | `1` |
| `min(1,234,567)` | `1` |
| `min(1,234.5)` | `1` |
| `round(1,234)` | `1` |
| `round(1, 234)` | `1` |
| `20!-2432902008176640000` | `0` |
| `25!-15511210043330985984000000` | `0` |
| `28!` | `3.0488834461e29` |
| `0.5!` | `0.8862269255` |
| `50.5!` | `2.1666837707e65` |
| `170.5!` | `9.4833675668e307` |
| `171.1!` | `∞` |
| `1e308!` | `Error: The result is out of range` |
| `1/171!` | `0` |
| `171!-171!` | `Error: The result is out of range` |
| `0*171!` | `Error: The result is out of range` |
| `(171!)^0` | `1` |
| `sin(171!)` | `Error: Unrecognized expression near 'sin'` |
| `sin(1, 234)` | `Error: Unrecognized expression near 'expected token'` |
| `sin(1,234 )` | `0.6019276548` |
| `sin(1,234,567)` | `0.3644521748` |
| `sin(12,34)` | `-0.224442219` |
| `sin(1,23,456)` | `Error: Unrecognized expression near 'number'` |
| `sin(1234,567)` | `0.0788309847` |
| `sum(1,234)` | `235` |
| `sum(1,234,567)` | `802` |
| `avg(1,234)` | `117.5` |
| `2(3)(4)` | `24` |
| `(2)(3)^2` | `36` |
| `2sin(1)^2` | `2.8322936731` |
| `2pi!` | `1,231.1029234657` |
| `pi!^2` | `51.6685333186` |
| `0!` | `1` |
| `1!` | `1` |
| `(-0.0)!` | `Error: Unrecognized expression near 'factorial of a negative number'` |
