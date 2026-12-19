# Windows / Linux desktop preview

XCast now has a separate `xcast-launcher` desktop entry for Windows and Linux.
The existing `xcast-desktop` remains the full macOS client. Both use GPUI, the
same Rust search/storage core, input control, message catalog and colors.
`xcast-launcher` is a cross-platform desktop preview; local features work without
an account, and optional cloud/team/enterprise features connect to `xcast-server`,
while some OS-specific capabilities (such as macOS system text expansion and local
Node/Docker extension execution) remain macOS-only.
An iOS/iPadOS companion exists as the Swift 6 `XCastMobile` package and multi-target
Xcode project under `mobile/ios/` (`XCastMobile.xcodeproj`, targeting iOS 18.0+);
prebuilt signed mobile binaries are not shipped yet.

## Scope

| Capability | macOS `xcast-desktop` | Windows/Linux `xcast-launcher` |
| --- | --- | --- |
| Application search, favorites, usage ranking | Yes | Yes, native application catalogs |
| Command aliases and hotkeys | Preferences | Searchable `Ctrl+K` Action Panel, per-result Alias/Global Shortcut editors; shortcuts on Windows/X11 (Wayland unsupported) |
| Quicklinks, snippets, notes | Yes (`#tags`, checklists, pinned float window, rich `Plain`/`Markdown`/`HTML` snippets, Quicklink Library, active-tab autofill) | Local CRUD, `#tags`, `xcast:browse-tags`, Quicklink Library presets, Quicklink local paths (`~`, Unix, Windows drives) + cross-platform `Open With`, Rich Snippet format toggle, lazy `{clipboard}` expansion (up to 1 MiB, without OS concealed-pasteboard markers) & bounded nested `{snippet}` expansion, Note pin & `[done/total]` badges, plus standalone Pop-Out `"XCast Notes"` GPUI window (`xcast:popout-notes`) |
| Plain snippet JSON import/export | File review/confirmation and unencrypted export | Same shared format; [scope and limits](snippet-json.md) |
| Quicklink JSON import/export | File review/confirmation, literal metadata preservation and unencrypted export | Same shared format; preserves local paths, icons, and cross-platform `Open With` target applications (invalid or missing targets fail visibly on launch); [limits](quicklink-json.md) |
| Calculator | Yes, with history, shared currency, and opt-in online calculator (`=weather`/`=distance`/`=flight`, off by default) | Arithmetic/units/dates, `xcast:calculator-history`, shared `xcast_core::currency` exchange rates, and opt-in `xcast:online-calculator` (`enabled: false` default) |
| English / 简体中文 / 繁體中文 / 日本語 / system | Yes | Yes |
| System/light/dark appearance & themes | Yes (`xcast:themes` presets/editor/JSON) | Yes (`xcast:themes` 4 contrast-safe presets + `custom-theme.json` import/export) |
| Global shortcut | Option+Space, configurable; Hyper Key (`hidutil`) | Ctrl+Alt+Space; Windows and X11 only (Wayland unsupported); `KeepAwakeGuard` |
| Native application icons | Yes | Win32/UWP and Linux icons; initial/favorite fallback |
| Clipboard history, file search, system utilities, windows, backup, Focus | Yes (plus Contacts, Calendar, Screenshots OCR, Camera, Translator, Auto Quit, Scheduled Backups, AX Window Switcher/Layouts) | Opt-in clipboard polling (`xcast:clipboard-history`), `xcast:file-search`, `xcast:system-commands` (including Windows Core Audio COM master-volume via `IMMDeviceEnumerator` / `IAudioEndpointVolume`), confirmed `xcast:run-command`, Translator (`xcast:translate`), Quicklink Library, Win32/X11 Window Switcher/Layouts/21 presets/Restore (honest Wayland fallback), `KeepAwakeGuard`, Auto Quit (`xcast:auto-quit`), Scheduled Backups (`xcast:backup-schedule`), Focus countdown + 5s distraction window minimizer (`xcast:focus`); OS clipboard OCR/image picker and a Windows/Linux system text-expansion daemon remain unsupported |
| Game library discovery (`CORE-18`) | `xcast:games` (Steam, Epic, Heroic, Lutris; unavailable-drive reporting & allow-listed URI launch) | `xcast:games` (Steam, Epic, Heroic, Lutris; unavailable-drive reporting & allow-listed URI launch) |
| Local AI conversations & Workspace | Floating chat window (multimodal text/PDF/image/screen capture, opt-in Browser/Contacts/Voice/`Ext Tools` host tools, Verified Citations, Reviewable Memory, Dictate, `Edit & Resend`, 8-turn queue), Quick AI, commands, BYOK/local/`claude-cli`/`codex-cli` presets, Reasoning/Auto, MCP PKCE OAuth, Agents, Projects, Memory, Skills, Automations, Image Gen | Integrated AI view + standalone Pop-Out `"XCast AI Chat"` GPUI window (`xcast:popout-ai-chat`), multimodal PDF/image attachments, Verified Citations, Reviewable Memory candidates, streaming follow-up queue (`8`), `Edit & Resend`, `WorkspaceContext`, `claude-cli`/`codex-cli` profiles + `xcast:cli-providers`, `xcast:dictate` draft formatter/styles, `xcast:generate-image`, Saved Commands, Agents/Projects/Memory/Skills/MCP OAuth PKCE/Automations — all usable without an account |
| Script commands (`EXT-03`) | `@raycast.*` / `@xcast.*` folder scan & `/usr/bin/sandbox-exec` (Seatbelt) execution | `xcast:scripts` (`SubView::Scripts`, `ScriptDialog`, root `EntryKind::ScriptCommand` launch) with portable process/env/storage isolation, `needsConfirmation`, 1 MiB output cap, timeout/cancel kill, and `inline` refresh |
| Cloud sync, account/team/enterprise, Hosted AI, Extension Store | Yes (13 opt-in E2EE categories via **Sync Categories…**, atomic recovery-key rotation, cloud wipe, local binding reset, Password/OIDC/SAML SSO, Device Sessions, TOTP 2FA, v1/v2 Team Sharing, Audit Logs, Enterprise Admin + IdP metadata import, Hosted Team AI/billing, signed Extension Store + local Node/Docker extension runtime) | Opt-in live Cloud Sync (`xcast:cloud-sync`, 10 synced collections + `xcast:sync-categories` + 60s background sync) with ChaCha20-Poly1305 E2EE, atomic recovery-key rotation & remote wipe; Password, OIDC PKCE & SP-initiated SAML 2.0 browser SSO; Device Sessions (`xcast:sessions`); TOTP 2FA setup/confirm/disable; v1/v2 Team Sharing & Invitations (`xcast:team-sharing`); Enterprise Audit Logs (`xcast:audit-logs`); Enterprise Admin (`xcast:enterprise-admin` including SAML IdP metadata XML import, domains, SCIM tokens, policy & audit prune); fail-closed `xcast:enterprise-policy`; Hosted Team AI & Billing (`xcast:hosted-ai` + `hosted-ai` CLI); read-only Extension Store Catalog & Safety browser (`xcast:extension-store` + `store` CLI flagging disabled versions & suspended packages, usable without signing in). Local Docker/Node extension execution runtime is not yet enabled on `xcast-launcher`; extensions remain untrusted processes (not OS-sandboxed) |
| Phone/tablet (`MOB-01`–`MOB-03`) | Swift 6 `XCastMobile` package & multi-target `mobile/ios/XCastMobile.xcodeproj` (`XCastMobileApp`, `XCastKeyboardExtension`, `XCastShareExtension`, `XCastWidgetsExtension`; `iOS 18.0+`, live `URLSession` E2EE sync/rotation/wipe, Password/OIDC/SAML SSO, Device Sessions, BYOK/hosted AI & remote HTTPS MCP, `WidgetKit`/`ControlWidget`, `AppIntents`; account-free local use; Simulator tests pass) | Source package & Xcode project live in `mobile/ios/`; no prebuilt signed `.ipa` or physical device TestFlight distribution yet (requires an Apple Developer Team ID) |

