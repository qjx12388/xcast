# XCast feature-parity roadmap

Updated 2026-11-14 against Raycast macOS/Windows 2.12 and iOS/iPadOS 1.5.4.
The [feature audit](raycast-feature-audit-2026-11-14.md) is the current inventory
of reference capabilities, XCast boundaries and official sources. This roadmap
supersedes the broad four-item roadmap and planning priorities in
[remaining tasks](remaining-tasks.md). Dated acceptance evidence remains valid
only for its recorded scope. Implementation progress is recorded below.

The objective is equivalent user workflows across declared platforms, including
capabilities Raycast places on paid plans. Local features remain usable without
an account; sync, sharing, hosted AI and the registry stay optional. Preserve the
independent `@xcast/sdk` and Docker extension architecture. Running arbitrary
Raycast Store packages or matching its ABI is not a parity requirement;
integration coverage must be demonstrated with XCast packages. Container
filesystem/network access is not a hostile-code sandbox merely because host API
calls have permissions. Linux is an additional XCast target without an identified
Raycast client: use equivalent workflows and native OS behavior.

## Delivery order

P0 is the next release foundation; P1 is daily desktop workflow completion;
P2 is advanced coverage; P3 is a separate client/organization program. These are
priorities, not dates or effort estimates. All packages remain open; existing
scoped implementations are starting points, not work to rewrite.

| Order | Package | Target and dependency |
| --- | --- | --- |
| 1 / P0 | R1 — release and interaction foundations | All desktop builds; begin now and gate every release. |
| 2 / P1 | R2 — native utilities and app/file actions | macOS first; R1; feed OS adapters into R8. |
| 2 / P1 | R3 — reusable content and clipboard | macOS first; R1; stable rich-content schema before R10/R11. |
| 2 / P1 | R4 — calculator | Shared offline core first; R1; online services are a later slice. |
| 3 / P1 | R5 — Notes, windows and Focus | macOS first; R1; settle document/layout schemas with R3. |
| 3 / P1 | R6 — AI conversation workspace | All desktop clients; R1; retain account-free provider access. |
| Alongside each desktop slice / P1 | R8 — Windows/Linux parity | R1 plus the owning feature package; no final bulk port. |
| 4 / P2 | R7 — AI tools, agents, context and voice | R6; native context from R2/R3, extension tools from R9. |
| 4 / P2 | R9 — extension workflows and hosted AI | R1; certify existing independent runtime paths. |
| 5 / P2 | R10 — sync and collaboration | R3/R5/R6 schemas; R7/R9 categories follow their implementations. |
| 6 / P3 | R11 — iOS/iPadOS | R3/R5/R6 and versioned R10 protocol; voice/tools from R7. |
| 6 / P3 | R12 — enterprise administration | R9/R10 identity, registry and policy boundaries. |

Deliver slices within each package independently. Start with app/file actions,
emoji, snippet placeholders, offline calculator dates/units and rich Notes.
Camera, flight data and enterprise identity need not block those releases.
R1 gates every slice; R8 may use different native integrations, but an
unsupported platform remains visibly open.

## R1 — Release and interaction foundations

**Covers:** CORE-01, CORE-03, CORE-16, CORE-30, DIST-01–03. **Priority:** P0.

**2026-12-02 progress (R1 remains open):** `xcast-launcher` now adds a searchable
`Ctrl+K` / `Cmd+K` Action Panel in Root Search and Emoji Picker modes with
four-language translations, per-profile `lifecycle.json` close-to-background and
login autostart (Linux XDG `.desktop`, macOS `LaunchAgents`, Windows Startup
`.lnk`), `lifecycle` CLI commands, and optional Linux `StatusNotifierItem` /
Windows `Shell_NotifyIconW` tray backends. `xcast-core` adds a release 10,000-entry
benchmark (`perf_budget`, passing at 33.063 ms indexing P95 / 100 ms budget and
27.055 ms search P95 / 45 ms budget on macOS arm64), and `performance-ax.swift` /
`local-performance.py` add 3x warm-activation, RSS/CPU sampling and
`--check-budget` thresholds (compile-checked; live GUI AX run not executed). See
[2026-12-02 R1 evidence](evidence/2026-12-02-r1-foundations/README.md). Human
accessibility, live GUI budget runs, native Windows CI/runtime, Wayland global
shortcuts, signing/notarization, updater activation and clean-machine acceptance
remain open.

**2026-11-14 progress (R1 remains open):** background catalog changes preserve
selected result identity; the preview has validated local alias and per-command
shortcut editors, including conflict handling and restart restoration;
Linux installer staging preserves the previous executable on failed upgrades.
Windows executable staging has a new native CI check awaiting execution;
uploaded GitHub assets are verified before draft publication, with mock coverage.
The user elected to leave native Windows validation open after GitHub blocked
its job for account billing/spending limits. macOS command shortcuts preserve
active drafts; simulated failure tests cover registration rollback recovery.
The [R1 evidence](evidence/2026-11-14-r1-foundations/README.md) records package,
native and performance checks and their limits. Action-filter accessibility
focus/selection now passes native macOS regression checks. Equivalent preview
action UI, human accessibility, numeric performance budgets and platform
distribution/recovery gates below still need completion.

- Preserve query, selection and unsaved edits across activation, indexing and
  background work. Complete action/alias/hotkey preferences, conflict recovery,
  keyboard traversal and screen-reader labels in supported locales.
- Establish cold/warm activation, search and indexing baselines on a documented
  machine/catalog: record p50/p95, memory/CPU and numeric release budgets before
  accepting performance changes. Exercise focus restoration, repeated invocation,
  permissions denied/revoked and sleep/wake.
- Deliver clean-machine installers, signing/notarization where applicable,
  authenticated update checks, interrupted-update recovery and data-preserving
  rollback. Publish releases/assets/checksums **only to GitHub**; never publish
  releases to `git.corrin.cc`. Track Microsoft Store/WinGet distribution separately
  after the standalone Windows installer.

**Close when:** each advertised architecture has recorded clean-install, launch,
upgrade, failed-update recovery and uninstall results; keyboard and VoiceOver /
Windows screen reader / Linux accessibility checks cover shipped workflows;
measured latency meets declared budgets. Unsigned archives and disabled updates
remain labeled. Reproducible-build verification is an XCast quality target, not
an audited property of Raycast.

## R2 — Native utilities and application/file actions

**Covers:** CORE-02, CORE-04, CORE-12–15, CORE-17, CORE-19–24,
CORE-31–32, CORE-38–40, CORE-42; supplies context for AI-16. **Priority:** P1.

**Progress (2026-12-02 Slice 9, `partial`):** `xcast-core`, `xcast-desktop` (`xcast-native-apple` Swift 6 helper), and `xcast-launcher` add dedicated Translator (`CORE-17`, 12 languages + `0o600` history), TCC-gated Contacts search/create (`CORE-19`), Calendar upcoming events/create/meeting-link join (`CORE-13`, `CORE-20`), Screenshot scanner/paste/Vision OCR (`CORE-22`), Camera preview/picker (`CORE-23`), opt-in `hidutil` Hyper Key & idle Auto Quit with protected exemptions (`CORE-15`, `CORE-31`), cross-platform `KeepAwakeGuard` (`CORE-21`), and eject/media/Wi-Fi/DND system actions (`CORE-14`, `CORE-24`, `CORE-38`–`40`) ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)); live TCC/GUI OS acceptance and Linux/Windows native contacts/calendar/OCR/hyper-key adapters remain open.

**Progress (2026-12-02):** `xcast-desktop` adds confirmed Force Quit, Hide Other
Applications, Copy Path and Copy Bundle ID (`CORE-02`); File Search recent files
(7-day Spotlight), folder browsing/parent return, relevance/name/modified sorting,
Show File Info metadata view, Copy Path/Name, Open in Terminal, collision-safe Duplicate,
Ask AI About File and confirmed Move to Trash (`CORE-04`, `CORE-42`); an 18-command
guarded macOS system actions catalog (`CORE-14`, `CORE-24`, `CORE-38`–`40`); timed
`caffeinate`-backed Keep Awake with quit/expiry cleanup (`CORE-21`); and classified
Run Command with confirmed bounded shell output (`CORE-32`). Automated suites pass
(`xcast-desktop` 356, `xcast-launcher` 102, `xcast-core` 271) with 1,030 localization
keys; live macOS GUI AX runs, `xcast-launcher` Windows/Linux ports, Calendar,
Contacts, Screenshots OCR, Camera, Hyper Key, Auto Quit and dedicated Translator UI
remain open ([2026-12-02 R2 evidence](evidence/2026-12-02-r2-native-utilities/README.md)).

