# Design System: XCast Obsidian Mint
**Project ID:** 1363512807153018028

## 1. Visual Theme & Atmosphere
Native macOS desktop command launcher inspired by Raycast, anchored to XCast's deep teal-slate and mint-cyan brand icon (`#0C1B24` / `#6BF2D4`). Translucent obsidian vibrancy over the desktop wallpaper pairs keyboard-first precision density with luminous hairline borders, tactile filled keycaps, and calm high-contrast legibility. Light mode mirrors the same clarity using crisp alabaster cards and deep teal accents.

## 2. Color Palette & Roles

### Dark Mode (Primary)
* **Obsidian Slate Window Canvas (`#12151B` / `92%` blur):** Translucent frosted glass backdrop for floating launcher, Settings, AI Chat, and Notes shells (`#12151B`).
* **Elevated Graphite Card (`#1A1E26`):** Elevated panels for the Calculator hero card, grouped preference cards, preview panes, and the floating `⌘K` Action Panel (`#1A1E26`).
* **Recessed Well Input (`#171B22`):** Search inputs, inspector text fields, and inset segmented control tracks (`#171B22`).
* **Surface Slate Control (`#232833`):** Secondary buttons, action pills, and interactive toolbar surfaces (`#232833`).
* **Mint-Tinted Slate Selection (`#2A3442`):** Active row highlights, selected navigation tabs, and active filter capsules (`#2A3442`).
* **Luminous Hairline Border (`#2D3545`):** Subtle 1px structural framing around floating windows, cards, and active rows (`#2D3545`).
* **XCast Mint Primary Accent & Focus (`#5EEAD4`):** Active focus rings, checked toggle tracks, interactive links, active toolbar icons, and calculator accent arrow (`#5EEAD4`).
* **Frost White Primary Text (`#F2F5F9`):** Primary command titles, preference labels, and calculated answers (`#F2F5F9`).
* **Cool Silver Secondary Text (`#C5CEDB`):** Secondary labels, keycap glyphs, alias pills, and footer branding (`#C5CEDB`).
* **Muted Slate Metadata (`#9AA6B8`):** Section headers, command subtitles, type labels, and helper descriptions (`#9AA6B8`).
* **Soft Coral Destructive (`#FF8B94`):** Destructive actions and error states (`#FF8B94`).

### Light Mode (Secondary)
* **Cool Alabaster Window Canvas (`#F6F8FA` / `95%` blur):** Translucent daylight frosted backdrop (`#F6F8FA`).
* **Pure Crisp Card (`#FFFFFF`):** Elevated cards and preview containers (`#FFFFFF`).
* **Mist Surface Control (`#E6EBF1`):** Buttons, inactive pills, and recessed control tracks (`#E6EBF1`).
* **Soft Mint Selection (`#D7E6E4`):** Active command row, active tab capsule, and selected toggle state (`#D7E6E4`).
* **Hairline Mist Border (`#D0D7E2`):** Subtle framing borders and card dividers (`#D0D7E2`).
* **Deep Teal Accent & Focus (`#0F766E`):** Primary focus rings, toggle tracks, and interactive links (`#0F766E`).
* **Deep Ink Primary Text (`#151B23`):** Primary headings and labels (`#151B23`).
* **Slate Secondary Text (`#3D4754`):** Secondary text and keycap labels (`#3D4754`).
* **Muted Graphite (`#535F6E`):** Subtitles, section captions, and hints (`#535F6E`).
* **Crimson Destructive (`#BE123C`):** Destructive actions and validation errors (`#BE123C`).

## 3. Typography Rules
* **UI Sans (`Inter`):** Used across search bars, section headers, command rows, Settings labels, and conversation transcripts.
  * Tracked Section Headers: `11px` Semibold (`600`), subtle wide letter-spacing.
  * Primary Command Rows & Controls: `13px` Medium (`500`).
  * Subtitles, Type Tags & Helper Captions: `11px–12px` Regular (`400`).
  * Calculator Result Display: `24px` Bold (`700`) with tabular numerals.
* **Monospace (`JetBrains Mono`):** Used for tactile keycaps (`⌘`, `K`, `↵`, `⇥`), hotkeys, aliases, math expressions, and code blocks.

## 4. Component Stylings
* **Window Shells:** Generously rounded (`14px`) floating translucent vibrancy frames enclosed by a crisp 1px hairline border (`#2D3545`).
* **Cards & Popovers:** Softly rounded (`12px`) elevated dark graphite containers (`#1A1E26`) for Calculator results, Settings preference groups, and the `⌘K` Action Panel popover with diffused drop shadow.
* **List Rows:** Gently rounded (`8px`) interactive rows with horizontal inset margins, `26×26` rounded-square translucent icon wells (`6px` radius) for built-in commands, and subtle hairline strokes on active selection (`#2A3442`).
* **Controls, Inputs & Keycaps:** Crisp `6px` inputs and buttons, inset `8px` segmented control tracks with elevated active pills, pill-shaped toggle switches (`38×22`) with high-contrast inner thumbs, and `5px` tactile filled keycap badges (`⌘`, `K`, `↵`, `⇥`).

## 5. Layout Principles
* **Main Launcher:** Standard `750×475` floating palette with a `64px` search header (leading search icon + `Ask AI ⇥` chip), scrollable grouped body (`Favorites`, `Suggestions`, `Commands`), and a `44px` utility footer bar.
* **Settings Window:** `920×640` macOS preferences window with a centered `70px` 7-tab icon toolbar (`General`, `Extensions`, `AI`, `Cloud Sync`, `Account`, `Advanced`, `About`) above either a centered `760px` max-width grouped card column or a full-width Extensions split-pane table and inspector:
  * **Extensions:** Split table + inspector featuring an **Enabled** toggle (`Show this command in XCast launcher`), dimmed disabled rows with a subtle `Disabled` pill, inline Alias editor, and Global Shortcut keycap recorder.
  * **AI:** Inline setup keeping configuration inside Settings — summary + `AI Usage Menu Bar` + Quick Preset pills (`Ollama`, `LM Studio`, `OpenAI`, `Anthropic`, `Claude Code CLI`, `Codex CLI`), inline Provider Profile editor (`Protocol` segmented control, Profile Name, Base URL, Model + clickable discovered model chips, masked API Key, `Default Reasoning`, `Save & Activate` + `Test & Fetch Models`), Saved Provider Profiles (`Active`/`Use`/`Edit`/`Delete`), async CLI AI Providers detection cards, and secondary AI Tools launchers.
  * **Cloud Sync & Advanced:** Direct inline controls instead of modal jumps — `Clipboard Retention` presets (`1d / 100` to `90d / 1000`), `Window Gaps` (`Outer`/`Inner` pixel presets), `File Search` indexed directory chips with native folder picker (`Add Folder…`, remove, `Reset to Home`), and native file pickers for portable JSON `.rayconfig` import/export.
* **Clipboard History & File Inspector:** Two-pane `38% / 62%` horizontal split below a single compact 1-row strip (6 filter pills left; `Exclusions…`, `Pause/Capture ⌘E`, `{days}d / {count} ⌘R`, and conditional paste-queue button right), delegating item operations to the `⌘K` Action Panel and footer.
* **Floating AI Chat & Notes:** Companion `240px` translucent sidebar + spacious main canvas split for pinned threads/notes, markdown previews, code blocks, and composer input.
