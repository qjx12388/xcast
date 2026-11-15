# Native Raycast postfix percentage reference

On 2026-11-14 local time, Raycast for macOS 2.12.1.0 Root Search was queried. The separately measured SHA-256 of `/Applications/Raycast.app/Contents/MacOS/Raycast` was `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`; global AppleLocale readback was `en_US`. These are environment observations rather than proof of every effective calculator locale setting. The selected running executable was PID 887.

[REA process evidence](evidence.json), ID `ev_2ef9974469aca0534c01bf2be6b2a5ac0a6dcdcc8c34bfafb889954ba6040ec4`, retains filtered output from the [wrapper](capture.py), which used the [AX helper](ax-helper.swift) via `/tmp/xcast-percent`, verified each exact query in Root Search, waited 0.8 seconds, and extracted calculator fields. The helper contains the then-current PID and is not portable as-is. REA captured helper output, not the raw AX tree or an independently bound Raycast executable. The wrapper cleared the query and exited 0. All 28 raw and normalized frames were retained; rendered terminal output omitted three frames and process sampling was interrupted at shutdown. Filesystem effects, network activity and inherited environment were not observed by REA. No results were activated, clipboard content accessed or settings changed.

[The first attempt](failed-evidence.json), ID `ev_1fde2201c71de835276a5a22de0bc42c9a2da5114fdd18ff18d67af8e95bff39`, stopped at its first query because the field was unavailable; it supplies no result or absence evidence.

| Input | Category | Displayed result |
| --- | --- | --- |
| `10%` | — | No calculator match observed |
| `200+10%` | Percentage | `220` |
| `200-10%` | Percentage | `180` |
| `200*10%` | Percentage | `20` |
| `200/10%` | Percentage | `2,000` |
| `200+10%*2` | Percentage | `200.2` |
| `(200+10%)*2` | Expression | `440` |
| `200+10%+10%` | Percentage | `242` |
| `200*10%+2` | Percentage | `22` |
| `10%+2` | Percentage | `2.1` |
| `(10%)` | Expression | `10%` |
| `10%2` | Remainder | `0` |
| `10 % 3` | Remainder | `1` |
| `100+10%-2` | Percentage | `108` |
| `2 * 10% off $60` | Percentage | `0.3333333333%` |
| `2*10% of 60` | Percentage | `12` |
| `2*10% tip on 60` | — | No calculator match observed |
| `10% of 2+3` | Percentage | `0.5` |
| `10+5% tip on 80` | Percentage | `94` |
| `2^3^2` | Expression | `512` |
| `1/8` | Divide | `0.125` |
| `200+(10%)` | Expression | `220` |
| `10%-2` | Percentage | `-1.9` |
| `10%*2` | Percentage | `0.2` |
| `10%^2` | Percentage | `0.01` |
| `-10%*2` | Percentage | `-0.2` |
| `$200+10%` | Expression | `$220.00` |
| `200+10% of 80` | Percentage | `17,600` |

No match applies only to the exact query and session. These displayed strings do not establish copied output, general grammar, other locales or behavior outside this corpus.

## Follow-up precedence corpus

[REA evidence](followup-evidence.json), ID `ev_774ec5c20111c14192ca2a90ceca028f45bf7ef26b98af5883d2a7ee5fa94cf2`, used the same verified-field method and environment with the [follow-up wrapper](followup-capture.py). All 25 raw, normalized and rendered frames were retained; the wrapper cleared the query and exited 0. Process sampling was interrupted at shutdown; other limitations above also apply. [The initial follow-up attempt](followup-failed-evidence.json), ID `ev_2bbffa5cbbef9084e4cb673409704b688e64c921a088ab3303dfe4b503622f33`, stopped at the first query when the field could not be verified and provides no result or absence evidence.

| Input | Category | Displayed result |
| --- | --- | --- |
| `100+10%2` | Expression | `100` |
| `10 % -3` | Percentage | `-2.9` |
| `10%+2%` | Percentage | `12%` |
| `10%*2+3` | Percentage | `3.2` |
| `(10%)*1` | Expression | `0.1` |
| `(10%)+2` | Expression | `2.1` |
| `200+10% of 2+3` | Percentage | `1,100` |
| `(200+10)% of 80` | Expression | `168` |
| `200+10% off 80` | Percentage | `272` |
| `200+10% tip on 80` | Percentage | `288` |
| `200+10% vat in 80` | Percentage | `207.2727272727` |
| `200+10% decrease from 80` | Percentage | `272` |
| `10+5% tip on 80` | Percentage | `94` |
| `2*10% of 60` | Percentage | `12` |
| `(2*10)% of 60` | Expression | `12` |
| `2*10% off 60` | Percentage | `0.3333333333%` |
| `(2*10)% off 60` | Expression | `48` |
| `2*10% vat in 60` | — | No calculator match observed |
| `2*10% decrease from 60` | — | No calculator match observed |
| `200+10%/2` | Percentage | `210` |
| `200/10%` | Percentage | `2,000` |
| `200+10%*2%` | Percentage | `200.4` |
| `10%%` | Percentage | `10%` |
| `200+(10%*2)` | Expression | `200.2` |
| `200+10%+10%` | Percentage | `242` |

## Percentage result types

[REA evidence](type-evidence.json), ID `ev_15c20c6227861cc15d90c3b45bce30ed75d7016ea33a1ab18eb87c6d0d2c08c9`, used the same verified-field method and environment with the [type wrapper](type-capture.py). All 18 raw, normalized and rendered frames were retained; the wrapper cleared the query and exited 0. Process sampling was interrupted at shutdown; other limitations above also apply.

| Input | Category | Displayed result |
| --- | --- | --- |
| `10%/2` | Percentage | `5%` |
| `10%*2%` | Percentage | `0.2%` |
| `10%/2%` | Percentage | `5` |
| `10%+2%` | Percentage | `12%` |
| `10%-2%` | Percentage | `8%` |
| `10%+10%` | Percentage | `20%` |
| `200-10%/2` | Percentage | `190` |
| `200+10%%` | Percentage | `220` |
| `-10%` | — | No calculator match observed |
| `=10%` | — | No calculator match observed |
| `2*20% off 80` | Percentage | `0.5%` |
| `3*10% off 60` | Percentage | `0.5%` |
| `2*10% off $80` | Percentage | `0.25%` |
| `2*10% off (30+30)` | Percentage | `0.3333333333%` |
| `(2*10%) off 60` | Expression | `0.3333333333%` |
| `10% off 60*2` | Percentage | `108` |
| `2/10% off 60` | Percentage | `33.3333333333%` |
| `2*10% of 60+2` | Percentage | `12.4` |