Local features and local/BYOK/CLI AI require no account or Docker. AI needs a
user-configured provider; only **Check Models**, **Send to AI** and the equivalent
CLI commands make provider requests. Startup, opening **AI Commands** and opening
its configuration do not. Opt-in cloud sync, team sharing, enterprise admin, and
Hosted Team AI (`xcast:hosted-ai` / `hosted-ai` CLI) connect only when explicitly
configured and signed in. The public Extension Store catalog & safety browser
(`xcast:extension-store` / `store list|safety`) works read-only without signing in
against a configured server URL, but does not execute extensions locally: extensions
remain untrusted processes (not OS-sandboxed), and local Docker/Node extension
runtime execution remains macOS `xcast-desktop`-only. See [local AI setup](local-ai.md).

Snippet date/time placeholders now support quoted locales, day/datetime and
relative offsets. Explicit locales use shared ICU4X formatting; portable defaults
use the UI/message locale, while macOS defaults honor system regional preferences.
Linux tests and isolated GUI checks are recorded in the
[locale evidence](evidence/2026-11-14-r3-date-locale/README.md). Native Windows
validation remains open by user choice after GitHub Actions billing limits.

## Build and run

Use Rust **1.99.1** and build on the target OS. Do not use `cargo build --workspace`
on Windows/Linux: `xcast-desktop` contains macOS-specific integrations.
Keep `--locked`: GPUI 0.2.2 pulls an old `xattr` that needs the compatible
`libc` version recorded in `Cargo.lock` on Linux.

