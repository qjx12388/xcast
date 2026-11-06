# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

XCast is an open-source, pre-1.0 Raycast-compatible launcher for macOS: a Rust/GPUI search window backed by SQLite, an experimental Node.js extension host that implements a subset of `@raycast/api`/`@raycast/utils`, and an optional self-hostable Postgres API for sync/SaaS. It is explicitly *not* a finished Raycast replacement — `docs/roadmap.md` lists the five maturity milestones and `docs/compatibility.md` is the dated, evidence-based record of what Raycast behavior currently works. Read both before assuming a Raycast API is supported.

## Build, run, test

Requires macOS 14+, Rust 1.99.1 (pinned in `rust-toolchain.toml`, includes `rustfmt`/`clippy`), Xcode CLT, and Node.js ≥22.15 for the extension bridge.

```sh
cargo test --workspace          # all three crates
cargo test -p xcast-core        # pure-logic SQLite/search/sync tests, no external deps
cargo test -p xcast-desktop     # see caveat below
cargo build -p xcast-server     # xcast-server has no tests; sqlx uses runtime `query()`, not `query!`, so building needs no live DATABASE_URL
cargo run -p xcast-desktop                                    # launch the GPUI app
cargo run -p xcast-desktop -- <subcommand>                    # add-link, add-snippet, search, list, delete, sync, login, account, teams, billing, ai, diagnostics, extension-add, extension-run, browser-install
```

**`cargo test -p xcast-desktop` spawns real processes.** `crates/xcast-desktop/src/extension.rs` has `run_interactive` gated `#[cfg(test)]`, and a chunk of its test module actually launches the sandboxed Node worker end-to-end (`sandbox-exec` + real `worker.mjs`). These require macOS and a working `node` on `PATH` and will hang or fail without them — don't assume a red/stuck run means your Rust change is wrong.

Node-side bridge tests (SDK shim surface, 93+ cases):
```sh
cd extensions/bridge && npm test   # node --test, Node >=22.15.0
```

Local server dev: copy `.env.example` to `.env`, `docker compose up -d postgres`, export `DATABASE_URL`, `cargo run -p xcast-server`. `xcast-server provision EMAIL` / `set-password EMAIL` are CLI subcommands of the same binary (no server start) — see `main()` arg dispatch in `crates/xcast-server/src/main.rs:262`.

Data lives in `~/Library/Application Support/XCast/` (`xcast.sqlite`, `browser.sock`); set `XCAST_DATA_DIR` to sandbox it during development instead of touching your real launcher data.

There is no CI config and the directory is not currently a git repository.

## Architecture

Three-crate Cargo workspace (`crates/xcast-core`, `crates/xcast-desktop`, `crates/xcast-server`) plus two standalone Node/JS surfaces (`extensions/bridge`, `browser/`).

### `xcast-core` — shared SQLite data layer

Single-file crate (`src/lib.rs`), a `Store` wrapping `rusqlite` (bundled). Inline schema in `Store::open` (`lib.rs:65-117`, WAL mode, no migrations directory — unlike xcast-server): `entries`, `extension_subtitles` (user subtitle overrides that survive extension re-registration), `sync_items`/`sync_cursors`/`sync_binding` (sync bookkeeping). `Entry` has an `EntryKind`: Application/Quicklink/Snippet/Command/Extension/Calculator (`lib.rs:7-24`).

- `search(query, limit)` (`lib.rs:416-466`): a leading `=` strips itself and evaluates the rest via `evalexpr::eval_number`, returning a synthetic unpersisted `Calculator` entry. Otherwise in-memory ranking: exact title=1000, prefix=800, substring=600, subtitle substring=300, else `strsim::jaro_winkler * 250` (floor 180 to show at all).
- Sync bookkeeping (`lib.rs:239-366`): only `Quicklink`/`Snippet` kinds sync. `mark_uploaded` only clears `pending` if a `local_version` counter still matches what was sent, so an edit made mid-upload isn't silently dropped.
- `check_sync_binding`/`bind_sync` (`lib.rs:368-393`): one SQLite file is locked to one `sha256(server_url\ntoken)` fingerprint, to stop mixing accounts in the same local DB.
- App-bundle scanning (3 levels deep under `/Applications`, `/System/Applications`, `~/Applications`) is **not** here — it's in `xcast-desktop`'s `main.rs` (`scan_apps`, `main.rs:2527`).

### `xcast-desktop` — the GPUI launcher app

`src/main.rs` (~2800 lines) is the app shell: a `Mode` enum (`main.rs:35-55`: `Search`, `ExtensionView{title,view: serde_json::Value}`, `Name`, `Value`, `ConfirmDelete`) driving a single `Launcher` entity (`main.rs:701-727`, `impl Render` at `:1664`). Extension UI state (List/Grid/Detail/Form) is untyped `serde_json::Value` passed straight through from the Node worker — there's no Rust-side schema for the Raycast view tree.