**Progress (2026-11-14):** macOS application actions now include native Hide and
normal Quit requests, with instance identity rechecks and visible unavailable
errors. The disposable native-app acceptance passes hide, exit, unavailable
instance and termination refusal; [evidence and limits](evidence/2026-11-14-r2-native-actions/README.md).
File Search adds action-panel Open/Reveal/Quick Look with checked background
Open/Reveal results and bounded preview ownership/cancellation. Native acceptance
verifies Open, Finder reveal, preview lifecycle and later preview failure reporting.
Emoji/symbol search now uses an offline Unicode 17 catalog with CLDR 48 English
keywords, exact-sequence copy, persistent pins and default/per-use skin tones.
macOS provides configurable primary copy/paste and paste-and-keep-open; the
preview supports copying and tone/pin controls. Both launchers now provide a
6–10-column grid, persisted width and catalog-derived category filters
([grid evidence](evidence/2026-11-14-r2-emoji-grid/README.md)), plus local custom
keyword add/edit/remove and search ([keyword evidence](evidence/2026-11-14-r2-emoji-keywords/README.md)).
Inline colon completion is implemented in shared XCast inputs; see the [field inventory and acceptance limits](evidence/2026-11-14-r2-emoji-inline/README.md). Copy Unicode now uses the [observed Raycast scalar format](evidence/2026-11-14-r2-emoji-unicode/README.md) in both clients. Simplified Chinese, Traditional Chinese and Japanese catalog names/search now follow the interface language, with English fallback and stable sequence identity ([localization evidence](evidence/2026-11-14-r2-emoji-localization/README.md)). Native Windows acceptance and exact reference runtime equivalence remain open ([emoji evidence](evidence/2026-11-14-r2-emoji-symbols/README.md)).
The same-token extension-field regression is resolved for the reproduced scenario:
the acceptance test now waits for focus, and accessibility focus survives
asynchronous field value updates. Two consecutive full native regressions passed
([diagnosis and limits](evidence/2026-11-14-r2-emoji-localization/accessibility-focus.md)).
The catalog also covers all 100 exact query-selected symbols in a bounded
Raycast 2.12.1.0 comparison, including 68 Greek characters, with 95 appended
entries and preserved existing rows ([symbol coverage](evidence/2026-11-14-r2-symbol-coverage/README.md)).
Opt-in AI suggestions now cover no-match searches, Tab alternatives, visible
loading/errors, stale-result suppression and optional phrase
saving on successful copy/paste, including exact tone variants
([AI acceptance and limits](evidence/2026-11-14-r2-emoji-ai/README.md)). Local
search remains account-free; provider use is disclosed and disabled by default.
A [native AI transition comparison](evidence/2026-11-14-r2-emoji-ai-transitions/README.md)
corrects both clients to simultaneous local/AI sections, repeated-Tab refresh
and AI output preserved across local category changes. Duplicate selection
provenance and selection retention protect keyword learning and open actions.
Both clients now implement section-wide space-separated copy and prefilled
snippet drafts with preserved picker state and distinct same-name records
([reference and acceptance](evidence/2026-11-14-r2-emoji-section-snippet/README.md)).
The subsequent [snippet-editor slice](evidence/2026-11-14-r2-emoji-snippet-editor/README.md)
establishes successful reference save-return for a local example and observed
multiline/keyword persistence. Both clients provide simultaneous name, multiline
content and keyword fields with atomic persistence and draft retention on error.
Linux ARM64 native acceptance passed. The subsequent
[macOS suite](evidence/2026-11-14-r3-snippet-launch/macos-editor/README.md)
passed after waiting for observed accessibility input; the earlier multiline
failure did not reproduce. A discovered authentication overlay limits its visual
evidence. Tags, icons, rich
formatting, two-pane layout and exact validation remain open.
The subsequent [tone/copy comparison](evidence/2026-11-14-r2-emoji-tone-keyboard/README.md)
confirms macOS copy dismissal, the six tone labels/order and Option-Return for
keep-open. XCast implements these bounded behaviors and reports paste dispatch
separately from restoration failure. Native macOS checks pass repeated copy/shortcut
reopen and two keep-open pastes with target receipt and picker focus restored.
Linux tone-menu cancellation now preserves
pending AI results and the selected local/AI duplicate, including deferred input
updates. The installed reference matches the current public macOS ARM64 download
version, 2.12.1.0 ([dated version evidence](evidence/2026-11-14-raycast-version-reference/reference.md)).
The subsequent [navigation comparison](evidence/2026-11-14-r2-emoji-navigation/README.md)
verifies Medium-tone paste into a disposable editor and sampled eight-column
keyboard boundaries. Both clients now traverse horizontally across rows and
local/AI sections, stopping at the overall ends; vertical column/clamping behavior
is preserved. Repeated Tab during visible reference loading retained that state
until results arrived; the underlying request semantics remain unverified.
The subsequent [loading-state slice](evidence/2026-11-14-r2-emoji-loading/README.md)
adds a selected non-result tile, arrows to local results, no-op placeholder
actions and first-AI selection on completion in both clients, while preserving
captured open-menu targets. The tile never enters catalog results, usage,
learning or snippet content. Provider request internals and pixel-level loading
animation/outline fidelity remain unverified.
Platform ports,
the remaining application actions and richer file/utilities workflows are still
open. R1's outstanding acceptance gates remain release gates.

- First slice: running-app actions; dedicated file results with metadata/recent
  files, folder navigation/sort, Quick Look, duplicate, terminal, share and AI
  handoff; emoji/symbol search, variants, favorites and target-app insertion.
  For the emoji workflow, use the [documented reference contract](evidence/2026-11-14-r2-emoji-symbols/reference.md):
  persistent pins, default/per-use tones, copy/paste actions, category navigation
  and the configurable 6–10-column grid are implemented with the platform limits
  above. Custom keywords support add/edit/remove and local search; inline colon
  completion supports the eligible XCast fields listed in its evidence. The [100 observed exact-query selections](evidence/2026-11-14-r2-symbol-coverage/README.md)
  are covered, including the original nine gaps and the Period/full stop alias.
  The [documented AI Results interactions](evidence/2026-11-14-r2-symbol-coverage/ai-next-reference.md)
  now have the bounded implementation and [acceptance above](evidence/2026-11-14-r2-emoji-ai/README.md).
  AI section/category/refresh behavior now follows the installed 2.12.1.0 build
  within the [retained probe scope](evidence/2026-11-14-r2-emoji-ai-transitions/README.md).
  Copy All Emojis from Section and Save as Snippet now follow the bounded
  [copy/draft comparison](evidence/2026-11-14-r2-emoji-section-snippet/README.md).
  The [editor comparison](evidence/2026-11-14-r2-emoji-snippet-editor/README.md)
  now establishes a bounded successful save-return and multiline/keyword reopen.
  Next compare tags, icons and rich formatting, paragraph serialization and
  submitted invalid values; retain current validation until that contract is
  established. Broaden source/category return cases separately.
  The [navigation/tone-paste run](evidence/2026-11-14-r2-emoji-navigation/README.md)
  establishes exact 👍🏽 target receipt and sampled eight-column keyboard
  boundaries. Other widths/modifiers and in-flight Tab request semantics remain
  open; its visible loading continuity is recorded without inferring transport
  cancellation or provider behavior. The latest keep-open
  probe delivered to the disposable editor but hid the reference window; retain
  the working XCast restore behavior while its exact reference state is unresolved.
  Do not infer model/ranking fidelity from fixture responses.
  Account/provider/default-setting equivalence remains unverified.
  Continue reference inventory probes for
  unverified Greek/punctuation, aliases and category semantics; the bounded
  sample cannot close catalog parity. Check font coverage for newer symbols
  that render as missing-glyph boxes on the observed Mac. Runtime comparison must establish any
  undocumented ordering and the remaining exact interaction details
  before this row can close.
- Second slice: calendar agenda/join/create and meeting settings; contacts
  search/create; screenshots with local OCR/text/date search and paste latest;
  camera preview/remembered device. Request permissions at use time and show
  actionable denied/unavailable states.
- Third slice: OS-specific power/session, keep-awake, audio/mixer/devices,
  display/appearance, storage/trash and connectivity commands; Hyper Key,
  idle Auto Quit, general Run and Translator. Confirm shell execution and
  destructive actions; disclose translation provider/network use.

**Close each slice when:** a reference action inventory records supported and
unsupported OS actions; real apps/files/devices demonstrate operation, failure
and permission revocation. Cover Unicode/space-containing paths, unavailable
volumes, unsaved apps, conflicting keys and insertion focus. Verify calendar/
contact mutations in the native store and timer/sleep behavior for keep-awake
and Auto Quit. Local launch/search remains available offline.

## R3 — Clipboard, snippets, Quicklinks and portable settings

**Covers:** CORE-05–07, CORE-16, CORE-27, CORE-29, CORE-33–37. **Priority:** P1.

- Clipboard: preserve supported original representations, choose paste-as,
  search/filter types, OCR/QR, edit/rename, pins, sequential paste, bulk deletion
  and AI handoff. Keep exclusions, retention and storage/payload limits explicit.
