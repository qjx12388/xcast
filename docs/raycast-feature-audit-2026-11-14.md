# Raycast feature parity audit — 2026-11-14

This audit compares the latest publicly listed Raycast releases with XCast's
current source and recorded acceptance evidence. It covers first-party product
capabilities, including paid features, rather than every third-party Store
extension. Broad family rows and detailed rows intentionally overlap: they must
not be added up into a percentage of parity. Provider/model catalogs and every
OS-specific command need a maintained conformance matrix during implementation.

The result is **substantial local launcher foundations, partial macOS workflow
coverage, and an earlier Windows/Linux preview**. The largest gaps are native
productivity tools, rich Notes/snippets/clipboard workflows, the expanded
calculator, advanced AI/voice, and equivalent desktop/mobile clients. Registry
and SDK surface area do not establish user-visible parity.

Each XCast cell gives **macOS / Windows+Linux** status, its boundary, repository
evidence, and the work package in the [roadmap](roadmap.md). Statuses:

- **I**: implementation exists for the stated scope; this is not a fresh live test.
- **P**: part of the Raycast workflow exists; the cell identifies what remains.
- **M**: no built-in implementation found in the reviewed command routes/modules.
- **U**: insufficient evidence; verify before declaring support or absence.
- **D**: deliberate architectural/product difference, with functional work still tracked.

