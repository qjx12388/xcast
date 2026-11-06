# Raycast SDK contract audit (2026-11-05)

## Current authoritative status (2026-11-06)

Latest ActionPanel evidence is retained in
[the independent-search archive](evidence/2026-11-06-action-panel-search/README.md).
A separate compact action input filters titles case-insensitively and keeps raw
action indices. Empty results do not dispatch; standard text-editing keys take
precedence over declared actions while searching. Focused native acceptance
covers preserved List queries and edited Form drafts, focus restoration after
action/Escape/outside click, global-hotkey focus, filtered submenu entry and
reopening with a cleared query. Desktop tests pass 156/156. Exact materials,
typography, all visual combinations and real IME composition remain open.


Latest Metadata evidence is retained in
[the split-detail archive](evidence/2026-11-06-metadata-layout/README.md).
Selected List details now occupy an independently scrolling right pane instead
of appearing below the list. Metadata titles and right-aligned values/tags use
separate columns. Four long details, including two generated item IDs, passed
top-to-bottom scrolling and selection checks without moving the left list;
empty detail, tooltips, callbacks, controlled List/Grid and standalone Detail
navigation also passed focused native acceptance. Desktop tests pass 153/153.
The official app was not rerun; complete visual parity remains open.

Latest Grid evidence is retained in
[the Grid archive](evidence/2026-11-06-grid-layout/README.md): root/section tile
aspect ratios, labels/accessories below content, visible one-line ellipsis,
eight-column layout, section keyboard scrolling and List/Grid tooltips passed
focused native acceptance. Independent review caught and corrected a shared
legacy List accessory placement regression; the rebuilt final bundle passed
its added tooltip acceptance. Desktop tests now pass 153/153.
Preceding execution evidence is retained in
[the continuation archive](evidence/2026-11-06-phase-b-continuation/README.md),
alongside [the preceding Phase B archive](evidence/2026-11-06-phase-b/README.md). Native calendar
selection (with text editing retained), Quick Look host-SIGKILL cleanup,
Accessibility fullscreen restoration, live Chromium native messaging,
controlled List/Grid, small Grid labels and component loading have focused
native acceptance. A real two-Space experiment failed; unverified movement calls
were removed and the final helper explicitly rejects cross-Space movement before
changing fullscreen or bounds. The later final-code one-Space skip verifies
cleanup only. Same-Space/fullscreen regressions and real List/Grid Cmd+G dispatch
passed. Installed Raycast 2.11.1.0 comparison exposed Metadata, ActionPanel, date,
List and Grid layout differences; complete visual parity and multi-display remain
open. Phase B is still open;
the strict plan has not advanced to Store, SaaS production or release work.
Git commits are local only; GitHub Actions has not been observed.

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

This Grid continuation passed desktop build, bundle, 153 desktop tests, formatting,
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
  real IME composition and combination parity remain open.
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
  roundtrip is tested; actual non-UTF-8 filenames could not be created on this
  filesystem (EILSEQ), so real native operations on them remain unaccepted.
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
* Window Spaces use opaque `space:<id>` values and private read APIs for
  enumeration/membership, with a screen-based fallback. Same-Space bounds and
  fullscreen operations pass focused acceptance. Cross-Space movement is
  explicitly unsupported: a real two-Space experiment failed and neither
  unverified private movement call ships. Symbol presence alone does not prove
  a working ABI or behavior; no SIP cause is established.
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
* Cross-Space movement requires a working, verified implementation and independent
  destination visual acceptance. Final-code validation rejects unavailable or
  different Spaces before changing fullscreen/bounds; the invalid-desktop native
  regression confirms fullscreen is preserved. A later one-Space skip does not
  replace the earlier two-Space failure evidence.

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
