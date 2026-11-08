# Raycast SDK contract audit (2026-11-05)

## Current authoritative status (2026-11-08)

The latest [measured-alignment/USB evidence](evidence/2026-11-08-phase-b-metadata-usb/README.md)
records Markdown heading/divider, DatePicker radius and ActionPanel row/keycap
alignment, plus native empty-section and separator-placement fixes. A new
scroll-edge assertion first fails, then passes after moving top padding into the
scroll viewport; root/submenu/last-row measurements remain unchanged. Desktop
**159/159**, build/ad-hoc bundle, fmt and clippy (existing warnings) pass.
Ten serial native batches pass on the pre-scroll-edge bundle; the final bundle
then passes the focused panel comparison, full ActionPanel and real system
Pinyin suites. This is a debug development bundle, not distribution signing.
The synthetic wheel helper now lives 100ms after asynchronous HID posting;
48/48 first-event trials passed before the final padding-only change, and the
full ActionPanel wheel check passes afterward. This is a tested mitigation,
not an established macOS root cause or physical-trackpad guarantee.

The mounted `/Volumes/test` is Journaled HFS+: valid-name operations pass, but
invalid filename bytes become ASCII percent sequences in actual directory
entries. It cannot validate real non-UTF-8 native operations; no disk or
permission change was made. The connected REA server is Linux/arm64 and cannot
access the Mac target or perform native macOS observation; no REA rendering
conclusion is claimed. Full material/font/spacing/footer and all-combination
visual parity remain open. Prior cross-Space/shared-Space geometry acceptance
retains its recorded scope. Per the user's 2026-11-08 instruction, unfinished
Phase B work is [deferred, not completed](phase-b-deferred-2026-11-08.md).
Phase B3 (Extension Store) includes S1's wrapper-manifest schema and signed-index
verifier, plus a [native Mac Store interface](evidence/2026-11-08-store-mac-ui/README.md)
prioritized by the user ahead of registry work. “Browse Extension Store” opens a
searchable, read-only list of locally registered packages and their details;
the online catalog and installation are explicitly unavailable. This reuses the
native list/detail host; it does not complete S5's search/install acceptance.
Registry, publishing and install/update/remove remain unimplemented; Phase C/D
and GitHub Actions remain unstarted. Delivery continues through local commits only.

Earlier increments retain their original scope:

The [material/MenuBarExtra increment](evidence/2026-11-08-phase-b-material/README.md)
adds native blurred backing, translucent extension surfaces, compact 18pt keycap
spacing and a full-height Metadata split divider. Actual AppKit section/submenu
callbacks, Cmd-Shift-J and disabled-item click guards pass, alongside primary/
alternate tooltip OCR and native item/image observations. Visual-comparison and
menu captures use an owned-window allowlist. Filtered captures flatten behind-window material;
a separate guarded external-display dark/light/dark probe passes (28.80/59.22/
28.80), proving background response only. The built-in sample remains rejected.
Desktop 158/158 and eight final-bundle native suites pass; earlier menu tracking
failures and a second-push failure before two unchanged navigation passes remain
archived, without a claimed root-cause fix. Full visual parity and
native operations on real non-UTF-8 files are still open. The preceding shared-
Space geometry scope is unchanged. This earlier increment predates the Phase B
deferral and Store S1 work described above.

The [unlocked final-bundle archive](evidence/2026-11-08-phase-b-unlocked/README.md)
supersedes the locked-console pending checkpoint. Footer primary labels now use
semibold white text and a 6pt gap. Actual header-click acceptance exposed a
missing Detail back button; Detail now shares the existing handler and 45pt
no-search Form header while retaining attached hidden input focus for actions.
Desktop **158/158**, build/bundle, fmt and clippy (existing warnings) pass.
The final bundle passes serial visual, navigation, full ActionPanel, physical
system Pinyin and component/loading/callback acceptance. Detail Cmd-K/Escape,
header click/onPop and Cmd-B pass. Nine visual states, seven inspected reference
pairs and unchanged sampled List/Grid pixel assertions pass. Full material/font/
spacing/keycap and Metadata/MenuBarExtra visual parity remains open. Earlier
accepted bundles retain their own scope; bridge/workspace were not rerun here.