- All keyboard handling is one `on_key_down` closure inside `render()` (`main.rs:2204-2467`): Cmd+L/S/E/D for Quicklink/Snippet/edit/delete, arrow nav, Tab for actions, Enter/Escape for submit/pop.
- CLI subcommands are matched directly in `fn main()` (`main.rs:2575-2641`, no clap). No args → GUI: scans apps, opens the GPUI window, registers the Option+Space global hotkey (`global-hotkey` crate, `:2665-2668`), and polls native tray `MenuEvent`s (`:2782-2795`).
- Extension lifecycle events (`view`, `toast`, `hud`, `launch_command`, `create_entry`, etc.) are matched by type string in an async loop at `main.rs:1409-1657` — this is the entire view-model bridge between the Node worker and GPUI.
- `resolve_extension_icon` (`main.rs:174-197`) canonicalizes icon paths and rejects anything outside the extension's own directory or the bundled `extensions/bridge/icons`, blocking `../` traversal.

**Extension host & IPC** (`src/extension.rs`, ~2600 lines): spawns `sandbox-exec -p <profile> node --permission ... worker.mjs <extensionDir>` (`extension.rs:249-530`, spawn at `:281-315`) and speaks **NDJSON over stdin/stdout** (1 MiB/line, 4 MiB/response caps). Handshake: worker emits `{"type":"ready","protocol":1,"manifest":...}`; host sends `{"type":"invoke","request_id":...,"command":...}`. The worker can call back into the host via `host_call`/`host_result` (dispatcher at `extension.rs:1009-1232`: OAuth, window management, browser-extension reads, `confirmAlert`, clipboard, `closeMainWindow`, preferences). `register()` (`:149-204`) validates each extension's manifest (command name charset, `dist/<command>.js` must exist, mode ∈ {no-view,view,menu-bar}, no duplicate names).

**Native macOS integration** is shelled out, not GPUI-native: `src/window_management.swift` uses the Accessibility API (`AXUIElement`) plus `CGWindowListCopyWindowInfo` to match on-screen windows to AX elements for bounds/fullscreen control; `src/alert.applescript` drives a real `NSAlert` for `confirmAlert`; `src/clipboard.jxa` reads/writes `NSPasteboard` (text/HTML/file). `notification.rs` itself is pure GPUI (a borderless popup window) — it does not invoke these scripts directly, that happens from `main.rs`/`extension.rs`.

**Supporting modules**, each with their own SSRF/resource hardening worth knowing before touching them:
- `input.rs`: a hand-built `EntityInputHandler` text element (adapted from a GPUI example) for IME/marked-text composition, grapheme-aware selection, and UTF-16↔UTF-8 offset conversion (macOS text APIs are UTF-16). Masked (password) mode maps displayed-asterisk index to real byte index separately from cursor math.
- `sync.rs`/`saas.rs`: blocking `reqwest` clients for the sync and SaaS APIs. Both require HTTPS (or HTTP only on localhost) and reject URLs with embedded credentials. `sync.rs` (`:45-148`) pages through `/v1/sync/{collection}`, and on a revision conflict clones either side into a new `conflict:{uuid}` entry rather than overwriting silently.
- `browser_bridge.rs`: a Unix socket at `{data}/browser.sock` (mode 0600) speaking newline-delimited JSON to the Chrome native-messaging host, one active client at a time via a guarded global slot.
- `remote_image.rs`: resolves its own DNS and rejects any image URL/data-URI that resolves to a private/loopback/link-local/CGNAT address (IPv4 and IPv6) before fetching — real SSRF hardening, not just a URL-shape check. Caps bodies at 2 MiB and sniffs magic bytes against the declared MIME.
- `markdown.rs`: a hand-rolled walk over `pulldown-cmark` events (not its tree) into flat `Block`/`Span` structs GPUI renders directly; parses Raycast's `?raycast-width/height/tint-color` query params off image URLs before handing the bare URL to `remote_image.rs`.
- `tinted_image.rs`: rasterizes SVG via `resvg`/`tiny_skia` or decodes raster images with explicit `image::Limits` (2048×2048, 16 MB) to bound decompression bombs, then recolors by alpha (true tint, not blend).

### `xcast-server` — self-hostable sync/SaaS API

`axum` + `sqlx` (Postgres, runtime queries — see build note above). `main()` (`main.rs:256`) connects, runs `sqlx::migrate!`, then checks raw `std::env::args()`: `provision`/`set-password` are CLI branches that never start the server; empty args build the `Router` (`main.rs:341-366`) and bind `XCAST_BIND` (default `127.0.0.1:8787` — **binding and TLS are both just conventions, not enforced in code**). There is no tower auth layer; every handler calls `account_id(&headers, &state.db)` (`main.rs:63-73`) itself.