Missing built-ins may be approximated by user scripts or an extension; that does
not make them shipped, discoverable first-party workflows. Hardware acceptance,
accessibility, operating conditions and actual provider behavior are separate
release gates. Linux has no Raycast reference client identified in the official
[iOS FAQ](https://www.raycast.com/ios), and remains an additional XCast target.

## Release baseline

| Platform | Latest publicly listed release observed | Evidence |
| --- | --- | --- |
| macOS | 2.12, November 13, 2026; public ARM64 download 2.12.1.0 | [macOS changelog](https://www.raycast.com/changelog), [retained download observations](evidence/2026-11-14-raycast-version-reference/reference.md) |
| Windows | 2.12, November 13, 2026; public x64 download 2.12.1.0 | [Windows changelog](https://www.raycast.com/changelog/windows), [retained download observations](evidence/2026-11-14-raycast-version-reference/reference.md) |
| iOS/iPadOS | 1.5.4, November 13, 2026; requires iOS 18 | [iOS changelog](https://www.raycast.com/changelog/ios), [iOS product](https://www.raycast.com/ios) |

The release pages listed these as the newest entries in the initial documentation audit; no authenticated account was inspected. A subsequent [dated HTTP check](evidence/2026-11-14-raycast-version-reference/observations.json) confirms the public macOS ARM64 and Windows x64 download filenames both contain 2.12.1.0. The installed macOS reference matches that version; this does not establish binary identity, Microsoft Store rollout or other architectures. Bounded runtime comparisons and their exact scope are linked in the relevant rows. Windows build and changelog versions use different precision and should not be treated as proof of identical binaries.

## Core interaction and productivity

The [pricing page](https://www.raycast.com/pricing) lists core built-ins and public extensions on Free, with a three-month clipboard history limit; custom window commands, custom themes, Translator and Cloud Sync are paid. Platform labels below refer to the evidence cited, not an exhaustive compatibility assertion.

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| CORE-01 | Global launcher, search bar, command discovery and navigation ([search](https://manual.raycast.com/search-bar), [navigation](https://manual.raycast.com/navigation)) | macOS; Windows launcher explicitly advertised ([Windows](https://www.raycast.com/windows)); Free | I / I: search, discovery and native activation exist [X01] [X02]; end-to-end latency, focus and accessibility remain acceptance work. R1, R8. |
| CORE-02 | Search and launch applications, including actions for running apps ([applications](https://manual.raycast.com/applications), [changelog](https://www.raycast.com/changelog)) | macOS and Windows; Free | P / P: native catalogs, icons, launch and favorites exist; macOS adds native Hide and normal Quit requests with instance identity rechecks ([acceptance and limits](evidence/2026-11-14-r2-native-actions/README.md)). Preview running-app actions and the complete action inventory remain [X01] [X02]. R2, R8. |
| CORE-03 | Action panel, keyboard navigation, command aliases and configurable hotkeys ([actions](https://manual.raycast.com/action-panel), [hotkeys](https://manual.raycast.com/command-aliases-and-hotkeys)) | Desktop; Windows explicitly advertises hotkeys and aliases; detailed platform equivalence unknown | P / P: macOS searchable actions, aliases and per-command hotkeys; preview now has local alias/hotkey editors and Windows/X11 shortcut dispatch, with Linux X11 lifecycle evidence; equivalent action UI, native Windows validation and Wayland global hotkeys remain open [X01] [X02] [R1 evidence](evidence/2026-11-14-r1-foundations/README.md). R1, R8. |
| CORE-04 | File and folder search and actions ([file search](https://manual.raycast.com/file-search), [Windows](https://www.raycast.com/windows)) | macOS and Windows; Free | P / M: macOS Spotlight filename/content queries, configured roots and action-panel Open/Reveal/Quick Look; full dedicated metadata, browsing and file-action workflow remains [X03] [R2 evidence](evidence/2026-11-14-r2-native-actions/README.md). R2, R8. |
| CORE-05 | Clipboard history, search and paste; history controls and sequential paste ([clipboard](https://manual.raycast.com/clipboard-history), [changelog](https://www.raycast.com/changelog)) | macOS and Windows; Free history limited to three months; exact platform capabilities unknown | P / M: macOS capture/search/paste/pins/retention exist; sequential paste and broader management/representations are not established [X04]. R3, R8. |
| CORE-06 | Snippets, keyword expansion, reusable content and dynamic placeholders ([snippets](https://manual.raycast.com/snippets), [placeholders](https://manual.raycast.com/dynamic-placeholders)) | macOS, Windows, iOS; Free; full placeholder equivalence unknown | P / P: local CRUD on all desktops; macOS keyword expansion plus ordinary launch/copy date/time, arguments, clipboard and UUID templates ([launch/copy evidence](evidence/2026-11-14-r3-snippet-launch/README.md); [per-workflow matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14); native UUID insertion remains open). Both clients add [selectable argument options](evidence/2026-11-14-r3-argument-options/README.md) and [pipe modifiers for arguments/simple snippet tokens](evidence/2026-11-14-r3-placeholder-modifiers/README.md), with native choice/default/transform semantics still open. Both clients now expose simultaneous name/multiline-content/keyword fields and atomic saves ([reference and limits](evidence/2026-11-14-r2-emoji-snippet-editor/README.md)); tag storage/transfer now uses [versioned documents](content-documents.md). Both clients add [plain JSON import with review and export](snippet-json.md); tag UI, rich formatting and exact reference validation/import/export semantics remain open. Preview now prompts for arguments and renders date/time/UUID during copy; clipboard context and system expansion remain open ([portable evidence](evidence/2026-11-14-r3-portable-snippet-copy/README.md)) [X05] [X02]. R3, R8. |
| CORE-07 | Quicklinks to websites and system links with search arguments ([quicklinks](https://manual.raycast.com/quicklinks), [Windows](https://www.raycast.com/windows)) | macOS, Windows, iOS; Free | P / P: CRUD/open exist; both clients now share [required/default/repeated argument prompts and value encoding](evidence/2026-11-14-r3-quicklink-arguments/README.md), with three distinct inputs; macOS icon and preferred application metadata exist. Both clients add [selectable argument options](evidence/2026-11-14-r3-argument-options/README.md) and [argument modifier chains with raw](evidence/2026-11-14-r3-placeholder-modifiers/README.md); exact native choice/transform/encoding semantics remain open; both clients add [reviewed JSON interchange](quicklink-json.md) with duplicate skipping and local metadata preservation. [Prepared leaf references and supported snippet context in targets](evidence/2026-11-14-r3-field-references/README.md) now render in both clients, with native encoding semantics still unverified. [Selected-text placeholders](evidence/2026-11-14-r3-quicklink-selection/README.md) use a frozen macOS Accessibility snapshot or explicit portable input; native capture/absence/encoding comparison and hotkey/editor autofill remain open. Import does not prove complete path/deeplink/placeholder launch support; tags, library and complete placeholder workflow remain [X06] [X02]. R3, R8. |
| CORE-08 | Calculator: arithmetic, units, dates, currencies and natural-language expressions; 2.12 adds weather, flights, places and travel times ([calculator](https://manual.raycast.com/calculator), [macOS](https://www.raycast.com/changelog), [Windows](https://www.raycast.com/changelog/windows)) | macOS and Windows 2.12; individual online data services may require connectivity | P / P: arithmetic and bounded units; macOS currency and history. Natural-language dates, richer math and new online answers are separate gaps [X07]. R4, R8. |
| CORE-09 | Window positioning, management and layouts, screen and window gaps, restore and Spaces ([window management](https://manual.raycast.com/window-management), [changelog](https://www.raycast.com/changelog)) | macOS; current manual documents Windows controls/layouts, while the [product page](https://www.raycast.com/windows) contains preview copy; custom commands paid; verify exact build | P / M: native window enumeration/movement exists on macOS; switcher UX, layout, gaps, restore and OS coverage require individual comparison [X08]. R5, R8. |
| CORE-10 | Notes editor, checklists, pinned window and notes access on mobile ([notes](https://manual.raycast.com/notes), [iOS](https://www.raycast.com/ios), [changelog](https://www.raycast.com/changelog)) | macOS and iOS; Notes included Free; manual documents Windows shortcuts, while product-page availability is less clear; verify exact build | P / P: create/edit/delete and title/body search; current editor is a plain title/body entry in the launcher, without the independent rich Notes window [X06]. R5, R8. |
| CORE-11 | Focus sessions and pause/resume ([focus](https://manual.raycast.com/focus), [changelog](https://www.raycast.com/changelog)) | macOS; manual documents Windows taskbar behavior but product page describes Focus as forthcoming; verify exact build; Free | M / M: no Focus session/blocking workflow in reviewed built-ins [X01]. R5, R8. |
| CORE-12 | Emoji and symbols search and insertion ([emoji](https://manual.raycast.com/emoji-symbols), [Windows](https://www.raycast.com/windows)) | macOS and Windows; Free | P / P: offline Unicode 17 catalog with CLDR 48 English keywords, exact-sequence copy, device-local pins, default/per-use tones and configurable macOS copy/paste/keep-open actions; preview search/copy with pin/tone controls; both launchers have category filters and a configurable 6–10-column grid ([grid evidence](evidence/2026-11-14-r2-emoji-grid/README.md)). Both launchers add local custom keyword editing, removal and search ([keyword evidence](evidence/2026-11-14-r2-emoji-keywords/README.md)). Inline colon completion is implemented in eligible XCast inputs ([scope and evidence](evidence/2026-11-14-r2-emoji-inline/README.md)). Both pickers provide Copy Unicode with the observed unpadded scalar format ([reference and checks](evidence/2026-11-14-r2-emoji-unicode/README.md)). Simplified Chinese, Traditional Chinese and Japanese catalog names and keywords now follow the interface language with English fallback ([sources and acceptance](evidence/2026-11-14-r2-emoji-localization/README.md)). The catalog covers all 100 exact query-selected matches from a bounded native probe, including 68 Greek characters; 95 entries were appended with stable existing rows ([symbol evidence](evidence/2026-11-14-r2-symbol-coverage/README.md)). Both clients offer opt-in AI no-match/Tab suggestions and optional keyword saving, with bounded catalog-only output and local search preserved ([AI acceptance and limits](evidence/2026-11-14-r2-emoji-ai/README.md)). A [native 2.12.1.0 transition comparison](evidence/2026-11-14-r2-emoji-ai-transitions/README.md) corrects both clients to simultaneous local/AI sections, repeated-Tab refresh and category-preserved AI output. Both clients add section-wide copy and prefilled snippet drafts with state restoration and distinct same-name saves ([copy/draft evidence and limits](evidence/2026-11-14-r2-emoji-section-snippet/README.md)). A [bounded tone/copy probe](evidence/2026-11-14-r2-emoji-tone-keyboard/README.md) confirms skin-tone copy, copy dismissal/HUD, six tone choices and the Option-Return keep-open shortcut; XCast implements these and preserves AI provenance across preview tone-menu cancellation. The subsequent [navigation comparison](evidence/2026-11-14-r2-emoji-navigation/README.md) verifies Medium-tone paste target receipt and sampled eight-column boundaries; both clients now traverse horizontally across rows and local/AI sections with overall endpoint clamping. The [loading-state slice](evidence/2026-11-14-r2-emoji-loading/README.md) adds a selected non-result loading tile, local navigation, no-op placeholder actions and first-AI selection on completion, preserving open-menu target capture. The [snippet-editor comparison](evidence/2026-11-14-r2-emoji-snippet-editor/README.md) establishes bounded successful local save-return and multiline/keyword persistence; both clients add simultaneous name/body/keyword fields with atomic saves. Linux ARM64 native acceptance passed. A subsequent [macOS editor suite](evidence/2026-11-14-r3-snippet-launch/macos-editor/README.md) passed after synchronized accessibility entry; an earlier multiline failure did not reproduce and an authentication overlay limits visual evidence. Request internals, pixel-level loading presentation, other layouts/modifiers, exact keep-open visibility, tags/icons/rich formatting, paragraph serialization and exact validation remain open. Native Windows validation, broader inventory coverage and remaining exact reference runtime interactions remain [X01] [X02] [acceptance](evidence/2026-11-14-r2-emoji-symbols/README.md). R2, R8. |
| CORE-13 | Calendar and meeting workflows ([calendar](https://manual.raycast.com/calendar)) | macOS documented; other platform availability unknown; Free | M / M: no calendar agenda/meeting join built-in. Form date pickers do not provide Calendar integration [X01]. R2, R8. |
| CORE-14 | System commands, keep awake, screenshots, camera and related native actions ([system](https://manual.raycast.com/system-commands), [screenshots](https://manual.raycast.com/screenshots), [changelog](https://www.raycast.com/changelog)) | macOS documented; exact actions vary by OS; Free | M / M: no comparable native system-actions catalog. The detailed power, audio, display and storage rows below define scope [X01]. R2, R8. |
| CORE-15 | Hyper Key, application auto-quit and Run command ([hyper key](https://manual.raycast.com/hyper-key), [auto-quit](https://manual.raycast.com/auto-quit), [run](https://manual.raycast.com/run)) | macOS documented; other platform availability unknown | M / M: ordinary modifier hotkeys exist, but no Hyper Key remapping mode [X01]. Auto Quit and Run are tracked separately below. R2, R8. |
| CORE-16 | Preferences, appearance, built-in/custom themes and import/export ([settings](https://manual.raycast.com/settings), [themes](https://manual.raycast.com/themes), [import/export](https://manual.raycast.com/import-export)) | Custom themes paid; platform-specific coverage unknown | P / P: system/light/dark, four languages and saved macOS interface sizes; custom themes and comprehensive backup are separate gaps [X09] [X02]. R1, R3, R8. |
| CORE-17 | Translation command ([translate](https://manual.raycast.com/translate)) | Paid; platform availability unknown | P / M: macOS AI translate prompt exists; dedicated translation UI, language controls/history and provider-independent workflow are missing [X10]. R2, R8. |
| CORE-18 | Game launcher with support for multiple game launchers ([Windows](https://www.raycast.com/windows), [games](https://manual.raycast.com/games)) | Windows explicitly advertised; other platforms unknown | M / M: application catalogs do not establish dedicated installed-game discovery/actions [X01] [X02]. R8. |


### Additional detailed capabilities

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| CORE-19 | Search and create contacts ([macOS changelog](https://www.raycast.com/changelog)) | macOS 2.12; other platforms unknown | M / M: no contacts search/create UI or address-book integration [X01]. R2, R8. |
| CORE-20 | Calendar events and meeting workflows ([calendar](https://manual.raycast.com/calendar)) | macOS documented; other platforms unknown | M / M: event creation, natural-language duration and meeting provider/calendar settings remain; separate from agenda reading [X01]. R2, R8. |
| CORE-21 | Keep Awake duration controls ([macOS changelog](https://www.raycast.com/changelog)) | macOS; other platforms unknown | M / M: no timed keep-awake control or status indicator [X01]. R2, R8. |
| CORE-22 | Screenshot commands including paste latest screenshot ([screenshots](https://manual.raycast.com/screenshots), [macOS changelog](https://www.raycast.com/changelog)) | macOS; other platforms unknown | M / M: no screenshot OCR index, filtered gallery or paste-latest command. File search and clipboard PNG capture are narrower [X03] [X04]. R2, R8. |
| CORE-23 | Open Camera and remember selected camera ([macOS changelog](https://www.raycast.com/changelog)) | macOS; other platforms unknown | M / M: no camera preview/device picker workflow [X01]. R2, R8. |
| CORE-24 | System actions and controls ([system commands](https://manual.raycast.com/system-commands)) | macOS documented; exact command and OS matrix unknown | M / M: no built-in lock/sleep/restart/logout catalog with guarded destructive actions [X01]. R2, R8. |
| CORE-25 | Place and resize an individual window ([window management](https://manual.raycast.com/window-management)) | macOS documented; current manual includes Windows controls; exact binary coverage unverified | P / M: native window geometry and display/Space movement exist; compare named commands, restore, gaps and app restrictions. Responsive launcher-size presets do not provide app-window presets [X08]. R5, R8. |
| CORE-26 | Apply window layouts, move between Spaces and restore positions ([macOS changelog](https://www.raycast.com/changelog)) | macOS; custom commands paid; other platform coverage unknown | P / M: extension host can move windows; no established named multi-app layout editor, capture/apply lifecycle or launch arguments equivalent [X08]. R5, R8. |
| CORE-27 | Rich snippets retain formatting, links and nested snippet expansion ([macOS changelog](https://www.raycast.com/changelog)) | macOS; other platform coverage unknown | M / M: snippets are stored/rendered as text; clipboard HTML support does not supply a rich snippet editor or nested rich snippets [X05] [X06]. R3, R8. |
| CORE-28 | Notes editing with checklists and pinned window ([notes](https://manual.raycast.com/notes), [macOS changelog](https://www.raycast.com/changelog)) | macOS; iOS has Notes; exact editor equivalence unknown | M / M: no rich note document model, tasks, images/GIFs, drag reordering or pinned cross-Space note window [X06]. R5, R8. |
| CORE-29 | Clipboard exclusions by application, image formats and paste representations ([macOS changelog](https://www.raycast.com/changelog)) | macOS; exact Windows coverage unknown | P / M: macOS supports text/HTML/PNG/file collections, app exclusions and pins; arbitrary original formats, OCR/QR and representation selection remain [X04]. R3, R8. |
| CORE-30 | Command favorites, keywords and predictable search ([Windows](https://www.raycast.com/windows)) | Windows; other platforms and ranking details unknown | I / P: favorites, local usage ranking and normalized/Pinyin/typo matching exist; preview now has alias/hotkey editors with Linux X11 lifecycle evidence; equivalent action UI and native Windows validation remain. Rankings need real-library comparison [X01] [X02]. R1, R8. |

## AI and voice

Raycast AI requires a paid plan outside eligible trials; model access and credit allowances differ by tier, and BYOK is included on paid plans ([pricing](https://www.raycast.com/pricing)). Features can depend on provider, model, permissions, and network connectivity; individual model parity is a separate continually changing inventory.

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| AI-01 | Quick AI and full AI Chat with conversation history ([Quick AI](https://manual.raycast.com/ai/quick-ai), [chat](https://manual.raycast.com/ai/ai-chat)) | Paid; Quick AI on Windows, chat on iOS and macOS; exact feature parity unknown | P / P: streaming text chat, stop/retry/follow-up and encrypted bounded history; no Quick AI-to-independent-chat workspace transition [X10]. R6, R8. |
| AI-02 | AI Commands, reusable prompts and selection-aware workflows ([commands](https://manual.raycast.com/ai/ai-commands), [iOS](https://www.raycast.com/ios)) | Paid; desktop and iOS | P / P: macOS ask/summarize/translate/rewrite with editable prompt/input, selected text and copy/insert; both clients now add [explicit local template/argument/selection previews and separate send](evidence/2026-11-14-r3-ai-field-references/README.md), preserving literal ordinary chat/retries. macOS adds [browser-tab format/selector context in explicit previews](evidence/2026-11-14-r3-browser-context/README.md), with a frozen send snapshot; portable browser capture and native extraction comparison remain open. Portable selection is explicit text; clipboard capture, macOS built-in transformations and copy/insert remain unported. Saved custom command library and equivalent native entry actions remain [X10]. R6, R8. |
| AI-03 | Multiple models, model selection, BYOK, local models and custom or extension providers ([BYOK](https://manual.raycast.com/ai/bring-your-own-key), [local](https://manual.raycast.com/ai/local-models), [custom providers](https://manual.raycast.com/ai/custom-providers), [extension models](https://manual.raycast.com/ai/extension-models)) | Paid; top-tier model access varies by plan; provider and platform support unknown | P / P: configured OpenAI Chat Completions or Anthropic Messages endpoint/model. Compatible local gateways may work; multi-provider catalog, local discovery and capability routing are absent [X10]. R6. |
| AI-04 | Attachments in chat and screen awareness as optional context ([chat](https://manual.raycast.com/ai/ai-chat), [screen awareness](https://manual.raycast.com/ai/screen-awareness), [changelog](https://www.raycast.com/changelog)) | Paid; platform and attachment-type matrix unknown | P / P: explicitly chosen bounded UTF-8 text attachments and keyword retrieval; no vision/PDF/binary attachment or screen-awareness capture [X10]. R6, R7. |
| AI-05 | AI extensions/tools and MCP server integration ([AI extensions](https://manual.raycast.com/ai/ai-extensions), [MCP](https://manual.raycast.com/ai/model-context-protocol)) | Paid; iOS can read AI-extension chats but AI Extensions do not work there ([iOS FAQ](https://www.raycast.com/ios)); MCP iOS support evidenced by [iOS changelog](https://www.raycast.com/changelog/ios) | P / P: only calculate/search_documents are wired to local AI. macOS Developer Tools manually runs extension tools; this is not AI dispatch. MCP execution remains missing [X10] [X11]. R7. |
| AI-06 | Agents, projects with instructions, personalization and memory ([agents](https://manual.raycast.com/ai/agents), [projects](https://manual.raycast.com/ai/projects), [personalization](https://manual.raycast.com/ai/personalization)) | Paid; projects and memory on iOS with Cloud Sync v2 ([iOS changelog](https://www.raycast.com/changelog/ios)) | M / M: no persisted named Agent with model/instructions/tool scope. Memory and projects are separate rows below [X10]. R7. |
| AI-07 | AI automations and skills ([automations](https://manual.raycast.com/ai/automations), [skills](https://manual.raycast.com/ai/skills)) | Paid; supported platforms and runtime details unknown | M / M: no AI schedule/missed-run policy or skill discovery/loading. Extension refresh scheduling is a different mechanism [X10] [X11]. R7. |
| AI-08 | Dictation, transcription history and AI post-processing; Dictate to AI can include focused-app context ([dictation](https://manual.raycast.com/ai/dictation), [macOS changelog](https://www.raycast.com/changelog), [iOS](https://www.raycast.com/ios)) | Paid; macOS and iOS; exact capabilities vary | M / M: no microphone dictation, transcription history, styles or Dictate to AI [X10]. R7. |
| AI-09 | Browser-connected AI tools, browser pairing and browser history/bookmark access ([macOS changelog](https://www.raycast.com/changelog)) | macOS 2.12; other platforms unknown; user pairing required | P / M: existing macOS Chromium native-messaging bridge reads tabs/page content for extensions and now supplies explicit AI Command browser-tab previews ([evidence and limits](evidence/2026-11-14-r3-browser-context/README.md)); no paired AI history/bookmark or tab-management tool workflow [X12]. R7, R8. |
| AI-10 | AI usage, credits, plan management and top-ups ([credits](https://manual.raycast.com/ai/ai-credits), [pricing](https://www.raycast.com/pricing), [changelog](https://www.raycast.com/changelog)) | Paid; usage-based plans; menu-bar usage in macOS 2.11 | P / M: optional SaaS billing/AI usage UI exists; not equivalent to model credits, provider limits, top-ups or AI menu-bar usage. Local BYOK remains account-free [X13] [X10]. R9. |


### Additional AI capabilities

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| AI-11 | Search and read prior conversations with AI Chat tools ([iOS changelog](https://www.raycast.com/changelog/ios)) | iOS; paid; other platform coverage unknown | P / P: local history can be reopened; no model tool to search/read other conversations [X10]. R6, R7. |
| AI-12 | Web search in AI chat ([iOS changelog](https://www.raycast.com/changelog/ios)) | iOS evidenced; provider, model and other platform coverage unknown | M / M: no web-search/fetch tool in the local AI allow-list [X10]. R7. |
| AI-13 | Queue or steer follow-up messages, edit and resend prior messages ([iOS changelog](https://www.raycast.com/changelog/ios)) | iOS; other platforms unknown | P / P: stop/retry and completed-response follow-up exist; no streaming queue/steer or edit-and-resend branch workflow [X10]. R6. |
| AI-14 | Archive chats, restore recently deleted chats and search chat contents ([iOS changelog](https://www.raycast.com/changelog/ios)) | iOS; deleted chats retained up to 60 days; other platforms unknown | P / P: bounded session list/delete/clear; no content search, archive/pin or recoverable recently-deleted collection [X10]. R6. |
| AI-15 | Connect MCP servers, including authentication; use AI tool calls ([MCP](https://manual.raycast.com/ai/model-context-protocol), [iOS changelog](https://www.raycast.com/changelog/ios)) | Paid; iOS and macOS evidenced; transport and authorization coverage unknown | P / M: macOS can install/list/export/remove configurations; no MCP server connection/tool execution. Existing extension OAuth is not MCP authentication [X11]. R7. |
| AI-16 | AI integrations for contacts and dictation ([macOS changelog](https://www.raycast.com/changelog)) | macOS; AI extensions unavailable on iOS | M / M: no first-party contacts/dictation AI tools; generic extension tool runners are not substitutes [X10] [X11]. R7 after R2. |
| AI-17 | Chat projects, custom instructions and model selection ([projects](https://manual.raycast.com/ai/projects), [iOS changelog](https://www.raycast.com/changelog/ios)) | Paid; iOS Cloud Sync v2 and desktop; exact coverage unknown | M / M: session-specific model configuration exists, but no project-scoped chats/files/instructions/model workspace [X10]. R7. |
| AI-18 | Provider-specific subscriptions and custom model providers ([subscriptions](https://manual.raycast.com/ai/bring-your-own-subscription), [providers](https://manual.raycast.com/ai/custom-providers)) | Paid; provider and platform eligibility unknown | P / P: one custom protocol endpoint is configurable; no provider-subscription CLI authentication/model adapter or multi-provider registry [X10]. R6, R7. |

## Extensibility, sync and organizations

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| EXT-01 | Extension Store: discover, install, update and manage extensions ([extensions](https://manual.raycast.com/extensions), [developers](https://developers.raycast.com/)) | Free public extensions; macOS and Windows support varies per extension ([Windows FAQ](https://www.raycast.com/windows)) | P+D / M: independent registry/install/update/rollback/moderation works for XCast packages, not arbitrary Raycast Store packages. Adoption and integration catalog remain [X11]. R9, R8. |
| EXT-02 | Developer API and tooling for custom extensions, UI, commands and actions ([developer documentation](https://developers.raycast.com/)) | Free custom extensions; API supports macOS and/or Windows, native code affects portability ([Windows FAQ](https://www.raycast.com/windows)) | P+D / M: independent @xcast/sdk, native views/actions and Docker protocol; neither ABI identity nor export counts establish workflow parity [X11]. R9, R8. |
| EXT-03 | Script commands and local automation ([script commands](https://manual.raycast.com/script-commands)) | Desktop documented; exact platform coverage unknown | I (scoped) / M: macOS registered scripts, arguments/password/dropdown, confirmation and inline refresh; environment/output/native portability still needs conformance [X14]. R9, R8. |
| EXT-04 | Menu-bar commands and extensions ([developers](https://developers.raycast.com/), [macOS changelog](https://www.raycast.com/changelog)) | macOS documented; Windows support unknown | P / M: macOS native menu sessions and scheduling exist for legacy extension paths; validate independent Docker SDK lifecycle before promising equivalent menu extensions [X11]. R9, R8. |
| SYNC-01 | Cloud Sync across devices for supported content and settings, with device management; Cloud Sync v2 expands data types ([sync](https://manual.raycast.com/cloud-sync), [iOS changelog](https://www.raycast.com/changelog/ios)) | Paid; current manual explicitly includes Windows v2; product-page preview copy conflicts; verify supported categories per build | P / M: optional private E2EE sync for links/snippets/notes/favorites/aliases. AI chats, MCP, rich assets/themes/layouts/extensions and category control are not covered [X15]. R10, R8. |
| TEAM-01 | Organizations, roles and shared snippets, quicklinks and commands; private Store ([teams](https://manual.raycast.com/teams), [sharing](https://manual.raycast.com/teams/shared-features), [roles](https://manual.raycast.com/teams/roles-and-permissions)) | Free team limited to 30 snippets, 30 quicklinks and 5 commands; paid removes listed limits ([pricing](https://www.raycast.com/pricing)) | P / M: team membership and Quicklink/Snippet sharing/revocation exist; broader shared AI objects/commands and polished organization workflows remain [X13]. R10. |
| TEAM-02 | Enterprise administration: SAML/SCIM, domain capture, 2FA, IP and extension allow-lists, cloud sync and AI policy controls, managed deployment ([enterprise](https://manual.raycast.com/enterprise), [pricing](https://www.raycast.com/pricing)) | Enterprise; exact platform coverage unknown | M / M: no demonstrated enterprise SAML/SCIM/MDM or full organization policy enforcement. Basic roles/auth/registry moderation are narrower [X13]. R12. |

## Mobile and distribution

| ID | Raycast capability and evidence | Platform / plan evidence | XCast |
| --- | --- | --- | --- |
| MOB-01 | Customizable mobile home, unified search and access to notes, snippets, quicklinks and AI ([iOS](https://www.raycast.com/ios), [iOS changelog](https://www.raycast.com/changelog/ios)) | iOS/iPadOS; sync and AI paid | M: no iOS/iPadOS client. Desktop account/sync schemas alone do not provide mobile search, Notes or chat [X02]. R11. |
| MOB-02 | System keyboard: typing, swipe, suggestions, snippet expansion, AI, dictation, emoji, GIFs and quicklinks ([keyboard](https://manual.raycast.com/ios/keyboard), [iOS changelog](https://www.raycast.com/changelog/ios)) | iOS/iPadOS; AI and dictation paid; language support varies | M: no system keyboard, swipe/suggestions, snippet/AI/dictation/emoji/GIF surface [X02]. R11. |
| MOB-03 | iOS share sheet, widgets, controls, Shortcuts and Action button ([iOS](https://www.raycast.com/ios), [share extension](https://manual.raycast.com/ios/share-extension), [Shortcuts](https://manual.raycast.com/ios/apple-shortcuts), [widgets](https://manual.raycast.com/ios/widgets-and-controls)) | iOS/iPadOS; AI and sync paid | M: no share-sheet, widget/control, App Intents/Shortcuts or Action-button integration [X02]. R11. |
| DIST-01 | Native distribution and updates; Windows distribution through Microsoft Store or WinGet, without requiring Store access ([Windows FAQ](https://www.raycast.com/windows), [changelogs](https://www.raycast.com/changelog)) | macOS, Windows, iOS; signing and update internals not assessed | P / P: 0.0.1 archives exist for macOS ARM64/Intel, Windows x64 and Linux x64. macOS is ad-hoc/unnotarized, Windows unsigned; release updater is not enabled [X16]. R1, R8. |

## Detailed gaps needed to close the families above

These rows split capabilities that need independent acceptance and sequencing.
Their plan eligibility follows the linked feature page and the family above;
this is not a promise that the same entitlement applies to every platform.

| ID | Raycast capability and official evidence | XCast macOS / Windows+Linux and required work |
| --- | --- | --- |
| CALC-01 | Natural-language math, lists/functions, percentages/tips/VAT, fractions and bases ([calculator](https://manual.raycast.com/calculator)) | P / P: [ordinary arithmetic](evidence/2026-11-15-r4-arithmetic/README.md) now uses bounded exact rational values with real division and right-associated exponents; fractional and large powers use a bounded floating-point expression tree. The earlier native corpus measured `1/8` and `2^3^2`, while [new capture attempts](evidence/2026-11-14-r4-arithmetic-reference/README.md) did not establish broader behavior. Existing built-in syntax is retained with corrected nested numeric arguments. Plus [bounded numeric percentage/of/off/tip/VAT/decrease phrases](evidence/2026-11-14-r4-percentage/README.md), checked against macOS Raycast display observations. Binary remainder and app-name search retained. [Ratio percentages](evidence/2026-11-14-r4-ratio/README.md) now add real arithmetic, compatible quantities and matching dollar/euro comparisons with percent strings retained in XCast AI/copy/history. [Money phrases and split bills](evidence/2026-11-14-r4-money/README.md) now add exact rational intermediates, final currency rounding, USD/EUR/GBP/JPY display and measured asymmetric precedence. [Postfix and mixed percentages](evidence/2026-11-14-r4-postfix/README.md) add exact typed results, relative arithmetic and measured phrase precedence against the [native corpus](evidence/2026-11-14-r4-postfix-reference/README.md), with final 10-place half-away rounding and en-US grouping for numeric percentages (very small magnitudes retain floating-point formatting). [Numeric functions and explicit base conversions](evidence/2026-11-15-r4-functions/README.md) now cover 14 names, numeric argument lists, nested arithmetic, measured rounding examples and prefixed base outputs against a [native corpus](evidence/2026-11-15-r4-functions-reference/README.md). The subsequent precision work below supersedes the earlier literal and base limits. [Prefixed arithmetic and unit-valued lists](evidence/2026-11-15-r4-base-unit/README.md) now add typed mixed-base arithmetic, bitwise operations/shifts, nested compatible quantities, compound durations, affine temperature conversion and output suffixes against a [native corpus](evidence/2026-11-15-r4-base-unit-reference/README.md). The implemented [precision slice](evidence/2026-11-15-r4-precision/README.md) adds exact literals, 96-bit decimal arithmetic with scale-28 ties-to-even normalization per operation, 96-bit base inputs, 128-bit shifts, measured T/P and scientific formatting, exact unit metadata and ratios against a [bounded native reference](evidence/2026-11-15-r4-precision-reference/README.md). Final validation passed macOS core 206 and desktop 339 tests, Linux core 204 and launcher 36 library plus 62 binary tests, both release builds, and macOS native acceptance (111 positive, seven rejections and both 1Password fixture routing checks), with matching executable and harness hashes. Maximum plus `0.4` rounds to the maximum and plus `0.5` is rejected; measured T/P and scientific carries are supported. Negative round precision below -28 is rejected while positive 309 remains supported. Local 512/32/256/4096 limits remain. Native base propagation through `average`, `gcd`, `floor` and `ceil`, native copy, locale and Windows remain open. Transcendentals and pi use f64; `floor`/`ceil` use a documented 15-significant-digit approximation. Plain conversion supports the measured negative Kelvin output below absolute zero; the public f64 API and quantity functions retain rejection, and native quantity behavior is unobserved. Cross-currency rates, specialized units and additional native grammar remain open. [X07] R4. |
| CALC-02 | Compound/specialized units, constants, chemistry, pace, data transfer and musical notes ([2.12](https://www.raycast.com/changelog), [manual](https://manual.raycast.com/calculator)) | P / P: four-token length/mass/volume/temperature/duration conversions, plus [compatible unit-valued function lists and compound duration display](evidence/2026-11-15-r4-base-unit/README.md) against a bounded native corpus. [Ordinary Root Search routing](evidence/2026-11-14-r4-unit-routing/README.md) accepts expressions with or without `=`. Unknown/ambiguous units are rejected; specialized units, constants, chemistry, pace, data transfer, musical notes, broader grammar and native Windows verification remain open. [X07] R4. |
| CALC-03 | Dates, workdays, time zones, DST-aware clock math and place names ([calculator](https://manual.raycast.com/calculator)) | M / M: date templates and form pickers are not date arithmetic. [X07] R4. |
| CALC-04 | Currency conversions and result history ([calculator](https://manual.raycast.com/calculator)) | P / P: macOS cached currency results and local history; preview arithmetic/copy lacks history UI/currency connection. Verify stale rates and rounding. [X07] [X02] R4, R8. |
| CALC-05 | Weather now/forecast and weather values in calculations ([2.12](https://www.raycast.com/changelog)) | M / M: requires an explicit online data adapter, location consent, units and freshness/error display. [X07] R4. |
| CALC-06 | Flight-number status tracking ([2.12](https://www.raycast.com/changelog)) | M / M: provider/license/region/refresh dependency unresolved. [X07] R4. |
| CALC-07 | Places, distance and route travel times ([2.12](https://www.raycast.com/changelog)) | M / M: distinguish geometric distance from routed duration; do not infer live traffic. [X07] R4. |
| CORE-31 | Per-application idle Auto Quit ([manual](https://manual.raycast.com/auto-quit)) | M / M: application launch tracking is not idle/app-quit policy. [X01] R2. |
| CORE-32 | Run paths, URLs and shell commands ([manual](https://manual.raycast.com/run)) | P / P: stored Quicklinks/scripts and app launch cover selected targets; no comparable general Run entry. Confirm shell execution explicitly. [X01] [X14] [X02] R2. |
| CORE-33 | Custom theme creation/import/export and sharing ([manual](https://manual.raycast.com/themes)) | M / M: existing light/dark/system settings are narrower. [X09] R3. |
| CORE-34 | Selective import/export, scheduled backups and migration ([manual](https://manual.raycast.com/import-export)) | P / P: [plain snippet JSON interchange](snippet-json.md), [Quicklink JSON interchange](quicklink-json.md) and isolated export/recovery APIs exist; comprehensive selective backup/restore remains open. Never import credentials. [X06] [X15] R3. |
| CORE-35 | Snippet/Quicklink tags, management filters, Quicklink library and active-tab autofill ([snippets](https://manual.raycast.com/snippets), [quicklinks](https://manual.raycast.com/quicklinks)) | P / P: CRUD and macOS link metadata exist; [versioned tag storage/transfer](content-documents.md) is implemented, while tag management/filtering, library and autofill UI remain open. [X06] [X12] R3. |
| CORE-36 | Dynamic snippet nesting, cursor, UUID, selected text, calculator/browser placeholders and modifiers ([manual](https://manual.raycast.com/dynamic-placeholders)) | P / P: macOS keyword expansion and ordinary launch/copy evaluate local date/time, clipboard, interactive arguments and UUID; reference preview UUID identity/case differ from current XCast choices and copy equivalence remains unverified ([evidence](evidence/2026-11-14-r3-snippet-launch/README.md)); no complete evaluator. Preview now renders date/time/UUID and arguments; original clipboard context fails explicitly pending native privacy checks ([portable evidence](evidence/2026-11-14-r3-portable-snippet-copy/README.md)). [Leaf snippet references](evidence/2026-11-14-r3-nested-snippets/README.md) now resolve before arguments/context in both snippet-copy clients and macOS keyword expansion, with exact unique-name lookup and bounded leaf-only insertion. Native matching/errors and child-token semantics remain unverified. [Quicklink field references](evidence/2026-11-14-r3-field-references/README.md) now use prepared leaf snapshots, shared argument forms, supported context tokens and whole-reference URL encoding in both clients; exact native layering remains open. [AI Command field references](evidence/2026-11-14-r3-ai-field-references/README.md) now add explicit prepare/preview/send workflows in both clients, with three shared arguments, AI-only selection and default triple-quote delimiters/`raw`. Exact native quoting and reference layering remain open. [Pipe modifiers](evidence/2026-11-14-r3-placeholder-modifiers/README.md) now transform arguments and simple snippet context tokens; modified clipboard retains existing context restrictions. Transform order, Unicode and encoding policies need native comparison; [Referenced-snippet modifiers](evidence/2026-11-14-r3-reference-modifiers/README.md) now render child arguments/context before reference transforms, retaining prepared form snapshots and structural keyword-request identity. Child/transform ordering and macOS insertion remain native gates. [Date/time offsets](evidence/2026-11-14-r3-date-offsets/README.md) add signed terms with provisional calendar arithmetic. [Custom date/time formats](evidence/2026-11-14-r3-date-formats/README.md) add ICU4X-backed patterns with captured locale and a resolved named zone; [Textual quarters](evidence/2026-11-14-r3-date-quarters/README.md) now cover the remaining documented widths with bundled CLDR 49 names; [Locale/default placeholders](evidence/2026-11-14-r3-date-locale/README.md) now add locale attributes, day/datetime, calendar/hour-cycle selection and macOS regional defaults. Approximate locale inventory, unsupported h24, portable regional overrides, native formatting/error parity, Quicklink/AI field-formatting parity and other field-specific support remain open. macOS/Linux automated tests and release builds plus isolated Linux GUI checks passed; native macOS interaction and Windows acceptance remain open. [X05] [X06] R3. |
| CORE-37 | Clipboard OCR/QR, edit/rename, type filters, paste-as, sequential paste, bulk deletion and AI handoff ([manual](https://manual.raycast.com/clipboard-history)) | P / M: pins/delete/clear/retention and stored text search exist; listed advanced actions need their own tests and native integration. [X04] R3. |
| CORE-38 | Power/session, storage/trash and disk actions ([manual](https://manual.raycast.com/system-commands)) | M / M: create an OS-specific command matrix with unsupported states and destructive confirmation. [X01] R2. |
| CORE-39 | Media, volume/mixer and audio input/output device control ([manual](https://manual.raycast.com/system-commands)) | M / M: no native system audio workflow. Exact per-OS command support requires reference acceptance. [X01] R2. |
| CORE-40 | Desktop/appearance/Stage Manager/HDR/Night Light, notifications and connectivity actions ([manual](https://manual.raycast.com/system-commands)) | M / M: app theme switching does not control system settings. Implement supported OS controls individually. [X01] [X09] R2. |
| CORE-41 | Focus categories, app/site block or allow lists and sleep-aware sessions ([manual](https://manual.raycast.com/focus)) | M / M: a timer alone would not close this gap. Model blocking permission and recovery behavior explicitly. [X01] R5. |
| CORE-42 | File metadata/recent files, folder navigation/sort and richer actions such as Quick Look, duplicate, terminal and AI handoff ([manual](https://manual.raycast.com/file-search)) | P / M: macOS File Search now has built-in Quick Look alongside checked Open/Reveal; metadata/recent files, folder browsing/sort, duplicate, terminal, share and AI handoff remain open. [X03] [X11] [R2 evidence](evidence/2026-11-14-r2-native-actions/README.md). R2. |
| AI-19 | Reasoning effort, automatic model selection and capability-aware routing ([chat](https://manual.raycast.com/ai/ai-chat), [agents](https://manual.raycast.com/ai/agents)) | M / M: no advertised reasoning controls/Auto routing; endpoint compatibility does not establish these capabilities. [X10] R6. |
| AI-20 | Long-context compaction, background runs/completion notifications and floating chat ([chat](https://manual.raycast.com/ai/ai-chat)) | P / P: asynchronous streaming exists, but history is capped at 20 sessions/20 rounds; no equivalent run management/compaction. [X10] R6. |
| AI-21 | Image/document context and model-generated visuals ([chat](https://manual.raycast.com/ai/ai-chat)) | M / M: text-file attachment implementation does not establish vision/PDF or image generation. Provider limits apply. [X10] R7. |
| AI-22 | First-party context/tool permission decisions, citations and browsable tool results ([chat](https://manual.raycast.com/ai/ai-chat), [AI extensions](https://manual.raycast.com/ai/ai-extensions)) | P / P: bounded allow-listed calculator/document tools and source markers exist. Need per-tool approval/result UI and verified provenance; markers are not verified citations. [X10] R7. |
| AI-23 | Global personalization and automatic memory, with review/delete/disable ([manual](https://manual.raycast.com/ai/personalization)) | M / M: encrypted conversation history is not reusable AI memory. Keep discovery and memory explicitly controllable. [X10] R7. |
| AI-24 | Paid provider subscriptions through Claude Code/Codex CLI, including model discovery and tool hosting ([manual](https://manual.raycast.com/ai/bring-your-own-subscription)) | M / M: not provided by API-key configuration. Use supported provider login, never copy browser cookies or subscription tokens. [X10] R7. |
| SYNC-02 | Category-selectable content/settings sync, including AI history/projects, MCP, themes/layouts and extension configuration ([manual](https://manual.raycast.com/cloud-sync)) | P / M: only current local content/favorites/aliases sync; shortcuts and usage deliberately stay local today. New categories require a versioned opt-in schema. [X15] R10. |
| SYNC-03 | Synced-device rename/remove, recovery and disabled-sync lifecycle ([manual](https://manual.raycast.com/cloud-sync)) | P / M: named login sessions/revocation and recovery export exist; compare sync device removal, key rotation, account changes and remote-data deletion separately. [X13] [X15] R10. |
| TEAM-03 | Shared AI Commands/Agents/dictation styles and organization-scoped private extension distribution ([manual](https://manual.raycast.com/teams/shared-features)) | P / M: registry/team sharing foundations exist; no shared AI object model or equivalent client workflows. Shared Skills are explicitly Coming Soon in Raycast, so not a shipped parity gate. [X11] [X13] R10. |
| DIST-02 | Background/tray/login integration and OS-native lifecycle ([settings](https://manual.raycast.com/settings), [Windows](https://www.raycast.com/windows)) | P / P: macOS native lifecycle/tray paths exist; preview close quits, no tray/autostart. Wayland raising/hotkeys and Windows desktop acceptance remain. [X01] [X02] R1, R8. |
| DIST-03 | Installation/update workflow and recovery ([XCast release baseline][X16], [Raycast releases](https://www.raycast.com/changelog)); signing/reproducibility are additional XCast quality gates, not verified Raycast properties | P / P: macOS conditional Sparkle infrastructure exists; 0.0.1 updater disabled. Linux staged installer preserves the old executable on failed upgrades, with partial metadata-update limits. Windows staging awaits native CI; uploaded GitHub draft assets require integrity verification (mock-tested). Clean-machine install/recovery, automatic updates and signing remain open [X16] [R1 evidence](evidence/2026-11-14-r1-foundations/README.md). R1, R8. |

## Evidence register for XCast

These are reviewed implementation/evidence entry points, not proof that every
historical claim in a long document remains current. Source inspection used the
built-in registration and execution routes, the preview feature matrix and the
specific modules below. There was no source change or fresh application run.

| Ref | Reviewed source or recorded evidence | What it establishes |
| --- | --- | --- |
| X01 | [macOS main](../crates/xcast-desktop/src/main.rs), [application catalog](../crates/xcast-desktop/src/app_catalog.rs), [hotkeys](../crates/xcast-desktop/src/launcher_hotkey.rs), [search](../crates/xcast-core/src/search.rs) | Registered built-ins, root actions, note routes, aliases/hotkeys, ranking; absent native tool claims are scoped to these routes. |
| X02 | [platform matrix](cross-platform.md), [preview main](../crates/xcast-launcher/src/main.rs), [preview library](../crates/xcast-launcher/src/lib.rs) | Windows/Linux implementation and explicit omissions, native icons/activation and platform acceptance limits. |
| X03 | [file search](../crates/xcast-desktop/src/file_search.rs), [macOS main](../crates/xcast-desktop/src/main.rs) | Spotlight roots/content/index status and built-in open/reveal/action flow. |
| X04 | [clipboard history](clipboard-history.md), [clipboard core](../crates/xcast-core/src/clipboard.rs) | Format/payload/retention/exclusion and paste boundaries; dated native evidence. |
| X05 | [text expansion](text-expansion.md), [templates](../crates/xcast-core/src/arguments.rs) | Date/time/clipboard/argument evaluator, helper behavior, physical input/IME limitations. |
| X06 | [entry store](../crates/xcast-core/src/lib.rs), [macOS editor](../crates/xcast-desktop/src/main.rs) | Plain note/snippet schema, Quicklink metadata and CRUD; no rich document model demonstrated. |
| X07 | [calculator/search](../crates/xcast-core/src/search.rs), [conversions](../crates/xcast-core/src/conversion.rs), [currency](../crates/xcast-desktop/src/currency.rs), [history](../crates/xcast-core/src/calculator_history.rs) | Arithmetic grammar, bounded conversions, currency and history implementation. |
| X08 | [window native helper](../crates/xcast-desktop/src/window_management.swift), [domain delivery](domain-completion-2026-11-12.md) | Window enumeration/set/membership and responsive launcher presets; these presets resize the launcher, not named multi-app layouts. |
| X09 | [theme](../crates/xcast-desktop/src/theme.rs), [platform matrix](cross-platform.md) | System/light/dark and language/size scope. |
| X10 | [local AI](local-ai.md), [AI core](../crates/xcast-core/src/ai.rs), [macOS AI views](../crates/xcast-desktop/src/ai_views.rs), [preview AI](../crates/xcast-launcher/src/ai.rs) | Provider protocols, session limits, text attachments, bounded tools and missing preview entry actions. |
| X11 | [independent Docker platform](docker-extensions.md), [independent SDK](../extensions/sdk/README.md), [MCP evidence](sdk-contract-matrix.md), [runtime](../extensions/runtime/server.mjs), [macOS main](../crates/xcast-desktop/src/main.rs) | Independent permissions/runtime versus legacy extension paths; MCP configuration-only state and manual tool runner. |
| X12 | [browser bridge](../crates/xcast-desktop/src/browser_bridge.rs), [browser worker](../browser/chrome/service-worker.js) | Chromium connection, get_tabs/get_content only; single active bridge client, no pairing/history/bookmark/manage-tab protocol. |
| X13 | [SaaS UI](../crates/xcast-desktop/src/saas_ui.rs), [sharing](../crates/xcast-desktop/src/sharing.rs), [server](../crates/xcast-server/src) | Optional account, device sessions, billing, team sharing and service foundation. |
| X14 | [script commands](../crates/xcast-desktop/src/script_commands.rs) | Registered local script argument/confirmation/output handling. |
| X15 | [sync](../crates/xcast-desktop/src/sync.rs), [launcher sync](../crates/xcast-core/src/launcher_sync.rs), [continuation status](continuation-plan.md) | E2EE/local sync categories, local shortcut/usage policy and recovery constraints. |
| X16 | [0.0.1 release](releases/0.0.1.md), [macOS signing](macos-release.md), [automatic updates](automatic-updates.md) | Actual package scope and signing/updater limits, distinct from available packaging infrastructure. |

[X01]: ../crates/xcast-desktop/src/main.rs
[X02]: cross-platform.md
[X03]: ../crates/xcast-desktop/src/file_search.rs
[X04]: clipboard-history.md
[X05]: text-expansion.md
[X06]: ../crates/xcast-core/src/lib.rs
[X07]: ../crates/xcast-core/src/search.rs
[X08]: ../crates/xcast-desktop/src/window_management.swift
[X09]: ../crates/xcast-desktop/src/theme.rs
[X10]: local-ai.md
[X11]: docker-extensions.md
[X12]: ../browser/chrome/service-worker.js
[X13]: ../crates/xcast-desktop/src/saas_ui.rs
[X14]: ../crates/xcast-desktop/src/script_commands.rs
[X15]: ../crates/xcast-core/src/launcher_sync.rs
[X16]: releases/0.0.1.md

## Sources and limitations

Accessed 2026-11-14 via public HTTPS and the browser: the platform changelogs and product/pricing pages linked above; the official [manual sitemap](https://manual.raycast.com/sitemap.xml) and [developer documentation](https://developers.raycast.com/). The initial manual inventory came from the official sitemap. The audit then
retrieved and read the relevant feature pages directly, including calculator,
applications/files, snippets/placeholders/Quicklinks, clipboard, Notes/Focus,
window management, native system tools, AI chat/agents/skills/automations/MCP,
providers/subscriptions, cloud sync, shared features and enterprise. Linked
product/changelog pages establish the release baseline and recent additions.

**Conflicting Windows evidence:** the current manual gives Windows controls for
Notes, Focus, window layouts and Cloud Sync, while the Windows product page still
contains preview/upcoming language for some of them. The roadmap includes these
functional targets, but exact Windows availability must be checked in the stated
binary before closing a parity gate. A manual shortcut is evidence of documented
intent/support, not a successful live test.

Plans, regional rollout, provider limits and permission requirements can change.
No authenticated account, installed Raycast binary, third-party extension catalog
or live workflow was tested. XCast statuses use source and existing evidence,
not a new runtime certification. This report does not establish performance,
visual, accessibility, security certification or every OS-version match. Read
[the roadmap](roadmap.md) for measurable closure gates and update this baseline
before starting each release slice.


## 2026-11-15 CALC-01 follow-up

The [implicit/factorial slice](evidence/2026-11-15-r4-implicit-factorial/README.md)
adds bounded native-engine comparisons and shared calculator implementation for
implicit multiplication, factorial and their measured numeric boundaries.
It follows the numeric-fidelity, expanded-function and comma-grammar slices.
Those records supersede the earlier CALC-01 precision/grammar gaps only for
observed cases. CALC-01 and CALC-02 remain partial: complete grammar, native copy,
locales, specialized units and platform acceptance are still open. The original
audit's runtime-evidence limitation describes its initial review; subsequent
linked observations identify their actual engine or GUI scope.

### CALC-01 dimensional follow-up — 2026-11-15

The [dimensional slice](evidence/2026-11-15-r4-specialized-dimensional-slice/README.md)
adds a bounded exact-factor vocabulary for speed, area, volume, density and derived
units, plus selected compatible two-quantity arithmetic. Shared launcher/AI routing
is compared against 67 native records, including ordinary quantity arithmetic.
Errors remain rejected rather than reproducing native error text. CALC-01 remains
partial: music, chemistry, broader grammar, copy/locale and platform
acceptance are still open. No percentage-of-parity estimate is inferred.

### CALC-02 pace/data follow-up — 2026-11-15

The [pace/data slice](evidence/2026-11-15-r4-rates-slice/README.md) adds bounded
scalar pace, decimal/binary data-size and transfer-rate conversions against 39
native records through plain and explicit shared calculator routing. Observed
speed-to-pace rejection and case-sensitive aliases are preserved. Broader
arithmetic/grammar, copy/locale and platform acceptance remain open; these comparisons do not establish complete CALC-02 fidelity.

### CALC-02 music/chemistry and dimensional follow-up — 2026-11-15

The [music/chemistry slice](evidence/2026-11-15-r4-music-chemistry-slice/README.md)
adds all 118 measured elemental weights, bounded grouped formulas and selected
mass/mol conversions, natural and flat note-to-Hz and Hz-to-note conversions,
and simple Hz/kHz and mol/mmol conversions. Its 194-record fixture contains
172 compared cases, 19 unsupported cases and three hydrate/trailing-text
exclusions. Two dimensional boundary closures extend the earlier 67 native
records to 69. See the linked slice for validation and its scope. Concentrations,
broader grammar, precision, locales, copy behavior and platform acceptance remain
open; these bounded comparisons do not establish complete fidelity.

### CALC-02 science semantics follow-up — 2026-11-15

The [science semantics slice](evidence/2026-11-15-r4-science-semantics/README.md)
supersedes the earlier five measured concentration cases and three
hydrate/trailing-text exclusions. Concentration labels use distinct rational
factors, with slash `mol/L` applying the measured special 0.001 factor relative
to ordinary mol per L. Molar-mass parsing ignores the measured delimiter suffix;
amount formulas remain strict. All 194 prior records match on both shared
routes, including 14 handled outside the science module. Of 90 new native records,
89 match, with a known
ordinary-unit default difference for `1 M`: native engine `3 feet 3.3700787402
inches`, XCast `1 m`. Installed Raycast 2.12.1 displays that result for `1M`
and `1m`; `1m to ft` displays `3.280839895 feet` ([GUI captures](evidence/2026-11-15-r4-science-semantics/gui-reference/uppercase.json), [lowercase](evidence/2026-11-15-r4-science-semantics/gui-reference/lowercase.json) and [explicit conversion](evidence/2026-11-15-r4-science-semantics/gui-reference/explicit.json)). Unit preference dependence remains unverified.
General concentration/formula grammar, precision, locales, copy behavior and
platform acceptance remain open. See the linked slice for validation and scope.

### CALC-02 dimensional grammar follow-up — 2026-11-15

The [dimensional grammar slice](evidence/2026-11-15-r4-dimensional-grammar/README.md) extends
bounded scalar compounds. The original 92-record corpus improved from 40 to 61
matches; 31 known native successes remain unsupported and eight native errors
remain absent as results. All 18 added compact/spaced slash and compound/ordinary
`sum`, `avg`, `min` and `round` cases match both shared routes. macOS passed 232 core and 8 integration tests and core/desktop release builds; Linux passed 230 core and 8 integration, 36 launcher library and 62 launcher binary tests and the release build. The first full macOS GUI attempt hit an AX input timeout after 241 positive and 14 absence checks; a targeted rerun passed three absence and two app-routing checks. The subsequent full rerun passed 241 positive, 45 absence and two app-routing checks without retries ([validation record](evidence/2026-11-15-r4-dimensional-grammar/validation/validation.json)). Native Windows verification remains open. Remaining dimensional grammar and the `1 M` default-unit discrepancy remain open; these observations do not establish full calculator fidelity.

### CALC-02 compound addition and formatting — 2026-11-15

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
