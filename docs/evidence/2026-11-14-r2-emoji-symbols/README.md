# Emoji and symbols — 2026-11-14

Partial [R2](../../roadmap.md#r2--native-utilities-and-applicationfile-actions)
implementation against the public Raycast macOS 2.12 documentation baseline.
No authenticated reference-app runtime comparison has been performed.

The account-free picker uses 11,377 unique Unicode 17 emoji/symbol sequences,
with English Unicode names and CLDR 48 English keyword annotations. The bundled
catalog needs no runtime network. Upstream hashes, regeneration instructions and
the Unicode license are retained in [catalog sources](../../../crates/xcast-core/data/README.md).
Search preserves exact sequence equality before case folding names/keywords.
Unit tests cover ZWJ, flags, skin tones, uppercase symbols, CLDR synonyms,
multiple terms, duplicates and result bounds.

macOS offers Copy and Paste into Previous Application through keyboard actions
and the native accessibility action panel. Paste uses the captured external PID;
missing/failed targets show errors. Clipboard write and optional paste run as one
background task; repeated picker actions are rejected while it runs, and stale
completion feedback cannot replace a newer query/mode's status. The preview
offers search and copy, preserving the root query and selected command when
leaving the picker.

## Package verification

```sh
cargo test -p xcast-core --features ai --quiet
cargo test -p xcast-desktop --quiet
cargo test -p xcast-launcher --quiet
cargo build --release -p xcast-desktop
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/emoji-symbols-window.py
```

- Core with AI enabled: **79 passed**; desktop: **287 passed**; preview:
  **55 passed**, zero failures. Release desktop build passed with compiler warnings.
- Release macOS binary SHA-256:
  `cbd4cfb90a66bb61907519f4d32eb65e681180d76d31346a8f6eb27cceee24d5`.

## Native macOS acceptance

[Retained result](macos.json); original artifacts: `/tmp/xce-fgxbgkju/`.
The release binary passed command discovery, browsing, multiword search, action
panel access, exact ZWJ/flag/skin-tone/uppercase-symbol copies, query restoration,
actual insertion into a focused disposable NSTextView, and a visible paste
failure after that target exited. The original clipboard was restored and
verified. This proves insertion for the fixture, not arbitrary third-party
editors or denied/revoked permissions.

## Linux preview acceptance

The final Linux ARM64 container build and full Xvfb X11 acceptance passed,
including copying the complete `👩‍💻` sequence into a stored entry through the
real clipboard. [Retained output](linux.txt). Debug binary SHA-256:
`43dd5005d7e3e2dd186a590bd65d75336588e683fa442083b35c78b643262eb8`.
The suite also retained its existing installer, alias, shortcut, calculator,
application launch and content workflow checks. This is a container virtual
display check, not physical Linux or Wayland acceptance.

```sh
docker run --rm -v "$PWD:/work:ro" \
  -v xcast-linux-cargo:/usr/local/cargo \
  -v xcast-linux-rustup:/usr/local/rustup \
  -v xcast-linux-target:/target -w /work \
  -e CARGO_TARGET_DIR=/target \
  -e PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
  xcast-linux-test:1.99.1 cargo build --locked --offline -p xcast-launcher
docker run --init --rm -v "$PWD:/work:ro" \
  -v xcast-linux-target:/target:ro -w /work \
  -e LIBGL_ALWAYS_SOFTWARE=1 -e WGPU_BACKEND=vulkan \
  xcast-icon-acceptance:local xvfb-run -a -s '-screen 0 1280x800x24' \
  python3 scripts/acceptance/cross-platform-linux.py /target/debug/xcast-launcher
```

The container images/volumes follow the [R1 Linux setup](../2026-11-14-r1-foundations/linux.md).

## Limits

Catalog names/keywords remain English, though picker UI labels use the existing
localization system. OS/font support controls visible glyphs. macOS displays up
to 500 search matches; search finds individual tone variants, but favorites,
an explicit variant selector and the richer reference layout remain open.
Native Windows validation remains open by user choice after GitHub billing
blocked the validation job. Preview insertion, Wayland, physical keyboard/IME
and human screen-reader acceptance remain open.

Native macOS acceptance temporarily changes the clipboard. The harness preserves
all pasteboard items/types in a restrictive local backup, restores only when the
last test payload still owns it, and verifies restoration. NSPasteboard has no
atomic compare-and-write; a concurrent identical write is indistinguishable.
The disposable editor must be wrapped in a temporary `.app` for reliable AppKit
activation; AX text focus alone does not establish that it is frontmost.
