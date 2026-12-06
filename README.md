<p align="center">
  <img src="packaging/macos/AppIcon.png" alt="XCast" width="112" height="112">
</p>

# XCast

[English](README.md) · [简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md)

A local-first macOS launcher built with Rust and GPUI, with optional Docker services and an independent extension SDK.

XCast is under active development. Raycast is an experience reference; full Raycast parity and compatibility with its extensions are not promised. Local launcher features work without an account. The current target is local Mac use and self-hosted ecosystem rehearsal, with public hosting deferred.

## Interface overview

Design previews generated with Stitch for the macOS client (visual overview; actual screens and labels vary with local configuration and language).

![XCast Main Launcher — root search, calculator, and action panel](.stitch/designs/main-launcher.png)

| Clipboard History | Floating AI Chat |
| --- | --- |
| ![XCast Clipboard History](.stitch/designs/clipboard-history.png) | ![XCast Floating AI Chat](.stitch/designs/floating-ai-chat.png) |

| Settings — General | Settings — Extensions |
| --- | --- |
| ![XCast Settings - General](.stitch/designs/settings-general.png) | ![XCast Settings - Extensions](.stitch/designs/settings-extensions.png) |

| Settings — AI | Settings — Advanced |
| --- | --- |
| ![XCast Settings - AI](.stitch/designs/settings-ai.png) | ![XCast Settings - Advanced](.stitch/designs/settings-advanced.png) |

## Windows and Linux desktop preview

A new `xcast-launcher` entry provides local application search/launch, favorites,
Quicklinks, Snippets, Notes and calculator results on Windows/Linux. It shares
the Rust core, four interface languages and light/dark appearance with macOS.
Windows/X11 use Ctrl+Alt+Space; Wayland global activation is pending.

```sh
cargo run --locked -p xcast-launcher
```

Build this package on its target OS. See [platform setup, portable packages and
feature boundaries](docs/cross-platform.md). The feature table below describes
the full **macOS** client: AI, sync, Docker extensions, clipboard history and
system integrations are not connected to the preview yet. Phone/tablet clients
follow Windows/Linux and are not implemented. CI artifacts are development
builds, not signed releases or evidence of real-device acceptance.

## Features

| Area | Current capabilities |
| --- | --- |
| Launcher | Application search, favorites, recent usage, aliases, configurable shortcuts, pinyin and typo matching |
| Local tools | Quicklinks, snippets, clipboard history, text expansion, calculator and calculation history, Spotlight file search |
| Interface | Native search and action panels, light/dark appearance, three window sizes, four interface languages |
| AI | Your configured OpenAI Chat Completions or Anthropic Messages service; streaming, conversations, explicit text attachments and optional bounded tools |
| Extensions | Independent `@xcast/sdk`, React List/Grid/Detail/Form views, Docker runtimes and host capability authorization |
| Optional sync | Quicklinks, snippets, notes, favorites and aliases; opt-in background sync and private-sync E2EE |
| Local ecosystem | Docker API, PostgreSQL, OCI distribution, developer/reviewer console, reports, safety controls and a local npm registry |

See [verified behavior and boundaries](docs/compatibility.md) and [remaining work](docs/remaining-tasks.md).

## Quick start

Run the following from the repository root. Building requires **macOS 14+**, the **Rust 1.99.1** toolchain pinned in `rust-toolchain.toml`, **Xcode Command Line Tools**, and **Node.js 22.15+** for the extension bridge. Docker is only needed for container extensions and self-hosted services.

```sh
cargo run -p xcast-desktop
```

For a local optimized app bundle with Node, the bridge and native helpers included:

```sh
scripts/bundle-macos.sh --release --standalone
open target/release/bundle/XCast.app
```

The bundle uses ad-hoc signing by default and needs no paid Apple Developer membership. It is **not notarized**; macOS may require approval to open it. The build targets the current architecture. See [packaging and release modes](docs/macos-release.md) for portable Node paths and production signing.

### Everyday use

| Shortcut | Action |
| --- | --- |
| Option + Space | Show/focus XCast while it is running; configurable in settings |
| ⌘K | Open actions for the selected result |
| ⌘L / ⌘S | Create a Quicklink / Snippet |
| ⌘E / ⌘D | Edit / delete the selected supported item |
| Return / Escape | Run or confirm / return to the previous page |

Empty search shows favorites, suggestions, commands and every indexed application. XCast scans `/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications` and `~/Applications`, including nested folders. It skips app bundle contents and directory symlinks; apps elsewhere on disk are outside this scan.

Search **Clipboard History**, **Text Expansion**, **File Search** or **Calculator History** to open the local tools. Clipboard capture and text expansion start disabled; enable them and grant the relevant macOS permissions when needed.

### Interface language

**XCast Settings → General → Language** offers **English**, **简体中文**, **繁體中文**, **日本語** and **Follow System**. The selection persists locally and applies to host screens, built-in commands and host authorization prompts. Application names, user content, extension-authored text and raw diagnostics may retain their original language.

These four README versions cover the same setup and boundaries. Linked technical guides retain their existing languages.

## Configure your AI service

