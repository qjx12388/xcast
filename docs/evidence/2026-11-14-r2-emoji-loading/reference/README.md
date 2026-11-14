# Raycast emoji AI loading observations

Captured 2026-11-14 on macOS arm64 with Raycast 2.12.1.0 (executable SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`). Each independent trial searched the synthetic query `rocket` and entered AI loading using Tab. PNGs show the Raycast window; JSON files are filtered accessibility captures containing named text fields, static text, buttons, images, and menu elements with role, title, label, value, frame, focus and selection fields. They are filtered copies, not raw AX dumps.

## Observed behavior

- The loading tile had an outline resembling a selection, with four local results still visible. AX did not expose a selected flag or named actionable result for the tile; selection is a visual interpretation.
- `left-*`: Left selected the last local item, Woman Astronaut. After results arrived, the first AI Rocket was visibly outlined, despite that earlier selection.
- `up-*`: Up selected the first local Rocket. After results arrived, the first AI Rocket was visibly outlined. The local and AI sections distinguish the duplicate Rocket items.
- `escape-*`: Escape returned to the prior emoji view, which showed the previously selected Thumbs Up. This observation does not establish whether a provider request was canceled.
- `paste-*` and `copy-*`: Return and Command-Return, respectively, were sent after a loading capture in separate trials. The immediate view remained loading and AI results subsequently appeared. A disposable editor was confirmed frontmost and contained `TEST` before Raycast was opened; it still contained `TEST` afterward. The complete clipboard was verified unchanged in each trial. The editor and clipboard checks are manually transcribed from the probe output; that terminal output was not saved. These observations do not establish a universal rule for actions during loading.

An earlier repeated-Tab trial is documented in `../../2026-11-14-r2-emoji-navigation/reference/`. A loading screenshot preceded the second Tab; the next screenshot still showed loading and results appeared later. UI evidence cannot determine whether requests were ignored, queued, restarted, or canceled.

The screenshots and AX captures represent bounded observations from individual runs, not a specification of provider or network behavior. `SHA256SUMS` records the evidence files, including this README.