[Shared-Space acceptance](evidence/2026-11-07-phase-b-shared-spaces/README.md)
supersedes earlier straddling limitations only for the tested configuration:
AppKit confirms separate Spaces disabled, and `(-400,100) 600×300` spans the
2x/1x displays with matching SDK/AX geometry and confirmed restoration. Ordinary
dual-display moves pass with shared Space membership. The harness now checks
the effective AppKit setting instead of assuming per-display Spaces. Separate-
Spaces-on rejection/restoration remains documented; arbitrary rectangles, full
visual parity and native non-UTF-8 file operations remain open. Only acceptance
scripts changed; Swift compilation, Python syntax and the two native suites pass.
Desktop/bridge/workspace tests were not rerun; no new filesystem was installed.

The following dated increments retain their original configuration-specific scope.

The [action/Metadata increment](evidence/2026-11-06-phase-b-action-metadata/README.md) supersedes the
visual-alignment run for this scope: Metadata rows/tags/link typography and narrow
List accessory clipping follow the reference more closely. Root/submenu search,
ellipsis and first/second default shortcuts now match the view kind. Shortcuts
share native/host submission without mutating persistent action selection;
PickDate custom/default, host Account exact request bodies, snapshot-free action
counters, Metadata, physical Pinyin and eight visual-state regressions pass.
Desktop tests are **158/158**. Seven retained-reference pairs show progress,
not complete visual parity. Materials, exact fonts, footer/MenuBarExtra
combinations, arbitrary straddling and native byte-file operations remain open.

The [visual-alignment increment](evidence/2026-11-06-phase-b-visual-alignment/README.md)
adds compact keycaps, Form header/control geometry, neutral action surfaces,
submenu labels and command/extension footer icons. Eight visual states and seven
normalized retained-reference pairs pass state/OCR checks, not parity. The final
bundle passes 157 desktop tests, full ActionPanel (three independent mouse clicks,
search/submenus/scroll, icon override/fallback/host clearing), DatePicker,
Form reset and physical Pinyin regressions. Pixel assertions convert embedded
display ICC profiles to sRGB. Synthetic mouse events now include an 80ms press
interval after a minimized reproduction failed with zero-duration clicks and
passed 12 consecutive callbacks with that sole timing change. Full visual
parity, arbitrary spanning and native byte-file operations remain open.

The [latest bounds/byte-path archive](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md)
supersedes the prior archive for this increment. Final-bundle DatePicker text and
calendar, invalid/out-of-range draft retention and zero callbacks, action guards,
Form reset and real Pinyin pass. All actions (including custom reset actions) are
blocked while a date draft is invalid; text correction and Calendar remain usable.
Host resets no longer emit date edits, and IME commit notifies the date observer.
Window changes now verify requested fields and restore/report original geometry
on failure. Partial-field and physical dual-display checks pass independent AX.
The straddling request remains unsupported but is explicitly rejected and restored,
not silently reported successful. This does not establish spanning support.

Actual invalid UTF-8 filename bytes were tested through an owned OrbStack mount:
listing/stat and SDK Buffer clipboard roundtrip pass; native read/create/rename
return EINVAL, unlink reports success without effect, and SDK Trash rejects. An
independent Linux read/rename/unlink oracle passes. Byte-path native acceptance is
therefore incomplete. A private pasteboard flavor preserves SDK file-URL bytes
when macOS discards public.file-url; this supplies no native file-open guarantee.
Eight current visual states/seven retained-reference pairs show the UI changes
and remaining material/font/spacing/footer differences. Full visual parity stays
open. Desktop tests remain 157/157; bundle, fmt, clippy (existing warnings), syntax
and geometry/bounds self-checks (4/12) pass. No later phase was started.

