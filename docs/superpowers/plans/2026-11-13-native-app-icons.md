# Native Application Icons Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Render local native application icons in the Windows/Linux launcher while preserving immediate search, isolated profiles, and initial-marker fallback.

**Architecture:** Catalog entries carry a side-channel `entry.id → icon source` map. A non-GUI `icons` module validates and caches PNG/SVG/ICO files, resolves Linux hicolor/pixmaps sources, and batches Windows PowerShell Win32/UWP resolution. GPUI schedules 16-source batches in the background and applies results by catalog generation without touching launcher input state.

**Tech Stack:** Rust 1.99.1, existing `serde_json`/`uuid`/GPUI 0.2.2, Windows PowerShell 5.1 + System.Drawing + AppxManifest XML, XDG hicolor/pixmaps, Python 3, Xvfb, xdotool, ImageMagick.

## Global Constraints

- Win32 and UWP sources are in scope; every failure retains the existing initial/favorite marker.
- No `Entry`/SQLite schema change, no network icon download, and no launch/search dependency on icon completion.
- Cache is under the current `XCAST_DATA_DIR`; different profiles never share it.
- Accept only regular PNG/SVG/ICO files of at most 2 MiB; validate extension and signature before GPUI.
- Process at most 16 sources per background batch; PowerShell retains an 8-second process deadline and 4 MiB output cap.
- Win32 extraction stores the native System.Drawing result (typically 32 px), rendered at 32 px without forced upscaling. UWP selects the variant nearest 64 px.
- Icon application never resets query, selection, focus, form, single-instance, or global-hotkey state.
- Routine icon failures stay out of the footer; real catalog errors retain the existing warning channel.
- Use `--locked`; do not run workspace-wide formatting. Update compatibility and evidence with actual limits.

---

## File Structure

- Create `crates/xcast-launcher/src/hash.rs`: shared FNV-1a 64-bit helper for profile and icon-cache names.
- Create `crates/xcast-launcher/src/icons.rs`: validation, cache keys/writes, Linux resolution, Windows batch parsing/extraction, UWP variant selection.
- Modify `crates/xcast-launcher/src/catalog.rs`: expose icon sources from Desktop Entries and Windows application targets.
- Modify `crates/xcast-launcher/src/instance/mod.rs`: reuse the shared hash helper without changing instance behavior.
- Modify `crates/xcast-launcher/src/lib.rs`: export `icons` and register the shared hash module.
- Modify `crates/xcast-launcher/src/main.rs`: generation-safe asynchronous icon coordinator and 32 px image rendering.
- Modify `scripts/acceptance/cross-platform-linux.py`: known-color native icon acceptance in the existing real-window flow.
- Modify `docs/cross-platform.md`, `docs/compatibility.md`, `docs/remaining-tasks.md`: actual icon support and limits.
- Create `docs/evidence/2026-11-13-native-app-icons/README.md`: final commands, test counts, CI links, and remaining native acceptance limits.

### Task 1: Catalog sources, validation, cache, and Linux resolution

**Files:**
- Create: `crates/xcast-launcher/src/hash.rs`
- Create: `crates/xcast-launcher/src/icons.rs`
- Modify: `crates/xcast-launcher/src/catalog.rs`
- Modify: `crates/xcast-launcher/src/instance/mod.rs`
- Modify: `crates/xcast-launcher/src/lib.rs`

**Interfaces:**
- Produces:
  - `Catalog { entries, warnings, icons: HashMap<String, String> }`
  - `pub fn validate_icon_file(path: &Path) -> Result<PathBuf>`
  - `pub fn resolve_linux_icon(roots: &[PathBuf], source: &str) -> Option<PathBuf>`
  - `pub fn cache_icon_file(source: &Path, cache_dir: &Path) -> Result<PathBuf>`
  - `pub(crate) fn fnv1a64(bytes: &[u8]) -> u64`
- Later tasks consume raw source strings and cache paths; no platform state is stored in SQLite.

- [ ] **Step 1: Write failing catalog and icon tests**

Add tests for:

