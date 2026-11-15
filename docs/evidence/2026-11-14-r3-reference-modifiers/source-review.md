# Referenced snippet modifiers: source review

Reviewed prepared reference parsing, seams, rendering and limits; desktop and portable form snapshots; context detection and clipboard privacy gates; and the macOS expansion helper's live, deferred and reply routes. No material source finding remains. This is source inspection, not native Raycast, accessibility, or host GUI acceptance. Builds and tests are reported separately.

A review found that a dynamic keyword typed during a prior insertion could remain literal: the deferred path replayed the delimiter without routing the match to the renderer. The helper now uses the same match dispatcher for live and deferred events and preserves the remaining input queue. The deferred route cancels an earlier interactive request when later typing arrives. Runtime behavior still needs native interaction verification.

Prepared snippets retain child boundaries and modifier plans across forms, reject template tokens formed across reference seams, and preserve literal inserted values. Modified child intermediates are capped, while expansion output retains its existing limit. Desktop expansion requests identify the keyword, text and plan revision; configuration changes reject stale requests. Clipboard context is acquired only when a parsed placeholder requires it, respecting the existing desktop privacy request; the portable launcher rejects clipboard placeholders before obtaining clock context. Reference processing and native parity limitations are described in [reference.md](reference.md).

## Reviewed source SHA-256

```text
289d05daac114ffa6005678344ee8ff9f8dae33e3036269c5578132a06bd8f8b  crates/xcast-core/src/arguments.rs
c33092b2ef439878708971183097c70b4ec828f77d5d6ec9275c40d32c0448be  crates/xcast-core/src/lib.rs
4a6fd24850201a3f8d2bae4a814c8d8e6999c710a84608807c9cabc2ca892c5d  crates/xcast-core/src/text_expansion.rs
073d98116572b3970b194498bdefd1eaec80b778e4d6eaf728f4d61a64691c66  crates/xcast-desktop/src/main.rs
bb1458c65fab52c98cb2b9c7354fe66871a0dd62da1d9e904cef029fbafa08b9  crates/xcast-desktop/src/text_expander.swift
ac7504d9c45ba8a00bda04c0c468692478f28bce25ddc1bc051b3f3dc6226429  crates/xcast-desktop/src/text_expansion.rs
4730674ccdf59b19230ad395c883afe2bfd54eb6fc04ecf4a107de77ae6b544d  crates/xcast-launcher/src/main.rs
2063b03f04f36c1b04f0fbc753f4aefe4c2c06ec8f995b4669745f62aa36c69d  crates/xcast-launcher/src/snippet.rs
```
