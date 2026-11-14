# Linux preview inline emoji evidence

- Environment: ARM64 Linux container under Xvfb (virtual X11), software Vulkan; this is not physical Linux, Wayland, or Windows validation.
- `cargo test --locked -p xcast-launcher`: 29 library and 30 binary tests passed before the later accessibility changes; all 10 focused input tests passed afterward.
- The optimized Linux ARM64 binary built and tested at `/target/release/xcast-launcher` has SHA-256 `24fe34e58ab171cc5ea84a0b3f31cea9a79375fb747550545356f9e93fb26df9`.
- Xvfb acceptance passed on that release binary, including custom-keyword completion in root search and note title/body, complete Unicode persistence, use-count recording, dismissal without replacement, picker and shortcut regression flows, and the per-user installer. Full output is in `linux.txt`.
- `linux-xvfb-dejavu.png` shows the popup at the 620 × 580 minimum window size on the preceding build. Its 🚀 sample appears as a missing glyph with the original container's DejaVu-only fonts; persisted text and usage contain the correct Unicode sequence.
- `linux-xvfb-noto.png` shows the same 🚀 sample rendered correctly after installing Debian `fonts-noto-color-emoji` 2.042 in a disposable test image. Font coverage for other catalog symbols remains unverified and depends on installed fonts.
- These checks do not establish AI prompt behavior, physical keyboard/IME behavior, or coverage of every catalog codepoint.