Previous evidence is retained in [the native-polish archive](evidence/2026-11-06-phase-b-native-polish/README.md).
The final bundle passed 157 desktop tests; eight retained-reference visual
samples cover dates, Metadata, ActionPanel root/submenu/scroll, List and Grid.
The UI now uses a compact extension header/footer and action popup, neutral dark
surfaces, split details and accessory fitting. Real system Pinyin entered through
physical keycodes passed main/action search and Form composition, commit, cancel
and backspace without accidental actions. Marked-text UTF-16 selection is now
relative to replacement text.

SDK-driven cross-Space moves passed to an active Space on the other screen and
an inactive Space on the same screen, with independent destination screenshots,
OCR, membership and restoration. This supersedes the earlier failed experiment.
Physical two-display acceptance passed negative origins, different scale factors,
positions below the built-in display and near its edge, and roundtrip restoration.
The private SkyLight ABI is verified only on macOS 27.2 (26B123); a timeout may
precede late completion and combined desktop/bounds operations may partially
succeed. AppKit ignored a tested straddling rectangle, which remains unaccepted.

Final-bundle ActionPanel, Metadata, calendar/text input, controlled List/Grid,
small Grid labels/aspect ratios and component/loading regressions also pass in
the latest archive. MenuBar primary/alternate tooltip OCR and exact native
properties, template-image replacement and callbacks pass after calibrating AX
points to Retina screenshot pixels. Personal desktop captures are not retained.

Earlier Quick Look SIGKILL cleanup, Chromium,
fullscreen and binary-path evidence remains in the preceding archives. Complete
visual parity (materials, fonts/keycaps, spacing and MenuBarExtra combinations)
and native operations on real non-UTF-8 filenames remain open. Phase B stays
open; Store, SaaS production and release work have not started. Commits remain
local only and GitHub Actions has not run.

This audit is a current-source gap record, not a completion certificate. The
implementation currently includes the focused local paths for Keychain-backed
sessions, registration/verification/reset, Stripe billing idempotency and
webhook safety (including concurrent checkout, replay, stale and unpaid cases),
host-mediated SDK operations, and React slots/forms. SSE AI transport is
implemented but provider end-to-end acceptance remains in progress. Controlled
search/selection, Form refs, focus/blur callbacks and searchable dropdown host
popup requests are implemented and tested; focused native acceptance for the
React slots/forms, ActionPanel and DatePicker paths has passed, while complete
visual parity remains in progress. The remaining
gaps below are intentional and must not be inferred away from export counts.

Local operation does not require a SaaS account. External OAuth consent and
relay deployment, live Stripe credentials/payment reconciliation, AI provider
credentials, and macOS/browser/Accessibility/Keychain permission flows remain
environment-specific acceptance boundaries. Extension workers remain
untrusted and retain only the documented host-mediated capability boundary.

The earlier Grid continuation passed desktop build, bundle, 153 desktop tests, formatting,
clippy with existing warnings, and focused native regressions. The preceding
archive's complete terminating snapshot is bridge 250/250 plus parser 4/4;
the latest completed workspace snapshot is 180/180 tests
(core 24 + desktop 152 + server 4). Formatting, clippy (with existing warnings),
export/member name checks and the ad-hoc debug bundle pass. Logs and focused
native screenshots are in the Grid and earlier Phase B evidence archives. These results
do not certify full Raycast compatibility: comparative visual parity,
external-provider acceptance and the explicit open boundaries remain gates.

This is a current-source audit, not a claim of complete Raycast compatibility.
It separates declaration coverage, implemented host behavior, and acceptance
evidence. The pinned comparison target is Raycast 2.11.1 (`/tmp/raycast-api-2.11.1.d.ts`).

## Current declaration coverage

`scripts/check-raycast-exports.mjs` currently reports:

```json
{"officialCount":79,"runtimeCount":121,"missing":[]}
```