- Snippets/Quicklinks: simultaneous plain name/body/keyword editing now exists
  with atomic saves ([scope](evidence/2026-11-14-r2-emoji-snippet-editor/README.md));
  macOS keyword expansion now adds `{uuid}` with a
  [per-workflow placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14)
  and [bounded automated checks](evidence/2026-11-14-r3-snippet-uuid/README.md).
  The subsequent [launch/copy slice](evidence/2026-11-14-r3-snippet-launch/README.md)
  evaluates the same supported tokens from the original macOS snippet template,
  including argument submission, while preserving literal inserted values and
  ordinary empty/large copy behavior. The subsequent
  [portable-copy slice](evidence/2026-11-14-r3-portable-snippet-copy/README.md)
  adds argument prompts and date/time/UUID evaluation to the preview. Original
  clipboard tokens fail explicitly until native privacy-marker/change checks
  are available; portable system-wide expansion remains open.
  Establish reference copy output and repeated-token UUID identity/casing before
  closing that behavior: the sampled reference preview differs from XCast's
  current UUID choices. Resume native copy acceptance on an unlocked desktop.
  The [leaf-reference slice](evidence/2026-11-14-r3-nested-snippets/README.md)
  adds `{snippet name="Name"}` to snippet copy in both clients and macOS
  keyword expansion, resolving before argument/context checks and retaining
  the resolved form snapshot. The documented leaf-only restriction is enforced;
  exact matching, ambiguity/errors and child-token evaluation remain native
  reference gates. Quicklink field references now have a provisional implementation
  below; verify their native behavior alongside the AI Command field slice. Continue rich editor, tags/filters, cursor,
  selection, dates, calculator/browser context and modifiers; library import
  and active-tab autofill. Specify placeholder support per field; bound recursion/
  output and detect cycles. Handle IME, combining characters and secure input.
  The [metadata foundation](evidence/2026-11-14-r3-snippet-metadata/README.md)
  adds versioned tag/keyword documents through private sync, conflict copies and
  team sharing, with atomic saves and inactive duplicate received keywords.
- **Progress (2026-12-02):** `xcast-core` and `xcast-desktop` add Clipboard
  type filters, item editing/renaming, plain-text copy/paste, FIFO paste queue,
  searchable `⌘K` actions, detail preview, confirmed unpinned deletion, and AI
  handoff; Quicklink/Snippet tag UI, visual `#tag` badges, and **Filter by Tag**;
  `{calc}`/`{calculator}` snippet/AI placeholders; WCAG-validated custom themes
  and four presets (`custom-theme.json` shared with `xcast-launcher`); and strict
  v1 selective local backup/restore (`snippets`, `quicklinks`, `notes`, command
  preferences, favorites) excluding secrets, clipboard, and AI history
  ([2026-12-02 R3 evidence](evidence/2026-12-02-r3-clipboard-tags-themes-backup/README.md)).
  *2026-12-02 Slice 9 follow-up (`partial`):* Added `SnippetFormat` (`Plain`/`Markdown`/`Html`) SQLite persistence, sanitized HTML clipboard copy, bounded depth-8/128 KiB nested `{snippet}` expansion, clipboard image OCR (`xcast-desktop`), 16 curated `quicklink_library` presets + macOS Chrome active-tab Quicklink autofill, and `BackupScheduleConfig` (`Off`/`Daily`/`Weekly`, atomic `0o600` exports excluding secrets/clipboard, retention `1..=30`) with 300s ticks in both clients ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)); cross-platform clipboard OCR/image capture, Windows/Linux browser autofill, system-wide typing daemon, and live GUI verification remain open.
  Clipboard OCR/QR, rich snippets, Quicklink library presets/autofill, scheduled
  backups, `xcast-launcher` UI parity, and live GUI/Windows runs remain open.
  [Upgrade boundaries](content-documents.md) exclude same-profile downgrades;
  larger-than-64-MiB download backlogs currently fail safely without progress.
  [Primary documentation](evidence/2026-11-14-r3-snippet-metadata/reference.md)
  establishes tag creation and single-tag filtering, but runtime evidence still
  establishes only an empty Tags field. Observe native normalization, editing
  and filter behavior before exposing tag UI. Define rich bodies from reference
  evidence and preserve them through every transfer path so a plain editor
  cannot silently discard formatting.
  [Plain snippet JSON interchange](snippet-json.md) now supplies file selection,
  review/confirmation and atomic batch import in both desktop clients, plus
  unencrypted export of names/text/requested keywords. It rejects unknown fields
  and tagged exports. Establish native reference validation/merge/export details
  before closing import fidelity; rich/tag-bearing files and encrypted full
  backups remain open. See [evidence](evidence/2026-11-14-r3-snippet-json/README.md).
  [Quicklink JSON interchange](quicklink-json.md) now adds reviewed import and
  unencrypted export in both clients, with exact name/target duplicate skipping,
  atomic new entries/metadata and preservation of literal targets and optional
  icon/application strings. Tagged entries and custom subtitles refuse lossy
  export. Metadata remains device-local; portable launch rejects preferred
  applications visibly and retains its HTTP(S) restrictions. See the
  [reference, checks and platform limits](evidence/2026-11-14-r3-quicklink-json/README.md).
  The [ordinary Quicklink argument slice](evidence/2026-11-14-r3-quicklink-arguments/README.md)
  shares value encoding across both clients, with up to three distinct inputs,
  defaults and repeated names. Portable launch now prompts instead of forwarding
  literal argument tokens, preserves entered values after failure, and validates
  the final HTTP(S) URL. The subsequent
  [argument-choice slice](evidence/2026-11-14-r3-argument-options/README.md)
  adds visible selectable `options` to snippet and Quicklink forms, with shared
  choice validation and literal/encoded output appropriate to each workflow.
  Native selection/default/delimiter behavior remains unverified. The
  [modifier slice](evidence/2026-11-14-r3-placeholder-modifiers/README.md) adds
  chained transforms to arguments and existing simple snippet context tokens,
  with per-occurrence transforms and Quicklink `raw`. Left-to-right ordering,
  default/explicit encoding interactions and Unicode rules remain provisional
  pending native comparison. The subsequent
  [reference-modifier slice](evidence/2026-11-14-r3-reference-modifiers/README.md)
  renders child arguments/context before applying the reference chain in both
  snippet-copy clients and macOS keyword expansion. Forms retain prepared
  snapshots; helper requests identify the keyword and structural revision,
  including deferred dynamic-keyword dispatch. Native transform order, child
  UUID semantics and interaction remain gates. The subsequent
  [date/time offset slice](evidence/2026-11-14-r3-date-offsets/README.md) adds
  signed minute/hour/day/month/year terms to existing snippet date/time tokens,
  retaining lazy clock acquisition, reference snapshots and literal inputs.
  Sequential wall-calendar arithmetic, month/year clamping and bounds are
  provisional; native output and time-zone/DST behavior remain gates. The
  [custom-format slice](evidence/2026-11-14-r3-date-formats/README.md) adds
  ICU4X-backed format patterns to date/time with captured locale and a resolved named zone;
  the subsequent [textual-quarter slice](evidence/2026-11-14-r3-date-quarters/README.md)
  adds the remaining documented widths `QQQ`/`QQQQ`, plus stand-alone `qqq`/`qqqq`,
  from bundled CLDR 49 data with canonical locale lookup and fallback. All
  documented widths are accepted. The subsequent
  [locale/defaults slice](evidence/2026-11-14-r3-date-locale/README.md) implements
  quoted locale attributes, `{day}`/`{datetime}`, locale-selected calendars and
  hour cycles, offset combinations and format/locale rejection. macOS defaults
  honor system regional preferences through CoreFoundation; explicit locales and
  portable defaults use ICU4X. Locale inventory approximation, `h24`, portable
  regional overrides, other unsupported fields and native output/error equivalence
  remain gates. macOS/Linux automated tests and release builds plus isolated Linux
  GUI checks passed; native macOS interaction and Windows acceptance remain open.
  The [Quicklink field-reference slice](evidence/2026-11-14-r3-field-references/README.md)
  adds prepared leaf references in both clients, child arguments in the shared
  three-input form, supported context tokens and URL-component encoding after
  child rendering and reference modifiers. Save-time probes avoid context reads;
  final targets retain each client's launch restrictions. Child expansion and
  encoding layering remain provisional pending native comparison.
  The [AI Command field-reference slice](evidence/2026-11-14-r3-ai-field-references/README.md)
  adds explicit template preparation, argument/context preview and separate submission
  in both clients. Root values and whole references receive triple-quote delimiters
  unless `raw`; reference children render plainly before outer transforms.
  Ordinary chat/continuations, CLI input and retries remain literal. macOS context
  uses the existing selection snapshot and privacy-aware clipboard adapter; the
  portable workflow offers explicit selection text and rejects clipboard context.
  Exact quoting/layering, embedded quotes, native context behavior and GUI comparison
  remain gates; saved AI Command libraries stay in R6.
  The [cursor slice](evidence/2026-11-14-r3-cursor-context/README.md) carries one
  original marker as a structured UTF-16 insertion offset through unmodified
  references and macOS keyword injection. Both copy clients remove that marker;
  inserted values remain literal. Duplicate markers and transformed references
  containing a marker fail before native context reads. Copy semantics, delimiter
  behavior and reference edge cases need native Raycast comparison. Launcher
  Paste to Active App, cursor modifiers, selection/browser/calculator context and
  rich content remain open.
  Five isolated macOS caret cases and Linux copy acceptance pass; native
  warning/focus-race failure paths and Windows acceptance remain gates.
  The [Quicklink selection slice](evidence/2026-11-14-r3-quicklink-selection/README.md)
  adds `{selection}` and modifiers in root targets and prepared leaf references.
  macOS uses its foreground Accessibility snapshot and freezes it across argument
  forms; the portable launcher offers an explicit multiline selection field.
  Missing/empty context fails before clock/clipboard acquisition and URL launch.
  Inserted values stay literal and use the existing provisional encoding policy.
  Native Raycast timing/absence/encoding, portable selection capture, single-argument
  hotkey autofill and Create Quicklink selected-text autofill remain open.
  The [AI browser context slice](evidence/2026-11-14-r3-browser-context/README.md)
  connects default Markdown, text, HTML and selector placeholders to the macOS
  Chromium bridge. Preview batches distinct requests in one active-tab injection
  and Send retains that snapshot; the portable client explicitly rejects capture.
  Quoted metadata and inserted values stay opaque, and context-free validation
  precedes acquisition. This is partial functionality: native Raycast conversion,
  selectors, timing and errors, live Chromium acceptance, multi-browser routing and portable capture remain
  open. The installed-reference investigation did not establish calculator input
  semantics; do not infer them from the Root Search evaluator.
  Next continue calculator reference/workflow and rich content, using the
  [field-specific source findings](evidence/2026-11-14-r3-context-research.md)
  and explicit native-context boundaries; remaining selection
  workflows and comparison gates must also close before declaring parity.
  For [rich snippets](evidence/2026-11-14-r3-rich-snippet-reference.md), first
  observe owned styled fixtures through editor persistence, clipboard, paste and
  keyword expansion. Public documentation does not specify the representation
  or image/export fidelity, so choose storage only after that comparison.
  Exact native parsing/encoding and platform comparison are still gates.
  Native matching/validation, export serialization, library presets and active-tab
  autofill remain open; import acceptance does not prove target launch support.
