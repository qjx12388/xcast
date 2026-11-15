# Dynamic placeholder modifiers: official reference

Raycast's [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders#modifiers), accessed 2026-11-14 via HTTP, identifies its last modification as 20 August 2026. No native Raycast, browser GUI, clipboard or Keychain probe was performed.

## Documented pipe modifiers

The manual says modifiers transform a placeholder's value using syntax such as `{clipboard | uppercase}`, and that they work on **all placeholders**. It documents the following ([source](https://manual.raycast.com/dynamic-placeholders#modifiers)):

| Modifier | Documented operation |
| --- | --- |
| `uppercase` | `Foo` → `FOO` |
| `lowercase` | `Foo` → `foo` |
| `trim` | Removes whitespace at the beginning and end. |
| `percent-encode` | Replaces special characters with percent-encoded equivalents; `Foo Bar` → `Foo%20Bar`. |
| `json-stringify` | Makes a JSON string, including its enclosing quotes; `Foo "Bar"` → `"Foo \"Bar\""`. |
| `raw` | Opts out of context-dependent default formatting. |

The manual shows chaining with `{clipboard | trim | uppercase}` but does not expressly specify evaluation order. Left-to-right is a reasonable inference from the example, not an established native result for noncommuting transforms. It says Quicklinks percent-encode special characters by default, while AI Commands wrap placeholders in `"""`; `{clipboard | raw}` opts out of that default formatting. It does not specify the order of explicit transforms versus automatic formatting, whether explicit `percent-encode` is encoded again, or how `raw` behaves at different positions in a chain.

The page introduces placeholders for Quicklinks, Snippets and AI Commands and lists applicability restrictions for individual placeholders. Its unqualified statement that modifiers work on all placeholders is broader than any specific example; it does not give an example or runtime result for every placeholder and context. In particular, behavior on non-text effects such as cursor positioning, nested snippet content, and argument attributes is not explained. The [Quicklinks](https://manual.raycast.com/quicklinks#dynamic-placeholders) and [Snippets](https://manual.raycast.com/snippets#dynamic-placeholders) pages also refer to dynamic placeholders; they do not supply a per-modifier compatibility matrix.

## Date/time parameters are separate

The same manual documents `offset` for date/time placeholders, including signed minutes (`m`), hours (`h`), days (`d`), months (`M`) and years (`y`), multiple offsets such as `{date offset="+2y +5M"}`, and no space after the sign. It documents custom `format` and `locale` attributes, their mutual exclusion, and locale support for `{date}`, `{datetime}`, `{time}` and `{day}` ([offset](https://manual.raycast.com/dynamic-placeholders#date--time-offset), [format](https://manual.raycast.com/dynamic-placeholders#custom-date-formats), [locale](https://manual.raycast.com/dynamic-placeholders#date--time-locale)). Although the page calls offset a modifier, these attribute forms are distinct from pipe transforms and require date/time functionality and platform-dependent formatting.

## Unspecified behavior and recommendation

The manual does not define whitespace grammar around pipes, modifier case sensitivity, unknown or malformed modifiers, escaping, Unicode case mapping, whitespace classification, precise URL encoding character set, JSON escaping policy, chain evaluation order, or interaction between default formatting and `raw`/explicit encoding. It does not show how a repeated named argument with differing modifiers should render, whether inserted content is reparsed, or results across native platforms. Do not present implementation decisions in these areas as verified Raycast behavior.

A bounded first implementation should support the five documented text transformations, chaining and `raw` on existing value-producing placeholders in Snippets and Quicklinks, including named arguments, without introducing date/time or AI features. Preserve the existing default Quicklink encoding unless `raw` is present, avoid reinterpreting inserted values as templates, and explicitly document provisional chain order and encoding interactions. Cover the examples, noncommuting chains, JSON quotes and Unicode, repeated named arguments, default/explicit encoding and malformed syntax. Native comparison is still required to establish the unspecified semantics and complete all-placeholder fidelity.