```rust
#[test]
fn linux_entry_preserves_icon_source() {
    let text = "[Desktop Entry]\nName=Fixture\nIcon=fixture-icon\n";
    let parsed = desktop_entry_info(text, "en", "GNOME").unwrap();
    assert_eq!(parsed.name, "Fixture");
    assert_eq!(parsed.icon.as_deref(), Some("fixture-icon"));
}

#[test]
fn validation_rejects_xpm_and_oversized_files() {
    let dir = tempfile::tempdir().unwrap();
    let xpm = dir.path().join("icon.xpm");
    std::fs::write(&xpm, b"/* XPM */").unwrap();
    assert!(validate_icon_file(&xpm).is_err());
    let png = dir.path().join("large.png");
    std::fs::write(&png, vec![0; 2 * 1024 * 1024 + 1]).unwrap();
    assert!(validate_icon_file(&png).is_err());
}
```

Add failing tests for valid PNG/ICO/SVG signatures, absolute Linux paths, hicolor nearest-size/SVG selection, pixmaps, invalid theme names (`../icon`, `a/b`, empty), missing sources, and cache invalidation after a source length/mtime change. Include a Windows catalog test proving `icons[id]` is the existing application target without changing `entries`.

- [ ] **Step 2: Run the focused tests and confirm failure**

```bash
cargo test --locked -p xcast-launcher icons:: catalog:: -- --nocapture
```

Expected: FAIL because `icons`, the catalog map, and `desktop_entry_info` are not implemented.

- [ ] **Step 3: Share FNV-1a and extend catalog metadata**

Create `hash.rs`:

```rust
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
```

Use it from `instance::profile_id` without changing canonicalization or resource names. Add `mod hash;`, `pub mod icons;` to `lib.rs`.

Add `pub icons: HashMap<String, String>` to `Catalog`, defaulting to empty. Replace `desktop_name` with:

```rust
struct DesktopEntryInfo {
    name: String,
    icon: Option<String>,
}

fn desktop_entry_info(text: &str, language: &str, desktop: &str) -> Option<DesktopEntryInfo>;
```

Keep all existing localization/visibility behavior and copy a nonempty trimmed `Icon` value. For Windows, populate each icon source from the entry’s existing target after parsing/deduplication. Do not add icon paths to `Entry`.

- [ ] **Step 4: Implement icon validation and profile cache**

`validate_icon_file` must reject directories, symlinks that do not resolve to a regular file, files over 2 MiB, and extension/signature mismatches. Use PNG’s eight-byte signature and ICO’s `00 00 01 00`; for `.svg`, require `<svg` in the first 4096 bytes after XML/comment whitespace. Return the canonical path.

`cache_icon_file` canonicalizes and validates the source, computes an FNV-1a key over the canonical path bytes, source length, and modification time in nanoseconds, creates `cache_dir` with private permissions, and writes `cache_dir/<hex>.<ext>` through a uniquely named `create_new` temporary file followed by rename. Never write through an existing symlink. Return the validated cache path. A source change must produce a different path because GPUI caches image content by pathname.

- [ ] **Step 5: Implement Linux hicolor/pixmaps resolution**

Reject absolute theme-name handling ambiguity by treating a leading `/` as an explicit path; otherwise require nonempty `[A-Za-z0-9._-]`. Try `.png`, `.svg`, and `.ico`.

The production caller computes roots from `$XDG_DATA_HOME/icons/hicolor`, `~/.icons/hicolor`, `/usr/share/icons/hicolor`, and `/usr/share/pixmaps`, with user roots first. Tests pass explicit roots and never mutate process environment.

For hicolor roots, inspect `<size>/apps/<name>.<ext>` directories. Score scalable SVG as preferred when the bitmap would need upscaling; otherwise select the bitmap whose numeric size is closest to 64, with larger sizes winning exact distance ties. Validate every selected file. Pixmaps lookup is directly `<root>/<name>.<ext>`. Return `None` on any missing/invalid candidate and continue to the next root.

- [ ] **Step 6: Run tests and strict checks**