- Custom theme editing/import/export/sharing, selective backup/restore, scheduled
  backups and migration previews. Version schemas before sync; exclude credentials
  and provide recoverable import errors.

**Close when:** a published placeholder/format matrix covers positive, absent-
context and malformed/cycle cases; rich content round-trips through storage,
backup and target apps without silent formatting loss. Native clipboard tests
cover text/HTML/images/files, exclusions, paste-as, retention and sequential
order. Failed expansion/import preserves prior content and secure fields reject
expansion. Document clipboard at-rest protection/migration: current storage must
not be implied encrypted.

## R4 — Calculator, dates and online answers

**Covers:** CORE-08, CALC-01–07. **Priority:** P1 offline, P2 online.

- Current bounded slice: [ordinary unit conversion routing](evidence/2026-11-14-r4-unit-routing/README.md)
  now accepts the existing four-word unit grammar directly in Root Search,
  retaining arithmetic/application-name guards and invalid-unit rejection.
  Unit vocabulary and numeric copy behavior are unchanged; exact Raycast output
  and Windows acceptance remain open. The [R3 rich-snippet probe](evidence/2026-11-14-r3-rich-snippet-native/README.md)
  reached an unsaved draft but lost window access before formatting/save/reopen;
  that evidence remains a preceding gate. Do not choose a rich storage schema
  from docs alone.