```sh
cargo test --locked -p xcast-core -p xcast-launcher
cargo build --locked --release -p xcast-launcher
cargo run --locked -p xcast-launcher
```

Windows builds need the MSVC C++ toolchain and Windows SDK, including `fxc.exe`.
If GPUI cannot find the shader compiler, set `GPUI_FXC_PATH` to the SDK's
`bin/<version>/x64/fxc.exe`. Use a Windows 10/11 desktop with a working Direct3D
driver; minimum-version and clean-machine compatibility are not yet certified.

Linux builds target a glibc desktop with X11 or Wayland and a working Vulkan
driver. On Debian/Ubuntu install build dependencies:

```sh
sudo apt-get install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig1-dev libudev-dev libssl-dev libegl1-mesa-dev libvulkan-dev \
  clang cmake pkg-config
```

Running needs the corresponding runtime libraries, a Vulkan driver,
`gio` (Debian/Ubuntu: `libglib2.0-bin`) to launch Desktop Entries, and
`xdg-open` (`xdg-utils`) for browser links. Distribution, GPU and compositor
compatibility still need real-machine acceptance. A Docker build cannot prove
that a user's display server, GPU, global shortcuts or IME work.

On Debian 12 ARM64 with Xvfb, Mesa 22.3.6's software Vulkan driver produced a
black window in both this client and GPUI's official minimal example. Updating
Mesa to 25.0.7 fixed the same reproduction, including without a window manager.
Use a current Vulkan driver; a successful build alone does not verify rendering.
The Linux acceptance script requires ImageMagick and rejects blank window content.

The [desktop CI workflow](../.github/workflows/desktop.yml) builds and tests
Windows x86_64 and Ubuntu x86_64, then uploads portable artifact folders.
Workflow configuration alone is not a successful run or a signed release.
Tagged releases use the [release workflow](../.github/workflows/release.yml) to
run these checks, build standalone Apple Silicon/Intel macOS apps, and publish
versioned archives plus SHA-256 checksums. See the [0.1.0 release notes](releases/0.1.0.md)
for package contents, signing status and acceptance limits.
After downloading an artifact, extract it before running the app. On Linux,
restore executable permission with `chmod +x xcast-launcher install.sh`.

