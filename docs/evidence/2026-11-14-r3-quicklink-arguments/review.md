# Quicklink arguments source review

Reviewed shared argument parsing and value encoding, desktop create/edit, CLI
and launch paths, and portable validation, form and background launch paths.
No host GUI, clipboard or Keychain was used. Package tests and GUI acceptance
are reported separately. No material source-review finding remained after the
repair below.

## Finding resolved

Desktop create/edit and CLI `add-link` initially accepted malformed or more
than three distinct arguments and only rejected them on launch. They now parse
and enforce the argument limit before saving. Imported entries remain literal
until explicitly edited and are validated when launched.

## Reviewed behavior and limits

The shared renderer resolves required and default values, reuses named inputs,
limits distinct arguments to three and percent-encodes UTF-8 value bytes while
preserving literal target text. Portable validation probes the template at
edit time and validates the final rendered URL before opening. Its argument
form retains values on validation or background-open failure, prevents actions
while the launch is pending, and records usage after successful opening.
Desktop uses the same argument renderer and preserves the form on errors.

The [public reference](reference.md) does not establish the complete encoding
character set or all native parsing and error behavior. Modifiers, options and
other dynamic placeholders remain outside this slice. Source inspection is not
native Raycast or native GUI acceptance; Windows native verification remains
open after the Actions billing/spending block, as the user requested.

## Reviewed source SHA-256

```text
62325c3da70dfe1c9df218961ffa6d2706bcdb3de9509f57d860e42d83a01ac9  crates/xcast-core/src/arguments.rs
736d800ab1631c2414b0ffac8365c07ce02bba37032d0c03fe750206f8280329  crates/xcast-core/src/lib.rs
5ce662a90da5cc22f1b3d962190670b2ea400f612c2a37516353da1eabb3dbee  crates/xcast-desktop/src/main.rs
47fab9bab8337d23d1273f57e4cae8657639403349fc164b41de8e2c2c3c73ec  crates/xcast-launcher/src/main.rs
83e9b71ac9d2cdf03dbac3af654e9504bbe559b1a851c63e3bb0d5c3c2a36981  crates/xcast-launcher/src/lib.rs
```
