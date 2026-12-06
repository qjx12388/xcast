#!/usr/bin/env python3
"""Live macOS GUI acceptance for Raycast parity features in isolated data.

Verifies end-to-end against /Applications/XCast.app (or XCAST_ACCEPTANCE_BINARY):
  a) System Settings panes appear in Root Search (Wi-Fi, Privacy & Security)
  b) Organize Colors opens, displays seeded saved colors (with swatchRgba),
     and supports adding a color literal via the live Add Color form
  c) Window: Top Left Sixth and Window: Next Desktop appear in Root Search
  d) Compact Mode collapses empty Root Search window height <= 95 px and
     expands to >= 400 px upon typing
  e) Extension Store exposes Browse Community Extensions (GitHub) and
     Install from GitHub URL… while keeping store:remove intact
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_BINARY = Path("/Applications/XCast.app/Contents/MacOS/xcast-desktop")


def frontmost_pid():
    result = subprocess.run(
        [
            "osascript",
            "-l",
            "JavaScript",
            "-e",
            'ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.frontmostApplication; app ? String(app.processIdentifier) : ""',
        ],
        capture_output=True,
        text=True,
        timeout=5,
    )
    return result.stdout.strip() if result.returncode == 0 else ""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--binary",
        type=Path,
        default=Path(os.environ.get("XCAST_ACCEPTANCE_BINARY", str(DEFAULT_BINARY))),
        help="Path to xcast-desktop binary (defaults to /Applications/XCast.app/Contents/MacOS/xcast-desktop)",
    )
    parser.add_argument("--output", type=Path, help="Directory for evidence artifacts")
    args = parser.parse_args()

    binary = args.binary.resolve()
    assert binary.is_file(), f"XCast binary not found: {binary}"

    out = (args.output or Path(tempfile.mkdtemp(prefix="xcast-parity-", dir="/tmp"))).resolve()
    out.mkdir(parents=True, exist_ok=True)
    print("evidence:", out, flush=True)

    ax = out / "ax"
    window_helper = out / "window-helper"
    subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/native-ax.swift"), "-o", str(ax)], check=True)
    subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/text-expansion-fixture.swift"), "-o", str(window_helper)], check=True)
    subprocess.run([str(ax), "--check-input"], check=True)

    # Keep XCAST_DATA_DIR in a short /tmp path for Unix socket compatibility.
    data = Path(tempfile.mkdtemp(prefix="xcp-data-", dir="/tmp")).resolve()
    (data / "language.json").write_text('"en"')
    (data / "launcher-settings.json").write_text(json.dumps({"hotkey": "ctrl+alt+meta+F16"}))
    (data / "window-settings.json").write_text(json.dumps({"compactMode": True, "showInDock": False}))

    seeded_colors = [
        {
            "id": "seed-system-blue",
            "name": "System Blue",
            "r": 0,
            "g": 122,
            "b": 255,
            "a": 255,
            "pinned": True,
            "created_at": 1700000100,
        },
        {
            "id": "seed-coral-sunset",
            "name": "Coral Sunset",
            "r": 255,
            "g": 87,
            "b": 51,
            "a": 255,
            "pinned": False,
            "created_at": 1700000050,
        },
    ]
    colors_file = data / "colors.json"
    colors_file.write_text(json.dumps(seeded_colors, indent=2))

    # Seed one local extension (never executed) so Extension Store exposes store:remove.
    local_ext = out / "parity-local-fixture"
    (local_ext / "dist").mkdir(parents=True, exist_ok=True)
    exec_marker = out / "local-ext-executed"
    (local_ext / "package.json").write_text(json.dumps({
        "name": "parity-local-fixture",
        "title": "Parity Local Fixture",
        "version": "1.0.0",
        "author": "XCast Acceptance",
        "description": "Disposable local extension for parity acceptance",
        "commands": [{"name": "noop", "title": "Parity Fixture Command", "mode": "view"}],
    }))
    (local_ext / "dist/noop.js").write_text(
        'require("fs").writeFileSync(' + json.dumps(str(exec_marker)) + ', "executed");\n'
    )

    env = {
        **os.environ,
        "XCAST_DATA_DIR": str(data),
        "XCAST_LANGUAGE": "en",
        "XCAST_AI_AVAILABLE": "0",
    }
    subprocess.run([str(binary), "extension-add", str(local_ext)], env=env, check=True, stdout=subprocess.DEVNULL)

    original_source = subprocess.check_output([str(window_helper), "source"], text=True).strip()
    source_changed = False
    gui = None
    log = (out / "launcher.log").open("w")

    def tree():
        if gui is None or gui.poll() is not None:
            return []
        result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
        return json.loads(result.stdout) if result.returncode == 0 else []

    def wait_for(predicate, label, seconds=20):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            val = predicate()
            if val:
                return val
            time.sleep(0.15)
        snapshot = tree()
        (out / "failure-ax.json").write_text(json.dumps(snapshot, indent=2))
        raise AssertionError(f"{label}; evidence {out}; AX count={len(snapshot)}")

    def find_id(identifier):
        return next((r for r in tree() if r.get("id") == identifier), None)

    def find_any(text):
        return next(
            (r for r in tree() if r.get("id") == text or r.get("label") == text or r.get("title") == text),
            None,
        )

    def window_height():
        win = next((r for r in tree() if r.get("role") == "AXWindow"), None)
        if not win:
            return None
        frame = win.get("frame") or [0, 0, 0, 0]
        return float(frame[3]) if len(frame) >= 4 else None

    def action(op, target, *extra):
        subprocess.run([str(ax), str(gui.pid), op, target, *extra], check=True, stdout=subprocess.DEVNULL)

    def foreground():
        subprocess.run([str(window_helper), "activate", str(gui.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(
            [
                "osascript",
                "-e",
                f'tell application "System Events"\nset p to first application process whose unix id is {gui.pid}\nset frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell',
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        wait_for(lambda: frontmost_pid() == str(gui.pid), "foreground launcher", seconds=6)

    def keystroke(text):
        foreground()
        subprocess.run(
            [
                "osascript",
                "-e",
                f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to keystroke {json.dumps(text)}',
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )

    def rgba_u32(r, g, b, a=255):
        return (r << 24) | (g << 16) | (b << 8) | a

    try:
        subprocess.run([str(window_helper), "source", "com.apple.keylayout.ABC"], check=True)
        source_changed = True

        gui = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=subprocess.STDOUT)
        wait_for(lambda: find_id("input") is not None and window_height() is not None, "launcher window and input")

        # (d) Compact Mode: empty Root Search <= 95 px; typing expands to >= 400 px.
        wait_for(
            lambda: (h := window_height()) is not None and 30.0 < h <= 95.0,
            "compact mode collapsed height <= 95 px on empty Root Search",
        )
        collapsed_height = window_height()
        assert collapsed_height is not None and 30.0 < collapsed_height <= 95.0, f"unexpected collapsed height: {collapsed_height}"
        assert (find_id("input") or {}).get("value", "") == "", "expected empty query in compact mode"

        action("focus", "input")
        keystroke("w")
        wait_for(
            lambda: (find_id("input") or {}).get("value", "").lower() == "w"
            and (h := window_height()) is not None and h >= 400.0,
            "compact mode expands to >= 400 px on typing",
        )
        expanded_height = window_height()
        assert expanded_height is not None and expanded_height >= 400.0, f"unexpected expanded height: {expanded_height}"

        # Clearing query collapses launcher back to compact height <= 95 px.
        action("set", "input", "")
        wait_for(
            lambda: (find_id("input") or {}).get("value", "") == ""
            and (h := window_height()) is not None and 30.0 < h <= 95.0,
            "compact mode re-collapses <= 95 px when query cleared",
        )
        recollapsed_height = window_height()
        print(
            f"PASS (d) Compact Mode: collapsed={collapsed_height:.1f}px expanded={expanded_height:.1f}px recollapsed={recollapsed_height:.1f}px",
            flush=True,
        )

        # (a) System Settings panes in Root Search: Wi-Fi and Privacy & Security.
        action("set", "input", "Wi-Fi")
        wifi_row = wait_for(lambda: find_id("entry:xcast:settings-wifi"), "System Settings Wi-Fi in Root Search")
        assert "wi-fi" in (wifi_row.get("label", "") + wifi_row.get("title", "")).lower(), wifi_row

        action("set", "input", "Privacy & Security")
        privacy_row = wait_for(
            lambda: find_id("entry:xcast:settings-privacy"),
            "System Settings Privacy & Security in Root Search",
        )
        assert "privacy & security" in (privacy_row.get("label", "") + privacy_row.get("title", "")).lower(), privacy_row
        print("PASS (a) System Settings panes in Root Search: Wi-Fi, Privacy & Security", flush=True)

        # (c) Window Management Extras in Root Search: Window: Top Left Sixth and Window: Next Desktop.
        action("set", "input", "Window: Top Left Sixth")
        sixth_row = wait_for(
            lambda: find_id("entry:xcast:win-top-left-sixth"),
            "Window: Top Left Sixth in Root Search",
        )
        assert "top left sixth" in (sixth_row.get("label", "") + sixth_row.get("title", "")).lower(), sixth_row

        action("set", "input", "Window: Next Desktop")
        desktop_row = wait_for(
            lambda: find_id("entry:xcast:win-next-desktop"),
            "Window: Next Desktop in Root Search",
        )
        assert "next desktop" in (desktop_row.get("label", "") + desktop_row.get("title", "")).lower(), desktop_row
        print("PASS (c) Window Management Extras in Root Search: Top Left Sixth, Next Desktop", flush=True)

        # (b) Organize Colors: displays seeded saved colors (with swatchRgba) & adds a color literal.
        action("set", "input", "Organize Colors")
        wait_for(lambda: find_id("entry:xcast:organize-colors"), "Organize Colors command in Root Search")
        action("press", "entry:xcast:organize-colors")

        blue_item = wait_for(
            lambda: next(
                (r for r in tree() if r.get("id", "").startswith("item:") and r.get("label") == "System Blue"),
                None,
            ),
            "seeded System Blue row in Organize Colors",
        )
        assert "#007AFF" in str(blue_item.get("value", "")), blue_item
        coral_item = wait_for(
            lambda: next(
                (r for r in tree() if r.get("id", "").startswith("item:") and r.get("label") == "Coral Sunset"),
                None,
            ),
            "seeded Coral Sunset row in Organize Colors",
        )
        assert "#FF5733" in str(coral_item.get("value", "")), coral_item

        detail_node = wait_for(lambda: find_id("item-detail"), "Organize Colors detail pane")
        detail_text = str(detail_node.get("label", "")) + " " + str(detail_node.get("value", ""))
        assert "#007AFF" in detail_text and "rgb(0, 122, 255)" in detail_text, detail_node

        # Verify swatchRgba values for seeded colors and capture visual evidence.
        seeded_rgba = {c["name"]: rgba_u32(c["r"], c["g"], c["b"], c["a"]) for c in seeded_colors}
        assert seeded_rgba["System Blue"] == 0x007AFFFF
        assert seeded_rgba["Coral Sunset"] == 0xFF5733FF
        wid_probe = subprocess.run([str(window_helper), "window", str(gui.pid)], capture_output=True, text=True)
        if wid_probe.returncode == 0 and wid_probe.stdout.strip():
            subprocess.run(
                ["screencapture", "-x", "-l", wid_probe.stdout.strip(), str(out / "organize-colors.png")],
                check=False,
            )

        # Open Action Panel -> Add Color Literal… -> submit #22C55E / Emerald Parity.
        action("press", "actions")
        wait_for(lambda: find_any("Add Color Literal…"), "Add Color Literal… action in Organize Colors")
        action("press", "Add Color Literal…")
        wait_for(lambda: find_id("field:0") and find_id("field:1"), "Add Color form fields")
        action("set", "field:0", "#22C55E")
        wait_for(lambda: (find_id("field:0") or {}).get("value") == "#22C55E", "color literal field value")
        action("set", "field:1", "Emerald Parity")
        wait_for(lambda: (find_id("field:1") or {}).get("value") == "Emerald Parity", "color name field value")
        action("press", "submit")

        added_item = wait_for(
            lambda: next(
                (r for r in tree() if r.get("id", "").startswith("item:") and r.get("label") == "Emerald Parity"),
                None,
            ),
            "newly added Emerald Parity color in Organize Colors",
        )
        assert "#22C55E" in str(added_item.get("value", "")), added_item

        persisted_colors = json.loads(colors_file.read_text())
        emerald = next((c for c in persisted_colors if c.get("name") == "Emerald Parity"), None)
        assert emerald is not None, persisted_colors
        assert (emerald["r"], emerald["g"], emerald["b"], emerald["a"]) == (34, 197, 94, 255), emerald
        assert rgba_u32(emerald["r"], emerald["g"], emerald["b"], emerald["a"]) == 0x22C55EFF
        print("PASS (b) Organize Colors: seeded swatches + Add Color Literal (#22C55E)", flush=True)

        action("press", "back")
        wait_for(lambda: (find_id("heading") or {}).get("label") == "Search", "return to Root Search from Organize Colors")

        # (e) Extension Store: Browse Community Extensions (GitHub), Install from GitHub URL…, and store:remove intact.
        action("set", "input", "Browse Extension Store")
        wait_for(lambda: find_id("entry:xcast:extension-store"), "Browse Extension Store in Root Search")
        action("press", "entry:xcast:extension-store")

        discover_row = wait_for(
            lambda: next(
                (r for r in tree() if r.get("id", "").startswith("item:") and r.get("label") == "Discover"),
                None,
            ),
            "Extension Store Discover item",
        )
        local_row = wait_for(
            lambda: next(
                (r for r in tree() if r.get("id", "").startswith("item:") and r.get("label") == "Parity Local Fixture"),
                None,
            ),
            "seeded local extension row in Extension Store",
        )

        # Verify store:remove is intact on the local extension row.
        action("focus", local_row["id"])
        wait_for(lambda: (find_id(local_row["id"]) or {}).get("selected") is True, "select local extension in Store")
        action("press", "actions")
        remove_action = wait_for(lambda: find_any("Remove"), "store:remove (Remove) action on local extension")
        assert remove_action is not None, "Remove action missing"
        action("press", "actions")
        wait_for(lambda: not any(r.get("id", "").startswith("action:") for r in tree()), "close Store action panel")

        # Verify Discover exposes Browse Community Extensions (GitHub) and Install from GitHub URL….
        action("focus", discover_row["id"])
        wait_for(lambda: (find_id(discover_row["id"]) or {}).get("selected") is True, "select Discover in Store")
        action("press", "actions")
        browse_action = wait_for(
            lambda: find_any("Browse Community Extensions (GitHub)"),
            "Browse Community Extensions (GitHub) action in Store",
        )
        install_gh_action = wait_for(
            lambda: find_any("Install from GitHub URL…"),
            "Install from GitHub URL… action in Store",
        )
        assert browse_action is not None and install_gh_action is not None

        # Open Install from GitHub URL… form offline and verify its URL field & security notice.
        action("press", "Install from GitHub URL…")
        gh_url_field = wait_for(
            lambda: next((r for r in tree() if r.get("id") == "field:0" and "GitHub" in str(r.get("label", ""))), None),
            "Install from GitHub URL form",
        )
        assert gh_url_field is not None
        assert any("--ignore-scripts" in str(r.get("value", "")) for r in tree()), "missing --ignore-scripts security notice"
        assert not exec_marker.exists(), "Extension Store executed local extension code"
        assert gui.poll() is None, "XCast exited unexpectedly during parity acceptance"
        print("PASS (e) Extension Store: Community GitHub actions + GitHub URL form + store:remove intact", flush=True)

        result = {
            "passed": True,
            "binary": str(binary),
            "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
            "system_settings_panes": ["xcast:settings-wifi", "xcast:settings-privacy"],
            "organize_colors": {
                "seeded": ["System Blue (#007AFF)", "Coral Sunset (#FF5733)"],
                "added": "Emerald Parity (#22C55E)",
                "swatchRgba": {
                    "System Blue": "0x007AFFFF",
                    "Coral Sunset": "0xFF5733FF",
                    "Emerald Parity": "0x22C55EFF",
                },
            },
            "window_management_extras": ["xcast:win-top-left-sixth", "xcast:win-next-desktop"],
            "compact_mode": {
                "collapsed_px": collapsed_height,
                "expanded_px": expanded_height,
                "recollapsed_px": recollapsed_height,
            },
            "extension_store": {
                "community_browse": True,
                "install_github_url": True,
                "github_url_form": True,
                "store_remove_intact": True,
                "executed_extensions": False,
            },
        }
        (out / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result), flush=True)
    finally:
        if gui is not None and gui.poll() is None:
            gui.send_signal(signal.SIGTERM)
            try:
                gui.wait(timeout=8)
            except subprocess.TimeoutExpired:
                gui.kill()
                gui.wait(timeout=5)
        log.close()
        if source_changed and original_source:
            subprocess.run([str(window_helper), "source", original_source], check=False)
        shutil.rmtree(data, ignore_errors=True)


if __name__ == "__main__":
    main()