The Windows folder includes `install.ps1`: run it in PowerShell to copy the
executable into `%LOCALAPPDATA%\Programs\XCast` and create a per-user Start menu
shortcut. Follow the machine's PowerShell execution policy; no administrator
access is needed. There is no Authenticode signature or automatic updater.
Packages containing CLDR quarter data include `CLDR-QUARTER-LICENSE.txt`; keep it
beside the installer. Installation retains the notice in the program folder.
The installer stages the new executable and then replaces the old file; failed
copying or refused replacement retains the previous executable. It does not
stop a running app. Shortcut creation is separate from binary replacement.
The [Windows recovery regression](evidence/2026-11-14-r1-foundations/windows-installer.md)
is configured in CI but awaits native execution for this change.

The Linux folder includes `install.sh`: run `sh install.sh` (requires Python 3)
to install into `~/.local/bin` and the XDG application/icon directories. This
does not need root. Uninstall by deleting the installed binary, desktop entry
and icon; user data is retained. Windows uninstall likewise removes the installed
program folder and Start menu shortcut, keeping user data.
Packages containing CLDR quarter data also require `CLDR-QUARTER-LICENSE.txt`
beside the installer; installation retains it in `$XDG_DATA_HOME/xcast/licenses`
(normally `~/.local/share/xcast/licenses`).

Linux upgrades stage package files and replace the executable last. Missing or
invalid package files and failed executable replacement preserve the previous
executable. Replacement also works while it is running. The installed
files are not a single transaction: a late failure can leave newer notice/icon/desktop
metadata alongside the old executable. No automatic rollback or updater is implied.

## Search and controls

Empty search shows all indexed applications and saved local items. Search
retains the shared pinyin, token, Unicode and typo ranking. Application scans run
in the background at startup, every 60 seconds, and on **Refresh**.
Background scans preserve the selected result by ID through reordering. If it
disappears, selection falls back to the nearest valid row; a new query starts at
the first result.

Windows uses `Get-StartApps` for registered Win32/UWP applications plus shortcuts
in user/system Start menu Programs folders. Portable programs that have no
registered application or Start menu shortcut are outside the catalog.
PowerShell catalog errors are displayed and shortcuts remain the fallback.
Native `ShellExecuteW` opens the selected application without passing it through
`cmd.exe`.

Linux scans the user/system XDG `applications` directories, honors desktop IDs,
user overrides, `Hidden`, `NoDisplay`, desktop visibility and `TryExec`, and uses
localized names. These are launchable application entries, not every package
or executable on disk. GIO handles `Exec` field codes without a shell parser in
XCast. Directory symlinks are skipped; file symlinks such as Flatpak exports are
read. Scans are limited to 16 directory levels and 20,000 catalog entries.

Native icons load in background batches of 16 and never delay application search
or launch. Windows extracts Win32 executable/shortcut icons through PowerShell
at their native System.Drawing size (typically 32 px) and selects local UWP
`Square44x44Logo` assets nearest to 64 px. Linux resolves absolute `Icon=` paths
and names through hicolor and `/usr/share/pixmaps`. PNG, SVG and ICO files up to
2 MiB are accepted; unsupported or failed icons retain the initial/favorite
marker. The profile-local `icons` cache keys source identity, size and mtime so
changed icons receive a new path. XPM, desktop-specific theme inheritance and
every installed-UWP packaging variation are not universally supported.

