# R2 native utilities, app/file actions, system commands, Keep Awake and Run — 2026-12-02

This slice extends the macOS `xcast-desktop` implementation of [R2](../../roadmap.md#r2--native-utilities-and-applicationfile-actions) without adding external dependencies (`Cargo.lock` unchanged). All local workflows remain account-free.

## Delivered capabilities and permission boundaries

1. **Running application actions (`CORE-02`, [`app_actions.rs`](../../../crates/xcast-desktop/src/app_actions.rs), [`main.rs`](../../../crates/xcast-desktop/src/main.rs)):**
   - Added **Force Quit Application** (`Action::ForceQuit` / `forceTerminate`, gated behind a native `PromptLevel::Warning` confirmation dialog while keeping PID/path/`launchDate` rechecks), **Hide Other Applications** (`Action::HideOthers`, hiding other visible regular GUI apps while excluding the target bundle and XCast), **Copy Path**, and **Copy Bundle ID** (`/usr/bin/plutil -extract CFBundleIdentifier raw -o -` off the UI thread).

2. **File actions, metadata, recent files and folder browsing (`CORE-04`, `CORE-42`, [`file_actions.rs`](../../../crates/xcast-desktop/src/file_actions.rs), [`file_search.rs`](../../../crates/xcast-desktop/src/file_search.rs), [`extension.rs`](../../../crates/xcast-desktop/src/extension.rs)):**
   - Extracted shared `extension::trash_item` (`NSFileManager::trashItemAtURL`) used by both extension approvals and interactive File Search **Move to Trash** (gated behind a native confirmation dialog).
   - Added **Browse Folder**, **Go to Parent Folder**, **Return to Spotlight Search**, **Sort by Relevance / Name / Modified Date**, 7-day Spotlight recent-file population on empty query (`kMDItemFSContentChangeDate >= $time.today(-7)`, sorted newest-first, capped at 100), **Show File Info** detail view (with return-to-search/folder state restoration and action dispatch), **Copy Path**, **Copy Name**, **Open in Terminal** (`/usr/bin/open -a Terminal`), collision-safe **Duplicate** (regular files, dotfiles, symlinks, and bounded recursive directories up to 32 levels / 10,000 items), and **Ask AI About File** (delegating to `ai_views::documents` UTF-8 text validation and preview flow).

3. **Guarded macOS system commands (`CORE-14`, `CORE-24`, `CORE-38`–`40`, [`system_commands.rs`](../../../crates/xcast-desktop/src/system_commands.rs)):**
   - Added 18 built-in commands executed off the UI thread: **Lock Screen**, **Sleep**, **Sleep Displays** (`/usr/bin/pmset displaysleepnow`), **Start Screen Saver** (`/usr/bin/open -a ScreenSaverEngine`), **Log Out**, **Restart**, **Shut Down**, **Empty Trash**, **Toggle Hidden Files** (`defaults write com.apple.finder AppleShowAllFiles` + `killall Finder`), **Toggle System Appearance** (Dark/Light via `System Events`), **Toggle Mute**, **Volume Up**, **Volume Down**, and **Set Volume to 0% / 25% / 50% / 75% / 100%**.
   - **Log Out**, **Restart**, **Shut Down**, and **Empty Trash** require native warning confirmation before execution. Lock Screen and appearance/session commands rely on macOS Accessibility / System Events permissions when triggered interactively.

4. **Timed Keep Awake (`CORE-21`, [`keep_awake.rs`](../../../crates/xcast-desktop/src/keep_awake.rs), [`window_lifecycle.rs`](../../../crates/xcast-desktop/src/window_lifecycle.rs)):**
   - Added **Keep Awake** (form with preset durations `Indefinite`, `15m`, `30m`, `1h`, `2h`, `4h`, or custom parser supporting `30m`, `1h30m`, `90s`, bare minutes, up to 7 days) and **Toggle Keep Awake** backed by an owned `/usr/bin/caffeinate -di [-t <secs>]` child process.
   - Polls exit state in the 150 ms desktop loop (emitting `"Keep Awake ended"` HUD), updates built-in subtitles with active/remaining status, and reaps the child in `Drop` and `window_lifecycle` `on_app_quit`.

5. **General Run Command (`CORE-32`, [`run_command.rs`](../../../crates/xcast-desktop/src/run_command.rs)):**
   - Added **Run Command** (`xcast:run-command`) classifying trimmed input (<= 4 KiB, no NUL) into existing local path (`~` expansion via `HOME`), HTTP(S) URL, or `/bin/sh -c` shell command.
   - Local paths and HTTP(S) URLs open via `/usr/bin/open`; shell commands require native `PromptLevel::Warning` confirmation showing the exact command string and run off the UI thread with a 15-second timeout and 256 KiB per-stream capture limit, presenting escaped dynamic-fence stdout/stderr Detail output with **Copy Output** and **Run Another Command** actions.

6. **Localization (`messages.json`):**
   - Added 157 `[zh-CN, zh-TW, ja]` entries (1,030 total unique keys) to [`messages.json`](../../../crates/xcast-desktop/locales/messages.json), covering all new built-in titles, subtitles, confirmation dialogs, forms, and error patterns.

## Verification (run after final code and localization edits)

| Check | Command | Result |
| --- | --- | --- |
| Lockfile invariant | `git diff Cargo.lock` | Empty (exit 0) |
| Localization JSON | `python3 -m json.tool crates/xcast-desktop/locales/messages.json >/dev/null` + duplicate-key check | Exit 0 (1,030 unique keys) |
| Targeted R2 / i18n / lifecycle unit tests | `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet -- app_actions::tests file_actions::tests file_search::tests system_commands::tests keep_awake::tests run_command::tests i18n::tests window_lifecycle::tests` | 32 passed, 0 failed |
| Full `xcast-desktop` suite | `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` | 356 passed, 0 failed |
| Full `xcast-launcher` suite | `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` | 36 lib + 66 bin (102) passed, 0 failed |
| Full `xcast-core` suite | `cargo test --locked -p xcast-core --all-features --quiet` | 262 unit + 9 integration (271) passed, 0 failed |
| Compiler check on new/modified R2 modules | `cargo check --locked -p xcast-desktop --all-targets --features gpui/runtime_shaders` | 0 warnings in new/modified R2 modules outside pre-existing `objc 0.2` `unexpected_cfgs` |

Notes on verification scope:
- Local GPUI builds on this host use `--features gpui/runtime_shaders` because Xcode (`27B47`) has `MetalToolchain` status `uninstalled`.
- Tests do not invoke destructive host commands (`Lock Screen`, `Sleep`, `Log Out`, `Restart`, `Shut Down`, `Empty Trash`, Finder `defaults write`), or long-running real `caffeinate` sessions; `keep_awake::tests` exercise lifecycle/polling/drop cleanup using `/bin/sleep` and `/bin/sh`.
- Live macOS GUI accessibility verification, `xcast-launcher` Windows/Linux equivalents for R2 workflows, native Windows validation, and remaining R2 areas (Calendar, Contacts, Screenshots OCR/gallery, Camera picker, Hyper Key, Auto Quit, dedicated Translator UI) remain open.