Local **AI Commands** need no XCast account. Search **AI Commands → Open AI Configuration** and fill in `~/Library/Application Support/XCast/ai-provider.json`:

```json
{
  "protocol": "openai",
  "base_url": "",
  "model": "",
  "api_key": ""
}
```

Use `openai` for Chat Completions or `anthropic` for Messages. Set `base_url` to your API root, for example `https://your-gateway.example/v1`; XCast appends `/chat/completions` or `/messages`. Leave provider credentials out of Git and Docker configuration. Keep the file private:

```sh
chmod 600 "$HOME/Library/Application Support/XCast/ai-provider.json"
```

There is no default provider or model, and opening the app or configuration does not probe an AI service. Requests occur when you send a prompt or explicitly check models. The configured provider receives submitted content. Text attachments require explicit selection; optional tools are limited to calculation and searching the shared attachments. Local conversation history is encrypted with a separate Keychain key. This is separate from team/server AI and private-sync E2EE. See [configuration, limits and CLI](docs/local-ai.md).

## Optional Docker services

Start the local API, PostgreSQL and OCI registry and connect the desktop app:

```sh
python3 scripts/local-cloud.py --connect
```

Restart XCast or review **Settings → Cloud Services**. The helper preserves existing secrets and data volumes; connecting does not enable background sync. Accounts are needed for sync, team and publishing features, while local tools remain account-free.

The operator console defaults to <http://127.0.0.1:8787/store>; use the actual Compose mapping if you change ports. To create local demonstration accounts and rehearse publishing, review, reporting, withdrawal and safety controls:

```sh
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py status
python3 scripts/local-operations.py rehearse
```

Demo credentials are stored locally in `secrets/local-operations.json`; do not share or commit them. See [self-hosting](docs/self-hosting.md), [local operations](docs/local-ecosystem.md) and [operator handbook](docs/ecosystem-operations.md). Public deployment requires its own TLS, backups and ongoing operations.

## Develop extensions

Create an independent XCast extension:

```sh
node scripts/create-extension.mjs my-tools
```

Follow the generated instructions to build its Docker image and connect it through **Docker Extensions**. Start with [GitHub Repository Search](extensions/examples/github-search/README.md) for a practical example.

For a local npm publication and installation loop:

```sh
python3 scripts/local-npm.py
```

This uses local Verdaccio, normally at `http://127.0.0.1:4873`. To scaffold a new extension with a pinned SDK dependency, pass `--registry http://127.0.0.1:4873` to the scaffold command instead. The SDK has **not been published to public npm**. See [SDK documentation](extensions/sdk/README.md) and [Docker runtime and permissions](docs/docker-extensions.md).

Treat extension code as untrusted. Host actions require declared capabilities and authorization, but SDK checks do not sandbox the extension's container filesystem or network. Store withdrawal stops distribution; signed safety controls can block managed execution, but cannot erase previously downloaded code or prevent manual execution outside XCast. Offline Store execution can use a valid safety snapshot for up to 24 hours. See [ecosystem safety boundaries](docs/ecosystem-operations.md).

## Data and current limits

- Local data defaults to `~/Library/Application Support/XCast/`; `XCAST_DATA_DIR` selects a separate development directory. Back up the SQLite database before experiments or migrations.
- Account sessions and encryption keys use macOS Keychain. The local AI configuration file holds the provider key and requires mode `0600`.
- Private-sync E2EE does not encrypt local SQLite, team sharing or AI requests. AI history uses separate local encryption. Background sync is opt-in.
- Physical keyboard/IME, human VoiceOver, clean-Mac acceptance and notarization remain deferred. Synthetic performance and local acceptance do not establish performance on every Mac or full Raycast parity.
- Public SDK publication, external developer adoption and sustained public operations remain future work.

## Documentation

| Topic | Guide |
| --- | --- |
| Current scope and roadmap | [Compatibility](docs/compatibility.md) · [Remaining work](docs/remaining-tasks.md) · [Roadmap](docs/roadmap.md) |
| Local services and sync | [Self-hosting](docs/self-hosting.md) |
| AI provider and tools | [Local AI](docs/local-ai.md) |
| Extension authoring | [SDK](extensions/sdk/README.md) · [Docker extensions](docs/docker-extensions.md) · [Script Commands](docs/script-commands.md) |
| Publishing and operations | [Registry](docs/extension-registry.md) · [Operations](docs/ecosystem-operations.md) · [Local npm](docs/local-ecosystem.md) |
| Local tools | [Clipboard](docs/clipboard-history.md) · [Text expansion](docs/text-expansion.md) |
| macOS integration | [Packaging](docs/macos-release.md) · [Updates](docs/automatic-updates.md) · [Accessibility](docs/accessibility.md) |
| Verification | [Acceptance evidence](docs/evidence/README.md) |

## Development checks

```sh
cargo test --workspace
cargo build --workspace
npm ci --prefix extensions/bridge
npm test --prefix extensions/bridge
npm test --prefix extensions/runtime
```

## License

[Apache-2.0](LICENSE). Third-party extensions and bundled dependencies retain their own licenses.
