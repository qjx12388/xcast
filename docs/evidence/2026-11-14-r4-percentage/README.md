# Numeric percentage phrases — partial R4

2026-11-14. This adds five complete numeric phrase forms to the shared offline
calculator; it does not close CALC-01 or general Raycast calculator parity.

## Reference and implementation

The [official manual examples](../2026-11-14-r4-percentage-reference.md) and
[bounded Raycast macOS 2.12.1.0 display observations](../2026-11-14-r4-percentage-native/README.md)
establish percentage-of, discount, tip total, included VAT and decrease. Examples
are `52% of 900` → `468`, `20% off 80` → `64`, `15% tip on 80` → `92`,
`20% vat in 120` → `20`, and `15% decrease from 813` → `691.05`.

`calculator_entry` now recognizes these anchored phrases before its unchanged
evalexpr fallback. Rate and amount are finite numeric literals; signs, decimals,
exponents, ASCII case-insensitive phrase words and whitespace are accepted.
The phrase branch is limited to 512 bytes and at most three phrase words after
`%`; additional words and operand expressions do not match. Existing `=` support,
unit conversion routing and application-name guards remain. All calculations
remain local and account-free; no dependency, storage or permission change occurs.

Discount/decrease subtract the percentage portion. Tip adds it. VAT computes the
tax already included in the amount (`amount × rate / (100 + rate)`); `-100%` has
no finite result. Nonfinite operands and results are rejected. Numeric percentage
titles and copy/tool targets use the existing unit-conversion formatter: up to
12 significant digits with a 12-decimal-place cap, with raw floating-point strings
below `1e-9` and at/above `1e12`. This suppresses common noise (`20% of 3` → `0.6`)
without rounding small finite values to zero; it is an XCast policy, not a
decimal-money or Raycast rounding contract. Ordinary arithmetic is unchanged.

Both Root Search clients, core Store search, history consumers and the opt-in AI
calculate tool use the shared entry. Core/desktop valid phrases replace catalog
matches; the portable launcher inserts them first. Malformed ordinary queries
remain eligible for application search. Results are ephemeral until an existing
user action explicitly records history; search creates no calculator sync item.

## Verification

- macOS: 183 core tests with all features, 339 serialized desktop tests and core
  and desktop release builds passed. [Logs and source/artifact hashes](macos/).
- Core checks cover all five forms, signed/zero/decimal/exponent operands, case,
  whitespace, both prefix forms, small values, malformed/trailing words,
  nonfinite/overflow and undefined VAT. Existing binary remainder and arithmetic
  precedence are exercised without rewriting `%`.
- Store checks cover exact-title application precedence, malformed-title lookup,
  zero limit, no persisted calculator entries and no calculator sync item.
  AI tool checks cover numeric tip output and denied permission.
- Linux ARM64: 181 core, 36 launcher library and 62 launcher binary tests passed,
  followed by the release build. [Command, logs and hashes](linux/README.md).
- [Native macOS acceptance](macos/native/README.md) passed on the final release
  executable: all five numeric percentage forms, four unit families, arithmetic
  and an owned `1Password` application fixture. Only owned AX rows/window images
  were retained; no clipboard action ran. Root inspected the tip and VAT images.
- Read-only review found ordinary floating-point display noise; percentage
  output now reuses the unit formatter, with `0.6`/`0.3` regression checks.
  The reviewer found no further concrete defect and did not independently rerun
  suites. Raycast's two decimal displays also have a retained REA process capture,
  with its wrapper/target limitations recorded in the reference evidence.

Retained test/build logs have trailing whitespace and extra final blank lines
removed; no output lines were omitted. `SHA256SUMS` identifies the evidence files.

## Open gates

Currency symbols/formatting, split bills, ratios, postfix percentages, mixed
arithmetic, broader natural-language math, precision and locale rules remain
open. Raycast displayed `200 + 10%` as `220`, `200 + 10% * 2` as `200.2`, and
`(200 + 10%) * 2` as `440`; these observations require a deliberate precedence
grammar and do not justify globally replacing `%` with division by 100.
Copied Raycast values were not inspected. No Linux GUI check or native Windows
verification is claimed; Windows remains open at the user's explicit choice.
The preceding rich-snippet reference and live Chromium extraction gates are
unchanged. All R1–R12 closure gates remain in the roadmap.
