# Raycast calculator: percentage reference

Source: [Raycast Calculator manual](https://manual.raycast.com/calculator.md), accessed 2026-11-14. This is documentation research, not a native-app test. The manual describes the calculator as available in Root Search and labels the general calculator Mac, Windows and iOS; its “More Units and Expressions” section is labeled Mac and Windows. These examples concern Root Search and do not specify the `{calculator}` AI placeholder workflow.

## Documented examples

| Expression | Documented behavior |
| --- | --- |
| `52% of 900` | A percentage between values; the manual gives no result. |
| `20% off 80` | A discount; the manual gives no result. |
| `15% tip on $80` | `$92.00`, total including tip. |
| `20% vat in 120` | `20`. |
| `25% off $60 split 3` | `$15.00` each. |
| `15% decrease from 813` | `691.05`. |
| `750 m as % of 3 km` | One value as a percentage of another, even with different units; no result stated. |
| `1/8 is what %` | `12.5%`. |
| `$1000 at 5% for 10 years compounded annually` | `$1,628.89`. |

The money, unit ratio, fraction and compound-interest examples are in “More Units and Expressions”; the first two are in the general section. All rows above cite the linked manual. The examples do not establish a complete grammar or general rules for precedence, associativity, whitespace, case, synonyms, currency, rounding, negative or zero values, invalid inputs, or display versus copied output. The VAT example alone does not establish an interpretation for other tax expressions.

## Bounded native observation corpus

Record platform, Raycast version, system locale, exact query, whether a calculator result appears, displayed result, copied result, and any delay. Start with the documented examples above. Then observe these variations without assuming their results:

- `10% of 200`, `200 * 10%`, `10%`, `200 + 10%`, `200 - 10%`.
- `10%2`, `10 % 2`, `200 + 10% * 2`, `(200 + 10%) * 2` to distinguish remainder, percentage and precedence behavior.
- `15% tip on $80`, `15% tip on 80`, `0% tip on $80`, `15% tip on -80`.
- `20% vat in 120`, `20% tax on 100`, `0% vat in 120`, `-20% vat in 120`.
- Case and spacing variations, decimal and grouped numbers under a recorded locale, an incomplete expression such as `10% of`, and a zero denominator for ratio forms.

Record unsupported and ambiguous inputs explicitly. Native observations are needed before treating these variants or an implementation policy as Raycast parity.
