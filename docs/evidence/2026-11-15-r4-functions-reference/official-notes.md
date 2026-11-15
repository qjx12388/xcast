# Raycast calculator: official function and base notes

Accessed 2026-11-15. These are statements and examples in Raycast's published
manual, not observations of a running version. The manual labels its calculator
available on Mac, Windows and iOS, and the “More Units and Expressions” section
containing the function and base examples available on Mac and Windows.

## Documented expressions

The [Calculator manual](https://manual.raycast.com/calculator.md#more-units-and-expressions)
gives these examples:

| Input | Documented result or claim |
| --- | --- |
| `round(123.456, -1)` | `120` |
| `min(3, 5)` | A supported function example; no result stated |
| `sum(1, 2, 3)` | A supported function example; no result stated |
| `gcd(48, 18)` | A supported function example; no result stated |
| `max(2 hours 30 min, 200 min)` | `3 hours 20 min`; functions work with units |
| `255 to base 7` | `513` |

The [same manual](https://manual.raycast.com/calculator.md#what-raycast-understands)
also gives `square root of 625` and `2 power 10` as natural-language math
examples, and names `cot`, `csc`, `sinh` and `acos` among advanced trigonometric
functions. It does not specify their call syntax or angle convention in that
passage. The manual gives comma-separated function arguments, but does not define
a separate list literal, accepted arities, domains, rounding ties, base range,
invalid-input behavior, precision or copy representation. Do not infer those
contracts from examples alone.

The [macOS 2.12 changelog, November 13, 2026](https://www.raycast.com/changelog)
describes `sum(1, 2, 3)` and `max(2 hours 30 min, 200 min)` as
“function-style lists”, gives `round(23.456, 1)`, and claims conversion to
“any base up to 36”. It does not establish the lower base limit or other edge
cases. These remain published claims rather than runtime measurements.

## Proposed bounded first slice and native corpus

Measure simple numeric function calls before extending grammar: the documented
`round(123.456, -1)`, `min(3, 5)`, `sum(1, 2, 3)` and `gcd(48, 18)`, plus
`max(2, 3)`. Probe nesting and arithmetic arguments with `sum(1, 2*3)` and
`min(1+2, 4)`, then invalid or ambiguous forms `sum()`, `min(1)`,
`sum(1,)`, `sum(1, 2) extra` and an application-name collision. Observe result,
category, formatting, copy value and absence separately on each platform.
Select a small numeric-only implementation only after those observations; defer
unit-valued functions and unconstrained list syntax until their semantics are
measured. Test `255 to base 7` and boundary cases such as `0 to base 2`,
`-15 to base 16`, `10 to base 1`, and `10 to base 37` separately before
choosing a base-conversion contract. These additional inputs are proposed probes,
not documented claims or measured behavior.
