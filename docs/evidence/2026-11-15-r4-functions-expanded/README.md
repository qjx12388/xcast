# R4 expanded functions and constants

This slice follows the precision and numeric-boundary work. It aligns measured offline functions and constant expressions with Raycast 2.12.1.0. Root Search, calculator history and the permission-gated AI tool share the implementation. Local calculations need no account or network. No dependency, tag or release is added; extension permissions are unchanged.

## Reference contract

`native.jsonl` contains 92 actual native responses/errors (57 displayed results and 35 rejected expressions), selected from the [98-case function inventory](../2026-11-15-r4-function-matrix-reference/README.md) and its 19-case independent combination review. `corpus.txt` lists the same inputs. The Rust integration test compares each displayed description or rejection without loading Raycast. The existing 362-case numeric corpus remains enabled.

The direct probe constructs `Calculator({locale: "en-US"})` without application locale profiles, rates or fetchers. The [engine setup](../2026-11-15-r4-engine-reference/README.md) records its source and installed module hashes. XCast never loads proprietary Raycast code. [Thirteen native GUI observations](../2026-11-15-r4-function-matrix-reference/gui-README.md) separately establish displayed function/constant results; they do not prove clipboard semantics.

## Implemented behavior

- Tangent, inverse trigonometric functions, hyperbolic/inverse hyperbolic functions, exponent, base-two/base-ten logarithms and cube root share checked numeric evaluation. Domain errors and invalid arities do not produce calculator rows.
- Inverse trigonometric results retain `rad`, including prefixed operands and addition in either order. Measured degree/radian conversion and nested trigonometric evaluation preserve their observed values. Explicit base conversion removes the angle unit.
- `e`, `tau`, `phi`, `pi` and `π` work within supported explicit expressions using measured decimal constants, including mixed base expressions. Bare names remain outside this slice's search-claiming contract.
- Function-specific unit behavior follows observations: trigonometric degree input converts to radians, other sampled units supply numeric magnitudes, and square/cube root reject the sampled unit arguments.

Native observations cover cases, not every possible function/unit/operator combination. Named `factorial(...)` and `atan2(...)` remain rejected, matching the sampled engine behavior.

## Verification

On macOS, 209 core unit tests and two integration tests covering 454 corpus expressions passed; the core development build and desktop release build succeeded. Native GUI acceptance passed 159 positive cases, 17 rejected expressions and two application-fixture checks, with 159 owned-window screenshots. The desktop executable SHA-256 was `7f2a7e12df6a3081fc4c68ea811225a4370daea5451d7179d48930ab8ac327a5`; the final harness hash is in `source.sha256`. On Linux ARM64, 207 core unit tests, the two integration tests covering 454 expressions, and 36 launcher-library plus 62 launcher-binary tests passed; release builds succeeded. Test logs and GUI results are retained under `macos/` and `linux/`.

The frozen source hashes in `source.sha256` match the Git index for this slice; the working tree has moved on to the next grammar slice. `SHA256SUMS` records the evidence artifacts. Earlier GUI attempts remain alongside the successful run: screenshot capture exited without a diagnostic twice, another attempt timed out setting an input, and a later run found that `2π` did not produce an XCast calculator row. The successful run checks `2*π`; implicit multiplication is not covered by its pass.

Separate Raycast GUI observations found `2π` displayed `6.2831853072`. Decimal-comma searches `1,2`, `1,2345`, `0,5`, `-1,2`, and `1234,567` produced calculator results; no Calculator row was observed for `1,234`, `123,456`, `1,234.5`, `=1,234`, or `=1,234.5`. These are individual GUI observations with the exact input verified, distinct from the offline engine corpus, and an absent row is not proof of universal rejection. Filtered AX text is retained in `macos/raycast-*-observations.json`; screenshots were omitted because the Raycast window could contain unrelated private results. No calculator result was activated and the clipboard was not read or written.

## Remaining work toward 100%

Continue with the [grammar reference](../2026-11-15-r4-grammar-reference/README.md): comma-number parsing versus function lists, implicit multiplication, factorial (including noninteger and infinity behavior), and bare-constant GUI/search ambiguity. Then follow the roadmap through specialized/compound units, chemistry/pace/data-transfer/music, dates/workdays/time zones/place names and opt-in online services.

Native copied values, complete locale behavior, Linux GUI and native Windows acceptance remain open. Windows stays open by explicit user choice after Actions billing blocked validation. Existing limits (512 input bytes, depth 32, bounded tokens/arguments/rationals and decimal domain) and f64 transcendental evaluation remain. Passing this finite corpus does not establish universal numeric fidelity or 100% product parity.
