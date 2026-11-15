# R4 ratio percentages — partial parity

The shared calculator accepts checked arithmetic followed by `is what %`,
`is what percent`, `as %` or `as percent`, and comparisons using `is what % of`
or `as % of`. Examples include `1/8 is what %` → `12.5%`, `(1+1)/8 is what %`
→ `25%`, `750 m as % of 3 km` → `25%`, and `$2 is what % of $8` → `25%`.
Matching euro comparisons also work. Compatible quantities reuse the existing
unit converter. Everything in this slice works offline without an account.

The existing evalexpr syntax tree is evaluated with checked f64 operations for
ratio operands, including real division, parentheses, signs, remainder and
right-associated exponent chains. Functions, variables, statements, invalid
nesting, zero divisors and nonfinite intermediate/results are rejected. The
ratio route has a 512-byte limit, a pre-parse parenthesis nesting limit of 32,
and an evaluation-depth limit of 32. Rejected inputs can still match ordinary
application search. Ordinary arithmetic retains its existing evaluator.

Formatting reuses `format_conversion`: up to 12 significant digits, capped at
12 decimal places, with f64 `to_string` below absolute 1e-9 or at/above 1e12.
ICU en-US grouping then formats the ratio and appends `%`. This is bounded f64
precision, not a claim of exact decimal or arbitrary integer arithmetic.
The display string, including grouping and `%`, is the XCast copy/tool target
and survives explicit calculator-history recording and reopen. Native copying
was not exercised; these target rules remain an XCast policy pending comparison.

[Native Raycast 2.12.1.0 observations](../2026-11-14-r4-ratio-reference/README.md)
provide the displayed reference cases and their limitations. The parenthesized
exponent regression cases also protect implementation semantics; not every
accepted arithmetic expression was independently measured in Raycast.

Verification:

| Platform | Result | Evidence |
| --- | --- | --- |
| macOS ARM64 | 186 core tests, 339 desktop tests, release build, 15 native result cases and application-search fixture guard passed | [macOS](macos/README.md) |
| Linux ARM64 container | 184 core, 36 launcher library and 62 launcher binary tests, release build passed | [Linux](linux/README.md) |
| Windows | Native validation remains open by the user's explicit choice after GitHub Actions billing blocked the job | No native result claimed |

Store tests verify result priority, zero limits, ephemeral search/no sync, and
malformed-ratio application fallback. AI tests verify the existing calculate
permission and percentage string result. History tests verify persistence.
Read-only review found no remaining concrete defect in this delta; the reviewer
did not rerun tests. All `.log` files have trailing whitespace and extra final
blank lines normalized; output lines are otherwise retained. `SHA256SUMS`
covers this evidence directory except the manifest itself.

Remaining work includes cross-currency rates, monetary percentage phrases and
split bills, postfix/mixed percentage grammar, broader unit vocabulary, general
precision/locale rules, native copied output, and native Windows acceptance.
Ordinary evalexpr arithmetic still uses integer division and left-associated
exponents; unifying that path with the verified real arithmetic remains open.
No Linux GUI run was performed. This slice does not close R4 or any other
roadmap closure gate.
