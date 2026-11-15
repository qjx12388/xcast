# Trailing plus for unit expressions

Twenty-four observations were captured offline with the Raycast 2.12.1.0 macOS arm64 calculator engine, locale en-US, on 2026-11-15. This is engine evidence, not GUI or clipboard validation. The sample covers trailing operators, nearby malformed expressions, parentheses, incompatible units and scalar controls. Native accepts a single trailing operator at the top level; a double operator or one inside parentheses is rejected.

The implementation only accepts a single top-level trailing `+` on an existing successfully parsed quantity with a unit, using the existing quantity route. Fifteen records are checked through both plain and explicit routes, including successful expressions and rejection controls. Trailing `-`, `*`, `/`, scalar-only expressions and arbitrary malformed input remain outside this change. The raw fixture includes errors as engine errors, which correspond to no XCast calculator result.