| Shortcut | Action |
| --- | --- |
| Ctrl+Alt+Space | Toggle the running app window visible/hidden on Windows/X11 (and macOS preview) |
| Up / Down / Enter | Select / open or copy (macOS also supports `Ctrl+N` / `Ctrl+P` in lists, Emoji grid, and Action Panel without conflicting with `Cmd+N`) |
| Ctrl+Enter / Cmd+Enter | Run secondary action (`Reveal` in File Search/Games, `Pin` in Clipboard History, `Copy Publisher` in Extension Store), or save open forms / send Hosted AI |
| Tab in Root Search | When query is non-empty, open local AI pre-filled with the query (no auto-send) |
| Tab in a form | Switch title/content or argument field focus |
| Ctrl+, / Cmd+, | Open Preferences (`SubView::Preferences` / `xcast:settings`, or click `XCast` in the bottom Action Bar) |
| Ctrl+L / Ctrl+S / Ctrl+N | Create link / snippet / note |
| Ctrl+E / Ctrl+D / Ctrl+F | Edit / request deletion / toggle favorite |
| Ctrl+Shift+A / Ctrl+Shift+H | Edit the selected result's alias / global shortcut |
| Ctrl+Shift+C / Ctrl+R | Copy path or URI / refresh catalog, games, cloud views, or store |
| Escape | Close Action Panel or modal (Cloud sub-modes step back to Overview), leave AI/subview, clear non-empty root query, or hide (macOS) / minimize |
| Ctrl+K / Cmd+K | Open or close the searchable Action Panel (with direct action shortcut execution across Root Search, Emoji Picker, and all SubViews) |
| Ctrl+Shift+L | Cycle system, English, 简体中文, 繁體中文, 日本語 |
| Ctrl+T | Cycle system, dark, light appearance |
| Ctrl+Q | Quit |

Language and appearance remain accessible from the header buttons and the searchable **Preferences** subview (`Ctrl+,` / `XCast` Action Bar pill), alongside a streamlined root Action Bar (`[Primary Action ↵] | [Actions Ctrl+K]`). Forms preserve local changes
after validation failure, and deletion requires confirmation naming the item.
Escape/Cancel discards the open form. Snippets copy text; `xcast-launcher` does not paste into another application or
run a Windows/Linux system text-expansion daemon. Snippet copies evaluate original
`{date}`, `{time}`, `{uuid}` and lazy `{clipboard}` tokens and prompt for named
arguments; repeated names share one input. Date/time use local `yyyy-MM-dd` /
`HH:mm:ss` formats (or explicit ICU4X locales). Argument values and defaults remain
literal, saved templates are unchanged, and ordinary empty/large plain copies remain
supported. Tab/Shift-Tab switches argument fields; Return or Ctrl/Cmd-Return copies,
Escape cancels. Rendering errors retain the form and leave the clipboard unchanged.
`{clipboard}` placeholders read the clipboard lazily only when referenced in a
template, rejecting empty or `> 1 MiB` clipboard text before substitution; cross-platform
GPUI clipboard reads on Windows/Linux do not inspect OS concealed/transient pasteboard
markers. A `{clipboard}` string inserted as an argument/default remains literal. See
the [per-workflow matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14)
and [portable-copy evidence](evidence/2026-11-14-r3-portable-snippet-copy/README.md)
for verification and remaining platform gates. Quicklinks support HTTP(S) URLs,
local filesystem paths (`~` home expansion, Unix `/...`, Windows `C:\...` / `C:/...`,
rejecting NUL/control characters, `file://`, and leading `-`), cross-platform
`Open With` target applications, and prepared leaf snippet references collecting
child arguments in the same three-input form. Child content renders before reference
modifiers and whole-value URL encoding; root supported date/time/UUID/clipboard
context is encoded as well. Save-time probes read no context and do not require
referenced names to exist; execution validates the snapshot and final target. See
[field-reference evidence](evidence/2026-11-14-r3-field-references/README.md).
Application, local-path and browser launches run off the GUI thread and show errors.
Select a non-calculator result and choose **Alias** to set its search alias.
Save with Ctrl+Enter; save an empty field to remove the alias. Duplicate aliases
are rejected without losing the draft or changing an existing command hotkey.
Choose **Global Shortcut** to set or clear a command shortcut with the same
save/cancel controls. Conflicts with the launcher or another command are
rejected; OS registration and persistence failures are shown. Saved shortcuts
restore at startup and run their command by stable ID. An open editor or AI
session is preserved and blocks command dispatch until closed. Deleting a local
quicklink, snippet or note releases its alias and shortcut; unavailable apps
retain their preferences. Linux X11 automation covers modified letter shortcuts
including deletion/reuse/restart; native Windows and function keys remain
unverified.

