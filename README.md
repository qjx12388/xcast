# XCast

An open-source Rust launcher for macOS, under active development. This repository contains a GPUI search window, SQLite-backed local entries, an interactive React extension bridge, and an optional self-hosted PostgreSQL API. Raycast is an experience reference; XCast develops its own extension platform. Third-party extensions can run in Docker and connect to the native app through the [XCast SDK and runtime](docs/docker-extensions.md). See [current behavior](docs/compatibility.md) and [remaining work](docs/remaining-tasks.md) for the verified scope.

The current target is local Mac use with Docker-based extension and team item
sharing. Start with [local use and self-hosting](docs/self-hosting.md). No paid
Apple Developer account is needed for this mode. See the [roadmap](docs/roadmap.md)
for deferred distribution and hosted-service work.

## Language and local cloud

**XCast Settings → General → Language** offers English, 简体中文, 繁體中文,
日本語 and Follow System. The choice persists locally and translates host
screens, built-in command search and host authorization prompts. Application
names, user content and extension-authored text keep their original language.

Run `python3 scripts/local-cloud.py --connect` to start the local Docker API,
PostgreSQL and OCI registry, preserve existing secrets/data, and connect XCast.
Restart the app or edit **Settings → Cloud Services**. Sign in only for account
features; background sync remains opt-in. Publishers can push an immutable OCI
digest and submit it for independent review before signed Store install/update.
Open [the local developer/operator console](http://127.0.0.1:8787/store) for profiles,
submissions, review, reports and audit in four languages. See
[self-hosting](docs/self-hosting.md), [submission](docs/extension-registry.md) and
[ecosystem operations](docs/ecosystem-operations.md).

## Build

Requires macOS 14+, Rust 1.99.1, Xcode command line tools, and Node.js 22.15+ for the extension experiment.

```sh
cargo test --workspace
cargo run -p xcast-desktop
```

The desktop app scans `/Applications`, `/System/Applications` and `~/Applications` in the background on startup and every 60 seconds, including nested app folders to depth three. It stores local entries in `~/Library/Application Support/XCast/xcast.sqlite`. Set `XCAST_DATA_DIR` to use a separate directory during development.

Build a minimal signed development bundle with `scripts/bundle-macos.sh`
(`--release` is optional). It produces `target/debug/bundle/XCast.app`, with Bundle
ID `dev.xcast.XCast`. The default signature is ad-hoc; set
`XCAST_CODESIGN_IDENTITY` to a local signing identity to use that instead. A fixed
bundle path/ID is useful for permission settings, but ad-hoc signing does not
guarantee TCC grants survive rebuilds. The embedded window helper still uses a
temporary executable path. This development bundle is not notarized and uses the
source checkout and Node on PATH for extensions. For a self-contained production
bundle with Developer ID signing, notarization and Gatekeeper checks, see
[macOS releases](docs/macos-release.md).

For local use without the source checkout, run `scripts/bundle-macos.sh
--standalone`. This builds `target/debug/bundle/XCast.app` with Node, the bridge
and native helpers included. The default ad-hoc signature does not require a paid
Apple Developer account; the app is not notarized, and macOS may require you to
approve opening it. `XCAST_NODE_PATH` and `XCAST_NODE_LICENSE_PATH` select a
portable Node installation and its license if they cannot be detected.

Executable scripts with Raycast metadata can be registered using
`script-commands-add FOLDER`. See [Script Commands](docs/script-commands.md) for
arguments, output modes, permissions and compatibility limits.

Press **⌘K** on a search result to open its actions: open/copy, add or remove
Favorites, and item-specific edit, delete or Show in Finder actions. An empty
query groups Favorites, Suggestions and Commands. Suggestions use local recent
usage and launch counts; favorites and usage stay on this Mac without an account.

Search **Clipboard History** to enable local clipboard capture, search previous
copies, paste, pin or clear items. Capture starts off. See
[Clipboard history](docs/clipboard-history.md) for retention, shortcuts and privacy.

Select a Snippet and press **⌘⇧K** to assign its keyword, then search **Text
Expansion** to grant permissions and enable system-wide expansion. It starts off;
keywords and app exclusions stay local. See [Text Expansion](docs/text-expansion.md)
for shortcuts, permissions and compatibility limits.

```sh
cargo run -p xcast-desktop -- add-link Docs https://example.com
cargo run -p xcast-desktop -- add-snippet Greeting 'Hello from XCast'
cargo run -p xcast-desktop -- search docs
cargo run -p xcast-desktop -- list
cargo run -p xcast-desktop -- delete 'link:Docs'
```

Adding a Quicklink or Snippet with the same name updates it. `list` shows IDs for `delete`; Quicklinks, Snippets and registered extensions can be deleted locally. The launcher has a GPUI native text input with selection, clipboard editing and macOS text composition support. Use ⌘L to create a Quicklink, ⌘S to create a Snippet, ⌘E to edit the selected item, and ⌘D to delete it with confirmation. Return advances or saves; Escape returns to search. Type `= (12 + 8) / 4` for a local calculator result; Return copies it. Snippet selection also copies text to the clipboard. Application indexing includes apps in nested folders up to three levels under `/Applications`, `/System/Applications`, and `~/Applications`. Option+Space focuses the launcher while it is running; a registration failure is shown in the window. Keyboard, IME and accessibility behavior still needs hands-on macOS verification.

## Local sync API development

For the complete local Docker API and PostgreSQL service, follow
[local Mac use and Docker sharing](docs/self-hosting.md). For native API development,
copy `.env.example` to `.env`, replace the password, then run `docker compose up -d postgres`.
Export `DATABASE_URL` from the same configuration and start `cargo run -p xcast-server`.
`xcast-server provision EMAIL` creates an account and prints a bearer token once.
Keep it private. The API is bound to localhost by default and must be placed behind TLS before remote use.

`GET /v1/sync/{collection}?after=REVISION` returns up to 500 changes and a cursor. `PUT /v1/sync/{collection}/{item_id}` accepts `{ "payload": {...}, "deleted": false, "expected_revision": null }`; update `expected_revision` with the last server revision on later writes. Collections: `settings`, `quicklinks`, `snippets`, `notes`.

With a bearer token, `GET /v1/account` returns the account ID and email, `POST /v1/tokens` issues another token, and `DELETE /v1/tokens/current` revokes the calling token. Provision an account, then set its password using `xcast-server set-password EMAIL` on a terminal. `--password-stdin` accepts two newline-separated copies for non-interactive setup. Setting or changing the password revokes all existing tokens. `POST /v1/login` accepts JSON `{ "email": "...", "password": "..." }` and returns a bearer token; repeated failures temporarily lock the email. The native **SaaS Account** screen and desktop CLI login save the session in macOS Keychain.

Authenticated team endpoints are `GET/POST /v1/teams`, `GET/POST /v1/teams/{team}/members`, `PATCH/DELETE /v1/teams/{team}/members/{account_id}`, and `GET /v1/teams/{team}/billing`. Members must already have provisioned accounts. Owners can promote or demote members; owners and admins can add allowed roles and manage billing. Configure the Stripe variables in `.env.example` to enable `POST /v1/teams/{team}/checkout`, `POST /v1/teams/{team}/portal`, and the signed webhook at `POST /v1/billing/stripe/webhook`. Payment requires your own Stripe account and live configuration; no live payment has been validated here.

Configure `XCAST_AI_ENDPOINT` and `XCAST_AI_MODEL` to enable `POST /v1/teams/{team}/ai/chat` with JSON `{ "messages": [{ "role": "user", "content": "Hello" }] }`. The endpoint must use HTTPS or local loopback; `XCAST_AI_API_KEY` is optional for a self-hosted compatible provider. Team usage is limited to 20 requests per month on free and 1000 on pro. Provider failures release the reserved request.

Search **Private Sync** in the launcher to synchronize Quicklinks, Snippets and Notes. **Sync Now** runs once; **Enable Background Sync** opts in to an initial run and checks one minute after each completed run while XCast is open. Background sync defaults off, persists across restarts and retries after failures. **Disable Background Sync** and logout stop future automatic runs; a running sync may finish. Local features remain available without an account.

Private sync uses the signed-in Keychain session, falling back to `XCAST_SYNC_TOKEN` only when no Keychain item exists. Locked, unavailable or invalid Keychain sessions fail instead of falling back. Configure `XCAST_SYNC_URL` before launching XCast. Tokens are never stored in SQLite. Use HTTPS for a remote server; HTTP is accepted only on localhost.

Local changes, deletions, revisions and cursors are kept in SQLite. A conflicting remote update leaves a local conflict copy; a conflicting local deletion preserves a copy of the remote item before retrying the deletion. Merge and cursor updates are atomic; overlapping CLI/background runs for the same database are rejected. The database binds to one server URL and authenticated account ID, allowing new login tokens for that account. An older token-bound database upgrades only with its original token; a mismatch requires that token or a separate `XCAST_DATA_DIR`, never a silent rebind.

```sh
XCAST_SYNC_URL=http://127.0.0.1:8787 cargo run -p xcast-desktop -- sync
cargo run -p xcast-desktop -- sync enable
cargo run -p xcast-desktop -- sync status
cargo run -p xcast-desktop -- sync disable
```

**Encryption Settings** in Private Sync offers one-way E2EE enablement and masked recovery-key import. Contents and original item IDs are encrypted before upload; keys stay in Keychain. Back up the key privately with `xcast-desktop encryption export`. Password reset cannot recover it. Local SQLite, team sharing and AI remain outside E2EE; the server still sees collection, sizes, timing and deletion status. Old backups may retain plaintext. See [encryption and session setup](docs/self-hosting.md#private-sync-encryption-and-sessions).

**Device Sessions** lists named logins, current session, last use and 90-day expiry; rename this device, revoke a session or revoke all others. Logout disables background sync, revokes the current server token and clears the local Keychain session. Offline logout still clears the local session but reports failed remote revocation. Revocation cannot erase downloaded data or recovery keys.

Native account, teams, billing and AI screens are implemented. Billing and AI need their respective provider configuration. Keep a backup of the local SQLite database while this development protocol is evolving.
The desktop CLI also exposes the self-hosted SaaS endpoints. Set `XCAST_SYNC_URL` to the server URL. `login EMAIL` reads the password from standard input, saves the session in Keychain, and prints a success message without exposing the token. `account`, `teams`, `billing TEAM_ID`, and `ai TEAM_ID` (prompt from standard input) use Keychain first and fall back to `XCAST_SYNC_TOKEN` when no session exists. The billing CLI command shows plan state; the native UI offers Checkout and Customer Portal actions.

```sh
XCAST_SYNC_URL=http://127.0.0.1:8787 cargo run -p xcast-desktop -- login you@example.com < password.txt
XCAST_SYNC_URL=http://127.0.0.1:8787 XCAST_SYNC_TOKEN=YOUR_TOKEN cargo run -p xcast-desktop -- teams
printf 'Hello' | XCAST_SYNC_URL=http://127.0.0.1:8787 XCAST_SYNC_TOKEN=YOUR_TOKEN cargo run -p xcast-desktop -- ai TEAM_ID
```

## Extension Store

Search **Browse Extension Store** in the launcher to browse, search, install,
update and remove packages from a signed registry. Set `XCAST_STORE_URL` and the
trusted `XCAST_STORE_PUBLIC_KEY` when launching XCast. Browsing and installation
need no account; submission requires a registry account and public distribution requires operator approval. The Store also supports
**Add Local Extension…**, folder reveal and local command unregistration when
offline. Removal preserves saved extension data and local source folders.

Operators can disable installed Store versions or suspend entire packages through
a signed safety feed. The Docker OCI gateway also blocks public downloads of
unapproved, withdrawn or disabled images, including known digests and layers.
Offline Store execution uses a valid safety snapshot for up to 24 hours; local
manual tools remain accountless. See [safety operations](docs/ecosystem-operations.md).

See [registry setup and publishing](docs/extension-registry.md) for configuration,
archive limits and API usage. A valid signature authenticates catalog metadata;
review the trust prompt before installing code. Commands run in a restricted
worker but can request actions and data through XCast; file read isolation
depends on Node permissions.

The CLI exposes the same managed package operations:

```sh
cargo run -p xcast-desktop -- extension-store search tools
cargo run -p xcast-desktop -- extension-store install PACKAGE_NAME
cargo run -p xcast-desktop -- extension-store update PACKAGE_NAME
cargo run -p xcast-desktop -- extension-store installed
cargo run -p xcast-desktop -- extension-store remove PACKAGE_NAME
```

## Local extensions

Register a local extension with `cargo run -p xcast-desktop -- extension-add /absolute/path/to/extension`, or invoke a command explicitly with `cargo run -p xcast-desktop -- extension-run /absolute/path/to/extension hello`. The manifest must define `no-view` or `view` commands, each with a matching `dist/COMMAND.js` default export. Registered commands appear in launcher search. The Node bridge keeps view commands alive and streams React `List`, `Grid`, `Detail`, and basic `Form` updates. Up/Down select an item or form field, Tab cycles actions, Return invokes a callback or declared action, and Escape pops a pushed page or returns to search. List and Grid filter titles/subtitles/keywords by default and call `onSearchTextChange` when supplied; `filtering={false}` disables automatic filtering. Empty views display their title and description and can run actions. `Action.Push` and `useNavigation` preserve parent view state. Forms support `TextField`, multiline `TextArea` (Return inserts a line break; ⌘ Return submits), `PasswordField`, `Checkbox` (Space toggles), `Dropdown` (Space selects the next option), `DatePicker` with date (`YYYY-MM-DD`) and date-time (`YYYY-MM-DD HH:mm:ss`) text input, `TagPicker` (array values), `FilePicker` (native macOS file dialog and path arrays), display-only `Description` and `Separator` rows, and `Action.SubmitForm` with current field values. Password input is masked in the launcher and the launcher copy shortcut is disabled; its value still travels through the extension protocol and resides in host process memory. DatePicker and `Action.PickDate` have no native calendar popup; `Action.PickDate` opens a nested text-input form. `FilePicker.showHiddenFiles` is not yet honored, and the sandbox does not grant extensions read access to selected paths outside their allowed directories. Form refs support focus and reset; focus and blur callbacks receive the current value. The SDK remains a small subset of Raycast 2.10.1; full filtering semantics and many host APIs are missing. macOS `sandbox-exec` denies network and limits writes to extension storage; Node permissions limit reads and deny child processes and native addons. The OS sandbox still allows broad reads, so read isolation depends on Node permissions. Inspect extension source and dependencies before installation.

## License

Apache-2.0. Third-party extensions keep their own licenses.