```bash
cargo test --locked -p xcast-launcher icons:: catalog:: -- --nocapture
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

Expected: PASS on macOS, including the pure Linux/Windows parser tests and unchanged instance tests.

- [ ] **Step 7: Commit the non-GUI icon foundation**

```bash
git add crates/xcast-launcher/src/hash.rs crates/xcast-launcher/src/icons.rs crates/xcast-launcher/src/catalog.rs crates/xcast-launcher/src/instance/mod.rs crates/xcast-launcher/src/lib.rs
git commit -m "feat: resolve and cache native application icons"
```

### Task 2: Windows Win32/UWP background extraction

**Files:**
- Modify: `crates/xcast-launcher/src/icons.rs`
- Modify: `crates/xcast-launcher/src/catalog.rs`

**Interfaces:**
- Consumes: `validate_icon_file`, `cache_icon_file`, and raw Windows target strings from Task 1.
- Produces:
  - `pub fn parse_windows_icon_location(value: &str) -> (String, i32)`
  - `pub fn select_uwp_logo(base: &Path, candidates: &[PathBuf]) -> Option<PathBuf>`
  - Windows-only `pub fn resolve_windows_batch(sources: &[(String, String)], cache_dir: &Path) -> Vec<(String, Option<PathBuf>)>`
- Task 3 calls the Windows batch with at most 16 `(entry.id, target)` pairs.

- [ ] **Step 1: Write failing Windows parser and UWP selection tests**

Cover:

```rust
#[test]
fn icon_location_defaults_to_zero_index() {
    assert_eq!(parse_windows_icon_location(r"C:\Apps\app.exe"), (r"C:\Apps\app.exe".into(), 0));
    assert_eq!(parse_windows_icon_location(r"C:\Apps\app.exe,2"), (r"C:\Apps\app.exe".into(), 2));
}