The check covers names only. It does not prove signatures, lifecycle behavior,
rendering, platform permissions, or side effects. The additional runtime names
are XCast helpers and transports. The final terminating snapshot is bridge
250/250 plus parser 4/4; a worker-only count must not be confused with the
full bridge suite. `AI.experimental_decide` is covered by the worker contract
test.

The nested value-member checker (`scripts/check-raycast-members.mjs`) now also
passes against the same declaration and bridge runtime: 100 expected nested
member paths, `missing: []`. This includes the deprecated
`ActionPanel.Item`, `Form.DropdownItem`, `Form.DropdownSection`, and
`Form.TagPickerItem` entry points, plus `Grid.Inset`, `Grid.ItemSize`, and
`Grid.Fit`. The checker and its parser regressions are covered by
`scripts/check-raycast-members.test.mjs`. This remains a runtime-name check;
it does not prove exact signatures, behavior, rendering, or permissions.

The focused image tooltip acceptance also passed List icon, Grid content and
Grid accessory icon hover/OCR checks (`/tmp/xcast-image-tooltip-final4.log`,
artifacts `/private/tmp/xcast-image-tooltip-ws7v8g82`). This verifies those
exercised paths, not every ImageLike combination or pixel parity.

Focused MCP native acceptance passed cancellation, host confirmation,
installation, CLI export/removal, reinstallation and launcher list/export/removal
(`/tmp/xcast-mcp-final3.log`; artifacts
`/private/tmp/xcast-mcp-servers-window-m_czfht3`). MCP installation saves
configuration only; it does not execute MCP tools or launch servers.

## Implemented and tested areas

The current source includes the core view components, actions, forms and hooks;
host-mediated clipboard, browser, file, SQL, HTTP, AI, OAuth, window-management,
cache, deeplink, notification, menu-bar, process and diagnostic paths; and Tool
plus `resourceProvider` dispatch. Tool confirmation is request-scoped and shown
by the trusted host, including cancellation and destructive styling. The worker
cannot open native dialogs, access host sockets directly, or perform arbitrary
network/process operations; it requests approved host operations over the
bridge and retains its existing extension-storage boundary.

The controlled `List`/`Grid` path propagates `searchText` and `selectedItemId`
through the live render protocol, coordinates controlled values with in-flight
user edits, and clamps selection safely when navigation replaces the list with a
shorter one. `MenuBarExtra` alternate actions use the official `left-click` and
`right-click` callback events. `FileIcon` is serialized through the bridge and
resolved by the macOS host with an invalid-path fallback. Form refs,
non-keyboard focus/blur callbacks, `Clipboard.paste`, `Action.Paste`, searchable
Dropdown/TagPicker popup requests, and `Action.SubmitForm(false)` draft
preservation have dedicated bridge/host coverage. `usePromise` uses the current
contract default terminal page size of 50, while `Stream` keeps its default
page size of 20. These are implemented contract paths, not
blanket proof of native visual parity.

Metadata Label and TagList icons now retain ImageLike masks and fallbacks,
resolved through the host's confined image loader. Mixed plain/decorated tags
retain their index so a plain tag cannot inherit a neighboring callback.
Focused native acceptance passed (`/tmp/xcast-metadata-fallback-native1.log`;
artifacts `/private/tmp/xcast-metadata-accessories-5b5jpodh`), including separate
plain/clickable tag actions and screenshot inspection of tinted masked
fallbacks. `useFetch` also leaves paginated URL factories unevaluated while
disabled; its disabled-to-enabled transition has bridge regression coverage.

The latest native acceptance also passed controlled List/Grid search and
selection (`/tmp/xcast-controlled-list-grid7.log`), List/Grid/Detail/Form
loading and callbacks (`/tmp/xcast-components-loading-window9.log`), searchable
Dropdown/TagPicker (`/tmp/xcast-searchable-dropdown5.log`), and navigation
callbacks (`/tmp/xcast-navigation-callback6.log`). Their artifact directories
are recorded in the contract matrix. These prove the exercised flows only and
do not establish pixel parity or every component combination.

