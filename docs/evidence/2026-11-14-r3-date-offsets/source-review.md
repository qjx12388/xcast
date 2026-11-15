# Date/time offsets: independent source review

Reviewed 2026-11-14. This is a source review, not native Raycast or interactive XCast verification. No host clipboard, GUI, or Keychain was accessed.

The parser accepts signed, bounded offset terms and validates them before rendering. Quoted offsets stop at the first closing brace, preventing an unclosed value from consuming a later placeholder. Unsupported date/time attributes without nested braces remain literal, including whitespace between `offset` and `=`. Unsupported attributes containing nested braces are rejected before clipboard or clock context is acquired, including through prepared references. Argument values and defaults remain literal. Substitution seams cannot form supported context tokens.

The renderer captures a single local clock for each invocation and uses checked wall-calendar arithmetic. Month and year changes clamp to the last valid day; terms apply in order. Magnitude and term-count bounds limit work and checked operations report overflow. Date/time output, DST behavior, term ordering and clamping are XCast policies, not verified Raycast fidelity.

Desktop copy and keyword dispatch use the prepared rendering path; the portable launcher also renders prepared snapshots and rejects clipboard placeholders. The keyword path identifies the prepared snapshot by keyword, revision, and template. Source review does not establish native input, focus, clipboard or Windows behavior; those gates remain open. Automated tests and builds are tracked separately by the implementation team.

## Reviewed source SHA-256

```text
fa1db7d318d3b335b97bb292897269c81106b72d54e64ef87e5fcebc67df3f55  crates/xcast-core/Cargo.toml
4d837b4e54a303c98ba008570b45b67b2e85febf5955c72643f7e7347c45b671  crates/xcast-core/src/arguments.rs
e77e1f0669def14fbfd10332a0a911df0fe3d2f4b98880ec1ca40641628b680d  crates/xcast-core/src/date_offsets.rs
0c11445d6ae108de739ac6335b2916eaf4f479f10cc656cb89eaaeb7ffdc07c5  crates/xcast-core/src/lib.rs
4a6fd24850201a3f8d2bae4a814c8d8e6999c710a84608807c9cabc2ca892c5d  crates/xcast-core/src/text_expansion.rs
073d98116572b3970b194498bdefd1eaec80b778e4d6eaf728f4d61a64691c66  crates/xcast-desktop/src/main.rs
1c71c32790e6568dd5edb16e87a67364d3294890cf7ef2425d022348fd7c8612  crates/xcast-desktop/src/text_expansion.rs
4730674ccdf59b19230ad395c883afe2bfd54eb6fc04ecf4a107de77ae6b544d  crates/xcast-launcher/src/main.rs
598ff4e61e789637cedbfbd75491a1481a4159b618d886fdd0be2f3e2a4dd54d  crates/xcast-launcher/src/snippet.rs
```
