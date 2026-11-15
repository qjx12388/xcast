# Raycast calculator precision reference

Captured 2026-11-15 on macOS arm64 with Raycast 2.12.1.0 (SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`), global AppleLocale `en_US`. The PID-aware accessibility helper selected Raycast PID 887, set and verified each exact query, extracted static text, and cleared Root Search. No result was activated, and clipboard and settings were not accessed. REA captured the wrapper output; it did not capture the raw accessibility tree or independently bind the Raycast executable identity. Display and category below are observed static text. “No match” means no Calculator row was observed for that query, not proof of a general boundary or cause.

All eight captures exited successfully. Raw and normalized frames were retained; the bounds capture omitted three rendered frames. Process sampling was incomplete at shutdown; inherited environment, network and filesystem effects were not observed. The retained JSON contains full capture limitations and evidence identifiers.

## Decimal

Evidence: `ev_4a22c2c9efa448a0b7c293511dab5082d5188614d362713dd7b90db29c0dc031`; script: `decimal-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `1/3` | Divide | `0.3333333333` |
| `2/3` | Divide | `0.6666666667` |
| `1/6` | Divide | `0.1666666667` |
| `1/7` | Divide | `0.1428571429` |
| `1/8` | Divide | `0.125` |
| `1/20000000000` | Divide | `5e-11` |
| `1e-10` | — | `No match observed` |
| `1e-11` | — | `No match observed` |
| `1e-20` | — | `No match observed` |
| `1e-100` | Expression | `0` |
| `1e-308` | Expression | `0` |
| `1e-320` | Expression | `0` |
| `1e-324` | Expression | `0` |
| `1e-330` | Expression | `0` |
| `1e308*10` | — | `No match observed` |
| `1e309` | — | `No match observed` |
| `0.1+0.2` | Sum | `0.3` |
| `0.12345678901234567890+0` | Sum | `0.123456789` |
| `round(1.005,2)` | Rounding | `1.01` |
| `round(2.675,2)` | Rounding | `2.68` |
| `round(-1.005,2)` | Rounding | `-1.01` |
| `round(1.23456789015,10)` | Rounding | `1.2345678902` |
| `round(1.23456789014,10)` | Rounding | `1.2345678901` |
| `round(5e-11,10)` | Rounding | `1e-10` |
| `round(4e-11,10)` | Rounding | `0` |
| `sqrt(2)` | Square Root | `1.4142135624` |
| `sin(1)` | Sine | `0.8414709848` |
| `1/0` | — | `No match observed` |
| `0/0` | — | `No match observed` |
| `99999999999999999999999999999999999999+1` | — | `No match observed` |

## Bounds

Evidence: `ev_1d80108b27e61553add3893a72aa58afc4b3342c8308324a52060e7a8fce3289`; script: `bounds-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `9007199254740991 to hex` | Expression | `0x1FFFFFFFFFFFFF` |
| `9007199254740992 to hex` | Expression | `0x20000000000000` |
| `9007199254740993 to hex` | Expression | `0x20000000000001` |
| `9223372036854775807 to hex` | Expression | `0x7FFFFFFFFFFFFFFF` |
| `9223372036854775808 to hex` | Expression | `0x8000000000000000` |
| `18446744073709551615 to hex` | Expression | `0xFFFFFFFFFFFFFFFF` |
| `18446744073709551616 to hex` | Expression | `0x10000000000000000` |
| `170141183460469231731687303715884105727 to hex` | — | `No match observed` |
| `170141183460469231731687303715884105728 to hex` | — | `No match observed` |
| `-9007199254740993 to hex` | Expression | `0xFFFFFFFFFFFFFFFFFFDFFFFFFFFFFFFF` |
| `-9223372036854775808 to hex` | Expression | `0xFFFFFFFFFFFFFFFF8000000000000000` |
| `-9223372036854775809 to hex` | Expression | `0xFFFFFFFFFFFFFFFF7FFFFFFFFFFFFFFF` |
| `-170141183460469231731687303715884105728 to hex` | — | `No match observed` |
| `0x7FFFFFFFFFFFFFFF+1` | Sum | `0x8000000000000000` |
| `0xFFFFFFFFFFFFFFFF+1` | Sum | `0x10000000000000000` |
| `0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+1` | — | `No match observed` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+1` | — | `No match observed` |
| `0x80000000000000000000000000000000 to decimal` | — | `No match observed` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF to decimal` | — | `No match observed` |
| `0x100000000000000000000000000000000 to decimal` | — | `No match observed` |
| `-0x80000000000000000000000000000000` | — | `No match observed` |
| `0x1<<63` | Expression | `0x8000000000000000` |
| `0x1<<64` | Expression | `0x10000000000000000` |
| `0x1<<126` | Expression | `0x40000000000000000000000000000000` |
| `0x1<<127` | — | `No match observed` |
| `0x1<<128` | — | `No match observed` |
| `0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF*2` | — | `No match observed` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF>>1` | — | `No match observed` |
| `0x10000000000000000+1` | Sum | `0x10000000000000001` |
| `0xFFFFFFFFFFFFFFFF*0x2` | Product | `0x1FFFFFFFFFFFFFFFE` |

## Followup

Evidence: `ev_4111a92600415a1f25c05162ab450b99a4ac8c9e3d3b67b1b97193adac75f33d`; script: `followup-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `1e-10+0` | Sum | `1e-10` |
| `1e-11+0` | Sum | `1e-11` |
| `1e-20+0` | Sum | `1e-20` |
| `1e-30+0` | Sum | `0` |
| `1e-40+0` | Sum | `0` |
| `1e-50+0` | Sum | `0` |
| `1e-100+0` | Sum | `0` |
| `1e-308+0` | Sum | `0` |
| `1e-330+0` | Sum | `0` |
| `1/10000000000` | Divide | `1e-10` |
| `1/100000000000` | Divide | `1e-11` |
| `1/100000000000000000000` | Divide | `1e-20` |
| `0.00000000005+0` | Sum | `5e-11` |
| `0.00000000004+0` | Sum | `4e-11` |
| `9999999999999999999999999999999999999+1` | — | `No match observed` |
| `10000000000000000000000000000000000000+1` | — | `No match observed` |
| `0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFE+1` | — | `No match observed` |
| `0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+0` | — | `No match observed` |
| `0x1<<125` | Expression | `0x20000000000000000000000000000000` |
| `0x1<<126` | Expression | `0x40000000000000000000000000000000` |
| `0x1<<127` | — | `No match observed` |
| `(0x1<<126)*2` | — | `No match observed` |
| `(-0x1)<<126` | Expression | `0xC0000000000000000000000000000000` |
| `(-0x1)<<127` | Expression | `0x80000000000000000000000000000000` |

## Targeted

Evidence: `ev_0f875e5c11f2f1b60786c8f62268ed98d43e9ef5e1159adaa65a76afa7f38348`; script: `targeted-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `79228162514264337593543950335+0` | Sum | `7.9228162514e28` |
| `79228162514264337593543950335+1` | — | `No match observed` |
| `79228162514264337593543950335+10` | — | `No match observed` |
| `79228162514264337593543950335 to hex` | Expression | `0xFFFFFFFFFFFFFFFFFFFFFFFF` |
| `79228162514264337593543950336 to hex` | — | `No match observed` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF to decimal` | Expression | `7.9228162514e28` |
| `0xFFFFFFFFFFFFFFFFFFFFFFFF+1` | — | `No match observed` |
| `0x1<<96 to decimal` | — | `No match observed` |
| `1e-9+0` | Sum | `1e-9` |
| `1e-10+0` | Sum | `1e-10` |
| `1e-11+0` | Sum | `1e-11` |
| `1e-12+0` | Sum | `1e-12` |
| `1e-20+0` | Sum | `1e-20` |
| `1e-21+0` | Sum | `1e-21` |
| `1e-22+0` | Sum | `1e-22` |
| `1e-23+0` | Sum | `1e-23` |
| `1e-24+0` | Sum | `1e-24` |
| `1e-25+0` | Sum | `1e-25` |
| `1e-26+0` | Sum | `1e-26` |
| `1e-27+0` | Sum | `1e-27` |
| `1e-28+0` | Sum | `1e-28` |
| `1e-29+0` | Sum | `0` |
| `1e-30+0` | Sum | `0` |
| `5e-29+0` | Sum | `0` |
| `4e-29+0` | Sum | `0` |
| `round(1,28)` | Rounding | `1` |
| `round(1,29)` | Rounding | `1` |
| `1/30000000000` | Divide | `3.3333333333e-11` |
| `1/70000000000` | Divide | `1.4285714286e-11` |
| `12.345678901234e-11+0` | Sum | `1.2345678901e-10` |
| `round(9007199254740993,0)` | Rounding | `9.0071992547P` |
| `floor(1.99999999999999999)` | Floor | `2` |
| `(1.0000000000000001-1)*1e16` | Expression | `1` |
| `1e-100*1e100` | — | `No match observed` |
| `round(1e-20,30)` | Rounding | `1e-20` |
| `9007199254740993 m to m` | Meters | `9.0071992547P m` |
| `1 ft to m` | Feet | `0.3048 m` |
| `1 m to ft` | Meters | `3.280839895 feet` |
| `sum(9007199254740993m,1m)` | Expression | `9.0071992547P m` |
| `sum(1ft,1m)` | Expression | `4.280839895 feet` |
| `1e-20 m to m` | Meters | `1e-20 m` |
| `-273.1500000001 C to K` | Celsius | `-1e-10 K` |
| `1e20+0` | Sum | `1e20` |
| `1e28+0` | Sum | `1e28` |
| `1e29+0` | — | `No match observed` |
| `0x1000000000000000000000000000000 to decimal` | — | `No match observed` |
| `999999999999999999999999999999999999+0` | — | `No match observed` |
| `9999999999999999999999999999999999999+0` | — | `No match observed` |
| `99999999999999999999999999999999999999+0` | — | `No match observed` |
| `999999999999999999999999999999999999999+0` | — | `No match observed` |

## Refinement

Evidence: `ev_891a28058a50c6743625c665b04bd9dd366534c231636152707dbdbf55091a45`; script: `refinement-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `999999999999+0` | Sum | `999,999,999,999` |
| `1e12+0` | Sum | `1T` |
| `1e15+0` | Sum | `1P` |
| `1e16+0` | Sum | `10P` |
| `1e-9+0` | Sum | `1e-9` |
| `1e-10+0` | Sum | `1e-10` |
| `(5e-29)*10` | Expression | `0` |
| `1e-28/2*10` | Expression | `0` |
| `(1/3)*3` | Expression | `1` |
| `(79228162514264337593543950335+1)-1` | — | `No match observed` |
| `floor(9007199254740993)` | Floor | `9.0071992547P` |
| `ceil(1.0000000000000001)` | Ceiling | `1` |
| `round(9007199254740993,0)` | Rounding | `9.0071992547P` |
| `abs((1.0000000000000001-1)*1e16)` | Expression | `1` |
| `round(1,28)` | Rounding | `1` |
| `round(1,29)` | Rounding | `1` |
| `0x1<<96` | Expression | `0x1000000000000000000000000` |
| `0x1<<96 to decimal` | — | `No match observed` |
| `0x1000000000000000000000000+0` | — | `No match observed` |
| `0x1000000000000000000000000 to decimal` | — | `No match observed` |

## Rounding

Evidence: `ev_943121b377c7683d8e9630f7bfc0112c16b8904a4511e96ca756e8948f2f4d1a`; script: `rounding-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `1.5e-28+0` | Sum | `2e-28` |
| `1.6e-28+0` | Sum | `2e-28` |
| `2.5e-28+0` | Sum | `2e-28` |
| `9e-29+0` | Sum | `1e-28` |
| `(1e-28/2)*10` | Expression | `0` |
| `(3e-28/2)*10` | Expression | `2e-27` |
| `1e18+0` | Sum | `1e18` |
| `1e21+0` | Sum | `1e21` |
| `1e24+0` | Sum | `1e24` |
| `1e27+0` | Sum | `1e27` |
| `-1e12+0` | Sum | `-1T` |
| `999999999999.99999999999+0` | Sum | `1T` |
| `1.234567890123e12+0` | Sum | `1.2345678901T` |
| `1e-9+0` | Sum | `1e-9` |
| `floor(9007199254740993)-9007199254740993` | Floor | `-3` |
| `round(9007199254740993)-9007199254740993` | Expression | `0` |
| `abs(9007199254740993)-9007199254740993` | Expression | `0` |
| `round(1,29)` | Rounding | `1` |
| `round(1,100)` | Rounding | `1` |
| `round(1,309)` | Rounding | `1` |


## Carry and rounding boundary

Evidence: `ev_857bea5bab039114419dc001f089b240fe00c4b508cf1fdc482685826db88d60`; script: `carry-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `9.99999999996e-10+0` | Sum | `1e-9` |
| `9.99999999994e-10+0` | Sum | `9.9999999999e-10` |
| `999999999999999.9999+0` | Sum | `1P` |
| `999999999999999999.9999+0` | Sum | `1e18` |
| `round(1,-29)` | — | `No match observed` |
| `round(1,-309)` | — | `No match observed` |
| `round(1e28,-29)` | — | `No match observed` |
| `79228162514264337593543950335+0.1` | Sum | `7.9228162514e28` |

## Overflow and display thresholds

Evidence: `ev_3b4c961e3825af6ddd8c2d43dc1d77ee45471b2ab91302c8d1df7ce7680f80de`; script: `overflow-capture.py`.

| Query | Category | Display |
| --- | --- | --- |
| `79228162514264337593543950335+0.4` | Sum | `7.9228162514e28` |
| `79228162514264337593543950335+0.5` | — | `No match observed` |
| `79228162514264337593543950335+0.6` | — | `No match observed` |
| `79228162514264337593543950335+0.9` | — | `No match observed` |
| `79228162514264337593543950335.1+0` | Sum | `7.9228162514e28` |
| `79228162514264337593543950335.5+0` | — | `No match observed` |
| `-79228162514264337593543950335-0.1` | Difference | `-7.9228162514e28` |
| `-79228162514264337593543950335-0.5` | — | `No match observed` |
| `9.99999999996e-9+0` | Sum | `1e-8` |
| `99999999999.99999999999+0` | Sum | `100,000,000,000` |