Set `XCAST_HOTKEY` before launch to replace the default shortcut, for example
`ctrl+shift+Space`. Registration conflicts are shown in the footer. Wayland
global shortcuts are not implemented: launch from the desktop menu or use the
compositor's window switcher.

### Lifecycle, close to background, tray and login autostart

By default, closing the `xcast-launcher` window hides/minimizes it to the
background (`close_to_background: true` in `lifecycle.json`) so single-instance
activation, global hotkeys (Windows/X11) and tray activation keep running; use
**Quit XCast** (`Ctrl+Q` / Action Panel) or toggle **Quit When Window Closes**
to exit on window close. When the main launcher window becomes inactive, it
also automatically hides (macOS) or minimizes (Windows/Linux) while keeping open
Notes/AI Chat popout windows and active file dialogs intact. An optional system
tray icon uses `StatusNotifierItem`
(with a 2-second bounded fallback when no desktop tray watcher is available) on
Linux and `Shell_NotifyIconW` (`Show XCast` / `Quit XCast`) on Windows.

**Enable Start at Login** in the Action Panel (or the `lifecycle` CLI) installs
or removes a per-user autostart entry:
- Linux: `$XDG_CONFIG_HOME/autostart/cc.corrin.xcast.desktop` (`~/.config/autostart` fallback)
- Windows: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\XCast.lnk`
- macOS: `~/Library/LaunchAgents/cc.corrin.xcast.launcher.plist`

```sh
cargo run --locked -p xcast-launcher -- lifecycle status
cargo run --locked -p xcast-launcher -- lifecycle background-close on|off
cargo run --locked -p xcast-launcher -- lifecycle autostart on|off
```

Live Linux desktop tray/autostart acceptance and native Windows runtime/CI
verification remain open.

## Single-instance activation

The GUI has one primary process per data directory. Starting another process
with the same `XCAST_DATA_DIR` activates the existing window instead of opening
another one. The second process exits successfully only after the primary accepts
the activation request. If delivery fails, it reports an error and exits nonzero;
it never responds by opening a second window. Separate data directories are
independent profiles and can run concurrently. `--list-apps` is a diagnostic
command and does not claim or activate the GUI instance.

Activation preserves the current query, selection and unsaved form contents.
Root search refocuses its input; an open form keeps focus in its current title or
body field. Forwarded activation and the global shortcut use this same path.

Linux always uses a per-profile `flock` on `instance.lock` and a mode-0600
`instance.sock` as the authoritative local claim and fallback channel. When a
session bus is available, D-Bus `org.freedesktop.Application` activation is
preferred. Primary D-Bus connection, service setup and name acquisition are also
bounded by the activation deadline; setup failure or timeout leaves the local
lock/socket primary usable instead of blocking GUI startup. Windows uses a
per-profile `Local\` named mutex and a current-user-only named pipe.

Secondary activation, including one claim/delivery retry, has a three-second
overall deadline. Individual local socket/pipe reads and writes are capped at two
seconds. The channel carries only a bounded activation request, not queries,
form contents or credentials. Normal shutdown releases the claim and listener;
a later launch can become primary.

See [single-instance evidence](evidence/2026-11-13-single-instance-activation/README.md)
for the actual X11/D-Bus and Windows CI checks. Those checks do not establish
real Windows desktop focus, Wayland compositor activation, physical keyboard/IME
or assistive-technology acceptance. Wayland window raising remains dependent on
compositor support for xdg-activation.

## Data

| OS | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/XCast` (unchanged) |
| Windows | `%LOCALAPPDATA%\XCast` (`APPDATA` fallback) |
| Linux | `$XDG_DATA_HOME/xcast` or `~/.local/share/xcast` |