`@raycast/utils` currently exports `useExec`, `runAppleScript`,
`runPowerShellScript` (a platform-gated Windows contract), `useStreamJSON`,
`useSQL`, `useFetch`, `usePromise`, `useCachedPromise`, `useCachedState`,
`useLocalStorage`, `useForm`, `useAI`, OAuth helpers, icon/deeplink helpers and
the documented utility aliases. Their presence is not equivalent to exact
Raycast behavior; the tests and acceptance notes are the evidence of the
implemented subset.

## Remaining compatibility gaps

* Manifest parsing now validates the implemented public command and preference
  schema: optional string metadata is rejected when malformed, dropdown values
  and string argument defaults are checked, duplicate command/argument/
  preference names are rejected, and platform/default validation is covered by
  tests. This does not claim Raycast Store publishing identity/signatures,
  update channels, or Windows runtime behavior; those remain separate gates.
* The local extension registry is not Raycast's signed public/private store:
  there is no compatible store identity, signature/update channel, rollback, or
  team distribution protocol.
* Browser, Markdown, image layout, icon rendering and several native permission
  flows have representative coverage but not complete pixel- and platform-parity
  acceptance across every supported configuration. MenuBarExtra primary and
  alternate callbacks, native tooltips, title/loading updates and Option
  selection passed the focused real-window run
  (`/tmp/xcast-menu-bar-template-native2.log`); a test-only observer independently
  confirmed actual `NSImage.isTemplate` on initial and asynchronously replaced
  status icons, plus both primary/alternate item images. Complete visual parity
  remains open.
* ActionPanel now overlays a compact lower-right popup; short submenus shrink
  to their content. Pointer scrolling no longer snaps back to keyboard selection.
  Keyboard/Tab wrapping, sections, long-title ellipsis, modifier shortcuts,
  mouse/submenu callbacks and dynamic overrides have committed
  [native evidence](evidence/2026-11-06-action-panel-layout/README.md).
  [Independent search evidence](evidence/2026-11-06-action-panel-search/README.md)
  additionally covers original-index execution, empty results, shortcuts and
  List/Form input preservation with focus restoration. Full typography/material,
  and combination parity remain open. Real Pinyin composition now has the focused native evidence above.
* DatePicker has a native calendar alongside editable text. Calendar selection,
  inclusive min bounds, DateTime cancel/accept and calendar time preservation,
  plus direct `Action.PickDate` cancel/accept passed in the committed Phase B
  archive. Complete DatePicker visual parity remains pending.
* Quick Look now preserves string/Buffer/file-URL path bytes and owns preview
  processes through a per-session monitor. Toggle, replacement, Escape,
  host-SIGKILL cleanup and unrelated-preview isolation passed in the committed
  Phase B archive. Pixel-identical previews remain outside this evidence.
  Binary paths use strict JSON/base64 encoding end to end, including selected
  file callbacks, submission, history and read grants. Native CFURL byte
  roundtrip is tested. APFS fixture creation failed with EILSEQ; an actual byte
  filename created by Linux in a temporary OrbStack volume was then listed/stat'd
  by macOS. Native read/create/rename returned EINVAL, unlink reported success
  without deletion according to the Linux oracle, and SDK Trash rejected.
  SDK Buffer clipboard passed. Actual native file operations remain unaccepted;
  the private pasteboard fallback only guarantees SDK byte-URL preservation.
  Native FilePicker selected/callback/hidden reads and unselected/forged
  rejection passed with spaces, percent and hash. SDK clipboard file roundtrips
  also passed string, Buffer and file URL inputs with Unicode and reserved
  characters; all original pasteboard types were restored.
* The Tool/Developer Tools UI is a native XCast surface, not a pixel-identical
  Raycast Developer Hub. Its protocol and launcher entry are covered by the
  isolated acceptance script. Undefined confirmation info values now omit the
  whole name/value pair; explicit empty values remain visible. Confirmation
  rejection/approval, optional-info OCR, Tool output, Escape to Search and
  resource-provider selection/output passed `/tmp/xcast-tool-info-native5.log`
  (artifacts `/private/tmp/xcast-developer-tools-rszpgsmh`). Every optional
  visual combination is not yet claimed.
