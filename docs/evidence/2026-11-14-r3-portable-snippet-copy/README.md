# R3 portable snippet copy — partial

The `xcast-launcher` preview now renders original date/time/UUID tokens and
prompts for snippet arguments. This covers the Windows/Linux client and the
same preview binary on macOS; the full macOS client has a
[separate copy path](../2026-11-14-r3-snippet-launch/README.md).

## Behavior and boundary

- Named arguments share one field across repeated occurrences. Required values
  and defaults use the shared core parser; inserted values remain literal.
- Return or Ctrl/Cmd-Return copies. Tab/Shift-Tab changes fields and Escape
  cancels. The form hides unrelated search/edit controls and shows its own keyboard hints. Launcher hotkey and
  second-instance activation preserve its current field focus.
- Original templates remain in storage. Plain empty/large copies retain their
  prior behavior. Calculator copying and Quicklink opening are unchanged.
- Clock acquisition is lazy and uses local time (`localtime_r` on Unix,
  `GetLocalTime` on Windows), producing `yyyy-MM-dd` / `HH:mm:ss`.
- Original `{clipboard}` tokens fail explicitly before copying. GPUI does not
  expose privacy-marker/change checks for context reads; no clipboard read is
  attempted. The same text in an argument/default stays literal.
- Rendering failure retains the form and precedes both clipboard write and
  usage recording. GPUI's clipboard write API has no success result, so OS write
  failure cannot currently be reported before usage is recorded.

Shared UUID behavior remains fresh uppercase UUID v4 per occurrence. The
[reference preview probe](../2026-11-14-r3-snippet-launch/reference/README.md)
showed a different value format/identity; actual Raycast copy behavior is still
unverified. No exact UUID fidelity claim is made.

## Verification

Retained macOS package checks are in [automated](automated/). Linux container
checks and their exact source/binary hashes are in [linux](linux/). Source review
also checked the platform clock API declarations and form activation callers.

| macOS command | Result |
| --- | --- |
| `cargo test --locked -p xcast-launcher` | 72 passed (29 library, 43 binary); doc tests passed |
| `cargo build --locked -p xcast-launcher` | Passed |

Linux ARM64 package tests passed (35 library, 43 binary), as did the release
build and isolated Xvfb/Openbox GUI acceptance. The checks cover argument
navigation/submission/cancel, second-instance activation, dynamic clipboard
output and unchanged clipboard/usage on errors. Exact logs and binary/source
hashes are retained in the Linux record. Stored-template immutability was not
asserted by the GUI script.

Tests cover lazy clock acquisition, native clock field ranges, UUID v4,
literal argument/default values, required/malformed input, unsupported clipboard
context and empty/large output. Existing dependency warnings remain in the logs.

The macOS GUI and clipboard were not used for this slice. Native Windows
validation remains open by user choice after GitHub Actions billing blocked
execution. Container X11 evidence cannot establish real GPU/Wayland, physical
keyboard/IME, accessibility or native Windows fidelity. Rich formatting,
portable system-wide expansion, native clipboard context and full R3 parity
remain open. The roadmap now requires observed tag behavior and a versioned
metadata transfer design before tag support can claim sync/sharing fidelity.

`source-sha256.txt` identifies the retained launcher sources and manifest.
`SHA256SUMS` identifies the evidence files.