The directory holds `xcast.sqlite`, `language.json`, `appearance.json`,
`lifecycle.json`, optional `cloud.json` / `sync-categories.json` /
`sync-extended-state.json` / `enterprise-policy-cache.json`, optional
`ai-provider.json` / encrypted AI history and platform-protected secret files,
and the profile-local `icons` cache. Saved AI keys, cloud sessions, and E2EE
recovery keys use macOS Keychain on macOS, per-user Windows DPAPI
(`CryptProtectData` / `CryptUnprotectData`) on Windows, and Freedesktop Secret
Service via `secret-tool` on Linux (automatically falling back to mode-`0o600`
`O_NOFOLLOW` files on headless sessions without a desktop keyring daemon).
`XCAST_DATA_DIR` overrides it for an isolated profile, including tests.
Opt-in cross-device synchronization uses `xcast:cloud-sync` (or the `cloud`,
`login`, `sso-login`, `saml-login`, `sync`, `encryption`, `sessions`, `2fa`,
`sharing`, `enterprise`, `hosted-ai`, and `store` CLI subcommands) with
ChaCha20-Poly1305 E2EE; `xcast-launcher` does not automatically migrate raw
SQLite files across machines. It shares the existing SQLite schema. Do not copy
a live database: quit XCast first or use a proper SQLite backup, including
outstanding WAL changes.

For catalog diagnostics without opening a window:

```sh
cargo run --locked -p xcast-launcher -- --list-apps
```

This prints application titles and local paths; review it before sharing.
Raw OS errors and application names are not translated.

## Acceptance boundary

See the [desktop preview evidence](evidence/2026-11-12-cross-platform/README.md),
[single-instance evidence](evidence/2026-11-13-single-instance-activation/README.md)
and [local AI evidence](evidence/2026-11-13-cross-platform-ai/README.md) for actual
checks. AI acceptance uses only an owned loopback stub, never a real provider.
Windows/Linux preview packages remain unsigned and unnotarized (no Authenticode
signature or automatic updater). Remaining feature and verification boundaries:

- No Windows/Linux system text-expansion daemon or OS concealed-pasteboard marker check.
- No Wayland global shortcuts (Wayland window raising remains compositor-dependent).
- No local Node/Docker extension execution runtime in `xcast-launcher` (`xcast:extension-store`
  is read-only catalog & safety inspection; extension workers, scripts, and MCP servers
  remain untrusted processes and are not OS-sandboxed).
- Portable pure-Rust features added in `xcast-launcher`: `Create Daily Note`
  (`xcast:create-daily-note`), `Wrapped 2026` (`xcast:wrapped-2026` with clipboard
  summary + deterministic SVG/PNG export), `Import MCP Servers`
  (`xcast:import-mcp-servers`), Notes checklist `Auto-Sort Tasks` & `↑`/`↓`
  reordering, Unicode-case-insensitive calculator history search, and inherited
  `xcast-core` calculator (crypto/travel-time/space-separated sums/Chinese dates)
  plus dynamic system proxy for trusted AI provider calls. macOS-only native
  integrations (Screen Awareness AX/`screencapture`, Apple Contacts/Calendar/Speech,
  Spaces `CanJoinAllSpaces`) remain exclusive to `xcast-desktop`.
- Windows/Linux CI checks compilation and automated logic; native GPU, physical
  keyboard/IME, screen reader, multi-monitor, Windows Core Audio hardware, live Linux
  desktop `secret-tool`/tray/autostart, packaged installation on a clean system,
  physical iOS device/TestFlight signing, and live external IdP/SCIM fleet acceptance
  remain uncertified here.