* `environment.canAccess` is intentionally capability-oriented: WindowManagement
  reports the host window-management path, while AI and BrowserExtension depend
  on their configured host availability flags. It is not a general Accessibility
  entitlement oracle and must not be documented as one. The actual operation can
  still fail when macOS permission is absent.
* Window Spaces use opaque `space:<id>` values and private APIs, with screen
  fallback for enumeration. Guarded SkyLight movement now passes active external
  and inactive same-screen destination visual acceptance and restoration. Actual
  Accessibility permission is required. Missing ABI fails explicitly; support
  outside macOS 27.2 remains unverified. Three-second timeouts may finish later;
  combined Space/bounds changes are not atomic. Physical multi-display acceptance
  covers negative origins and mixed scaling, not arbitrary straddling geometry.

* Metadata now uses a split List/detail layout with independent scrolling and
  two-column title/value alignment. Explicit and generated IDs, empty detail,
  accessories, TagList callbacks, root/empty callbacks and the ActionPanel
  screenshot passed the [focused native run](evidence/2026-11-06-metadata-layout/README.md), but all
  native typography, hit targets and visual combinations have not been
  accepted; this is not a pixel-parity claim.
* MenuBarExtra item/alternate protocol and callback semantics have focused native
  acceptance (`/tmp/xcast-menu-bar-template-native2.log`), including actual
  template-image property observation. Complete native visual parity remains
  pending.
* SaaS Account, Teams, Billing and AI native launcher flows have passed in the
  focused all-surfaces run. It uses isolated test data/Keychain and a loopback
  stub; production OAuth/Stripe/AI credentials and complete production E2E remain
  outside the acceptance boundary.
* Cross-Space private ABI stability across macOS releases and arbitrary
  cross-display straddling rectangles remain open. Existing same-Space/fullscreen
  acceptance and invalid-desktop validation remain required regressions; the
  earlier failure/skip entries are historical, superseded only for the tested
  successful movement scenarios in the latest archive.


Grid titles/subtitles and accessory icons now sit below the content tile and
within its column. Tile aspect ratio follows section overrides, then root,
then square. Long labels use a one-line clamp and display an ellipsis; native
inspection caught and corrected the previous clipping-only behavior.
[Durable acceptance evidence](evidence/2026-11-06-grid-layout/README.md) covers
eight columns, root 3:2, section 16:9/3:4, keyboard scrolling across sections
and back, and List/Grid tooltip regressions. Complete typography, spacing,
image scaling and comparative visual combinations remain open.

## OAuth and SaaS boundary

OAuth uses XCast-owned client identity/configuration, PKCE, loopback/App/AppURI
callbacks, an optionally configured XCast HTTPS Web relay, and Keychain-backed
tokens. `OAuthService` includes public provider presets (Asana, GitHub, Google,
Jira, Linear, Slack and Zoom), but presets only supply provider endpoints and
parsing defaults: callers must provide an XCast-registered client ID. XCast does
not copy Raycast's client, relay, login session, or credentials. Unit and local
provider tests do not prove real third-party consent, deployment of an HTTPS
relay, or every provider's production policy.

SaaS login, teams, billing, extension distribution and AI entitlement remain
optional host services. Login/teams and registration verification/reset are
implemented locally. Billing has isolated HTTP/database acceptance for
concurrent checkout idempotency, signed webhook replay/stale handling and
unpaid entitlement denial; live Stripe payment/reconciliation is still outside
the acceptance boundary. Local commands and local SDK features must remain
usable without an account; SaaS parity is not implied by the local SDK shim.
The SaaS launcher routes and local Account/Teams/Billing/AI surfaces have
protocol, isolated-service and native all-surfaces coverage
(`/tmp/xcast-saas-all-resume2.log`); complete production E2E acceptance remains
open. OAuth provider presets use XCast's own client and
relay identity; they do not copy Raycast's OAuth login identity, and presets do
not prove third-party production consent, CIMD/client metadata, or relay
deployment.

