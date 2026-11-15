# Independent source review

Reviewed the AI field-reference slice after the combined-input preflight fix. No source files were edited by this review. The review checked these SHA-256 hashes:

- `crates/xcast-core/src/arguments.rs`: `9978f8ee366917b9884ac28efbcdf2d6fff1b57bb9f0510cff15a05f71db5de9`
- `crates/xcast-desktop/src/ai_views.rs`: `cd378bf38558666fc223f764648b884549fbe7673f794aa34f702c7dd857c4b4`
- `crates/xcast-desktop/src/main.rs`: `d50ad509c166dfcad7d3746f44789a64adb89cd7a8ca83fc929ba853579c5dab`
- `crates/xcast-launcher/src/ai.rs`: `741b625486917c99c65ff3c5c52c37c2b799a2bdbd3102937e64ab72fc7b23ec`

The explicit command path stores a typed prepared snippet with reference boundaries; it does not accept reference boundaries from form JSON. Child values render as plain text before the outer reference modifier and wrapping. Values are not reparsed. Selection parsing is restricted to AI rendering and rejects tokens formed across reference seams. Default triple quotes and `raw` are formatting policy, not a prompt-injection boundary: embedded triple quotes are not escaped.

Preflight checks argument count, required and option values, modifiers, and context-free size before native context reads. It omits contextual tokens and does not generate UUIDs. Desktop additionally checks context-free instruction length plus fixed input length before clock or clipboard access; the regression test uses panicking read closures. Final contextual rendering checks the template size after transformations and wrapping. Context-dependent overflow can only be detected after the relevant read. The existing desktop prompt framing may make the final prompt longer than the 40,000-byte rendered-template limit.

The desktop draft retains the prepared template, form, settings, captured selection and rendered prompt in typed state. Argument options use the host dropdown handler, which updates the stored form; before an action runs, the active editable field's untrimmed text is flushed into the action's form snapshot. Preview uses privacy-aware clipboard access when required. Send Preview checks the current provider settings against the snapshot and sends the stored prompt with those saved settings. Preview metadata and prompt use separately sized Markdown fences to avoid embedded backticks closing them. The preview displays model, tools, conversation context and attachment excerpts.

Portable preview uses explicit selection text, rejects clipboard placeholders before clock access, and compares the template, selection and argument values with the stored preview before sending. It displays the conversation model, tools, previous-message count and attachment excerpts. Ordinary chat and retry continue through their existing send paths without template interpolation. Source inspection found no provider call or history mutation in the prepare/preview branches; explicit send starts the existing provider/history flow.

The initial review found a deterministic combined instruction/input length failure that could occur after a desktop clipboard read. The revised preflight and regression test address that case. No further concrete blocker was identified in the reviewed source. This is not a native UI, network, provider, Windows, or Raycast fidelity test. Selection capture timing, exact native delimiter behavior and prompt serialization remain unverified; see [reference.md](reference.md).