- **Auth**: a bearer token is two concatenated UUIDv4s (64 hex chars); only `hex(sha256(token))` is ever stored, in `api_tokens.token_hash`. Login lockout is a `login_attempts` table — 4 failures inside 15 minutes locks the email for 15 minutes (`saas.rs:40-77`). Changing the password deletes *all* of that account's tokens in the same transaction (`main.rs:313-328`).
- **Teams** (`saas.rs`): roles are `owner`/`admin`/`member` (DB `CHECK` constraint). Owners can't be removed or demoted by anyone else; add/remove/role-change permissions are enforced per-handler (`saas.rs:199-314`).
- **Stripe**: checkout/portal creation POSTs directly to `api.stripe.com` (no Stripe SDK). The webhook handler (`saas.rs:469-612`) manually verifies `Stripe-Signature` (HMAC-SHA256 over `"{timestamp}.{body}"`, ±300s clock skew), dedupes via a `stripe_events` table, and guards out-of-order delivery with `last_event_created <= $created` in the `UPDATE ... WHERE`.
- **AI chat proxy** (`saas.rs:624-715`): endpoint must be `https://` or loopback; quota is 20 (free) / 1000 (pro) requests/month per team, reserved *atomically* via `INSERT ... ON CONFLICT UPDATE ... WHERE requests < limit RETURNING`, and released with a best-effort `GREATEST(0, requests-1)` decrement if the upstream call fails — that release is a separate compensating update, not part of the same transaction as the request.
- Migrations: `001_initial.sql` is accounts/tokens/sync; `002_saas.sql` adds passwords, login attempts, teams, billing, Stripe events, AI usage.

### `extensions/bridge` — the Node extension worker (Raycast SDK shim)

`worker.mjs` is the process entry (`node worker.mjs EXTENSION_DIR`): uses `node:module` `registerHooks` to redirect an extension's `@raycast/api`→`sdk.mjs`, `@raycast/utils`→`utils.mjs`, `react`→its own `node_modules/react`, then speaks the same NDJSON protocol described above (`console.*` is redirected to stderr to keep stdout clean).

`sdk.mjs` (~1575 lines) is the `@raycast/api` surface: `Clipboard`, `AI`, `OAuth` (PKCE, loopback redirect), `LocalStorage`/`Cache`, `Toast`, `Alert`, `WindowManagement`, `BrowserExtension`, and the component surface `List`/`Grid`/`Detail`/`Form`/`ActionPanel`/`Action`. Its core is the `ViewSession` class (`sdk.mjs:~1085-1554`): it renders the extension's React tree with `react-test-renderer`'s `create()`/`act()`, then `snapshot()` walks custom host element types (`xcast-list`, `xcast-grid`, `xcast-detail`, `xcast-form`, …) into a plain JSON tree that gets sent to the Rust host — there is no real DOM anywhere in this path. `utils.mjs` is the parallel `@raycast/utils` shim (`useCachedState`, `useLocalStorage`, `useForm`, `usePromise`, `useCachedPromise`). `constants.mjs` and `ai-models.mjs` are pure data (the `Icon`/`Color` enums and the Raycast-model-name → internal-model-id map; actual AI routing happens host-side). `manifest.mjs` validates a `package.json`'s `commands` array.

### `browser/` — Chrome native-messaging bridge

A Chrome MV3 extension (`browser/chrome`, fixed ID, `nativeMessaging`+`tabs`+`scripting` permissions) whose service worker proxies `BrowserExtension.getTabs()`/`getContent()` calls through `chrome.runtime.connectNative`. `browser/native-host.mjs` is the native-messaging binary Chrome launches: it translates Chrome's length-prefixed framing into the newline-delimited JSON that `xcast-desktop`'s `browser_bridge.rs` Unix socket expects. Install via `cargo run -p xcast-desktop -- browser-install`.

## Security model (read before touching extension/browser code)

Extension processes are **untrusted** — AGENTS.md calls this out explicitly, and the actual boundary is narrower than "sandboxed" suggests:

- The `sandbox-exec` seatbelt profile is deliberately broad on reads (`allow file-read*`) and only restricts writes to the extension's storage subpath — it denies network, but **read isolation is enforced by Node's `--permission --allow-fs-read=...` flags, not the OS sandbox**. Don't describe the seatbelt alone as the isolation boundary.
- Node's permission model also denies `child_process` and native addons — that's what stops an extension from shelling out, not the seatbelt.
- The browser bridge has exactly one active connection and **no per-extension permission prompt**: any registered extension can read tab content while the bridge is connected. This is a known, documented privacy gap, not an oversight to silently "fix" by changing scope — see `docs/compatibility.md`.
- Everything that fetches a remote URL (`remote_image.rs`, the sync/SaaS HTTP clients, the server's AI proxy) independently re-validates scheme/host and, for images, resolves DNS and rejects non-public IPs before connecting. If you add a new outbound fetch path, match this pattern rather than trusting a URL string check alone.

## Keeping docs in sync

- `docs/compatibility.md` is an **append-only, dated journal**, not a status table — each entry names the Raycast API worked on, cites the official doc, lists the bridge tests that cover it, and names what's demonstrated in a real isolated macOS window (with a `/tmp/...png` screenshot path) versus what's still missing. When you change Raycast-facing behavior, add an entry in this style rather than editing older entries or just updating code comments.
- `docs/raycast-sdk-research.md` is written in Chinese; it cross-references official Raycast developer docs against current XCast gaps, API area by API area.
- `docs/roadmap.md` is the five-milestone plan (local launcher → extension compatibility → self-hostable service → hosted SaaS → release quality) — useful for judging whether a feature request is in-scope yet.