- [Numeric percentage phrases](evidence/2026-11-14-r4-percentage/README.md)
  now cover percentage-of, discount, tip total, included VAT and decrease with
  finite numeric operands. [Official examples](evidence/2026-11-14-r4-percentage-reference.md)
  and [bounded macOS Raycast observations](evidence/2026-11-14-r4-percentage-native/README.md)
  establish these forms and some boundaries; binary `%` remainder is unchanged.
  [Ratio percentages](evidence/2026-11-14-r4-ratio/README.md) now support
  checked real arithmetic, `is what %`/`as %` suffixes, numeric comparisons,
  compatible quantities in the existing unit vocabulary, and matching dollar/
  euro ratios. [Native observations](evidence/2026-11-14-r4-ratio-reference/README.md)
  establish these displayed forms and right-associated ratio exponent chains.
  Percent strings survive AI/copy/history in XCast; native copied output is
  unverified. Cross-currency ratios remain a known gap requiring rates.
  [Money percentages and split bills](evidence/2026-11-14-r4-money/README.md)
  add bounded exact rational arithmetic, final half-away-from-zero currency
  rounding, USD/EUR/GBP/JPY symbols/codes and en-US grouping. The
  [native monetary corpus](evidence/2026-11-14-r4-money-reference/README.md)
  records asymmetric amount/rate/split precedence and large exact values.
  Formatted strings survive XCast AI/copy/history; native copy remains open.
  Cross-currency expressions and ambiguous monetary dimensions are rejected.
  [Postfix and mixed percentages](evidence/2026-11-14-r4-postfix/README.md)
  now use typed exact values and measured shared precedence, including relative
  arithmetic, low-binding `of` and the mixed discount anomaly. The
  [native postfix corpus](evidence/2026-11-14-r4-postfix-reference/README.md)
  records the observed display behavior. Numeric percentage results round once
  to 10 decimal places, half away from zero, with en-US grouping; very small
  magnitudes retain the existing floating-point formatter. Native copied output,
  other locales, broader precision, unobserved grammar and native Windows
  acceptance remain open. [Ordinary arithmetic](evidence/2026-11-15-r4-arithmetic/README.md)
  now uses bounded exact rational arithmetic for real division, grouping, unary
  operators and right-associated exponents; fractional and large powers use a
  bounded floating-point expression tree. The prior native corpus measured
  `1/8` → `0.125` and `2^3^2` → `512`; [new capture attempts](evidence/2026-11-14-r4-arithmetic-reference/README.md)
  did not establish broader native behavior. Existing built-in syntax remains,
  including corrected nested numeric arguments, but native function grammar is
  open in that earlier slice. The subsequent [numeric functions and bases](evidence/2026-11-15-r4-functions/README.md)
  add 14 function names, nested numeric argument lists, decimal-safe rounding of
  the measured examples and explicit base conversions, against the [new native
  corpus](evidence/2026-11-15-r4-functions-reference/README.md). Decimal literals
  historically passed through f64; the precision slice below supersedes those limits.
  [Prefixed arithmetic and unit-valued lists](evidence/2026-11-15-r4-base-unit/README.md)
  now add mixed bases, bitwise operations/shifts, typed expression display,
  nested compatible quantities, compound durations, affine temperatures and
  conversion suffixes against a [native reference corpus](evidence/2026-11-15-r4-base-unit-reference/README.md).
  The implemented [precision slice](evidence/2026-11-15-r4-precision/README.md)
  adds exact literals, 96-bit decimal values with scale-28 ties-to-even
  normalization per operation, 96-bit base inputs, 128-bit shifts, exact unit
  metadata and ratios, and measured display formatting. The [native reference](evidence/2026-11-15-r4-precision-reference/README.md)
  records the observed cases; local 512/32/256/4096 limits remain. Transcendental
  functions and pi still use f64; `floor`/`ceil` use a documented
  15-significant-digit approximation. Native copy, locales and Windows validation
  remain open. Native base propagation through `average`, `gcd`, `floor` and `ceil`
  is unobserved. The plain conversion path supports the measured negative Kelvin
  output below absolute zero; the public f64 API and quantity functions retain
  rejection, with native quantity behavior unobserved. Final validation passed
  macOS core 206 and desktop 339 tests, Linux core 204 and launcher 36 library
  plus 62 binary tests, both release builds, and macOS native acceptance (111
  positive, seven rejections and both 1Password fixture routing checks), with
  matching executable and harness hashes. Maximum plus `0.4` rounds
  to the maximum, plus `0.5` is rejected; T/P and scientific displays handle
  measured carries. Negative round precision below -28 is rejected while positive
  precision 309 remains supported.
  The subsequent [numeric fidelity follow-up](evidence/2026-11-15-r4-fidelity/README.md)
  supersedes those pi, floating conversion, base propagation and quantity
  temperature limits. Direct raw-engine comparisons now cover measured function
  precision, trig zero handling, fractional gcd/avg, base-result propagation,
  shift operand bounds, negative modulo, percentage range, tiny currency,
  canonical quantity labels and mixed affine ratios. Retain the [minimal-engine
  configuration and locale limits](evidence/2026-11-15-r4-engine-reference/README.md);
  direct-engine observations do not establish all GUI or copied values.
  Validation passed all 362 reference cases, macOS core 207 tests, Linux core 205
  and launcher 36+62 tests, both release builds and macOS GUI 133 positive/nine
  rejection/two application-name checks. Desktop tests passed 338/339, then the
  timed-out worker OAuth test passed separately; retain that qualification.
  The [expanded function/constant slice](evidence/2026-11-15-r4-functions-expanded/README.md)
  adds measured trigonometric/hyperbolic functions, exp/logs/cube root, constant
  expressions and angle/base combinations, checked by 92 additional native cases
  (57 displayed results, 35 rejections) and an independent combination review.
  [Native GUI examples](evidence/2026-11-15-r4-function-matrix-reference/gui-README.md)
  confirm displayed angle units and constants. The next [grammar matrix](evidence/2026-11-15-r4-grammar-reference/README.md)
  records comma-number versus list parsing, implicit-multiplication precedence,
  factorial precision/infinity and bare-constant ambiguity. The implemented
  [comma grammar slice](evidence/2026-11-15-r4-commas/README.md) closes its measured
  number/list cases across shared calculator routing, with 79 native-engine
  comparisons and separate search-claiming checks. Its explicit `=` escape hatch
  remains an XCast behavior. The subsequent
  [implicit/factorial slice](evidence/2026-11-15-r4-implicit-factorial/README.md)
  adds measured adjacency/power binding, percent type propagation, exact small
  factorials and sampled fractional/extended/infinite values, including legacy
  inequality routing protection. Four ambiguous engine cases and bare-constant
  claiming remain open. Final source/build/native validation is linked per slice;
  the subsequent [dimensional slice](evidence/2026-11-15-r4-specialized-dimensional-slice/README.md)
  adds measured speed/area/volume/density and derived-unit conversions and bounded
  two-quantity arithmetic. Its 67 shared-route records also protect ordinary
  duration/length/mass arithmetic. The [pace/data slice](evidence/2026-11-15-r4-rates-slice/README.md)
  adds 39 shared-route records for scalar pace, decimal/binary data sizes and
  transfer rates, retaining observed asymmetric conversions and alias casing.
  The [music/chemistry slice](evidence/2026-11-15-r4-music-chemistry-slice/README.md)
  adds 118 measured element weights, bounded grouped formulas and selected
  mass/mol conversions, natural and flat notes in both frequency directions,
  and simple Hz/kHz and mol/mmol conversions. Its 194-record fixture has 172
  compared, 19 unsupported and three hydrate/trailing-text exclusions. Two
  dimensional boundaries extend the earlier 67 records to 69. Validation is
  recorded in the linked slice. Concentrations and broader dimensional/rate
  grammar, precision, locale, copy and platform gates remain open. Finite
  observations do not close the unit category.
  The subsequent [science semantics slice](evidence/2026-11-15-r4-science-semantics/README.md)
  closes the earlier five concentration cases and three hydrate/trailing-text
  exclusions for their measured forms. Concentration labels have distinct
  rational factors, including the special 0.001 factor for slash `mol/L` versus
  ordinary mol per L. Molar-mass delimiter suffixes are ignored in the measured
  cases while amount formulas remain strict. All 194 prior records match on both
  shared routes, including 14 handled outside the science module. Of 90 new
  native records, 89 match;
  the `1 M` ordinary default remains different (native engine `3 feet 3.3700787402
  inches`, XCast `1 m`). Installed Raycast 2.12.1 displays that result for
  `1M` and `1m`; `1m to ft` displays `3.280839895 feet` ([GUI captures](evidence/2026-11-15-r4-science-semantics/gui-reference/uppercase.json), [lowercase](evidence/2026-11-15-r4-science-semantics/gui-reference/lowercase.json) and [explicit conversion](evidence/2026-11-15-r4-science-semantics/gui-reference/explicit.json)).
  Unit preference dependence remains unverified. General
  concentration/formula grammar and this default remain open. Validation is
  recorded in the linked slice.
  The [dimensional grammar slice](evidence/2026-11-15-r4-dimensional-grammar/README.md) extends
  bounded scalar compounds: the original 92-record corpus improved from 40 to
  61 matches, with 31 native successes still unsupported and eight native errors
  absent as results. All 18 added slash and compound/ordinary list-function
  cases match both shared routes. macOS passed 232 core and 8 integration tests and core/desktop release builds; Linux passed 230 core and 8 integration, 36 launcher library and 62 launcher binary tests and the release build. The first full macOS GUI attempt hit an AX input timeout after 241 positive and 14 absence checks; a targeted rerun passed three absence and two app-routing checks. The subsequent full rerun passed 241 positive, 45 absence and two app-routing checks without retries ([validation record](evidence/2026-11-15-r4-dimensional-grammar/validation/validation.json)). Native Windows verification remains open. Continue with the remaining dimensional grammar
  and observed default-unit difference before broader date and online work.
  The compound addition and formatter follow-up ([addition](evidence/2026-11-15-r4-compound-addition-reference/README.md), [format](evidence/2026-11-15-r4-compound-format-reference/README.md), and [large boundaries](evidence/2026-11-15-r4-specialized-large-boundaries/README.md)) adjusts
  ordinary-time lookup so it no longer rejects valid compound sums. The original 92-record corpus
  now has 66 matches and 26 unsupported cases; all 18 added slash and list-function
  cases match. The 64-record addition corpus has 55 matches and nine unsupported
  cases, including 11 native errors represented as absence. The 62-record format
  corpus has 49 matches, 11 unsupported cases and two known differences: the
  `km/hour` label and ordinary `m` formatting. All 32 specialized large-boundary
  records match. Specialized values below `1e-6` use scientific notation; T/P
  formatting covers through 100P (absolute `1e17`, inclusive), with larger output
  using scientific notation. Ordinary money formatting is unchanged. macOS passed 235 core unit and eight integration tests; Linux passed 233 core unit, eight integration, 36 launcher library and 62 launcher binary tests. Core tests and release builds passed. macOS GUI acceptance passed 253 positive, 48 absence and two app-routing checks with 253 screenshots, no retries and an exact binary hash; see [validation](evidence/2026-11-15-r4-compound-format-reference/validation/validation.json). The `1 M` default discrepancy and native Windows gate
  remain open; these bounded results do not establish complete fidelity.
  The integrated dimensional follow-up supersedes the prior fixture exclusions for its measured cases: all 47 original power cases, all 29 [typed power arithmetic](evidence/2026-11-15-r4-typed-power-arithmetic/README.md) cases, all 26 [reciprocal follow-up](evidence/2026-11-15-r4-reciprocal-followup/README.md) and 57 original reciprocal cases, all 91 composition controls, all 21 power-composition cases including outer addition, and all 19 combined-length cases match both routes. The [division](evidence/2026-11-15-r4-division-followup/README.md) reference compares 19/20 review cases and 5/10 extra controls; six grouped or mixed-operation cases remain excluded. The [speed-power](evidence/2026-11-15-r4-speed-power-reference/README.md) slice selects 13 native controls rather than the full corpus. Two signed-exponent boundary panics were fixed with no-panic tests. Broader compound powers, repeated division and dimensional composition remain open. These finite en-US engine observations do not establish overall parity. macOS passed 262 core unit and nine integration tests, core and desktop release builds (desktop SHA-256 `c717d1edaf4348caffd1ec98e879d4537eae825af5e58e05fef61eef91980170`); Linux ARM64 passed 260 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `ee615990e558aced6b23a0655730a12c83762a91126306866f7d95df8dd255bb`). macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](evidence/2026-11-15-r4-typed-power-arithmetic/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

  For the six excluded division controls, investigate in this order: hour scalar and formatting, a grouped single operand, mixed grouped rendering, the compound speed boundary, then mixed multiplication and division. This order follows the finite existing division evidence and does not imply those cases are implemented.
  The bounded follow-up integrates [composition](evidence/2026-11-15-r4-composition-followup/README.md), [non-meter powers](evidence/2026-11-15-r4-nonmeter-powers/README.md), [hour powers](evidence/2026-11-15-r4-hour-powers/README.md) and [combined length powers](evidence/2026-11-15-r4-combined-length-powers/README.md). Both routes match 91 composition controls, the earlier area corpus 62/62 and cancellation controls 20/20, 49 selected non-meter power matrix cases and 56 controls, and 73 hour-power cases. Combined length powers match 17/19, and the earlier precision fixture now matches 6/6, including `m⁹`. Five original non-meter power exclusions and the three hour-precedence exclusions are removed. Eight original power gaps, two outer-addition composition cases, three reciprocal forms, the two excluded combined-length cases, and broader exponent and boundary behavior remain open. These bounded en-US engine comparisons do not establish full parity. macOS passed 255 core unit and nine integration tests, the core build and desktop release build (SHA-256 `fe305667bbad91bb3ce8a27484405f133a90fe4570ca0db297835d09573717a0`); Linux ARM64 passed 253 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `3391aa52bd7d23ded1337db3accd0f2603e5e185c97b36462a7c59e268c4f973`). macOS GUI acceptance passed 326 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 326 PNG and 388 JSON artifacts ([validation](evidence/2026-11-15-r4-composition-followup/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

  The subsequent [area alias and cancellation slice](evidence/2026-11-15-area-alias-reference/README.md) adds measured area aliases and function/scalar handling, `in²`, area multiplication/division by length in base meters, mixed-length stage canonicalization, scalar and ungrouped quantity chains, grouped length ratios, and foot/feet output. Both shared routes match 61/62 area and feet cases and 19/20 cancellation controls, including native error absences. A unit ratio followed by addition and repeated division remain unsupported. The integrated source passed macOS all-features core tests (251 unit and nine integration functions), the core build and desktop release build; Linux ARM64 passed 249 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. The desktop and Linux release SHA-256 values are `5c6ebc1dcb40c3a036a073c61fd02100800f22231f2c2cc1eedbb21915ccb563` and `9382a2e9c39625c09bbfa4b69c514db108a2f9049ee0f5e9d5c80f1e4db6a142`, respectively; the prior pre-review GUI run was interrupted with exit 130 and is not an acceptance pass. Fresh macOS GUI validation passed 310 positive, 59 absence and two app-routing checks with no retries, producing 310 PNG and 372 JSON artifacts ([validation](evidence/2026-11-15-dimensional-chain-reference/validation/validation.json)); clipboard was not accessed and native Windows remains open. These finite engine comparisons do not establish full fidelity.

  The reciprocal, unit-power, trailing-plus and chained-expression slice matches 92/92 original dimensional grammar cases and 64/64 addition cases on both shared routes. The bounded [power](evidence/2026-11-15-r4-unit-power-reference/README.md) fixtures contain 47 and 21 cases with 16 excluded; the [reciprocal](evidence/2026-11-15-r4-reciprocal-reference/README.md) fixture has 57 records with three excluded; the chain fixtures have 25 and six cases with one `m9` case excluded. The [power boundaries](evidence/2026-11-15-r4-unit-power-boundaries/README.md) contain 23 cases, grouped scalar exponents 16, and composition 21 with 19 covered. The [trailing-plus](evidence/2026-11-15-r4-trailing-plus-reference/README.md) implementation is limited to one top-level `+` after a successfully parsed unit quantity. The integrated GUI acceptance is recorded in the subsequent area and cancellation slice. These bounded en-US native-engine observations do not establish general grammar or product parity. Clipboard was not accessed. Next, extend remaining power and composition grammar, then area arithmetic, locale and preference behavior, native copy, native Windows verification, dates, and online services. Native Windows remains open by user choice.
  The latest [alias](evidence/2026-11-15-r4-compound-aliases/README.md), [meter default](evidence/2026-11-15-r4-meter-default/README.md), [ordinary format](evidence/2026-11-15-r4-ordinary-format-reference/README.md) and [square-centimeter](evidence/2026-11-15-r4-square-centimeter-reference/README.md) comparisons supersede the preceding counts and measured `1 M` discrepancy: aliases match 16/16 on both shared routes, addition 63/64, dimensional 69 matched / 23 unsupported, ordinary format 62/62, science 90/90 and square centimeters 25/25. The last includes the measured `cm²` to `mm²` conversion, not general area aliases. Only the measured en-US meter default is implemented; five-locale native-engine probes omit app locale profile, preferences and OS settings, whose effects remain unverified. Formatting agreement is limited to selected evaluated single-unit expressions and conversions. macOS passed 238 core unit and nine integration tests and core and desktop release builds; Linux passed 236 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. macOS GUI validation passed 271 positive, 50 absence and two app-routing fixture checks with no retries, producing 271 screenshots and 324 JSON artifacts ([validation](evidence/2026-11-15-r4-meter-default/validation/validation.json)). Clipboard was not accessed and native Windows remains open. Next close the 23 unsupported dimensional cases and malformed addition, then extend measured area aliases, locale and preference behavior, native copy and platform acceptance.
  Continue in this order, closing each matrix against native reference results:
  (1) remaining functions/constants and natural-language expression grammar;
  (2) specialized/compound units, chemistry, pace/data transfer/music;
  (3) dates, workdays, time zones and place-name ambiguity;
  (4) opt-in currency/weather/flight/travel services with provider contracts.
  Across every slice, close native copy, locale, client interaction and R1/R8
  platform gates; Windows remains explicitly open. A finite passing corpus is
  measured agreement, not 100% calculator or product fidelity.
- Offline: deterministic natural-language expressions, percentages/tips/tax,
  lists/functions, fractions/bases, compound/specialized units, constants,
  chemistry, pace/data transfer/music and history on every desktop. Preserve
  application-name search when expressions are ambiguous.
- Dates: relative/absolute dates, workdays, time zones and place names; specify
  locale, DST, holiday calendars and ambiguous-date behavior.
  - **Progress (2026-12-02):** Added offline account-free date, workday (Mon–Fri),
    calendar property, Unix timestamp, and DST-aware timezone/city calculator
    ([`calculator_dates.rs`](../crates/xcast-core/src/calculator_dates.rs)), plus
    `xcast:calculator-history` UI and actions in `xcast-launcher`
    ([2026-12-02 R4/R5 evidence](evidence/2026-12-02-r4-r5-dates-windows/README.md));
    regional holiday calendars and `xcast-launcher` currency conversion remain open.
- Online: currency freshness, weather/forecast values, flights, places and routed
  travel times. Select lawful providers and document cost, coverage, rate limits,
  attribution and caching before implementation. Use opt-in location/network
  access; distinguish geometric distance from routed duration.
  - **Progress (2026-12-02 Slice 9, `partial`):** Moved `xcast-core::currency` for shared Root Search conversion across `xcast-desktop` and `xcast-launcher`, and added opt-in `xcast-core::calculator_online` (`OnlineCalculatorSettings` with `enabled: false` default) supporting `= weather`/`= forecast`, `= distance`/`travel time` (distinguishing geometric Haversine distance from non-live OSRM route estimates), and user-configured HTTPS flight status endpoints via SSRF-pinned HTTPS ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)); live region/provider network tests remain open.

