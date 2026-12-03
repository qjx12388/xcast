# Remaining work for the independent XCast launcher

The integrated dimensional follow-up supersedes the prior fixture exclusions for its measured cases: all 47 original power cases, all 29 [typed power arithmetic](evidence/2026-11-15-r4-typed-power-arithmetic/README.md) cases, all 26 [reciprocal follow-up](evidence/2026-11-15-r4-reciprocal-followup/README.md) and 57 original reciprocal cases, all 91 composition controls, all 21 power-composition cases including outer addition, and all 19 combined-length cases match both routes. The [division](evidence/2026-11-15-r4-division-followup/README.md) reference compares 19/20 review cases and 5/10 extra controls; six grouped or mixed-operation cases remain excluded. The [speed-power](evidence/2026-11-15-r4-speed-power-reference/README.md) slice selects 13 native controls rather than the full corpus. Two signed-exponent boundary panics were fixed with no-panic tests. Broader compound powers, repeated division and dimensional composition remain open. These finite en-US engine observations do not establish overall parity. macOS passed 262 core unit and nine integration tests, core and desktop release builds (desktop SHA-256 `c717d1edaf4348caffd1ec98e879d4537eae825af5e58e05fef61eef91980170`); Linux ARM64 passed 260 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `ee615990e558aced6b23a0655730a12c83762a91126306866f7d95df8dd255bb`). macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](evidence/2026-11-15-r4-typed-power-arithmetic/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

The bounded follow-up integrates [composition](evidence/2026-11-15-r4-composition-followup/README.md), [non-meter powers](evidence/2026-11-15-r4-nonmeter-powers/README.md), [hour powers](evidence/2026-11-15-r4-hour-powers/README.md) and [combined length powers](evidence/2026-11-15-r4-combined-length-powers/README.md). Both routes match 91 composition controls, the earlier area corpus 62/62 and cancellation controls 20/20, 49 selected non-meter power matrix cases and 56 controls, and 73 hour-power cases. Combined length powers match 17/19, and the earlier precision fixture now matches 6/6, including `m⁹`. Five original non-meter power exclusions and the three hour-precedence exclusions are removed. Eight original power gaps, two outer-addition composition cases, three reciprocal forms, the two excluded combined-length cases, and broader exponent and boundary behavior remain open. These bounded en-US engine comparisons do not establish full parity. macOS passed 255 core unit and nine integration tests, the core build and desktop release build (SHA-256 `fe305667bbad91bb3ce8a27484405f133a90fe4570ca0db297835d09573717a0`); Linux ARM64 passed 253 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `3391aa52bd7d23ded1337db3accd0f2603e5e185c97b36462a7c59e268c4f973`). macOS GUI acceptance passed 326 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 326 PNG and 388 JSON artifacts ([validation](evidence/2026-11-15-r4-composition-followup/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

The subsequent [area alias and cancellation slice](evidence/2026-11-15-area-alias-reference/README.md) adds measured area aliases and function/scalar handling, `in²`, area multiplication/division by length in base meters, mixed-length stage canonicalization, scalar and ungrouped quantity chains, grouped length ratios, and foot/feet output. Both shared routes match 61/62 area and feet cases and 19/20 cancellation controls, including native error absences. A unit ratio followed by addition and repeated division remain unsupported. The integrated source passed macOS all-features core tests (251 unit and nine integration functions), the core build and desktop release build; Linux ARM64 passed 249 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. The desktop and Linux release SHA-256 values are `5c6ebc1dcb40c3a036a073c61fd02100800f22231f2c2cc1eedbb21915ccb563` and `9382a2e9c39625c09bbfa4b69c514db108a2f9049ee0f5e9d5c80f1e4db6a142`, respectively; the prior pre-review GUI run was interrupted with exit 130 and is not an acceptance pass. Fresh macOS GUI validation passed 310 positive, 59 absence and two app-routing checks with no retries, producing 310 PNG and 372 JSON artifacts ([validation](evidence/2026-11-15-dimensional-chain-reference/validation/validation.json)); clipboard was not accessed and native Windows remains open. These finite engine comparisons do not establish full fidelity.

The reciprocal, unit-power, trailing-plus and chained-expression slice matches 92/92 original dimensional grammar cases and 64/64 addition cases on both shared routes. The bounded [power](evidence/2026-11-15-r4-unit-power-reference/README.md) fixtures contain 47 and 21 cases with 16 excluded; the [reciprocal](evidence/2026-11-15-r4-reciprocal-reference/README.md) fixture has 57 records with three excluded; the chain fixtures have 25 and six cases with one `m9` case excluded. The [power boundaries](evidence/2026-11-15-r4-unit-power-boundaries/README.md) contain 23 cases, grouped scalar exponents 16, and composition 21 with 19 covered. The [trailing-plus](evidence/2026-11-15-r4-trailing-plus-reference/README.md) implementation is limited to one top-level `+` after a successfully parsed unit quantity. The integrated GUI acceptance is recorded in the subsequent area and cancellation slice. These bounded en-US native-engine observations do not establish general grammar or product parity. Clipboard was not accessed. Next, extend remaining power and composition grammar, then area arithmetic, locale and preference behavior, native copy, native Windows verification, dates, and online services. Native Windows remains open by user choice.

The latest bounded calculator follow-up supersedes the earlier counts and measured `1 M` discrepancy. The [alias](evidence/2026-11-15-r4-compound-aliases/README.md), [meter default](evidence/2026-11-15-r4-meter-default/README.md), [ordinary format](evidence/2026-11-15-r4-ordinary-format-reference/README.md) and [square-centimeter](evidence/2026-11-15-r4-square-centimeter-reference/README.md) references show 16/16 aliases across both shared routes, 63/64 addition, 69 matched / 23 unsupported dimensional, 62/62 formatting, 90/90 science and 25/25 square-centimeter cases, including the measured `cm²` to `mm²` conversion. Only the measured en-US meter default is implemented; five-locale engine probes do not establish app preference or OS dependence. Ordinary formatting covers selected evaluated single-unit expressions and conversions; broader area aliases and grammar remain open. macOS passed 238 core unit and nine integration tests and core and desktop release builds; Linux passed 236 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. macOS GUI validation passed 271 positive, 50 absence and two app-routing fixture checks with no retries, producing 271 screenshots and 324 JSON artifacts ([validation](evidence/2026-11-15-r4-meter-default/validation/validation.json)). Clipboard was not accessed. Prioritize the 23 unsupported dimensional cases, malformed trailing-plus addition, area aliases, locale/preferences, native copy and platform acceptance. The native Windows gate remains open.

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

The [dimensional grammar slice](evidence/2026-11-15-r4-dimensional-grammar/README.md) extends
bounded scalar compound parsing. Its original 92-record corpus improved from 40
to 61 matches; 31 native successes remain unsupported and eight native errors
remain absent as results. All 18 added slash and compound/ordinary `sum`, `avg`,
`min` and `round` cases match both shared routes. macOS passed 232 core and 8 integration tests and core/desktop release builds; Linux passed 230 core and 8 integration, 36 launcher library and 62 launcher binary tests and the release build. The first full macOS GUI attempt hit an AX input timeout after 241 positive and 14 absence checks; a targeted rerun passed three absence and two app-routing checks. The subsequent full rerun passed 241 positive, 45 absence and two app-routing checks without retries ([validation record](evidence/2026-11-15-r4-dimensional-grammar/validation/validation.json)). Native Windows verification remains open. Continue the remaining measured dimensional grammar and the `1 M` default-unit discrepancy.

The [science semantics follow-up](evidence/2026-11-15-r4-science-semantics/README.md)
closes the prior five measured concentration cases and three hydrate/trailing-text
exclusions. It preserves distinct rational factors for concentration labels,
including a special 0.001 factor for slash `mol/L` relative to ordinary mol per L;
molar mass ignores the measured delimiter suffix while amount formulas stay strict.
All 194 prior records match on both shared routes, including 14 handled outside
the science module. Of 90 new native records, 89 match. The `1 M` ordinary-unit default differs:
the native engine returns `3 feet 3.3700787402 inches`, XCast `1 m`. Installed
Raycast 2.12.1 displays that result for `1 M` and `1 m`; `1 m to ft` displays
`3.280839895 feet` ([GUI captures](evidence/2026-11-15-r4-science-semantics/gui-reference/uppercase.json), [lowercase](evidence/2026-11-15-r4-science-semantics/gui-reference/lowercase.json) and [explicit conversion](evidence/2026-11-15-r4-science-semantics/gui-reference/explicit.json)). Unit preference dependence remains unverified. General concentrations and formula
grammar, that default, precision, locale, copy and platform gates remain open.
See the linked slice for validation.

The latest [implicit/factorial slice](evidence/2026-11-15-r4-implicit-factorial/README.md)
supersedes earlier implicit-multiplication and factorial gaps for its measured
cases. Earlier [numeric fidelity](evidence/2026-11-15-r4-fidelity/README.md),
[expanded functions/constants](evidence/2026-11-15-r4-functions-expanded/README.md)
and [comma grammar](evidence/2026-11-15-r4-commas/README.md) slices supersede the
older precision limitations below where explicitly observed. The subsequent
[dimensional slice](evidence/2026-11-15-r4-specialized-dimensional-slice/README.md)
adds a bounded specialized/compound-unit vocabulary and two-quantity arithmetic,
checked through shared routing against 67 native records. The subsequent
[pace/data slice](evidence/2026-11-15-r4-rates-slice/README.md) adds 39 native
records for scalar pace, decimal/binary data sizes and transfer rates, including
measured rejections. The [music/chemistry slice](evidence/2026-11-15-r4-music-chemistry-slice/README.md)
adds all 118 measured elemental weights, bounded grouped formulas and selected
mass/mol conversions, natural and flat notes in both frequency directions, and
simple Hz/kHz and mol/mmol conversions. Its 194-record fixture includes 172
compared, 19 unsupported and three hydrate/trailing-text exclusions. Two further
dimensional boundary closures extend that corpus to 69 native records. See the
linked slice for validation. Next: concentrations and broader dimensional/rate
and formula grammar, then dates and online services. Numerical precision, native
copy, full locale behavior and platform gates remain open.
No finite corpus or completed slice establishes 100% product fidelity.

The [2026-11-15 calculator slice](evidence/2026-11-15-r4-base-unit/README.md)
adds prefixed-number arithmetic, bitwise operations/shifts, nested unit-valued
function lists, compound durations and output conversions, following the
[native reference](evidence/2026-11-15-r4-base-unit-reference/README.md).
The implemented [precision slice](evidence/2026-11-15-r4-precision/README.md)
adds exact literals, 96-bit decimal values and base inputs, scale-28
ties-to-even arithmetic, 128-bit shifts, exact unit metadata and ratios against
a [bounded native corpus](evidence/2026-11-15-r4-precision-reference/README.md).
Final validation passed macOS core 206 and desktop 339 tests, Linux core 204 and
launcher 36 library plus 62 binary tests, both release builds, and macOS native
acceptance (111 positive, seven rejections and both 1Password fixture routing
checks), with matching executable and harness hashes. Next R4 work: additional functions/constants
and natural-language syntax, then specialized units and remaining categories.
Transcendentals and pi use f64; `floor`/`ceil` use a documented 15-significant-
digit approximation. Local 512/32/256/4096 limits, native copy, locale,
Windows and unobserved base propagation through `average`, `gcd`, `floor` and
`ceil` remain open. Plain conversion supports the measured negative Kelvin output
below absolute zero; the public f64 API and quantity functions retain rejection,
and native quantity behavior is unobserved.

## 2026-12-02 Slice 14 R12 — enterprise IAM, policy enforcement & audit controls (roadmap R1–R12 implementation complete)

Implemented `R12` (`TEAM-02`) across `xcast-core`, `xcast-server`, `xcast-desktop`, and `xcast-launcher` without modifying `Cargo.toml`/`Cargo.lock` or gating local/BYOK personal use on an account, plus 35 `[zh-CN, zh-TW, ja]` keys (`2,203` total, verified across all static keys; [evidence](evidence/2026-12-02-slice14-r12-enterprise-iam-policy-audit/README.md)):
- **`xcast-core::enterprise_policy`:** Added `OrgRole` (`owner`/`admin`/`security_admin`/`member`/`auditor`), `IpCidr`, `EnterprisePolicy`, `PolicySource::{Mdm, ServerCache}`, and `ManagedPolicyEnvelope` enforcing AI (`ai::run_with_options`), extensions, sync E2EE/categories, and fail-closed stale caches on managed devices while returning `Ok(None)` on unmanaged personal devices.
- **`xcast-server`:** Added `011_r12_enterprise_iam_policy.sql` and `enterprise.rs` with pure-Rust RFC 6238 TOTP 2FA + single-use recovery codes, HMAC-SHA256 SSO ACS + nonce anti-replay, consumer-rejecting domain capture, SCIM 2.0 user provisioning/deprovisioning with immediate `api_tokens` revocation, IP allowlist enforcement, break-glass owner & `enterprise reset-lockout` CLI recovery, and SHA-256 hash-chained `enterprise_audit_log`.
- **`xcast-desktop` & `xcast-launcher`:** Added host extension/sync policy enforcement, optional TOTP login + cache sync, 2FA/policy/audit views in `saas_ui.rs`, and `xcast:enterprise-policy` local managed status inspector across both clients.
Remaining open external environment gates: live PostgreSQL/IdP/SCIM integration runs, live MDM fleet deployment, physical iPhone/iPad & App Store packaging (`R11`), live Docker daemon checks, and live multi-OS GUI QA.

## 2026-12-02 Slice 13 R11 — iOS/iPadOS core, Swift 6 client & system surfaces

Implemented R11 foundations across `xcast-core::mobile`, `crates/xcast-desktop/src/crypto.rs`, and `mobile/ios/` (`Swift 6`, deployment target `iOS 18.0+`) without modifying `Cargo.toml`/`Cargo.lock` or gating local features on an account ([evidence](evidence/2026-12-02-slice13-r11-ios-ipados-client-surfaces/README.md)):
- **`xcast-core` (`MOB-01`–`03`):** Added `mobile.rs` with `MobileCapabilityReport` (explicitly rejecting `stdio` MCP & desktop AI Extensions on iOS), `MobileHomeConfig` + `search_mobile_catalog`, `KeyboardSurfacePolicy` (`isSecureTextEntry` lockdown & offline `!hasFullAccess` mode), swipe/completion engine, `xcast://handoff` builder/parser, `ingest_share_payload`, `build_widget_snapshot`, and `validate_shortcut_intent`.
- **Swift 6 `mobile/ios/` (`XCastMobileCore` & `XCastMobileUI`):** Implemented `XCastMobileStore`, byte-for-byte `CryptoKit` AEAD/HMAC `XCastSyncCrypto` matching `crypto.rs`, `KeyboardTextEngine`, adaptive SwiftUI `XCastMobileHomeView` (iPad Split View, shortcuts, VoiceOver), `XCastKeyboardViewController`, `AppIntents`/`XCastAppShortcuts`/Action Button, `XCastHomeWidget`, iOS 18 `XCastQuickSearchControl`, and `XCastShareExtensionProcessor`.
Remaining open: physical iPhone/iPad device tests, signed `.xcodeproj` app/extension target bundling, live host-app keyboard switching, TestFlight distribution, and `R12`.

## 2026-12-02 Slice 12 R10 — category-selectable E2EE sync, device/key lifecycle & expanded team sharing

Implemented R10 items across `xcast-core`, `xcast-server`, `xcast-desktop`, and `xcast-launcher` without modifying `Cargo.toml`/`Cargo.lock` or gating local features on an account, plus 96 `[zh-CN, zh-TW, ja]` keys (`2,168` total, placeholder-verified; [evidence](evidence/2026-12-02-slice12-r10-cloud-sync-device-lifecycle-team-sharing/README.md)):
- **`xcast-core` (`SYNC-01`–`03`):** Added `sync_config.rs` (`SYNC_COLLECTIONS` 13 collections, opt-in `SyncCategorySettings` defaulting extended categories off, `DEVICE_LOCAL_EXCLUSIONS`, MCP secret stripping & local merge, `schema_version` guard, LWW/tombstone merge) plus `Store::rotate_encryption_key_pin` and `Store::reset_sync_state`.
- **`xcast-server` (`SYNC-01`–`03`, `TEAM-01`, `TEAM-03`):** Added `010_r10_sync_and_teams.sql`, 13-collection sync validation + per-collection payload caps, `PATCH /v1/sessions/{id}`, atomic `POST /v1/sync-encryption/rotate`, `DELETE /v1/sync`, `transfer-ownership`, token-hashed email invitations (`create`/`list`/`revoke`/`accept`), `FREE_SHARED_ASSET_LIMIT` + `privateExtensions` entitlements, and allow-listed `team_shared_assets` (`ai_command`, `ai_agent`, `dictation_style`, `private_extension`).
- **`xcast-desktop` & `xcast-launcher`:** Added 13-category E2EE sync with `note_assets` SHA-256 checks & MCP secret stripping, `rotate_with_keys`, `wipe_remote_with_base`, `reset_local_binding`, desktop UIs (`Sync Categories…`, `Rotate Recovery Key…`, `Wipe Cloud Sync Data…`, `Reset Local Sync Binding`, `Shared AI & Extensions`, `Invitations`, `Accept Team Invitation…`, `Transfer ownership`), and offline `xcast:sync-categories` in `xcast-launcher`.
Remaining open: live PostgreSQL multi-device/mixed-version convergence tests, live macOS Keychain/GUI acceptance, and `R11`–`R12`.

## 2026-12-02 Slice 11 R9 — independent extensions, portable scripts, integrations & hosted AI metering

Implemented R9 items across `xcast-core`, `extensions/`, `xcast-server`, `xcast-desktop`, and `xcast-launcher` without modifying `Cargo.toml`/`Cargo.lock` or gating any local feature on an account, plus 35 `[zh-CN, zh-TW, ja]` keys (`2,072` total, placeholder-verified; [evidence](evidence/2026-12-02-slice11-r9-extensions-scripts-integrations-ai-metering/README.md)):
- **Portable Script Commands (`EXT-03`):** Shared `xcast_core::script_commands` parser/registry/runner with `xcast:scripts` UI in `xcast-launcher` and `@raycast.platform = all` support on macOS `xcast-desktop`.
- **Docker Runtime Tools, Menu-Bar & AI Bridge (`EXT-01`/`EXT-02`/`EXT-04`/`AI-05`/`AI-22`):** `POST /v1/tools` in `server.mjs` (denying headless `host_call`/`tool_confirmation`), `@xcast/sdk` typings in `index.d.ts`, `Client::invoke_tool` + `start_remote_menu_session` with interval refresh in `xcast-desktop`, and opt-in `Ext Tools` in Floating AI Chat.
- **Curated Integrations (`EXT-01`/`EXT-02`):** Account-free `github-search` tool + `npm-registry` (`search`, `menu-bar`, `lookup-package` tool), plus preference-keyed `linear-issues` (`search`, `search-issues` tool with credential redaction).
- **Hosted AI Metering (`AI-10`):** `009_ai_metering.sql`, `xcast-server` `Idempotency-Key` dedup, quota/prepaid credits/spending cap decision engine, atomic upstream refund, topup/spending-limit/ledger endpoints, and `xcast-desktop` billing UI.
Automated checks passed (`node --test` 27, `xcast-core --all-features` 333, `xcast-server` 12, `xcast-launcher` 42/117, `xcast-desktop` 379). Remaining open: live Docker daemon install/rollback/menu-bar tests, live PostgreSQL migration/handler verification, live GUI acceptance, and `R10`–`R12`.

## 2026-12-02 Slice 10 R7 Completion — multimodal, dictation, browser bridge, host tools, MCP PKCE & CLI providers

Completed remaining local/desktop R7 items across `xcast-core`, `browser/chrome`, `xcast-desktop`, and `xcast-launcher` without modifying `Cargo.toml`/`Cargo.lock` or requiring an account, plus 95 `[zh-CN, zh-TW, ja]` keys (`2,037` total, placeholder-verified; [evidence](evidence/2026-12-02-slice10-r7-multimodal-dictation-browser-cli/README.md)):
- **`xcast-core`:** Multimodal `ImageAttachment` validation & `read_attachments` (`PNG`/`JPEG`/`WebP`/`GIF` magic bytes + zip-bomb-bounded `FlateDecode` PDF text extraction), `generate_image` / `save_generated_image`, opt-in `HostToolSpec`/`HostToolExecutor`, `extract_verified_citations`, secret-filtering `extract_memory_candidates`, non-shell `claude-cli`/`codex-cli` subscription adapters (`ai_cli_providers.rs`), `dictation` (`DictationStyle`, offline/AI cleanup, `0o600` 100-entry history), and MCP OAuth 2.0 `S256` PKCE + `0o600` token store with automatic Bearer injection.
- **Browser & `xcast-desktop`:** Chrome extension `open_tab`/`focus_tab`/`search_history`/`search_bookmarks`, multi-client `browser_bridge.rs` with failover, `xcast-native-apple` `PDFKit`/`Speech`/`screen-capture`/`audio-inputs`, Floating AI Chat opt-in `Browser`/`Contacts`/`Voice Tools` + Screen Capture + Dictate + Verified Citations + `Save Memory`/`Dismiss`, plus `xcast:dictate`, `xcast:generate-image`, `xcast:cli-providers`, and MCP OAuth PKCE Connect UI.
- **`xcast-launcher`:** Multimodal `read_attachments`, Verified Citations, Reviewable Memory candidates in inline `AiState` & `PopoutAiChatWindow`, plus `SubView::Dictation`, `SubView::CliProviders`, and `SubView::ImageGeneration`.
Automated checks passed after final code & localization edits (`xcast-core` 331, `xcast-launcher` 42 no-default + 116 GPUI, `xcast-desktop` 377, `browser/chrome` 7, `clippy`/`check` exit 0). Remaining open: live hardware/TCC mic & screen capture, live external OAuth/CLI/image-gen endpoints, live Windows/Linux GUI runtime acceptance, and `R9`–`R12`.

## 2026-12-02 Slice 9 P1 utilities, online calculator, cross-platform windows & pop-out windows (partial R2/R3/R4/R5/R8)

Implemented remaining R2–R5 and R8 P1 items across `xcast-core`, `xcast-desktop`, and `xcast-launcher` without requiring an account, plus 197 `[zh-CN, zh-TW, ja]` locale keys (`1,942` total, placeholder-verified; [evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)):
- **`xcast-core`:** `translator`, `quicklink_library` (16 presets), `auto_quit` (`1..=1440` min rules + protected exemptions), `BackupScheduleConfig` (`Off`/`Daily`/`Weekly`, atomic `0o600` exports, retention `1..=30`), `SnippetFormat` (`Plain`/`Markdown`/`Html` + sanitized HTML + bounded depth-8/128 KiB nested `{snippet}` expansion), shared `currency`, opt-in `calculator_online` (`enabled: false` default; weather/forecast, geometric vs OSRM driving route distance, HTTPS flight endpoint), and shared `window_layouts`.
- **`xcast-desktop` (macOS):** `xcast-native-apple` Swift 6 helper (Contacts, Calendar, Vision OCR, AVFoundation cameras), Screenshot gallery/paste/clipboard OCR (`0o600` temp cleanup), Hyper Key (`hidutil`, opt-in with restore defaults), Auto Quit (30s tick), Translator, Quicklink Library / active-tab autofill, Scheduled Backups (300s tick), Online Calculator opt-in settings/routing, Snippet format dropdown & nested expansion, closed-app layout launch, and media/eject/Wi-Fi/DND system actions.
- **`xcast-launcher` (Windows/Linux):** Win32 (`EnumWindows`/`SetWindowPos`) and Linux X11 (`wmctrl`/`xdotool`, honest Wayland fallback) window switcher/layouts/21 presets/restore, `KeepAwakeGuard`, Focus 5s non-destructive window minimizer, Auto Quit 30s tracker, shared `Currency` + opt-in `OnlineCalculatorSettings`, `TranslatorDialog`, Rich Snippet format toggle & nesting, AI follow-up queue (max 8) + `Edit & Resend`, and standalone Pop-Out Notes & Pop-Out AI Chat GPUI windows (`cx.open_window`).
Automated checks passed after final code edits (`xcast-core` 323, `xcast-launcher` 42 no-default + 115 GPUI, `xcast-desktop` 375, `browser/chrome` 6, `clippy`/`check` exit 0). Remaining open: live macOS TCC/AX/GUI acceptance, live Windows/Linux GUI runtime verification, live external online calculator/translation endpoints, and `R7`/`R9`–`R12`.

## 2026-12-02 R8 Game discovery (CORE-18) & cross-platform launcher parity (partial R8)

Added local, account-free `CORE-18` game discovery across Steam, Epic, Heroic (Legendary/GOG), and Lutris (`xcast-core::games`, `xcast:games` in both `xcast-desktop` and `xcast-launcher`) with unavailable-drive detection and allow-listed launch URIs, moved shared `WorkspaceContext` into `xcast-core::ai_workspace`, implemented OS utilities (`platform_ops.rs`), R6/R7 AI Workspace parity (`ai.rs`), and Core Utilities/Clipboard/File Search/Focus/Themes/Tags/Backup/Calculator History in `xcast-launcher` (`actions.rs`, `main.rs`), plus 94 `[zh-CN, zh-TW, ja]` keys (`1,745` total) ([evidence](evidence/2026-12-02-r8-launcher-parity-games/README.md)). Remaining open: live native Windows & Linux X11/Wayland GUI runtime runs, Wayland global hotkeys/window raising, Windows/Linux Focus enforcement adapters & Window Management (`CORE-09`), system text-expansion typing daemon, and `R7`/`R9`–`R12` items below.

## 2026-12-02 R7 MCP execution, web fetch, agents, projects, memory, skills & automations (partial R7)

Added local account-free R7 workspace and tool capabilities in `xcast-core` (`mcp.rs`, `ai_workspace.rs`, `ai_history.rs`, `ai.rs`) and `xcast-desktop` (`ai_views.rs`, `ai_chat_window.rs`, `main.rs`) plus 148 `[zh-CN, zh-TW, ja]` keys ([evidence](evidence/2026-12-02-r7-mcp-agents-memory-automations/README.md)): stdio/HTTP/Streamable HTTP/SSE MCP tool discovery and execution with per-`(server, tool)` `0o600` approvals and `ToolCallRecord` results, SSRF-hardened HTTPS `fetch_url`, built-in/custom AI Agents (`xcast:ai-agents`), scoped AI Projects with UTF-8 files (`xcast:ai-projects`), controllable Memory & Personalization with Private Mode suppression (`xcast:ai-memory`), read-only local Markdown `@skills` (`xcast:ai-skills`), and sleep-coalescing Once/Hourly/DST-aware Daily AI Automations (`xcast:ai-automations`). Remaining open: live external MCP/OAuth/PKCE acceptance, extension tool bridge (`R9`), dictation (`AI-08`), paired browser AI tools (`AI-09`), contacts AI tools (`AI-16`), vision/PDF/screen/image generation (`AI-21`), official CLI subscription adapters (`AI-24`), and Windows/Linux `xcast-launcher` UI parity (`R8`).

## 2026-12-02 R6 AI conversation workspace, saved commands, profiles & floating chat (partial R6)

Added local account-free R6 AI Workspace features in `xcast-core` (`ai_history.rs`, `ai.rs`, `ai_commands.rs`) and `xcast-desktop` (`ai_views.rs`, `ai_chat_window.rs`, `main.rs`) plus 131 `[zh-CN, zh-TW, ja]` keys ([evidence](evidence/2026-12-02-r6-ai-workspace/README.md)): 200-session/200-message encrypted history with priority eviction, 60-day recoverable Trash, pin/archive, full-text search, edit-and-resend rewind, context compaction, Markdown export, opt-in read-only `search_conversations` tool, `ReasoningEffort` controls, `0o600` multi-provider profiles (`ai-profiles.json` + local presets), transparent Auto routing, built-in + custom `ai-commands.json` library (`xcast:ai-library`), `xcast:ai-profiles`, `xcast:quick-ai`, and independent pinnable `"XCast AI Chat"` GPUI window (`xcast:ai-chat`) with follow-up queueing and completion HUD. Remaining open: live GUI provider sessions, multimodal/MCP/agent/voice (`R7`), and Windows/Linux `xcast-launcher` AI workspace UI parity (`R8`).

## 2026-12-02 R5 rich pinnable Notes & sleep-aware Focus (partial R5)

Added lossless `note_metadata` migration, pinning/sorting/manual reordering, Markdown formatting helpers, fenced-code-aware clickable checklists, magic-byte/`5 MiB`/`50 MiB`/path-containment validated local image/GIF attachments (`note-assets/`), and the independent pinnable `"XCast Notes"` GPUI window (`notes_window.rs`); plus sleep-aware UTC wall-clock Focus sessions (`focus.rs`, 5 categories, `Block`/`Allow` modes, pause/resume/+15m/stop, history), non-destructive macOS app hiding (`focus_enforcer.rs`), Focus-owned Keep Awake cleanup, paired Chromium `close_tab` enforcement (`browser/chrome`), and 90 `[zh-CN, zh-TW, ja]` keys ([evidence](evidence/2026-12-02-r5-notes-focus/README.md)). Remaining open: multi-device asset sync (`R10`), live GUI AX checks, Safari/non-Chromium site blocking, Calendar triggers, and Windows/Linux `xcast-launcher` Notes/Focus ports (`R8`).

## 2026-12-02 R4 dates & R5 macOS window workflows (partial R4/R5)

Added account-free offline date, weekday-only workday, calendar-property, Unix timestamp, and DST-aware timezone/city calculation in [`calculator_dates.rs`](../crates/xcast-core/src/calculator_dates.rs); `xcast:calculator-history` UI, copy/delete/clear actions, and Ctrl+K panel in `xcast-launcher`; and Accessibility-gated macOS window positioning (21 commands), per-window bounded undo/restore, `0..=64` px outer/inner gaps, searchable Window Switcher with focus/tiling actions, and multi-app Window Layouts with disconnected-monitor modulo fallback in [`window_management.swift`](../crates/xcast-desktop/src/window_management.swift) and [`window_workflows.rs`](../crates/xcast-desktop/src/window_workflows.rs), plus 122 `[zh-CN, zh-TW, ja]` keys ([evidence](evidence/2026-12-02-r4-r5-dates-windows/README.md)). Remaining open: live GUI Accessibility window acceptance, auto-launching closed apps on layout apply, Windows/Linux `xcast-launcher` window management and currency rates, regional holiday calendars, online R4 calculators (`CALC-05`–`07`), Rich Notes, and Focus.

## 2026-12-02 R2 macOS utilities & app/file actions (partial R2)

Added `xcast-desktop` implementations of Force Quit (confirmed) / Hide Others / Copy Path / Copy Bundle ID; File Search 7-day recent files, folder browsing, sorting, metadata Detail view, Duplicate, Open in Terminal, Ask AI About File and confirmed Move to Trash; 18 macOS system commands with destructive confirmation; timed Keep Awake (`caffeinate` lifecycle/cleanup); and general Run Command with confirmed bounded `/bin/sh -c` execution, plus `[zh-CN, zh-TW, ja]` translations ([evidence](evidence/2026-12-02-r2-native-utilities/README.md)). Remaining open in R2: `xcast-launcher` Windows/Linux equivalents, live macOS GUI AX runs, Calendar, Contacts, Screenshots OCR/gallery, Camera picker, Hyper Key, Auto Quit and dedicated Translator UI.

## Current planning baseline — 2026-11-14

Use the [Raycast feature audit](raycast-feature-audit-2026-11-14.md) and
[R1–R12 roadmap](roadmap.md) for current priorities, platform gaps and acceptance
gates. They supersede the planning order and broad completion claims below;
dated implementation/acceptance records remain evidence for their stated scope.
The baseline includes Raycast macOS/Windows 2.12 and iOS/iPadOS 1.5.4, including
advanced AI, expanded calculator, rich content, mobile and enterprise workflows.
Subsequent R1/R2 slices add interaction/release safeguards, native app/file
actions, and offline emoji search, preferences, categories, custom keywords and
[inline completion](evidence/2026-11-14-r2-emoji-inline/README.md), and
[Copy Unicode](evidence/2026-11-14-r2-emoji-unicode/README.md), plus
[opt-in AI suggestions and phrase saving](evidence/2026-11-14-r2-emoji-ai/README.md). Their dated
evidence records scoped macOS/Linux checks; native Windows validation remains
open by user choice after GitHub Actions billing blocked execution. See the
roadmap for the current progress and remaining gates.
The [native AI transition comparison](evidence/2026-11-14-r2-emoji-ai-transitions/README.md)
adds simultaneous sections, Tab refresh and category-preserved AI output.
[Section-wide copy and Save as Snippet](evidence/2026-11-14-r2-emoji-section-snippet/README.md)
now have bounded reference copy/draft evidence and implementations in both clients.
The [tone/copy comparison](evidence/2026-11-14-r2-emoji-tone-keyboard/README.md)
adds bounded reference tone-copy execution, dismissal/HUD and keep-open shortcut
observations, with implementation fixes for copy dismissal, paste restoration
reporting and Linux tone-menu provenance. The subsequent
[navigation comparison](evidence/2026-11-14-r2-emoji-navigation/README.md)
verifies reference Medium-tone paste and sampled horizontal/vertical boundaries;
both clients now traverse horizontally across rows and sections. In-flight Tab
has visible-state evidence only. The subsequent
[loading-state slice](evidence/2026-11-14-r2-emoji-loading/README.md) adds a selected
non-result tile, local navigation, no-op placeholder actions and first-AI
selection on completion. Provider request semantics, pixel-level loading
presentation, other layouts and modifiers and exact keep-open visibility remain open.
The [snippet-editor slice](evidence/2026-11-14-r2-emoji-snippet-editor/README.md)
adds bounded successful reference save-return and multiline/keyword persistence
observations. Both clients provide simultaneous name/content/keyword editing
with atomic saves and retained drafts on errors. Linux ARM64 native acceptance
passed. A subsequent [macOS run](evidence/2026-11-14-r3-snippet-launch/macos-editor/README.md)
passed multiline save/reopen and the full existing suite after synchronizing
accessibility input; an earlier failure did not reproduce. An authentication
overlay discovered in its screenshot limits visual evidence. Tags, icons, rich formatting,
two-pane layout, paragraph serialization, exact validation equivalence and
broader return cases remain open.
The [R3 UUID slice](evidence/2026-11-14-r3-snippet-uuid/README.md) adds `{uuid}`
to macOS keyword expansion and publishes a
[per-workflow placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14).
At that stage native UUID insertion, other launch paths and richer
placeholder/format support remained open.
The subsequent [R3 launch/copy slice](evidence/2026-11-14-r3-snippet-launch/README.md)
adds supported-token rendering to ordinary macOS snippet copies, including the
argument form, without recursively interpreting inserted values. The subsequent
[portable-copy slice](evidence/2026-11-14-r3-portable-snippet-copy/README.md)
adds argument prompts and date/time/UUID rendering to the preview. Original
clipboard context remains unsupported until native privacy checks are connected.
Native UUID keyword insertion, exact reference UUID semantics and richer formats
remain open; Windows native validation stays open by user choice.
The [metadata foundation](evidence/2026-11-14-r3-snippet-metadata/README.md)
preserves tag labels and requested keywords through storage, private sync,
conflict copies and v2 team sharing. Received duplicate keywords stay saved but
inactive; explicit local assignment still rejects collisions. Tag editing and
filters, rich content and native reference normalization remain open. Follow the
[document contract](content-documents.md) for upgrade boundaries: same-profile
downgrades are unsupported, and a content backlog over the 64 MiB staging cap
cannot currently progress. Native Windows validation remains open by user choice.
[Plain snippet JSON interchange](snippet-json.md) adds the documented import
shape with review/confirmation, atomic saves and new identities, plus an explicitly
limited unencrypted export. [Quicklink JSON interchange](quicklink-json.md) now
adds reviewed atomic import with exact name/target duplicate skipping and
unencrypted export retaining device-local icon/application metadata. Tagged
entries and custom subtitles fail export; imported targets may exceed each
client's launch support. Rich/tag-bearing files, `.rayconfig`, Quicklink library
presets/autofill and exact reference validation/merge/export behavior remain open.
In a subsequent [2026-12-02 R3 slice](evidence/2026-12-02-r3-clipboard-tags-themes-backup/README.md),
`xcast-core` and `xcast-desktop` added Snippet/Quicklink tag editing, `#tag` badges,
and **Filter by Tag** (`xcast:browse-tags`), `{calc}`/`{calculator}` placeholders,
Clipboard type filters, rename/edit, plain-text copy/paste, FIFO sequential paste
queue, `⌘K` actions, AI handoff, confirmed delete-unpinned, and detail preview,
WCAG-validated custom themes with four presets (`custom-theme.json` loaded by both
desktop entries), and selective local v1 backup export/review/restore excluding
secrets, clipboard, and AI history; OCR/QR, rich snippets, Quicklink library
presets/autofill, scheduled backups, `xcast-launcher` UI parity, and live GUI
acceptance remain open.
The installed macOS reference matches the latest public ARM64
download version in the [retained HTTP check](evidence/2026-11-14-raycast-version-reference/reference.md).

This is a product and acceptance inventory, not a statement that every item is
currently unimplemented. Check the linked documentation and dated evidence for
the exact behavior already delivered. Raycast is an experience reference;
running Raycast extensions or matching its SDK is not a project requirement.

## Cross-platform desktop preview — 2026-11-12

The separate [Windows/Linux entry](cross-platform.md) delivers local application
search/launch, favorites, Quicklink/Snippet/Note editing, calculation and shared
language/appearance. Per-data-directory single-instance activation is implemented:
Linux prefers D-Bus with an always-available `flock`/Unix-socket fallback, and
Windows uses a named mutex/current-user pipe. Activation preserves search and
unsaved form state, including the current form-field focus. Both Linux X11 routes
passed real CI acceptance; see the
[single-instance evidence](evidence/2026-11-13-single-instance-activation/README.md).

Native application icons are implemented for Win32/UWP and Linux Desktop
Entries, with asynchronous profile-scoped caching and initial/favorite fallback.
The Linux real-window pixel check and Windows executable extraction are covered;
installed-UWP and every icon-theme/package variation are not universally proven.

Account-free local AI conversations now share the macOS OpenAI/Anthropic protocol,
history, attachment and bounded-tool core. Windows/Linux have native streaming,
stop/retry/follow-up, picker-granted text attachments, encrypted history/private
mode and the `ai-provider` CLI. Linux uses a mode-0600 key file and Windows DPAPI;
macOS Keychain scope and the encryption format remain compatible. See
[AI acceptance](evidence/2026-11-13-cross-platform-ai/README.md) for the actual
loopback and Linux X11 coverage.

Next steps are real Windows desktop focus/picker, real GPU/Wayland compositor,
physical-input/IME and accessibility acceptance, live Linux/Windows desktop
verification of the new `Ctrl+K` Action Panel and tray/autostart/background-close
lifecycle ([2026-12-02 R1 evidence](evidence/2026-12-02-r1-foundations/README.md)),
and porting private-sync/extension screens and system tools. Wayland global
shortcuts and window raising need compositor/portal support. Phone/tablet clients
follow desktop work; no mobile client is implemented. See the feature matrix for
current boundaries.

## Scoped domain completion — 2026-11-12

The [eight-domain delivery](domain-completion-2026-11-12.md) adds saved responsive
window presets, bounded Unicode/token/typo search, local calculation history,
server-allowlisted conversation models and retry, native Docker diagnostics, a
practical independent-SDK GitHub search example, favorite/alias private sync and
four-language regression. [Evidence](evidence/2026-11-12-domain-completion/README.md)
records 335 Rust and 267 JavaScript tests, real Docker/API regression, three native
layout/theme suites, four-language Debug/Release pages and standalone packaging.
This closes the scoped items, without claiming full Raycast parity. The local
Docker service still needs a real AI provider/model configuration to serve AI.

Physical keyboard/IME, human VoiceOver, clean-Mac acceptance and notarization are
deferred by the user. Real-library performance, long-run multiple displays/Spaces,
native-speaker proofreading, advanced AI tools/multimodal, npm SDK publication,
external maintainers/adoption and public TLS/continuous operations remain open.
The dated notes below retain their original scope and historical limits.

## Search, AI and declared OAuth completion — 2026-11-11

The [configuration/AI/OAuth pass](evidence/2026-11-11-config-ai-oauth/README.md)
adds saved Spotlight roots and indexing diagnostics, bounded local streaming AI
conversations with continuation/stop/delete/restart, and recovery-key file export
from the native private-sync settings and CLI. Docker extensions can declare
OAuth providers and request native session consent; host PKCE callbacks, endpoint
binding and Keychain storage retain each extension/runtime/provider boundary.
The subsequent [privacy/OAuth hardening](evidence/2026-11-11-private-history-oauth-broker/README.md)
encrypts local AI history with an independent Keychain key and adds no-history/clear
controls. Host-mediated OAuth replaces default token sharing, with explicit
high-risk raw-token opt-in and native disconnect/durable revocation retries.
AI remains outside private-sync E2EE and the selected provider receives prompts. This closes these scoped
implementation items, not broad AI/provider integration or Raycast parity.
The linked evidence separates native release acceptance from package checks and
records the remaining provider, save-panel and hardware verification limits.

## Third-party ecosystem operations — 2026-11-11

The [operations pass](evidence/2026-11-11-ecosystem-operations/README.md) adds a
four-language developer/operator web console to the Docker server: profiles,
pending submissions, independent review, withdrawal/restoration, private reports
and paginated audit. API/concurrency/migration, browser and full Compose acceptance
cover this local loop. New uploads require approval; previously public releases
are preserved without claiming prior human review. See the
[operator handbook](ecosystem-operations.md) for setup and actual distribution limits.
The subsequent [safety pass](evidence/2026-11-11-ecosystem-safety/README.md) adds
independent version disable/package suspension, signed client execution checks,
and an authenticated OCI policy gateway with a private raw registry. Whole-package
suspension covers future versions; stopped containers preserve data and require
manual recovery after restoration. Normal withdrawal only stops distribution.
Previously downloaded code, old clients and manual host execution cannot be
revoked; offline execution has a 24-hour safety snapshot window. External developer
recruitment, continuous human review/support, public TLS deployment, an SDK npm
release and automated package scanning remain open.

## Scoped plan execution — 2026-11-11

The subsequent [languages/local-cloud pass](evidence/2026-11-11-local-cloud/README.md)
implements saved System/English/Simplified Chinese/Traditional Chinese/Japanese
selection, native Cloud Services configuration, local Docker startup and signed
OCI catalog publishing/install/update. Native tests passed all four locales and
real-image install/update/restart. API acceptance covers publisher ownership,
immutable versions, concurrent publication, sharing and restart persistence.
This closes the requested local publishing loop; remote hosting/TLS,
third-party adoption and sustained human operations remain open; local moderation
is implemented in the subsequent operations pass above. Raw service diagnostics
and extension-authored text are not automatically translated, and native-language
proofreading remains to do. After local Keychain unlock, all 312 Rust tests and
the production-executable private-sync acceptance passed, including dual-desktop
round trips, offline retention/retry, account isolation and fixture cleanup.

The subsequent [local completion pass](evidence/2026-11-11-gap-completion/README.md)
adds pinyin/initials and deterministic relevance ranking, arithmetic without
`=`, command aliases/global shortcuts, immediate launcher shortcut changes,
Command Settings and query-selection reset. OAuth loopback ports are reserved
before creating authorization URLs, avoiding the close-and-rebind window and
failing early on configured-port conflicts. A permission-free independent SDK
scaffold passed a real Docker build and session-render check. This does not
close localization, cloud-service/third-party integration breadth, published
SDK/catalog ecosystem, representative user-library validation, or the human
and hardware acceptance items below. Historical timing failures remain open
unless their specific cause is established in dated evidence.
The optimized standalone app passed 53 core, 247 desktop and 263 JavaScript
tests, sequential dark/light native acceptance with 32 reviewed captures, and
copied-bundle runtime checks. It replaced the locally installed app after a
backup. The latest 10,000-entry synthetic run measured median startup of
302.74 ms and AX search of 158.87 ms; these include automation overhead and
do not establish physical-keyboard latency or real-library performance.

The six locally actionable streams in the November 11 plan were executed:

- **Flaky-test reproduction:** ten ordinary parallel workspace runs passed
  all 291 tests each. Five bounded bursts of three concurrent workspace runs
  reproduced neither the historical sync-lock failure nor the OAuth sandbox
  channel timeout; their causes remain open. Contention did expose an accepted
  socket inheriting nonblocking mode, load-sensitive catalog-test startup and
  an OAuth callback test's fixed-port collision. Follow-up fixes use a lightweight
  Docker fixture and prebound ephemeral OAuth test listeners, and restore blocking
  mode on accepted production OAuth sockets. See the
  [commands, logs and validation](evidence/2026-11-11-flaky-test-repro/README.md).
  Final desktop build, 237 desktop tests and an uncontended serial workspace
  run of all 291 tests passed after the source edits.
  Follow-up concurrent validation is recorded in the
  [cache/concurrency remediation evidence](evidence/2026-11-11-cache-concurrency-fixes/README.md).
- **Docker matrix:** two real-Docker runs passed all six grouped checks,
  including seven control dispatches, five denied host operations, port/image
  validation, missing-shell snapshot recovery and one cross-process lock
  interleaving. Owned containers and volumes were cleaned. Native control
  visuals, a separate missing-copy-tool case and other interleavings are outside
  this [matrix](evidence/2026-11-11-docker-extension-matrix/README.md).
- **Performance:** a varied synthetic 10,000-entry library covered nine kinds,
  long titles and near duplicates. Existing release GUI measurements recorded
  median startup of 288.69 ms and search of 143.41 ms. This is a synthetic
  substitute on the preceding release artifact, not real large-library or
  cold-cache acceptance; see the
  [measurements and limits](evidence/2026-11-11-synthetic-fixture-performance/README.md).
- **File-picker errors:** selection failures now name the action and display
  the underlying cause: `Could not choose files or folders: …`. Desktop build
  and all 237 desktop tests passed after the change.
- **Internal security review:** the Docker, AX, hotkey, application-index and
  updater review is [recorded](security-review-2026-11-11.md). One confirmed
  **MEDIUM was fixed in the follow-up**: Sparkle now verifies each private
  snapshot of the cached archive and extracts into an invocation-specific
  directory before bundle re-signing. Poison, corruption, concurrency and
  cleanup regressions cover this boundary. No critical/high finding
  was confirmed in this scope. Independent external assessment remains pending.
- **IME matching:** the
  [design proposal](evidence/2026-11-11-ime-matching-design.md) compares AX
  observation and an Input Method Kit input source. No option was selected,
  implemented or accepted; IME/combining-sequence matching remains unsupported.

These scoped results do not close the human, hardware, Secure Input, signing,
clean-Mac or historical unexplained-failure items below. No commit, push or
deployment was performed.

## Execution order

The user requested completion in sequence, with a reminder when human assistance
is needed. Work through these groups and record scoped evidence before closing
each item:

1. Native recovery of stopped containers and interrupted upgrades/rollbacks
   passed [acceptance](evidence/2026-11-10-container-recovery/README.md).
   Retained-volume management and a 66.82-second controlled snapshot copy passed
   [native acceptance](evidence/2026-11-10-retained-volume-slow-copy/README.md).
   An earlier 180-second upgrade wait and subsequent reproductions remain under
   investigation. In attempt 15 the new image and volume were active, the
   authenticated catalog was ready, and the UI still showed Upgrading; catalog
   readiness alone does not establish that the UI received the backend result. Multiple following runs passed, including
   three with expanded dispatch probes (one with logging disabled). See the
   [upgrade diagnosis](evidence/2026-11-10-upgrade-timeout/README.md) for stage
   evidence and the remaining backend/UI distinction. A strict occlusion regression
   on the prior bundle failed after authenticated readiness because AX still showed
   Upgrading for ten seconds. A semantic-publication fix and native assertion harness
   are implemented; the old implementation failed the retained-frame assertion and
   the new implementation passes it. The preceding bundle passed strict occlusion
   acceptance in 69.350 seconds in [attempt 28](evidence/2026-11-10-upgrade-timeout/attempt-28.json).
   The newer bundle includes a same-batch AX focus/set fix and passed strict
   signature verification and 291 serial workspace tests. After unlocking, pure AX
   focus/value batches passed ten rounds each on debug and the final bundle,
   including persisted field values.
   This tested path does not establish the cause of every historical timeout. A separate readiness-budget
   defect is repaired: status queries and catalog requests share the remaining
   20-second verification budget. Slow-Docker and stalled-response-body regressions
   pass; an earlier probe-free bundle also passed the 66.77-second slow-copy,
   data-hash and cleanup acceptance. This does not explain the historical UI timeout.
2. Expand independently designed Docker host capabilities and authoring support;
   preserve default denial and explicit native authorization.
   HTTPS confirmation, picker-scoped file reads and current clipboard text reads
   passed [real-Docker/native acceptance](evidence/2026-11-10-docker-host-capabilities/README.md).
   Authoring examples and the guide describe these independent APIs.
3. Fill text-expansion template gaps and run broader native clipboard, scripts,
   Chinese input/IME, secure-field and offline regressions.
   **Scoped local acceptance passed:** argument/clipboard templates, bounded literal rendering and
   target-checked AX replacement are implemented. All 284 workspace tests pass;
   real-window template acceptance passed, including Space/Return/Tab, cancellation,
   target changes, secure fields and exact clipboard restoration. Broader native
   regression passed offline search/recovery, scripts, Pinyin composition and
   default accessibility checks. The full ordinary-expansion rerun and five
   maximum-body repeats passed; an initial 15-second maximum-body timeout remains
   unconfirmed in the [regression evidence](evidence/2026-11-10-native-regressions/README.md).
   A [controlled startup race](evidence/2026-11-10-expansion-timeout/README.md)
   was reproduced and repaired: unchanged configuration is no longer resent
   during helper startup. The sender regression and 285 workspace tests pass;
   this partial-output reproduction does not establish the earlier empty-output cause.
   A second controlled failure showed transient AX focus-query errors clearing
   the partially replayed next keyword. Matcher state is now retained while
   insertion is paused, with the existing target checks and cancellation deadline.
   The controlled case and all 14 native ordinary-expansion cases pass on the
   rebuilt bundle, followed by five passing maximum-body repeats. An observed buffered-input case losing its final character
   remains without a confirmed cause. The acceptance runner now waits for initial
   helper configuration readiness and owned-editor text focus before typing;
   later configuration changes still use the existing fixed wait.
   An earlier probe-free bundle passed all 14 native expansion checks after an
   earlier Tab failure; a temporary helper passed 30 alternating Tab/Space trials.
   Optional editor diagnostics now record secure-input booleans per key event
   and every 100 ms, without key values. System secure input changed between some
   attempts; the earlier Tab failure did not record its input-time state and
   remains unexplained. Current system secure input is enabled; the final
   15-case GUI rerun and template tests after the latest fixes remain pending.
   Final serial workspace tests passed 287/287; an earlier OAuth sandbox-channel
   timeout passed isolated and full-suite retesting but remains unexplained.
   The next [controlled busy-editor reproduction](evidence/2026-11-11-expansion-recovery/README.md)
   showed a 1.5-second AppKit stall exceeding the old one-second AX deadline and
   discarding the buffered second expansion. The deadline is now five seconds,
   retaining the same-field validation before resuming; three diagnostic repeats
   passed. Helper stdin writes now use a bounded ordered background queue, with
   full/disconnected-queue cleanup and write-failure regressions. An earlier rebuilt
   standalone bundle and 290 serial workspace tests passed; the preceding bundle
   passed occluded-upgrade validation. The current bundle passed build, strict
   signature and 291 serial workspace tests; pure AX focus/value batches passed
   ten rounds each on debug and final bundle. Final keyboard, template GUI and
   human VoiceOver validation remain pending. Neither fix establishes
   the cause of the historical empty output, missing character, Tab failure or
   Upgrading state. Acceptance now also checks actual editor foreground and
   secure-input state before typing; a no-XCast control exposed the focus-only
   readiness gap. Prior packaged GUI checks are recorded in the linked evidence;
   they do not validate the latest fixes.
   HID synthetic events do not reach the owned editor on this machine; explicit
   session-tap events pass the no-XCast control and native template cases. Return's
   CR-event/LF-editor mismatch is fixed and passes native retesting.
   The [template evidence](evidence/2026-11-10-text-templates/README.md)
   records the checks and remaining physical-keyboard/marked-IME limits.
4. Measure release-build startup/search with representative data; broaden
   accessibility, physical-device, display and macOS-version acceptance.
   Release CLI and GUI measurements are recorded in the
   [release evidence](evidence/2026-11-10-release-performance/README.md).
   Each GUI group passed 10 launches and 20 searches. Median startup/search
   was 277.92/128.10 ms with 10,000 synthetic entries and 267.21/147.20 ms
   with the real-library copy. The real-library sample contains only 148
   entries, so larger representative libraries remain unverified.
5. Verify a clean-Mac standalone installation, then prepare distribution signing
   and updates if the necessary credentials and devices are available.
   The latest standalone bundle passed [static preflight](evidence/2026-11-10-standalone-preflight/README.md)
   and a [copied-bundle runtime retest](evidence/2026-11-10-standalone-runtime/README.md)
   on this development Mac, including bundled Node/Bridge execution and isolated
   extension storage. This does not establish clean-Mac installation.
   This machine has no valid Developer ID Application signing identity. A clean
   Mac or VM and signing credentials still require user assistance.

Human-only device checks, auditory review, signing credentials and independent
security testing must be recorded as pending assistance rather than claimed as
automated acceptance. Completed Bridge diagnosis, multi-file clipboard repair,
container installation and data rollback are not reopened by this queue.

### Assistance needed to finish acceptance

- Keyboard acceptance is pending while system secure input remains enabled. The
  user cannot currently restart iTerm2 and requested container work first; the
  runner checks system state before injecting keys and does not change it. See
  [the diagnosis](evidence/2026-11-11-expansion-recovery/secure-input-diagnosis.md).
- Provide a clean macOS 14-or-newer Mac or VM for first-install testing without
  this checkout or development tools. The current inspected bundle is arm64;
  testing or distributing to Intel requires a separate matching build/runtime.
  The user currently has no clean Mac/VM and requested completion of local work
  first; this acceptance remains pending rather than blocking local checks.
- For public distribution, install the Developer ID Application certificate and
  private key locally and configure a `notarytool` Keychain profile using
  [the release guide](macos-release.md). Do not send private keys or credentials
  in chat. Production updates additionally need an owned HTTPS feed/archive host
  and the separate Sparkle signing-key setup in [the update guide](automatic-updates.md).
  The user confirmed these distribution resources are not currently available;
  signing, notarization and public distribution acceptance remain deferred.
- Arrange physical keyboard/trackpad, multiple displays and macOS versions,
  human VoiceOver listening, and an independent security assessment. Automated
  checks on this Mac do not substitute for those results.

## Docker extensions

- Native Docker discovery, command views, actions, permission denial and allow,
  permission-state display, **End Extension**, normal/cancelled session cleanup
  and disconnect recovery passed on the rebuilt bundle; see
  [integration evidence](evidence/2026-11-10-independent-integration/README.md).
  Broader third-party commands and failure combinations remain to test.
  The formal Dockerfile and Compose build passed with a temporary local-cache
  registry. A later no-cache Dockerfile build also passed using the default npm
  registry, followed by authenticated discovery, view/action/session lifecycle
  and non-root persistent-volume checks. A separate container test verified
  default ten-minute idle expiry: session and worker were gone after 635 seconds
  while discovery remained available.
- Native image installation, persistent retry, update and rollback controls are
  implemented. Broaden troubleshooting and authoring support. The
  [guide](docker-extensions.md) describes native and manual container management,
  SDK and storage workflows. The
  existing account API and signed package registry are separate from extension
  execution. A unified native command catalog and independent connection
  add/edit/refresh/remove controls are implemented for external connections.
  Managed connections preserve their credentials and expose container operations.
  Native upgrades now stop the old container and clone its data into a separate
  volume. Confirmed rollback restores the old container and its original data;
  failed upgrades cannot write into that old volume. Legacy shared-volume
  rollback is rejected. Manual Compose image rollback still requires separate
  data backups; see the guide for storage and copy-tool limits.
  The rebuilt standalone bundle passed native data-isolation, rollback-cancel,
  data-restoration and failed-migration checks with real Docker containers;
  see [data rollback evidence](evidence/2026-11-10-container-data-rollback/README.md).
  See [the repair evidence](evidence/2026-11-10-container-clipboard-repair/README.md)
  for this build's checks and remaining recovery limits.
- Two same-name commands from separate containers appeared independently in
  native search; failure of one connection preserved the other catalog. Native
  editing, refresh and removal passed while preserving the other connection.
  Clipboard approval is held only in that session's memory and is discarded when
  the session ends; there is no persistent grant to revoke. Broaden authentication,
  disconnect, resource-bound, isolation and malicious-extension coverage beyond
  the scoped checks in the integration evidence.
  Editing or removing a connection in another process does not end an already
  running session; end that session to discard its authorization.

## Everyday launcher

- Launcher shortcut activation, restart persistence, conflict warning and
  Alt-Space fallback passed on the rebuilt bundle. macOS now registers
  shortcuts exclusively; see the [integration evidence](evidence/2026-11-10-independent-integration/README.md).
  Additional physical keyboard layouts remain to test.
- Background application-index startup and periodic addition/removal passed in
  a real session. Discovery scans three Applications roots to depth three,
  refreshes every 60 seconds, and can also be requested via `applications-refresh`.
- Native GUI startup and search were measured with 10,000 synthetic application
  and file entries: median 326.25 ms to accessible input and 254.78 ms from AX
  input to expected result. See the [performance evidence](evidence/2026-11-10-local-performance/README.md).
  The newer [release measurements](evidence/2026-11-10-release-performance/README.md)
  passed with synthetic and sampled data, as described in execution group 4.
  Larger representative user libraries and genuinely cold operating-system
  caches remain unverified; AX timing includes automation overhead.
- The repaired multi-file writer passed real-window paste to an actual target,
  preserving both standard file URLs, alongside PNG paste and source exclusion.
  The original clipboard was restored and compared by item, type and byte;
  see [repair evidence](evidence/2026-11-10-container-clipboard-repair/README.md).
  Broader applications, formats and macOS versions remain to test. The earliest
  clipboard lost by an old memory-only test backup remains unavailable.
  Script inline refresh visibly changed output after 10.12 seconds. Scoped real-window per-snippet controls and
  date/time expansion passed. Pinyin composition and commit in search, actions
  and forms passed in the broader native regression; physical keyboard layouts
  and marked IME during expansion remain to test.
  Script password/dropdown arguments and confirmation have a scoped native
  acceptance recorded in [integration evidence](evidence/2026-11-10-independent-integration/README.md).
  IME/combining-sequence keyword matching remains unsupported.
  Interactive/clipboard templates pass unit/protocol and real-window acceptance
  as described in execution group 3; physical keyboard and marked IME remain open.
- Broaden offline GUI workflow coverage. A scoped no-account, IP-network-denied
  native search and Docker refresh failure/recovery test passed alongside CLI
  CRUD; see [integration evidence](evidence/2026-11-10-independent-integration/README.md).
  Scope file-system permissions and error messages to the action being taken.

## Acceptance and distribution

- Final timeout-repair validation passed all 285 workspace tests serially and
  rebuilt the standalone bundle with strict signature verification. A parallel
  run failed the sync-lock reacquisition assertion after releasing its first
  lock; the other 230 desktop tests passed. This additional failure is not
  diagnosed or repaired; see the
  [validation record](evidence/2026-11-10-expansion-timeout/final-validation.json).

- The original 249/250 Bridge failure is resolved: recovered session output
  identified a FilePicker test that compared the startup autofocus event with
  a later selected path. The existing correction passes; replaying the old
  steps reproduces the same failure in isolation. See the
  [red/green evidence](evidence/2026-11-10-bridge-recovered/README.md).
  Full-log capture remains available for future failures.

- Scoped real-window regression passed clipboard/templates, ordinary expansion,
  scripts, Pinyin input in search/actions/forms, keyboard navigation and the Docker
  permission/lifecycle scenarios linked above. An initial maximum-body expansion
  timeout remains unexplained despite subsequent passes; additional applications,
  physical devices and macOS versions still need testing.
- Test accessibility with human VoiceOver users and additional macOS versions;
  existing automated acceptance has a documented, narrower scope.
- Check physical trackpad behavior, real non-UTF-8 file operations and further
  display/Space arrangements on suitable hardware and filesystems; see the
  [recorded acceptance limits](phase-b-deferred-2026-11-08.md).
- Verify the self-contained local app on a clean Mac. Ad-hoc signing permits
  local testing but does not establish notarized/Gatekeeper distribution;
  Developer ID and notarization remain separate distribution tasks.
- Perform independent security testing of the native host and Docker boundary,
  including authorization bypasses, denial of service and cleanup on failure.

## Previously accepted baseline

The dated [release checks](evidence/2026-11-10-release-checks/README.md),
[accessibility evidence](evidence/2026-11-10-accessibility/README.md), and
[security review](security-review-2026-11-10.md) describe prior acceptance;
their historical counts do not establish that later changes were tested.
Optional account sync and team sharing have separate local-service evidence in
[continuation status](continuation-plan.md).