`OAuth.clientIdMetadataDocument` requires an XCast-owned HTTPS metadata URL
through `XCAST_OAUTH_CLIENT_METADATA_URL`; missing or blank configuration stays
undefined. CIMD authorization requires that configured identity or an explicit
HTTPS client ID, and never defaults to Raycast's metadata identity.

## Security and acceptance boundary

Extensions are untrusted processes. Any new host capability must retain explicit
validation, bounded input/output/time, and a documented host permission boundary.
Do not treat a passing declaration check as feature completion.

The current deterministic acceptance evidence includes:

* `node --test` from `extensions/bridge`: 246/246 tests passed in the
  complete terminating run (`/tmp/xcast-sdk-2.11-bridge-final.log`).
* `cargo test --workspace`: 175/175 tests passed
  (core 24 + desktop 147 + server 4; `/tmp/xcast-sdk-menu-session-workspace2.log`).
* `cargo check -p xcast-desktop`, formatting and the latest bundle build/sign
  completed successfully (`/tmp/xcast-sdk-menu-session-bundle.log`); bundle:
  `/Users/corrin/codexProjects/xcast/target/debug/bundle/XCast.app`.
* `scripts/acceptance/developer-tools-window.py` launches an isolated XCast
  window, opens Developer Tools through System Events, then validates native Tool
  confirmation, Tool output and resourceProvider output. It is an acceptance
  aid for the root agent and must be run serially; it is not evidence of full
  SDK or visual parity.

Additional focused native evidence from the current run:

* Two-field `useForm` native keyboard edits and Action-triggered no-argument
  reset passed `/tmp/xcast-form-reset-native1.log`; artifacts
  `/private/tmp/xcast-form-reset-window-2w8mgly9`. Both fields and the active
  input returned to Alpha/Beta and validation errors cleared; LocalStorage/OCR
  assertions and manual screenshot inspection passed. Bridge regressions also
  cover session closure and navigation/page-replacement isolation during reset.
* MenuBarExtra actual initial and asynchronously replaced status icons have
  independently observed `NSImage.isTemplate=true`, with primary/alternate
  item images, tooltip OCR, Option selection and callbacks passing
  `/tmp/xcast-menu-bar-template-native2.log`; artifacts
  `/private/tmp/xcast-menu-bar-window-ebao321j`. Full visual parity remains open.

* Metadata accessories, TagList callback, root/empty callbacks and ActionPanel
  screenshot passed in `/tmp/xcast-metadata-resume.log`; artifacts are in
  `/private/tmp/xcast-metadata-accessories-jbmjlc8h`.
* SaaS Teams create/add-member/change-admin/delete-member passed in
  `/tmp/xcast-saas-teams-resume.log`; artifacts are in
  `/private/tmp/xcast-saas-ui-sm5ug4vm`.
* SaaS AI textarea/Cmd+Return/team SSE/native reply passed in
  `/tmp/xcast-saas-ai-resume4.log`; artifacts are in
  `/private/tmp/xcast-saas-ui-xg2owbmd`. This uses a loopback stub and does not
  establish production AI credential/provider parity.
* SaaS all-surfaces native flow passed in `/tmp/xcast-saas-all-resume2.log`;
  artifacts are in `/private/tmp/xcast-saas-ui-i7rlbi9u`. Account auth,
  Teams CRUD, Billing checkout/portal and AI prompt streaming used isolated
  test data/Keychain plus a loopback stub; production service parity remains
  outside scope.
* Date/DateTime and direct `Action.PickDate` cancel/accept passed in
  `/tmp/xcast-date-picker-final1.log`; artifacts are in
  `/tmp/xcast-date-picker-i0kfy9md`. Complete visual parity remains open.

The remaining rows above are deliberately open until their behavior is tested
against the relevant official contract and, where applicable, a real macOS
window or platform permission state.
