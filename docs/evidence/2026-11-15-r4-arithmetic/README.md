# R4 ordinary arithmetic — partial parity

Root Search and the permission-gated AI calculator share real division, right-associated
powers, unary signs, grouped expressions and exact decimal/integer arithmetic. For
example, `1/8` displays `0.125`, `2^3^2` displays `512`, `(2^3)^2` displays `64`,
`0.1+0.2` displays `0.3`, and `9007199254740993+1` retains the exact grouped integer.
Search priority, application-name routing, zero-result limits, persisted history and
AI allow/deny behavior have regression coverage. Local use remains offline and
account-free; extension process permissions are unchanged.

The [earlier Raycast 2.12.1.0 reference](../2026-11-14-r4-postfix-reference/README.md)
measured `1/8` → `0.125` and `2^3^2` → `512`. The
[new reference capture attempts](../2026-11-14-r4-arithmetic-reference/README.md)
failed to verify Root Search and establish no broader native corpus. Other new
expectations are XCast behavior and mathematical regression cases, pending native
comparison. The retained native reference does not establish copied-output fidelity.

Ordinary arithmetic reuses the existing exact rational parser (512-byte input,
256 tokens, depth 32, bounded 4096-bit values and integer powers through 64).
Fractional/larger powers and legacy built-in function calls use the bounded floating
expression evaluator. That path corrects division and power association within
numeric function arguments while retaining integer, comparison and string argument
types. Quoted parentheses do not count toward structural nesting; overflowed numeric
function arguments are rejected. Legacy `math::sqrt(...)` syntax is retained for
compatibility; it is not evidence of Raycast function grammar parity.

Final ordinary numeric display rounds half away from zero to 10 decimal places,
trims trailing zeros and uses ICU en-US grouping. Very small magnitudes retain the
existing floating formatter. Exact nonzero values below floating range can still
underflow to zero; fractional powers/functions retain floating precision limits.
The f64 finite-range check also rejects exact outputs beyond that range. Broader
grammar, functions, lists, bases, locale and native copied output remain R4 work.

See [macOS validation](macos/README.md), [Linux validation](linux/README.md) and
[source fingerprints](source-state.json). macOS native acceptance checks XCast
displayed entries; Linux evidence covers ARM64 container tests/builds only.
Native Windows remains an explicitly open gate under the user's decision.