#[test]
fn uwp_selects_nearest_actual_pixel_size() {
    // Fixture candidates: scale-100 (44 px), scale-150 (66 px),
    // targetsize-44 (44 px), targetsize-64 (64 px).
    // The base Square44x44Logo selects targetsize-64 first; without it,
    // scale-150 wins over scale-100 for the 64 px target.
}
```

Also cover missing extension bases, `ms-resource:` rejection, non-PNG candidates, malformed scale names, and a real `Square44x44Logo` → `Square44x44Logo.scale-150.png` fixture.

- [ ] **Step 2: Run parser tests and confirm failure**

```bash
cargo test --locked -p xcast-launcher icons:: -- --nocapture
```

Expected: FAIL because the two helper functions do not exist.

- [ ] **Step 3: Implement pure Windows/UWP helpers**

`parse_windows_icon_location` splits only a trailing comma followed by a signed 32-bit integer; commas inside ordinary paths remain intact. Trim surrounding whitespace and reject empty paths with an empty result that the caller skips.

`select_uwp_logo` receives the manifest’s extensionless or explicit logo base and a candidate file list. Accept only regular PNG files matching the base stem plus `.scale-N` or `.targetsize-N`. Compute actual pixels as `44 * scale / 100` for scale variants and `N` for target-size variants. Select the closest to 64, prefer target-size on equal distance, then lexicographic path order for determinism. Never follow a candidate outside the package’s assets directory.

- [ ] **Step 4: Implement the bounded PowerShell batch**

Factor the existing catalog PowerShell process runner into a reusable `pub(crate)` helper rather than duplicating timeout/output logic. The icon runner:

1. Writes at most 16 JSON source records to a unique `create_new` file under the profile cache directory, with `0600` on Unix and the current-user profile directory on Windows.
2. Runs `powershell.exe` with `CREATE_NO_WINDOW`, no profile, an eight-second deadline, and a 4 MiB output bound.
3. Uses per-record `try/catch`; malformed or failed records produce no icon and do not hide valid results.
4. Deletes the input JSON on every path.

For `.lnk`, use `WScript.Shell.CreateShortcut` and prefer `IconLocation`, falling back to `TargetPath`. For an existing executable AppID/path, extract directly. `.appref-ms` and unresolved paths return no icon. Extract with `System.Drawing.Icon.ExtractAssociatedIcon`, save the native-size PNG, and emit `{Id, Path}` only after the file exists.

For AppIDs containing `!`, resolve `Get-AppxPackage` by exact `PackageFamilyName`, read `InstallLocation\AppxManifest.xml`, and use XML local-name matching to select the matching Application’s `VisualElements.Square44x44Logo`, falling back to package `Properties/Logo`. Reject `ms-resource:` and emit `{Id, Base, Candidates}` from the local assets directory. Rust then calls `select_uwp_logo` and `cache_icon_file`.

- [ ] **Step 5: Add the real Windows executable extraction test**

Add a Windows-only test that resolves the current test executable through the batch path with an isolated cache directory. Assert:

```rust
let path = result.expect("executable icon");
let bytes = std::fs::read(path).unwrap();
assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
assert!(bytes.len() > 100);
```

The test must not install packages, change shortcuts, or access the network. UWP coverage remains the synthetic manifest/assets fixture.

- [ ] **Step 6: Run checks and Windows CI**

Run locally:

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

After the Task 2 commit in Step 7, push the feature branch under existing authorization and run `desktop.yml`. Expected: Windows tests/clippy/release and Ubuntu regression all PASS. Do not claim real installed-UWP acceptance from the synthetic fixture.

- [ ] **Step 7: Commit Windows extraction**

```bash
git add crates/xcast-launcher/src/icons.rs crates/xcast-launcher/src/catalog.rs
git commit -m "feat: extract Windows application icons"
```

### Task 3: Generation-safe GPUI loading and rendering

**Files:**
- Modify: `crates/xcast-launcher/src/main.rs`
- Modify: `crates/xcast-launcher/src/icons.rs`

**Interfaces:**
- Consumes: catalog `icons`, Linux resolver/cache, and Windows batch from Tasks 1–2.
- Produces:
  - `pub fn resolve_batch(sources: Vec<(String, String)>, roots: &[PathBuf], cache_dir: &Path) -> Vec<(String, Option<PathBuf>)>`
  - GUI fields `icon_sources`, `entry_icons`, `icon_pending`, and `icon_generation`.

- [ ] **Step 1: Add failing coordinator-state tests**

Factor a pure helper and test that a new generation:

```rust
#[test]
fn new_catalog_keeps_hits_and_retries_failures_only_for_current_ids() {
    // Existing map: kept -> Some(icon), failed -> None, removed -> Some(old).
    // Current IDs: kept, failed, new.
    // Result retains kept, removes removed/failed, and leaves new unscheduled.
}
```

Also test that applying an old generation returns false and does not mutate `entry_icons`.

- [ ] **Step 2: Run coordinator tests and confirm failure**

```bash
cargo test --locked -p xcast-launcher icons:: -- --nocapture
```

Expected: FAIL because generation/pruning helpers do not exist.

- [ ] **Step 3: Implement platform-neutral batch resolution**

`resolve_batch` dispatches at most 16 records. On Linux, resolve each source through `resolve_linux_icon` and copy valid results into the profile cache. On Windows, call `resolve_windows_batch`. On other Unix targets, return `None` for unsupported sources without affecting application entries. Convert every individual error into `(id, None)` and log at diagnostic level only.

Implement pure pruning/application helpers with explicit `generation: u64` comparison. Existing `Some` icons for current IDs survive a rescan; `None` entries and removed IDs are dropped so failures can retry.

- [ ] **Step 4: Add Launcher icon state and schedule after scans**

Add:

```rust
icon_sources: HashMap<String, String>,
entry_icons: HashMap<String, Option<PathBuf>>,
icon_pending: HashSet<String>,
icon_generation: u64,
```

Initialize them empty in `Launcher::new`. In the existing `scan()` completion callback, increment `icon_generation`, replace `icon_sources` from `catalog.icons`, prune old entries, and call `request_icons(cx)`. Do not schedule from `refresh()` or per-keystroke handlers.

`request_icons` selects current sources not already resolved or pending, marks them pending, chunks them into 16, and uses `cx.background_executor().spawn(resolve_batch(...))` plus `cx.spawn` to apply each completed batch. Derive `cache_dir` from `default_db_path().parent().join("icons")`. Apply only if the generation matches; remove pending IDs, insert results, and call `cx.notify()`. Never alter input, selected index, editor, activation guard, or hotkey state.

- [ ] **Step 5: Render native images with the existing fallback**

Import `gpui::img`. Extract the existing marker construction into a small `application_marker` helper so it can be reused as GPUI’s explicit decode fallback:

```rust
if let Some(Some(path)) = this.entry_icons.get(&entry.id) {
    let marker_entry = entry.clone();
    row.child(
        img(path.clone())
            .size(px(32.))
            .rounded_md()
            .with_fallback(move || application_marker(&marker_entry).into_any()),
    )
} else {
    row.child(application_marker(entry))
}
```

GPUI 0.2.2’s `with_fallback` is the actual decode-failure mechanism; do not rely on signature validation alone. Keep row dimensions and click/keyboard actions unchanged, and do not create a persistent error loop.

- [ ] **Step 6: Run regression checks**

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Expected: PASS. Existing single-instance tests and activation behavior must remain unchanged.

- [ ] **Step 7: Commit GPUI icon loading**

```bash
git add crates/xcast-launcher/src/main.rs crates/xcast-launcher/src/icons.rs
git commit -m "feat: render native application icons"
```

### Task 4: Real-window icon acceptance

**Files:**
- Modify: `scripts/acceptance/cross-platform-linux.py`

**Interfaces:**
- Consumes: the real rendered launcher from Tasks 1–3.
- Produces: an ImageMagick histogram assertion for a known native icon.

- [ ] **Step 1: Add a failing known-color fixture**

Before starting the launcher, generate a 64×64 pure `#FF00FF` PNG in the isolated fixture directory and add its absolute path as `Icon=` in `xcast-acceptance.desktop`.