**Close when:** a versioned expression corpus covers all categories, rounding,
precision, ambiguity and invalid inputs on every client, including DST and locale
changes. Online fixtures cover stale data, offline, timeout, cancellation and
provider errors, followed by live checks in declared regions. An unresolved
provider/license keeps that service open without blocking the offline slice.

## R5 — Rich Notes, window workflows and Focus

**Covers:** CORE-09–11, CORE-25–26, CORE-28, CORE-41. **Priority:** P1.

- Notes: independent pinnable editor, Markdown/rich formatting, checklists,
  images/GIFs, search and ordering. Migrate plain notes losslessly; define asset
  limits and portable storage for sync/mobile.
  - **Progress (2026-12-02):** `xcast-core` and `xcast-desktop` add lossless
    `note_metadata` migration, pinning/sorting/manual reordering, fenced-code-aware
    clickable checklists, `5 MiB`/`50 MiB` magic-byte-validated local attachments in
    `note-assets/`, and the independent pinnable `"XCast Notes"` window with
    Split/Edit/Preview modes and autosave
    ([2026-12-02 R5 evidence](evidence/2026-12-02-r5-notes-focus/README.md));
    sync asset transfer (`R10`), live GUI validation, and Windows/Linux `NotesWindow`
    remain open.
- Windows: named positioning commands, gaps, restore, switcher, multi-app layout
  capture/edit/apply, launching/arguments and display/Space changes. Responsive
  launcher-size presets do not fulfill app-window layouts.
  - **Progress (2026-12-02):** `xcast-desktop` adds native Accessibility-gated work-area
    `"frame"` geometry and `"focus"` in `window_management.swift`, 21 positioning commands
    (`WindowPreset::ALL`), bounded per-window undo/restore (`xcast:win-restore`),
    configurable outer/inner gaps (`0..=64` px, `xcast:win-gaps`), searchable Window
    Switcher (`xcast:window-switcher`) with focus & tiling actions, and multi-app Window
    Layouts (`xcast:window-layouts`) with capture/apply/delete and disconnected-monitor
    fallback ([2026-12-02 R4/R5 evidence](evidence/2026-12-02-r4-r5-dates-windows/README.md));
    auto-launching missing layout apps, live AX GUI acceptance, and Windows/Linux
    `xcast-launcher` window management remain open.
- Focus: categories, app/site blocking or allow lists, duration parsing,
  pause/resume, keep-awake/calendar integration and visible status. Specify
  enforcement scope, bypass/recovery, browser support and sleep-aware timing.
  - **Progress (2026-12-02):** `xcast-core`, `xcast-desktop`, and `browser/chrome`
    add 5 offline categories, `Block`/`Allow` rules with XCast/system/localhost
    exemptions, UTC wall-clock sleep-aware sessions (`xcast:focus-start`,
    `xcast:focus-status`, pause/resume/+15m/stop, 100-entry history), optional
    Focus-owned Keep Awake cleanup, non-destructive macOS app hiding, and optional
    Chromium `close_tab` enforcement
    ([2026-12-02 R5 evidence](evidence/2026-12-02-r5-notes-focus/README.md));
    Safari/non-Chromium site blocking, Calendar triggers, live GUI session checks, and
    Windows/Linux Focus adapters remain open.
  - **2026-12-02 Slice 9 (`partial`):** Extracted shared geometry/layouts into `xcast-core::window_layouts`; added closed-app launching in macOS `apply_layout`, Win32 & Linux X11 (with honest Wayland fallback) window switcher/layouts/21 presets/restore, 5s Focus distraction window minimizer (`enforce_focus_windows`), and standalone Pop-Out `"XCast Notes"` window in `xcast-launcher` ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)); live multi-monitor/Wayland/Windows GUI acceptance remains open.

**Close each workflow when:** Notes survives crash/reopen and migration with
assets intact; layout capture/apply/restore works across displays, Spaces,
reopened apps and disconnected monitors; Focus enforces app/site rules, expires
correctly after sleep and releases restrictions on stop/failure. A timer alone
does not meet Focus parity.

## R6 — AI conversation workspace and providers

**Covers:** AI-01–04, AI-11, AI-13–14, AI-18–20. **Priority:** P1.

- Quick AI to separate floating chat, saved AI Commands, selection/copy/insert
  actions and provider/model catalog. Add capability-aware model selection,
  reasoning controls and optional automatic routing; support verified local
  endpoints alongside documented remote provider protocols.
- Search/pin/archive chats, restore recently deleted chats (reference: 60 days),
  edit/resend, queue/steer and background completion notifications. Replace fixed
  20-session/20-round caps with documented retention/context policy, compaction
  and explicit export/delete/private-mode behavior.
- Preserve encrypted history and bounded text attachments; surface provider,
  model, context limits, token/cost estimates and unsupported capabilities.

