# Linux Copy Unicode acceptance evidence

- Environment: Linux ARM64 container under Xvfb (virtual X11), software Vulkan, with Debian `fonts-noto-color-emoji` 2.042 in a disposable test image.
- The optimized release binary `/target/release/xcast-launcher` built and tested here has SHA-256 `37b4673fe461c1a08640d44120d5bf6970322674599c9d83982d4a0dbbef8e63`.
- The full X11 acceptance run passed; its raw output is in `linux.txt`. The shortcut copied `👩‍💻` as `U+1F469 U+200D U+1F4BB`, incremented usage for the original sequence, and did not run inside the custom keyword editor. No formatted Unicode value was recorded as an emoji usage key.
- The test clicked the visible Copy Unicode button at the 620 × 580 window size and verified `$` was copied as the unpadded scalar `U+24` and usage was recorded against the original symbol. `linux-button.png` shows the selected symbol and button immediately before the click; `linux-shortcut.png` shows the multi-scalar selection.
- This is virtual X11 evidence, not physical Linux, Wayland, Windows, or real IME validation. Font coverage of the full catalog remains dependent on installed fonts; some other symbols in the button screenshot render as missing glyphs.
