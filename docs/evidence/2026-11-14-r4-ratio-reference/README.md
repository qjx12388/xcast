# Native Raycast ratio reference

On 2026-11-14 local time, Raycast for macOS 2.12.1.0 Root Search was queried with the synthetic inputs below. The separately measured SHA-256 of `/Applications/Raycast.app/Contents/MacOS/Raycast` was `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`. The current global AppleLocale readback was `en_US`; the earlier Raycast backend process environment reported `LC_ALL=en-US-u-ca-gregory-co-standard-cu-usd-fw-sun-hc-h23-ms-ussystem-mu-fahrenhe-tz-uslax`. These do not prove every effective calculator locale setting.

[REA process evidence](process-evidence.json), ID `ev_262946d7e468e73d1f073899c48917b99c4d1be7582751cc87b3a21cb3b2000f`, retains the filtered terminal output of the [wrapper](capture.py), which set each query using the [AX helper](ax-helper.swift), checked that Root Search held the exact query, waited 0.8 seconds, and extracted calculator labels. The helper is session-specific and includes the then-current PID. REA captured the wrapper's output, not an independently bound Raycast executable or a raw AX tree. All 18 raw terminal frames are retained without terminal truncation; REA reports overall truncation because process sampling was interrupted at shutdown. The wrapper exited 0 and cleared the query. Filesystem effects, network activity and inherited environment were not observed by REA.

| Input | Displayed result | Category |
| --- | --- | --- |
| `1/8 is what %` | `12.5%` | Percentage |
| `1/3 is what %` | `33.3333333333%` | Percentage |
| `2 is what % of 8` | `25%` | Percentage |
| `2/8 as %` | `25%` | Percentage |
| `-1/8 is what %` | `-12.5%` | Percentage |
| `1/-8 is what %` | `-12.5%` | Percentage |
| `0/8 is what %` | `0%` | Percentage |
| `1/0 is what %` | No calculator match observed | — |
| `0/0 is what %` | No calculator match observed | — |
| `1/8 is what % please` | No calculator match observed | — |
| `(1+1)/8 is what %` | `25%` | Expression |
| `1/(4+4) is what %` | `12.5%` | Expression |
| `1+1/8 is what %` | `112.5%` | Expression |
| `1/8 IS WHAT %` | `12.5%` | Percentage |
| `1 / 8  is  what  %` | `12.5%` | Percentage |
| `1/8 is what percent` | `12.5%` | Divide |
| `$2 is what % of $8` | `25%` | Percentage |
| `25% off $60 split 3` | `$15.00` | Expression |

No calculator match applies only to the exact query and session. These are displayed strings, not verified copied values; no clipboard content was read or changed, no result was activated, and copy behavior remains open. Other grammar, locales and versions are unverified.

An earlier [invalid capture](invalid-process-evidence.json), ID `ev_170e1c2cb66fa72fc7974f2e6ebf55637167e5cc7e2727baf57327b5492ada98`, ran while Raycast had no AX window and consequently printed no matches for every query. It does not establish any negative result; the wrapper was subsequently updated to verify the search field before classifying results.

## Arithmetic and quantities follow-up

The same method was used for these 14 inputs. [REA process evidence](quantities-process-evidence.json), ID `ev_71d810edba591c607a106ff1d3524e2016aa3de644cacc738c166ba0156bd508`, retains all 14 filtered output frames from [the wrapper](quantities-capture.py). The process exited 0 and cleared the query. Raw terminal output was not truncated; overall REA truncation reflects interrupted process sampling at shutdown. As above, the capture observes the helper output rather than an independently bound Raycast executable or raw AX tree.

| Input | Displayed result | Category |
| --- | --- | --- |
| `2^3^2 is what %` | `51,200%` | Expression |
| `-2^2 is what %` | `-400%` | Percentage |
| `(10%3)/8 is what %` | `12.5%` | Expression |
| `1/(1/0) is what %` | No calculator match observed | — |
| `1e2/8 is what %` | `1,250%` | Percentage |
| `750 m as % of 3 km` | `25%` | Percentage |
| `2 kg as % of 8 kg` | `25%` | Percentage |
| `1 kg as % of 8 m` | No calculator match observed | — |
| `2 as % of 8` | `25%` | Percentage |
| `2 / 8 as percent` | `25%` | Divide |
| `$2/$8 is what %` | No calculator match observed | — |
| `€2 is what % of €8` | `25%` | Percentage |
| `$2 is what % of €8` | `22.67875%` | Percentage |
| `1e309/8 is what %` | No calculator match observed | — |

The cross-currency value is an observation at this time and can depend on exchange rates. No copied output was tested. The earlier limits on negative results and generalizing grammar still apply.