**Close when:** the conversation lifecycle works on every desktop; provider
fixtures cover fragmented streams, cancellation, retry, compaction and failures;
real supported providers/local models have dated results. Commands insert into
the intended app; background runs/history recovery survive restart. Protocol
compatibility does not certify reasoning, tools, attachments or subscriptions.

- **Progress (2026-12-02):** `xcast-core` and `xcast-desktop` add 200-session/200-message
  encrypted history with priority eviction, 60-day recoverable Trash, pin/archive, full-text
  search, edit-and-resend branch rewind, deterministic context compaction, Markdown export,
  read-only `search_conversations` tool, `ReasoningEffort` (`off`/`low`/`medium`/`high`
  OpenAI/Anthropic bodies & SSE tolerance), `0o600` `ProviderCatalog` (`ai-profiles.json`)
  with Ollama/LM Studio/OpenAI/Anthropic presets, transparent `route_model` Auto routing,
  6 built-in + custom `ai-commands.json` library (`xcast:ai-library`), `xcast:ai-profiles`,
  `xcast:quick-ai`, and independent pinnable `"XCast AI Chat"` GPUI window (`xcast:ai-chat`)
  with follow-up queueing and completion HUD
  ([2026-12-02 R6 evidence](evidence/2026-12-02-r6-ai-workspace/README.md)); live GUI tests
  against external provider endpoints, multimodal attachments (`R7`), and Windows/Linux
  `xcast-launcher` Floating AI Chat parity (`R8`) remain open.

## R7 — AI tools, agents, context, multimodal input and voice

**Covers:** AI-04–09, AI-11–12, AI-15–18, AI-21–24. **Priority:** P2.

Deliver independently after R6, with separate end-to-end evidence:

1. **Tools/MCP:** stdio, HTTP and Streamable HTTP connections, discovery/execution,
   applicable OAuth/PKCE, extension tool dispatch, scoped approvals/revocation,
   cancellation/timeouts and browsable results. Config installation is not tool
   execution. Model/page/tool content cannot authorize new host access.
2. **Context/browser:** web search/fetch, explicit screen context, image/PDF/
   document inputs and generated visuals; paired browser history/bookmarks and
   tab operations across declared browsers. Show context before transmission;
   citations resolve to captured sources or display failure. Verify multiple
   browser clients rather than relying on the current single connection.
3. **AI work organization:** Agents with role/model/tool scope, projects with
   files/instructions, personalization and review/delete/disable memory; local/
   catalog Skills with discovery, explicit mentions and controls. Agent grants
   remain distinct from prompt text and imported Skill content.
4. **Automations:** once/hourly/daily schedules, new/existing chat delivery,
   approvals and run history. Define app-awake requirements, missed-run
   coalescing, timezone/DST, restart and duplicate prevention.
5. **Voice/provider integrations:** microphone dictation, transcription history,
   styles, Dictate to AI and insertion; contacts/dictation tools after R2;
   provider-subscription login/model discovery through supported official CLI
   flows. API keys do not establish subscription support; no credential scraping.

**Close each slice when:** real tools/providers/browsers demonstrate success,
denial, revocation, disconnect and cancellation without cross-project/private-
chat leakage. MCP transports/auth have separate results; schedules have restart/
sleep/DST evidence; dictation covers devices, permissions and target focus.
Record model/region/network limits and costs. Source markers alone do not certify
provenance.

*2026-12-02 R7 progress (`partial`):* `xcast-core` and `xcast-desktop` add stdio/HTTP/Streamable HTTP/SSE
MCP client execution with per-tool approval persistence, `ToolCallRecord` logs, SSRF-pinned HTTPS
`fetch_url`, Agents, Projects, Memory/Personalization (suppressed in Private Mode), local read-only
`skills/*.md`, and sleep-coalescing Once/Hourly/Daily Automations ([evidence](evidence/2026-12-02-r7-mcp-agents-memory-automations/README.md)).

*2026-12-02 R7 completion (Slice 10):* Completed remaining local/desktop R7 items across `xcast-core`,
`browser/chrome`, `xcast-desktop`, and `xcast-launcher` ([evidence](evidence/2026-12-02-slice10-r7-multimodal-dictation-browser-cli/README.md)):
magic-byte PNG/JPEG/WebP/GIF attachments + zip-bomb-bounded `FlateDecode` PDF extraction (+ macOS `PDFKit`
fallback), interactive macOS `/usr/sbin/screencapture -i -x` capture & OpenAI `generate_image`, opt-in
`HostToolSpec`/`HostToolExecutor` (`Browser`, `Contacts`, `Voice Tools` defaulting OFF), verified citation
extraction (`extract_verified_citations`), reviewable non-private `extract_memory_candidates`, non-shell
`claude-cli` / `codex-cli` subscription adapters (`xcast:cli-providers`), `dictation` styles/offline+AI cleanup/`0o600`
history + macOS `Speech` capture (`xcast:dictate`), MCP OAuth 2.0 `S256` PKCE + `0o600` token store, Chrome
extension `open_tab`/`focus_tab`/`search_history`/`search_bookmarks`, and multi-client `browser_bridge.rs`
failover. Remaining external/live gates: real third-party OAuth logins, live `claude`/`codex`/image-gen
endpoints, live hardware mic/screencapture TCC/GUI runs, and general extension-tool dispatch (`R9`).

## R8 — Windows/Linux completion and platform adapters

**Covers:** every desktop-capable row: CORE-01–42, AI-01–24, CALC-01–07,
EXT-01–04, SYNC-01–03, TEAM-01–03 and DIST-01–03. Specifically owns CORE-18;
enterprise policy follows R12. **Priority:** P1 core, P2 advanced dependencies.

- Tray/background close behavior, login startup, native focus/raise, global/
  per-command shortcuts and conflict UI; explicit Linux X11/Wayland plans
  (`xcast-launcher` now adds close-to-background, `lifecycle.json`, login
  autostart and optional Linux/Windows tray backends; live Linux/Windows tray and
  autostart sessions and Wayland shortcuts/raising remain open).
  Unsupported compositor controls require visible, documented fallbacks.
- Port clipboard/expansion, files, Notes/windows/Focus, utilities, AI context/
  commands, extensions and optional sync/team UI alongside each owning package.
  Reuse data/protocols and implement native boundaries explicitly. Add the
  reference's game-launcher/library discovery and launch integrations, including
  unavailable-drive behavior.
- Keep separate macOS, Windows, Linux X11 and Wayland acceptance columns. Resolve
  conflicting reference Windows marketing/manual claims against a recorded 2.12
  binary before declaring Windows parity.

**Close per feature when:** native Windows and Linux sessions demonstrate the
full workflow, persistence and recovery. Cross-compilation or a Linux result
cannot certify Windows. Features without an OS equivalent need an explicit
product disposition, visible fallback and remaining parity limitation. Extend
architectures only after their installation/update and runtime gates pass.

*2026-12-02 R8 progress (`partial`):* Implemented local account-free `CORE-18` game discovery (`games.rs`, `xcast:games` in `xcast-desktop` & `xcast-launcher` covering Steam/Epic/Heroic/Lutris, unavailable-drive handling, and allow-listed launch URIs), shared `WorkspaceContext` in `xcast-core::ai_workspace`, `xcast-launcher` R6/R7 AI Workspace parity (`ai.rs`), cross-platform OS adapters (`platform_ops.rs`), and 10 Root Search built-ins (`xcast:games`, `xcast:clipboard-history`, `xcast:file-search`, `xcast:system-commands`, `xcast:run-command`, `xcast:themes`, `xcast:browse-tags`, `xcast:backup-export`, `xcast:backup-import`, `xcast:focus`), plus 94 `[zh-CN, zh-TW, ja]` locale keys ([evidence](evidence/2026-12-02-r8-launcher-parity-games/README.md)). Native Windows & Linux X11/Wayland GUI runtime acceptance, Wayland hotkeys/raising, OS Focus app/site blocking adapters on Windows/Linux, system text-expansion daemon, and Windows/Linux window management remain open.

*2026-12-02 Slice 9 R8 follow-up (`partial`):* Added `PopoutNotesWindow` (`xcast:popout-notes`), `PopoutAiChatWindow` (`xcast:popout-ai-chat`), AI follow-up queue (max 8) + `Edit & Resend`, `KeepAwakeGuard`, Win32/Linux X11 Window Switcher/Layouts/21 presets/Restore (explicit Wayland fallback), Focus 5s window minimizer, Auto Quit 30s tracker, Scheduled Backups, shared `Currency` + opt-in offline-guarded `OnlineCalculatorSettings`, `TranslatorDialog`, Rich Snippet formatting/nesting, and Quicklink Library in `xcast-launcher` ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)); live Windows/Linux X11/Wayland GUI runtime sessions remain open.

## R9 — Independent extensions, scripts, integrations and hosted AI

**Covers:** EXT-01–04, AI-10; supplies tools for AI-05/AI-22 and private packages
for TEAM-03. **Priority:** P2.

- Certify discovery/install/update/rollback/uninstall, native UI/actions,
  preferences, arguments, storage, OAuth and host operations through the actual
  independent Docker SDK. Close menu-bar lifecycle/refresh gaps on that path;
  legacy sessions are separate evidence. Complete script environment/output,
  scheduling, cancellation and native per-OS behavior.
