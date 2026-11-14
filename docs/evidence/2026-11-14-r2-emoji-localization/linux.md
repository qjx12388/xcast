# Linux emoji localization evidence

- Environment: Linux ARM64 container under Xvfb (virtual X11), software Vulkan, with Debian `fonts-noto-color-emoji` 2.042 and `fonts-noto-cjk` 20220127 in a disposable test image. Clipboard input used `xclip`; this does not test a real IME.
- The optimized release binary `/target/release/xcast-launcher` has SHA-256 `38def994e9f82e90277cce164249abb73fc2f9c3af2d23ec1676911ece9b5d59`. The full X11 acceptance run passed against it; raw output is in `linux.txt`.
- Picker searches for Simplified Chinese `独角兽`, Traditional Chinese `獨角獸`, and NFC Japanese `ロケット` copied the expected original symbols' Unicode scalars. Japanese also matched the English fallback `broken bar` and custom keyword `editedzebra`. Changing from Traditional Chinese to Japanese refreshed an existing inline `:ロケット` query and accepting it incremented usage for `🚀`. `linux-japanese.png` shows the Japanese search and localized title.
- Host `cargo test --locked -p xcast-launcher` passed 29 library and 31 binary tests, and `cargo build --locked -p xcast-launcher` passed.
- This is virtual X11 evidence; physical Linux, Wayland, Windows, and real keyboard/IME behavior were not tested. The screenshot illustrates one localized result, not exhaustive catalog or font coverage.
