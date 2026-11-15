# Native Raycast percentage observations

On 2026-11-14, Raycast for macOS 2.12.1.0 was queried in Root Search using Accessibility to set the search field. Calculator result text and category were read from its accessibility tree after each query. These are display observations, not copied values. No result was activated, no clipboard was accessed, and no settings were changed. The synthetic query was cleared afterward. The current macOS global `AppleLocale` readback was `en_US`; the earlier process inventory showed the Raycast backend `LC_ALL` as `en-US-u-ca-gregory-co-standard-cu-usd-fw-sun-hc-h23-ms-ussystem-mu-fahrenhe-tz-uslax`. These are environment observations, not proof of every calculator locale setting. Other locales and versions are untested.

The installed executable `/Applications/Raycast.app/Contents/MacOS/Raycast` had SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`; its bundle version string was `2.12.1.0`. The observations in the following two tables used a locally compiled AX helper, not REA, so those observations have no REA Evidence IDs. [Terminal output](terminal-output.txt) reproduces the filtered tool responses from the conversation; it was transcribed after the run, not saved as a raw capture. The helper set the exact query, waited 0.8 seconds, and traversed Raycast’s AX tree to depth 30; a wrapper printed the calculator fields only. No screenshots or independent raw AX records were retained, so the table cannot be independently checked against an original capture.

| Input | Displayed calculator result | Category |
| --- | --- | --- |
| `52% of 900` | `468` | Percentage |
| `10% of 200` | `20` | Percentage |
| `200 * 10%` | `20` | Percentage |
| `200 + 10%` | `220` | Percentage |
| `200 - 10%` | `180` | Percentage |
| `10%2` | `0` | Remainder |
| `10 % 2` | `0` | Remainder |
| `10%` | No calculator match observed | — |
| `200 + 10% * 2` | `200.2` | Percentage |
| `(200 + 10%) * 2` | `440` | Expression |
| `20% off 80` | `64` | Percentage |
| `15% tip on $80` | `$92.00` | Expression |
| `20% vat in 120` | `20` | Percentage |
| `25% off $60 split 3` | `$15.00` | Expression |
| `15% decrease from 813` | `691.05` | Percentage |
| `1/8 is what %` | `12.5%` | Percentage |
| `15% tip on 80` | `92` | Percentage |
| `120 incl 20% VAT` | No calculator match observed | — |
| `10% of -200` | `-20` | Percentage |
| `200 + 0%` | `200` | Percentage |

A missing calculator match is limited to the exact input and this session. These cases do not establish general grammar, precision, error handling, copied output, or behavior for other currencies and locales. In particular, the two precedence observations do not justify extrapolating every mixed arithmetic expression.

## Numeric and syntax boundaries

A follow-up in the same session used the same method; the query was cleared afterward. All matching results below were categorized as Percentage.

| Input | Displayed calculator result |
| --- | --- |
| `15% tip on 80` | `92` |
| `0% tip on 80` | `80` |
| `-20% vat in 120` | `-30` |
| `0% vat in 120` | `0` |
| `-100% vat in 120` | No calculator match observed |
| `-20% of 80` | `-16` |
| `20% off -80` | `-64` |
| `52% OF 900` | `468` |
| `52 % of 900` | `468` |
| `1e2% of 80` | `80` |
| `10% of` | No calculator match observed |

## Decimal display follow-up

A separate REA process capture on 2026-11-14 local time ran an owned Python wrapper and the AX helper against the existing Raycast window. `20% of 3` displayed `0.6` and `10% of 3` displayed `0.3`, both in the Percentage category. The wrapper cleared the query and exited with code 0. No result was activated and no clipboard was accessed.

REA Evidence ID `ev_e613c3f54865f476e9b433e5bcb827cdb32aaaef28ebc97b83e0df034bafb291` is retained in [the structured process capture](decimal-process-evidence.json), with the [wrapper](decimal-capture.py) and [AX helper source](decimal-ax-helper.swift). The helper reads other AX fields internally but the wrapper emits only calculator fields. REA observed the wrapper's filtered terminal output; it did not independently bind the running Raycast executable or capture the AX tree. The capture identifies Python, not Raycast, as its executable; Raycast's separately measured identity appears above. The helper source contains the process ID from this session and is not a portable acceptance script. REA reported no output truncation and a quiesced process; filesystem effects, network activity and inherited environment were not observed.