- Maintain a workflow/platform integration catalog. Choose an initial target set
  from actual product needs and record operations/gaps for each package. Export
  counts cannot substitute for working integrations and maintenance. Exhaustive
  third-party Raycast Store equivalence is outside this first-party audit.
- Optional hosted AI: usage/credits, entitlement, spending limits, top-ups and
  billing reconciliation. Keep local BYOK functional without hosted login.
  Document package trust and actual filesystem/network/host-grant boundaries.

**Close when:** clean installs on a real Docker runtime exercise the integration
catalog, interrupted updates and revoked grants; scripts/menu sessions survive
refresh/restart without leaked processes. Contract checks and native recordings
agree. Metering handles retries/idempotency and spending caps. Publish supported
workflows and limitations with the SDK contract.

*2026-12-02 Slice 11 R9 progress (`partial` — code & offline tests complete; live Docker/Postgres/GUI gates open):* Implemented `xcast_core::script_commands` + `xcast:scripts` in `xcast-launcher` (`EXT-03`), `POST /v1/tools` & `tools` catalog in `extensions/runtime/server.mjs` + `extensions/sdk/index.d.ts`, `Client::invoke_tool` & `start_remote_menu_session` in `xcast-desktop` (`EXT-04`), opt-in `Ext Tools` in Floating AI Chat (`AI-05`/`AI-22`), curated integrations `github-search`/`npm-registry`/`linear-issues` (`EXT-01`/`EXT-02`), and `009_ai_metering.sql` + `xcast-server` idempotent credits/top-ups/spending caps & `xcast-desktop` billing UI (`AI-10`), plus 35 `[zh-CN, zh-TW, ja]` keys ([evidence](evidence/2026-12-02-slice11-r9-extensions-scripts-integrations-ai-metering/README.md)). Live Docker daemon container runs, live Postgres migration/route integration, and multi-OS GUI acceptance remain open.

## R10 — Opt-in sync, devices and team sharing

**Covers:** SYNC-01–03, TEAM-01, TEAM-03. **Priority:** P2.

- Version category-selectable sync for links/snippets/Notes and assets, AI
  commands/Agents/chats/projects, MCP configs, themes/layouts, dictation styles
  and extension settings as schemas stabilize. Decide explicitly which ranking/
  hotkey/settings remain device-local. Exclude credentials, clipboard and scripts
  unless separately designed. Preserve XCast private E2EE; reference encryption
  claims do not establish E2EE.
- Device rename/removal, recovery/key rotation, disable/re-enable, account changes
  and remote deletion; define tombstones, conflicts, offline edits, quotas,
  asset retries and mixed-version behavior.
- Shared snippets/links/AI Commands/Agents/dictation styles/private extensions
  with roles, invitation/revocation and ownership lifecycle. Raycast labels
  Shared Skills Coming Soon: they are not a shipped parity gate.

**Close when:** two real clients plus an offline/mixed-version client converge
under concurrent edits/deletes and interrupted asset transfers. Recovery,
rotation, account switching and revocation have loss/leakage checks; team tests
prove isolation and access removal. Local content works logged out, with sync
disabled and when services are unavailable.

*2026-12-02 Slice 12 R10 progress (`partial` — implementation & offline/mock unit tests complete; live Postgres multi-client & GUI gates open):* Added `xcast_core::sync_config` (13 `SYNC_COLLECTIONS`, opt-in `SyncCategorySettings`, `DEVICE_LOCAL_EXCLUSIONS`, MCP secret redaction/merge, `schema_version` guard) + `Store::rotate_encryption_key_pin` / `Store::reset_sync_state`; added `010_r10_sync_and_teams.sql`, per-collection size bounds, `PATCH /v1/sessions/{id}`, atomic `POST /v1/sync-encryption/rotate`, `DELETE /v1/sync`, `transfer-ownership`, token-hashed invitations, and allow-listed `team_shared_assets` (`ai_command`, `ai_agent`, `dictation_style`, `private_extension`) with Pro/free caps in `xcast-server`; wired category sync, rotation, wipe, local reset, and team asset/invite/transfer UIs in `xcast-desktop`; added offline `xcast:sync-categories` in `xcast-launcher`; merged 96 `[zh-CN, zh-TW, ja]` keys (`2,168` total; [evidence](evidence/2026-12-02-slice12-r10-cloud-sync-device-lifecycle-team-sharing/README.md)). Live multi-device Postgres soak tests and live GUI acceptance remain open.

## R11 — iOS/iPadOS client and system surfaces

**Covers:** MOB-01–03; mobile variants of CORE-06–07/10, AI and R10 sync.
**Priority:** P3; a separate client program required for full product parity.

- Mobile home/search for Notes, snippets, Quicklinks, chats, projects/Agents and
  supported remote MCP. Keep mobile local content account-free; disclose cloud/
  provider requirements.
- Keyboard typing, swipe, suggestions, snippets, AI, dictation, emoji/GIF and
  Quicklinks, with explicit language and Full Access/network boundaries. Respect
  secure fields and keyboard microphone/background limits via app handoff.
- Share extension, widgets/controls, App Intents/Shortcuts and Action button;
  track iPad layout, hardware keyboard and accessibility separately.

**Close when:** real iPhone/iPad and keyboard tests cover offline use, conflicts,
app/keyboard handoff, denied permissions, secure input and background termination;
OS entry points complete their workflows. Mobile parity does not imply desktop
AI Extensions run on iOS. Confirm deployment targets against the current
reference (currently iOS 18 minimum).

*2026-12-02 Slice 13 R11 progress (`partial` — Rust core + Swift 6 iOS 18+ package & simulator builds complete; physical iPhone/iPad & signed Xcode app bundle gates open):* Added `xcast_core::mobile` (`MOB-01`–`03`, secure-field & Full-Access keyboard policies, swipe/suggestions, `xcast://handoff` parser, `https://`-only MCP boundary, Share ingestion, Widget snapshot, Shortcut intents), `cross_platform_ios_crypto_vector_matches_spec` in `crates/xcast-desktop/src/crypto.rs`, and the Swift 6 `mobile/ios/` package (`XCastMobileCore`, `XCastMobileUI` for SwiftUI Home/iPad Split View + `UIInputViewController` + `AppIntents`/`WidgetKit`/`ControlWidget`/Share Extension, and `XCastMobileCoreTests`) passing both `swift test` and `arm64-apple-ios18.0-simulator` builds ([evidence](evidence/2026-12-02-slice13-r11-ios-ipados-client-surfaces/README.md)). Physical iPhone/iPad, signed Xcode multi-target packaging, and TestFlight acceptance remain open.

## R12 — Enterprise identity and policy

**Covers:** TEAM-02. **Priority:** P3; depends on R9/R10 boundaries.

- SAML SSO, SCIM provisioning/deprovisioning, domain capture, 2FA, organization
  roles, IP restrictions and extension allow lists.
- Enforced sync/AI/provider policies, managed deployment/MDM, audit events,
  retention and recovery. Define offline/local policy scope and stale clients.

**Close when:** a test identity provider exercises join/change/disable/rejoin and
session revocation; managed devices demonstrate enforced policy, denial without
leakage, audit visibility and misconfiguration recovery. Basic roles, registry
moderation or hidden buttons do not close enterprise IAM.

*2026-12-02 Slice 14 R12 progress (`implemented & offline-verified` — core policy engine, server IAM/SSO/SCIM/2FA/audit, and desktop/launcher enforcement & views complete; live Postgres/IdP/MDM fleet gates open):* Added `xcast_core::enterprise_policy` (`OrgRole`, `IpCidr`, `EnterprisePolicy`, `ManagedPolicyEnvelope` with MDM override & stale cache fail-closed enforcement while unmanaged personal devices remain unrestricted), enforced AI policy in `xcast-core::ai::run_with_options`, added `011_r12_enterprise_iam_policy.sql` + `xcast-server::enterprise` (RFC 6238 TOTP 2FA + recovery codes, SAML/OIDC SSO ACS with nonce anti-replay, consumer-blocking verified domain capture, SCIM 2.0 `/v1/scim/v2/Users` with instant `api_tokens` revocation, IP allowlist, owner/CLI break-glass recovery, and hash-chained `enterprise_audit_log`), enforced extension & sync policies in `xcast-desktop`, added desktop TOTP/policy/audit UIs and `xcast:enterprise-policy` across `xcast-desktop` & `xcast-launcher`, and updated `messages.json` (`2,203` keys; [evidence](evidence/2026-12-02-slice14-r12-enterprise-iam-policy-audit/README.md)). Live PostgreSQL, external IdP/SCIM, and managed OS fleet QA remain open external environment gates.

## Completion ledger and baseline maintenance

For each release slice, put audit IDs in the implementation issue and record:
reference version/plan/OS, target OS/architecture, workflow/edge cases, source
change, automated checks, dated native evidence, remaining limits and product
disposition. Keep separate statuses for implemented, verified, externally blocked,
intentionally different and missing. Complete a package only when all declared
slices and platform gates pass. Accepted differences remain visible limitations.

Before starting a slice and releasing, refresh official changelogs, manual,
pricing and platform claims. Append new capabilities instead of silently moving
the baseline. Update the audit, roadmap, [compatibility](compatibility.md) and
current remaining-work summary together. Preserve historical evidence while
superseding stale completion claims explicitly. Do not report an additive parity
percentage: family/detail rows overlap and workflows have different impact.