After `search("XCastAcceptanceApp")` and before Return, poll the real window:

```python
def icon_pixels():
    run("import", "-window", window[0], str(root / "icon-frame.png"))
    histogram = run("convert", str(root / "icon-frame.png"), "-format", "%c", "histogram:info:-")
    return sum(int(line.split(":", 1)[0]) for line in histogram.splitlines()
               if "#FF00FF" in line.upper())

wait_for(lambda: icon_pixels() >= 400, "Native application icon was not rendered")
```

Optionally assert zero matching pixels before the fixture search to exclude theme collisions. Keep the existing nonblank and launch assertions.

- [ ] **Step 2: Verify the test fails against the pre-icon implementation**

Build and run the Task 3 parent in a separate temporary worktree, leaving the current implementation untouched:

```bash
git worktree add /tmp/xcast-native-icon-red HEAD~1
cargo build --locked --release -p xcast-launcher --manifest-path /tmp/xcast-native-icon-red/Cargo.toml
xvfb-run -a python3 scripts/acceptance/cross-platform-linux.py /tmp/xcast-native-icon-red/target/release/xcast-launcher
```

The script path is the final acceptance script in the current worktree; the executable is the parent implementation without Task 3 rendering. Expected: FAIL with `Native application icon was not rendered`. After capturing red, remove only this owned temporary worktree with `git worktree remove /tmp/xcast-native-icon-red`.

- [ ] **Step 3: Verify the final implementation and existing behavior**

Run against the final release build:

```bash
cargo build --locked --release -p xcast-launcher
xvfb-run -a python3 scripts/acceptance/cross-platform-linux.py target/release/xcast-launcher
```

Expected: PASS for known icon pixels plus all existing create/search/edit/delete/calculator/launch/hotkey/installer checks. Repeat through the normal desktop CI on Ubuntu x86_64; do not infer physical-GPU results.

- [ ] **Step 4: Commit icon acceptance**

```bash
git add scripts/acceptance/cross-platform-linux.py
git commit -m "test: verify native Linux application icons"
```

### Task 5: Documentation and final verification

**Files:**
- Modify: `docs/cross-platform.md`
- Modify: `docs/compatibility.md`
- Modify: `docs/remaining-tasks.md`
- Create: `docs/evidence/2026-11-13-native-app-icons/README.md`

**Interfaces:**
- Consumes: actual test/CI outputs from Tasks 1–4; no runtime interface changes.

- [ ] **Step 1: Update actual support and limits**

Replace the native-icon matrix limitation with the implemented Win32/UWP and Linux behavior. Document asynchronous loading, initial fallback, profile cache, 2 MiB/format bounds, 16-source batches, native Win32 size, UWP nearest-64 selection, and hicolor/pixmaps rather than claiming every icon theme/packager.

- [ ] **Step 2: Record exact evidence**

Record focused/package test counts, strict clippy, release builds, real Windows executable extraction, synthetic UWP scope, Linux icon-pixel acceptance, existing Linux regression, and final Windows/Ubuntu/macOS CI links. Separate these from real installed-UWP, physical GPU, IME, accessibility, and clean-machine acceptance.

- [ ] **Step 3: Run final local checks**

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
git diff --check origin/main..HEAD
git status --short --branch
```

The known unrelated local `file_icon` baseline failure is not modified or hidden. If full desktop tests are run, report its result separately.

- [ ] **Step 4: Push and verify final CI**

Push the branch to both authorized remotes using per-command HTTP/1.1 only if needed. Wait for the final `desktop.yml` Windows/Ubuntu jobs and full macOS CI on the implementation commit. Record actual links and counts; do not claim success before the runs complete.

- [ ] **Step 5: Commit final evidence**

```bash
git add docs/cross-platform.md docs/compatibility.md docs/remaining-tasks.md docs/evidence/2026-11-13-native-app-icons/README.md
git commit -m "docs: record native application icon acceptance"
```
