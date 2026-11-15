# Native Raycast money and split reference

On 2026-11-14 local time, Raycast for macOS 2.12.1.0 Root Search was queried. The separately measured SHA-256 of `/Applications/Raycast.app/Contents/MacOS/Raycast` was `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`; global AppleLocale readback was `en_US`. These are environment observations rather than proof of every effective calculator locale setting.

[REA process evidence](process-evidence.json), ID `ev_b9d957683fc422a32c9b4fc33974387fef38526a476ccee2f7b9e47586c779da`, retains all filtered terminal output of the [wrapper](capture.py), which set each exact query through the [AX helper](ax-helper.swift), verified the query field and waited 0.8 seconds before extracting calculator fields. The helper contains the then-current PID and is not portable as-is. REA captures helper output, not the raw AX tree or an independently bound Raycast executable. The wrapper cleared the query and exited 0. All 25 raw frames were retained; REA's overall truncation flag reflects interrupted process sampling at shutdown. Filesystem effects, network activity and inherited environment were not observed by REA. No results were activated, clipboard content accessed or settings changed.

| Input | Displayed result |
| --- | --- |
| `25% of $60` | `$15.00` |
| `25% of €60` | `€15.00` |
| `25% off $60` | `$45.00` |
| `25% off €60` | `€45.00` |
| `15% tip on $80` | `$92.00` |
| `15% tip on €80` | `€92.00` |
| `20% vat in $120` | `$20.00` |
| `20% vat in €120` | `€20.00` |
| `15% decrease from $80` | `$68.00` |
| `15% decrease from €80` | `€68.00` |
| `25% off $60 split 3` | `$15.00` |
| `15% tip on $80 split 3` | `$30.67` |
| `$60 split 3` | `$20.00` |
| `60 split 3` | `20` |
| `$0.10 split 3` | `$0.03` |
| `$1 split 8` | `$0.13` |
| `15% tip on $0.10` | `$0.12` |
| `$60 split 2.5` | `$24.00` |
| `$60 split 0` | No calculator match observed |
| `$60 split -3` | `-$20.00` |
| `0% tip on $80` | `$80.00` |
| `-20% vat in $120` | `-$30.00` |
| `25% OFF $1,200` | `$900.00` |
| `25% off 60 USD` | `$45.00` |
| `25% off ($40 + $20)` | `$45.00` |

All these results were categorized Expression. No match applies only to the exact query and session; displayed strings do not establish copied output, tie handling generally, other currencies/locales, or the full grammar.

A subsequent rounding follow-up did not obtain verified Root Search access. [First failure](invalid-rounding-evidence.json) and [retry](invalid-rounding-retry-evidence.json) stopped at the first query, so neither supplies result or absence evidence. A subsequent verified rounding capture succeeded. Copied output remains open.

## Follow-up captures

The following captures used the same verified-field wrapper and environment. Each exited successfully and retained all terminal frames; process sampling was interrupted at shutdown. The first two failed attempts above are not result evidence. Cross-currency output is rate-dependent. These bounded observations do not establish a general grammar or copied output.

### Rounding and currency

[Evidence](rounding-evidence.json), ID `ev_048c8ec86ea4b39ce1cd1012ca3fbf5affb5dbd01c6b174b9a37d4d51a4f1321`; [capture](rounding-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `$1 split 8` | Expression | `$0.13` |
| `$-1 split 8` | Expression | `-$0.13` |
| `-$1 split 8` | Expression | `-$0.13` |
| `$1.005 split 1` | Expression | `$1.01` |
| `$2.675 split 1` | Expression | `$2.68` |
| `0% of $-0.01` | Expression | `$0.00` |
| `20% off $-80` | Expression | `-$64.00` |
| `25% of £60` | Expression | `£15.00` |
| `15% tip on £0.10` | Expression | `£0.12` |
| `25% of ¥100` | Expression | `¥25` |
| `¥100 split 3` | Expression | `¥33` |
| `100 JPY split 3` | Expression | `¥33` |
| `£1 split 8` | Expression | `£0.13` |
| `15% tip on $0.10 split 2` | Expression | `$0.06` |
| `15% tip on $0.10 split 3` | Expression | `$0.04` |
| `5% tip on $0.10 split 2` | Expression | `$0.05` |
| `10+5% tip on $80` | Expression | `$94.00` |
| `(10+5)% tip on $80` | Expression | `$92.00` |
| `$60 split (1+2)` | Expression | `$20.00` |
| `$40+€20` | Expression | `€56.29` |
| `0% off $9007199254740993` | Expression | `$9,007,199,254,740,993.00` |
| `$9007199254740993 split 1` | Expression | `$9,007,199,254,740,993.00` |
| `25% off 1,200 USD` | Expression | `$900.00` |
| `25% off 60 EUR` | Expression | `€45.00` |

### Precedence

[Evidence](precedence-evidence.json), ID `ev_e33f0a3b3b050b3ecd319c5d1c0f9fa35cff96af7931517d053f33941e61e74d`; [capture](precedence-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `25% off $40 + $20` | Expression | `$45.00` |
| `25% off ($40 + $20)` | Expression | `$45.00` |
| `10% of 2+3` | Percentage | `0.5` |
| `10% of (2+3)` | Percentage | `0.5` |
| `10+5% tip on $80` | Expression | `$94.00` |
| `(10+5)% tip on $80` | Expression | `$92.00` |
| `$60 split 1+2` | Expression | `$62.00` |
| `$60 split (1+2)` | Expression | `$20.00` |
| `25% off $60 split 3+2` | Expression | `$16.50` |

### Final precedence

[Evidence](final-precedence-evidence.json), ID `ev_d439190cbc637af299698bc2b05011d32c077c93bb2fadd3ee93486eb525eed3`; [capture](final-precedence-capture.py).

| Input | Category | Displayed result |
| --- | --- | --- |
| `2 * 10% off $60` | Percentage | `0.3333333333%` |
| `10% of 2*3` | Percentage | `0.6` |
| `20% off $40 * 2` | Expression | `$64.00` |
| `15% tip on $80 split 2+1` | Expression | `$47.15` |
| `$60 split 2*3` | Expression | `$10.00` |
| `2+3 split 5` | Sum | `1` |
| `10% of $2 + 3` | Expression | `$0.50` |
| `($60 split 2)*3` | Expression | `$90.00` |
| `20% off -$80` | Expression | `-$64.00` |
