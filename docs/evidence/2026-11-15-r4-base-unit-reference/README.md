# Native Raycast prefixed arithmetic and unit function reference

On 2026-11-15 local time, Raycast for macOS reported version `2.12.1.0`; separately measured SHA-256 of `/Applications/Raycast.app/Contents/MacOS/Raycast` was `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`, and global AppleLocale was `en_US`. These observations do not establish the effective calculator locale or independently bind the selected process to the executable.

Each wrapper dynamically selected the unique installed Raycast process (PID 887), used the compiled [AX helper](ax-helper.swift) at `/tmp/xcast-functions-ax` to set and verify each exact query, waited 0.8 seconds and extracted calculator fields. The first wrapper requested app activation once when Root Search was initially unavailable. Each wrapper cleared the query and exited 0. REA captured filtered helper output, not the raw AX tree; filesystem effects, network activity and inherited environment were not observed. No results were activated, clipboard content accessed or settings changed. All raw, rendered and normalized terminal frames were retained. Process sampling was interrupted at shutdown in all captures except the unit corpus. No match means only that no calculator result was observed for that exact query and session; it does not establish a general rule or cause. Copied output and other locales remain unverified.

## Prefixed arithmetic

[Evidence](bases-evidence.json), ID `ev_5b338da1e0baacd2582bebab7fce64d31d4996ed90b4c35938aa7fb6bb1765b9`; [wrapper](bases-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `0xFF+1` | Sum | `0x100` |
| `0b1010+1` | Sum | `0b1011` |
| `0o10+1` | Sum | `0o11` |
| `1+0xFF` | Sum | `0x100` |
| `0x10+0b10` | Sum | `0x12` |
| `0b10+0x10` | Sum | `0b10010` |
| `0x10/2` | Divide | `8` |
| `0x10/3` | Divide | `5.3333333333` |
| `0x10%3` | Remainder | `0x1` |
| `0x2^3` | Power | `8` |
| `-0xF+1` | Expression | `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF2` |
| `0xF-16` | Difference | `0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF` |
| `0xF & 0x3` | Expression | `0x3` |
| `0xF | 0x3` | Expression | `0xF` |
| `0xF xor 0x3` | Expression | `0xC` |
| `(0xF+1)*2` | Expression | `0x20` |
| `abs(-0xF)` | Expression | `0xF` |
| `(0xF+1) to decimal` | Expression | `16` |
| `0xF+1 to binary` | Sum | `0b10000` |
| `170141183460469231731687303715884105727 to hex` | — | No calculator match observed |
| `170141183460469231731687303715884105728 to hex` | — | No calculator match observed |

## Unit functions

[Evidence](units-evidence.json), ID `ev_9dd3e4fafa414c66b58c4158f50bd897cff323467c09effa1f25bc15c480b2ca`; [wrapper](units-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `max(2hours 30min,200min)` | Expression | `3 hours 20 min` |
| `min(2hours 30min,200min)` | Expression | `2 hours 30 min` |
| `sum(1h,30min)` | Expression | `1.5 hours` |
| `average(1h,30min)` | Expression | `0.75 hours` |
| `gcd(60min,30min)` | Expression | `30 min` |
| `max(1h,30min) to min` | Expression | `60 min` |
| `max(30min,1h)` | Expression | `60 min` |
| `sum(30min,1h)` | Expression | `90 min` |
| `sum(1h,sum(30min,15min))` | Expression | `1.75 hours` |
| `max(1h,2kg)` | — | No calculator match observed |
| `sum(1m,2s)` | — | No calculator match observed |
| `round(1.5h)` | Expression | `2 hours` |
| `round(1.25h,1)` | Expression | `1.3 hours` |
| `abs(-2h)` | Expression | `2 hours` |
| `min(1km,500m)` | Expression | `0.5 km` |
| `sum(1km,500m)` | Expression | `1.5 km` |
| `average(1km,500m)` | Expression | `0.75 km` |
| `max(500m,1km) to m` | Expression | `1,000 m` |
| `max(1h,30min,2h)` | Expression | `2 hours` |
| `sum(1h,2)` | Expression | `3 hours` |
| `sum(1kg,500g)` | Expression | `1.5 kg` |

## Unit follow-up

[Evidence](followup-evidence.json), ID `ev_23dcdca81bc71cd3705948d1325bce6d8fb16c15e374abd3bd89cc76facc37e4`; [wrapper](followup-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `sum(2,1h)` | Expression | `3` |
| `min(1,30min)` | Expression | `1` |
| `sum(1h,2,30min)` | Expression | `3.5 hours` |
| `sum(0C,32F)` | Expression | `0 °C` |
| `max(0C,40F)` | Expression | `4.4444444444 °C` |
| `average(0C,100C)` | Expression | `50 °C` |
| `sum(1h,30min) to min` | Expression | `90 min` |
| `round(2h30min)` | Expression | `2 hours 30 min` |
| `sum(2h30min,40min)` | Expression | `3 hours 10 min` |
| `min(-1h30min,0h)` | Expression | `-1 hour 30 min` |
| `max(1h,30min)+30min` | Expression | `1 hour 30 min` |
| `max(2h,150min)` | Expression | `2.5 hours` |
| `sum(0x2h,30min)` | — | No calculator match observed |
| `sum(1h,10%)` | Expression | `1.1 hours` |

## Arithmetic and function follow-up

[Evidence](bases-followup-evidence.json), ID `ev_1f71440dae7893fb49c1591a03ea3d05b1c92c0bf52c8fd872d7c5ae8acaac1b`; [wrapper](bases-followup-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `0x10/2+1` | Expression | `9` |
| `0x10+4/2` | Expression | `0x12` |
| `0x2^3+1` | Expression | `9` |
| `0xFF/1 to hex` | Divide | `0xFF` |
| `0xFF/2 to hex` | — | No calculator match observed |
| `0x2^3^2` | Expression | `512` |
| `0x10>>1` | Expression | `0x8` |
| `0x1<<4` | Expression | `0x10` |
| `~0xF` | — | No calculator match observed |
| `-0x2^2` | Expression | `-4` |
| `0xF&0x3+1` | Expression | `0x4` |
| `min(0xF,2)` | Expression | `0x2` |
| `sum(0xF,1)` | Expression | `0x10` |
| `sqrt(0x10)` | Square Root | `4` |
| `round(0xF/2)` | Expression | `8` |
| `max(0b10,0x10)` | Expression | `0b10000` |
| `sum(0xF kg,1kg)` | — | No calculator match observed |

## Final precedence and display discriminators

[Evidence](discriminators-evidence.json), ID `ev_a9d1630ab04ea5a0e7c9c9bc2b97e4dd7cc993589862cd1bc3c9e04e44191592`; [wrapper](discriminators-capture.py). All four raw, rendered and normalized frames were retained, the wrapper cleared the query and exited 0; process sampling was interrupted at shutdown.

| Input | Category | Displayed result |
| --- | --- | --- |
| `0x2&0x1+1` | Expression | `0x2` |
| `1+0x10/2` | Expression | `9` |
| `min(2,0xF)` | Expression | `2` |
