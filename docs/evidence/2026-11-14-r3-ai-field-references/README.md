# AI Command field references acceptance

This partial R3 slice adds an explicit local AI Command template workflow to both
desktop clients. It uses prepared leaf snippet references and up to three shared
arguments, and shows the rendered prompt before a separate send action. Local
template preparation and preview require no XCast account. Sending uses the
user-configured AI provider.

The [public-source reference](reference.md) establishes arguments, selected text,
default triple-quote delimiters and `raw`. It does not establish exact delimiter
bytes, embedded-quote escaping, reference layering or the serialized provider
request. These choices remain provisional XCast policy, pending native comparison.
No live Raycast AI submission or user configuration was used.

## Rendering and submission policy

Root argument/context values receive literal `"""` delimiters after their modifier
chain unless that occurrence uses `raw`. A referenced child renders as plain
snippet content, then its outer modifiers run, then the whole reference receives
one delimiter pair unless the reference uses `raw`. Child `raw` does not remove
the enclosing delimiter. Embedded triple quotes remain literal; these delimiters
are formatting, not a prompt-injection security boundary. Inserted argument,
default, clipboard and selection values are never parsed again.

References retain their prepared content through child database edits. Missing or
ambiguous names, nested references, conflicting argument definitions, invalid
choices and more than three distinct arguments fail explicitly. Templates support
the existing date/time/day/datetime, UUID and clipboard vocabulary plus AI-only
`{selection}`, including modifiers. Selection retains literal snippet/Quicklink
behavior outside this explicit AI flow. Unsupported token syntax follows the
existing literal-text policy.

Context-free input and transformed-size validation runs before native context
acquisition, without generating UUIDs. The rendered template is limited to 40,000
UTF-8 bytes; final prompt construction and conversation limits remain in force.
Date context captures one clock only when used. macOS clipboard access uses the
existing privacy-aware adapter. The portable client rejects clipboard placeholders
and offers an explicit Selection Preview text field instead of capturing another
application's selection.

Preparing and previewing create no model request. Send uses the stored rendered
preview; edits require a new preview. Ordinary chat, macOS ordinary sends and
continuations, CLI input and retry keep literal behavior. Retry reuses the already
sent prompt rather than acquiring fresh context or re-expanding its braces.
Saved AI Command libraries remain in R6.

## Validation

| Platform | Automated tests | Release builds |
| --- | --- | --- |
| macOS ARM64 | Core all features: 174; launcher: 30 library + 59 binary; desktop: 331 with serialized scheduling | Core all features, launcher, desktop |
| Linux ARM64 | Core: 172; launcher: 36 library + 59 binary | Launcher |

macOS commands are `cargo test --locked -p xcast-core --all-features`,
`cargo test --locked -p xcast-launcher`, `cargo test --locked -p xcast-desktop`,
and corresponding `cargo build --release --locked -p <package>` commands (core
also uses `--all-features`). Logs and toolchain details are under `macos/`.
Subprocess timezone checks are not additional top-level tests.

The final macOS desktop suite passes with `-- --test-threads=1`
(`macos/desktop-test-serial.log`). Two default parallel runs each passed 330/331
and timed out in the existing OAuth extension worker test; both failure logs are
retained. That test passes alone (`macos/desktop-oauth-isolated.log`). It uses
Seatbelt, Node, loopback HTTP and macOS Keychain with a 40-second deadline.
Scheduling sensitivity is plausible, but its root cause remains unresolved;
the serialized pass does not certify reliable parallel execution.

On macOS, open **AI Commands**, enter the template in the prompt field, choose
**Prepare AI Command Preview…**, supply arguments, then **Preview Prompt** and
**Send Preview**. On the portable client, open **AI Commands**, choose
**AI Command…**, enter a template, **Prepare Command**, supply arguments and
explicit selection text, then **Preview Command** and **Send Command**.

The [Linux reproduction and results](linux/README.md) use an isolated
Docker/Xvfb/Openbox session and loopback mock provider. The harness asserts no
provider request or history write during preparation/preview, reference snapshots
through database edits, preview invalidation after input edits, exact submitted
prompt bytes, shared arguments, selection, root/reference quoting and raw
references. Retry retains the sent prompt, ordinary chat keeps braces literal,
and unsupported clipboard context sends no request or history change. Retained
screenshots were visually inspected for the prompt, invalidation and clipboard
error; exact provider content is asserted separately.

The [independent source review](source-review.md) covers rendering boundaries,
context acquisition order, preview snapshots and literal ordinary send paths.
It found a deterministic combined instruction/input limit failure after a native
clipboard read; the fix moves that check before context acquisition and adds a
regression with panicking context closures. Quote delimiters do not prevent
prompt injection. Native GUI and reference-runtime equivalence remain open.

Source, local artifact and evidence checksum manifests identify the validated
state. Retained logs have trailing whitespace normalized. Compiler warnings
remain.

## Open gates

Exact native Raycast quoting, reference/child order, context timing and errors
remain unverified. Native macOS GUI/context acceptance and native Windows
verification remain open. The user explicitly left Windows verification open
after GitHub Actions billing/spending limits blocked validation; Linux results do
not certify Windows. Wayland, physical keyboard and assistive-technology checks
remain outside this acceptance. R3 and overall parity remain incomplete.

No tag, public release or packaging change is part of this slice. Local release
builds are validation artifacts.
