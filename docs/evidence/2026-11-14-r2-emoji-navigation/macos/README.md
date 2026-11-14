# macOS acceptance

On 2026-11-14, `python3 scripts/acceptance/emoji-ai-window.py` passed against `target/release/xcast-desktop` SHA-256 `983be3a77d1ec14d1585a77d024a66b5faea3b283358d072f781c037cf6ab421`. Results are in `result.json`. The original clipboard was restored and verified.

Native accessibility checks verified horizontal navigation across a local grid row and between local and AI results, with clamping at both global endpoints. Paste with Skin Tone selected the medium variant and delivered it to the disposable editor, hid the picker, recorded and learned the selected variant once, and preserved the default tone. The existing AI, copy, paste, focus, and persistence regression checks also passed using an isolated loopback provider.
