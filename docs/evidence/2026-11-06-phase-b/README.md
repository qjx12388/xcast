# Phase B execution evidence — 2026-11-06

Execution follows [the accepted plan](../../continuation-plan.md): Phase 0 → B → B3 → C → D. The user selected local commits only, a native calendar with retained text input, and binary-safe path transport. There is no remote push or observed GitHub Actions run.

This archive contains synthetic fixture windows and focused behavior evidence. It is not a certificate of complete Raycast visual parity. The comparison target remains `@raycast/api` 2.11.1 and `@raycast/utils` 2.3.3.

| Check | Evidence | Result |
| --- | --- | --- |
| Metadata accessories, ImageLike fallback, mixed clickable/plain tags | `metadata-native.log`, `metadata/` | Passed focused native behavior and screenshot inspection |
| ActionPanel keyboard, submenu, scroll, dynamic override | `action-panel-native.log`, `action-panel/` | Passed focused native behavior and screenshot inspection |
| MenuBarExtra loading/title, primary/Option callbacks, tooltips, actual initial/replacement template images | `menu-bar-native.log`, `menu-bar/` | Passed; only synthetic menu/tooltip crops retained |
| Quick Look toggle, replacement, normal exit, host SIGKILL, unrelated preview isolation | `quick-look-native.log`, `quick-look/` | Passed |
| WindowManagement AX fullscreen and ordinary bounds restoration | `fullscreen-native.log`, `fullscreen/` | Passed; AX state, SDK geometry and owned window captures |
| Native DatePicker calendar + retained text, min bound, DateTime cancel/accept and calendar time preservation, direct Action.PickDate | `date-picker-native.log`, `date-picker/` | Passed on final bundle |
| Chromium live native messaging / tabs / HTML, text and Markdown content | `chromium-native.log`, `chromium/` | Passed in disposable profile against synthetic local page |
| Controlled List/Grid search, selection and action-panel transition | `list-grid-native.log`, `list-grid/` | Passed; does not certify Cmd+G shortcut behavior |
| Small Grid labels / icons and component loading / callback state | `grid-labels-native.log`, `grid-labels/`, `components-loading-native.log`, `components-loading/` | Passed representative layouts |
| Native FilePicker selected read / callback / hidden file / forged grant | `file-picker-native.log`, `file-picker/` | Passed with spaces, percent and hash in the selected filename; unselected neighbor and forged grant rejected |
| SDK clipboard file path roundtrip | `clipboard-file-native.log` | Passed string, Buffer and file URL inputs with Unicode, spaces, percent and hash; captured bytes of all original pasteboard types restored |
| Binary-safe paths | `bridge-final.log`, `workspace-final.log` | Buffer/base64 transport, FilePicker callbacks including focus/blur, submission and history; CFURL byte roundtrip passed. Actual non-UTF-8 filenames unavailable on local filesystem (EILSEQ) |
| Cross-Space SDK move | `cross-space-native.log` | SKIPPED: fewer than two usable Spaces; exit 0 denotes a harness skip |
| Automated final checks | `bridge-final.log`, `parser.log`, `exports.log`, `members.log`, `fmt.log`, `clippy.log`, `bundle.log` | Bridge 250/250, parser 4/4, export/member names missing: [], formatting, clippy and ad-hoc bundle passed; existing compiler warnings remain |
| Initial workspace test | `workspace-baseline.log`, `oauth-recheck.log` | Initial OAuth worker timeout; isolated retry passed |
| Complete workspace rerun | `workspace-final.log` | Passed: 180 tests (core 24 + desktop 152 + server 4) |

Native commands are `python3 scripts/acceptance/<name>.py` from repository root: `metadata-accessories-window`, `action-panel-window`, `menu-bar-extra-window`, `quick-look-window`, `file-picker-read-window`, `clipboard-file-path`, and `window-management` (with `--fullscreen` or `--cross-space`). Browser acceptance uses `browser-extension-window.py --browser /path/to/Chromium`; it uses a disposable browser profile and local fixture page. GUI runs are strictly serial.

Only one online 2560×1440 display and one usable Space were observed. `space-environment.log` records the unsuccessful attempt to expose a reversible add-desktop control; no Space was added. Multi-display movement and real cross-Space movement remain unaccepted. Metadata, MenuBarExtra, ActionPanel, DatePicker and List/Grid still need complete combinations and controlled comparative Raycast typography/hit-target/visual evidence. Phase B therefore remains open; Store, SaaS production work and release work have not started.

Log trailing whitespace is normalized for Git checks. Logs may include paths to temporary fixture files. Those paths aid diagnosis; the retained evidence is the committed content here. No browser profile, generated executable, dependency tree or runtime data directory is archived.
