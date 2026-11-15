# Windows / Linux desktop preview

XCast now has a separate `xcast-launcher` desktop entry for Windows and Linux.
The existing `xcast-desktop` remains the full macOS client. Both use GPUI, the
same Rust search/storage core, input control, message catalog and colors.
This is a local desktop preview; it does not yet match every macOS feature.
Mobile and tablet clients follow the desktop work and are not implemented.

## Scope

| Capability | macOS `xcast-desktop` | Windows/Linux `xcast-launcher` |
| --- | --- | --- |
| Application search, favorites, usage ranking | Yes | Yes, native application catalogs |
| Command aliases and hotkeys | Preferences | Per-result Alias/Global Shortcut editors; shortcuts on Windows/X11 |
| Quicklinks, snippets, notes | Yes | Local create/edit/delete; browser launch or clipboard copy |
| Plain snippet JSON import/export | File review/confirmation and unencrypted export | Same shared format; [scope and limits](snippet-json.md) |
| Quicklink JSON import/export | File review/confirmation, literal metadata preservation and unencrypted export | Same shared format; imported preferred applications fail visibly on launch; [limits](quicklink-json.md) |
| Calculator | Yes, with history | Results and copy; no history screen |
| English / 简体中文 / 繁體中文 / 日本語 / system | Yes | Yes |
| System/light/dark appearance | Yes | Yes |
| Global shortcut | Option+Space, configurable | Ctrl+Alt+Space; Windows and X11 only |
| Native application icons | Yes | Win32/UWP and Linux icons; initial/favorite fallback |
| Clipboard history, text expansion, file indexing | Yes | Not connected |
| Local AI conversations | Templates, selected-text input, streaming, history, attachments and bounded tools | OpenAI/Anthropic streaming, history, attachments and bounded tools; no templates or selected-text capture |
| Private sync, Docker extensions, account/team screens | Yes | Not connected |
| Phone/tablet | No | Deferred |

Local features require no account or Docker. AI needs a user-configured provider;
only **Check Models**, **Send to AI** and the equivalent CLI commands make provider
requests. Startup, opening **AI Commands** and opening its configuration do not.
Existing Docker services remain available separately; their existence does not
imply that the new desktop entry can use them yet. See [local AI setup](local-ai.md).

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
versioned archives plus SHA-256 checksums. See the [0.0.1 release notes](releases/0.0.1.md)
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
| Ctrl+Alt+Space | Activate the running app on Windows/X11 |
| Up / Down / Enter | Select / open or copy |
| Ctrl+L / Ctrl+S / Ctrl+N | Create link / snippet / note |
| Ctrl+E / Ctrl+D / Ctrl+F | Edit / request deletion / toggle favorite |
| Ctrl+Shift+A / Ctrl+Shift+H | Edit the selected result's alias / global shortcut |
| Ctrl+Enter / Escape | Save form or send AI input / cancel, leave AI, clear query, or minimize |
| Tab in a form | Switch title/content focus |
| Ctrl+R | Refresh applications |
| Ctrl+Shift+L | Cycle system, English, 简体中文, 繁體中文, 日本語 |
| Ctrl+T | Cycle system, dark, light appearance |
| Ctrl+Q | Quit |

Language and appearance also have visible buttons. Forms preserve local changes
after validation failure, and deletion requires confirmation naming the item.
Escape/Cancel discards the open form. Snippets copy text; they do not paste into
another application or perform text expansion. Snippet copies evaluate original
`{date}`, `{time}` and `{uuid}` tokens and prompt for named arguments; repeated
names share one input. Date/time use local `yyyy-MM-dd` / `HH:mm:ss` formats.
Argument values and defaults remain literal, saved templates are unchanged,
and ordinary empty/large plain copies remain supported. Tab/Shift-Tab switches
argument fields; Return or Ctrl/Cmd-Return copies, Escape cancels. Rendering
errors retain the form and leave the clipboard unchanged.
Original `{clipboard}` tokens report an unsupported-context error before copy:
the preview lacks native privacy-marker/change checks. A `{clipboard}` string
inserted as an argument/default remains literal. See the
[per-workflow matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14)
and [portable-copy evidence](evidence/2026-11-14-r3-portable-snippet-copy/README.md)
for verification and remaining platform gates. Quicklinks now use prepared leaf
snippet references and collect child arguments in the same three-input form.
Child content renders before reference modifiers and whole-value URL encoding;
root supported date/time/UUID context is encoded as well. Clipboard placeholders
retain the unsupported-context boundary above. Save-time probes read no context
and do not require referenced names to exist; execution validates the snapshot
and final target. See [field-reference evidence](evidence/2026-11-14-r3-field-references/README.md).
Quicklinks accept HTTP(S) URLs only. Application/browser launches run off the GUI thread and show errors.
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
compositor's window switcher. Closing the window quits this preview; tray and
autostart integration are not implemented.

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

The directory holds `xcast.sqlite`, `language.json`, `appearance.json`, optional
`ai-provider.json`/encrypted AI history and its platform-protected key, and the
profile-local `icons` cache.
`XCAST_DATA_DIR` overrides it for an isolated profile, including tests. The new
entry does not automatically migrate files across machines and does not sync.
It shares the existing SQLite schema. Do not copy a live database: quit XCast
first or use a proper SQLite backup, including outstanding WAL changes.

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
Windows/Linux CI checks compilation and automated logic;
native GPU, physical keyboard/IME, screen reader, multi-monitor, packaged
installation on a clean system and long-running acceptance remain separate work. Phone/tablet UI,
cross-device sync and desktop feature parity remain follow-up implementation.
