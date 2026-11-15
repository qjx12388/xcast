# Argument options: public reference

First-party documentation accessed 2026-11-14 via HTTP. No Raycast native
probe was performed.

## What is documented

[Dynamic Placeholders: Argument Options](https://manual.raycast.com/dynamic-placeholders#arguments)
says to present a predefined set of choices with an `options` parameter and
gives this example:

```text
{argument name="tone" options="happy, sad, professional"}
```

The same section says each unnamed argument creates an input, up to three;
matching names reuse one value. Arguments are required unless a `default` is
specified, which makes them optional. Its examples of defaults do not combine
`default` and `options`, and it does not state a default choice or whether a
default must be one of the choices.

The [Quicklinks](https://manual.raycast.com/quicklinks#dynamic-placeholders)
and [Snippets](https://manual.raycast.com/snippets#dynamic-placeholders)
pages both describe dynamic placeholders in their respective content. The
dynamic placeholders page introduces arguments in those contexts and does not
mark the argument row with a context footnote. The pages do not separately
demonstrate the options control in each context or establish identical UI
across Mac, Windows and iOS.

The [modifier documentation](https://manual.raycast.com/dynamic-placeholders#modifiers)
says Quicklink placeholder values are percent-encoded by default. It does not
specify every encoded character or the complete interaction of modifiers and
choices. Literal template text is distinct from a chosen value.

## Unestablished behavior

The example shows commas and spaces but does not define a complete grammar:
escaping commas or quotes, trimming, empty choices, repeated choices, maximum
choice count or length, Unicode normalization, and malformed attributes are
unspecified. It does not say whether arbitrary typed values are accepted, how
choices are filtered or ordered, whether the first option is preselected,
whether selection is required, or what happens to a default not present in the
list. Matching argument names share a value, but conflicts between their
`options`, defaults, or other attributes are not specified. Native comparison
is needed before claiming fidelity for these details.

## Recommended scoped implementation

Support the documented double-quoted, comma-separated example in both
Quicklink and snippet argument forms, with a visible selectable choice control
and the existing named-value sharing and required/default handling. Apply the
existing Quicklink value encoding after choice selection; snippet values remain
text. Use explicit, documented conservative rules for empty items, whitespace,
escaping and conflicting repeated definitions rather than presenting them as
Raycast rules. Preserve values on validation errors and cancel without
launching or expanding. Native tests should establish selection, defaults and
free-text behavior before making stronger parity claims; options do not imply
support for unrelated dynamic placeholders or modifiers.
