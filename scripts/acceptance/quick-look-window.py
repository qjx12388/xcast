#!/usr/bin/env python3
"""Opt-in native-window acceptance for ``Action.ToggleQuickLook``.

The fixture uses only public Raycast SDK props: a List.Item with an absolute
``quickLook.path`` and the built-in ToggleQuickLook action.  The acceptance
proves same-file toggling, replacement, session cleanup, and cleanup after a
forced host termination; it does not compare Quick Look UI pixels.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-quick-look-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true")
args = parser.parse_args()

fixture_a = ARTIFACTS / "quick-look-acceptance-a.txt"
fixture_b = ARTIFACTS / "quick-look-acceptance-b.txt"
fixture_a.write_text("XCAST QUICK LOOK ACCEPTANCE A\nAction.ToggleQuickLook first preview\n")
fixture_b.write_text("XCAST QUICK LOOK ACCEPTANCE B\nAction.ToggleQuickLook replacement preview\n")
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "quick-look-acceptance", "type": "module",
    "commands": [{"name": "quick-look", "title": "Quick Look Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/quick-look.js").write_text(f'''\
import React from 'react';
import {{Action, ActionPanel, List, LocalStorage}} from '@raycast/api';
const targetA = {json.dumps(str(fixture_a))};
const targetB = {json.dumps(str(fixture_b))};
export default function Command() {{
  React.useEffect(() => {{ void LocalStorage.setItem('snapshot', JSON.stringify({{mounted: true, targetA, targetB}})); }}, []);
  return React.createElement(List, {{searchBarPlaceholder: 'Quick Look acceptance'}},
    React.createElement(List.Item, {{id: 'target-a', title: 'QUICK LOOK TARGET A', subtitle: 'absolute file preview A', quickLook: {{path: targetA, name: 'quick-look-acceptance-a.txt'}},
      actions: React.createElement(ActionPanel, null, React.createElement(Action.ToggleQuickLook))}}),
    React.createElement(List.Item, {{id: 'target-b', title: 'QUICK LOOK TARGET B', subtitle: 'absolute file preview B', quickLook: {{path: targetB, name: 'quick-look-acceptance-b.txt'}},
      actions: React.createElement(ActionPanel, null, React.createElement(Action.ToggleQuickLook))}}));
}}
''')

if args.static:
    subprocess.run(["node", "--check", str(EXTENSION / "dist/quick-look.js")], check=True)
    source = EXTENSION.joinpath("dist/quick-look.js").read_text()
    for marker in ("Action.ToggleQuickLook", "quickLook", "absolute file preview A", "absolute file preview B", "LocalStorage"):
        assert marker in source, marker
    print(f"PASS static Quick Look fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Quick Look Acceptance", "XCAST_DEV_LAUNCH_DEBUG": "1"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
gui = None
unrelated = None
log = (ARTIFACTS / "launcher.log").open("w")

def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def snapshot():
    try:
        return json.loads(json.loads(STORAGE.read_text()).get("snapshot", "{}"))
    except (FileNotFoundError, json.JSONDecodeError):
        return {}

def osa(script):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
{script}
end tell'''], check=True, stdout=subprocess.DEVNULL)

def key(code, command=False):
    osa(f"tell p to key code {code}" + (" using {command down}" if command else ""))

def release_modifiers():
    subprocess.run(["osascript", "-e", '''tell application "System Events"
key up option
key up command
key up control
key up shift
end tell'''], check=False)

def ql_pids():
    result = subprocess.run(["pgrep", "-x", "qlmanage"], capture_output=True, text=True)
    return {int(line) for line in result.stdout.split() if line.isdigit()}

def ql_window(pid):
    result = subprocess.run([str(HELPER), "window", str(pid)], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else ""

def capture_quicklook(pid, label):
    window = ql_window(pid)
    if not window:
        return ""
    image = ARTIFACTS / f"{label}.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    try:
        return subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8).lower()
    except subprocess.TimeoutExpired:
        return ""

try:
    baseline = ql_pids()
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    release_modifiers()
    wait_for(lambda: snapshot().get("mounted") is True, "Quick Look fixture mount")
    osa('perform action "AXRaise" of window 1 of p')
    key(40, command=True)  # Cmd-K
    key(36)  # ToggleQuickLook action for target A
    wait_for(lambda: bool(ql_pids() - baseline), "Quick Look process")
    quick_pid = next(iter(ql_pids() - baseline))
    wait_for(lambda: "quick look acceptance a" in capture_quicklook(quick_pid, "quick-look-open-a"),
             "Quick Look native preview A")

    # Toggling the same selected item a second time must close its owned
    # preview, rather than spawning another qlmanage process.
    osa('perform action "AXRaise" of window 1 of p')
    key(40, command=True); key(36)
    wait_for(lambda: not ql_window(quick_pid) and quick_pid not in ql_pids(),
             "same-item Quick Look toggle close")

    # Re-open A, then change selection while A's native preview is still open.
    # This exercises replacement rather than merely opening B after cleanup.
    osa('perform action "AXRaise" of window 1 of p')
    key(40, command=True); key(36)
    wait_for(lambda: bool(ql_pids() - baseline), "Quick Look reopen process")
    reopened_pid = next(iter(ql_pids() - baseline))
    wait_for(lambda: "quick look acceptance a" in capture_quicklook(reopened_pid, "quick-look-reopen-a"),
             "Quick Look reopen A")
    osa('perform action "AXRaise" of window 1 of p')
    key(125)
    key(40, command=True); key(36)
    wait_for(lambda: any(pid != reopened_pid for pid in ql_pids() - baseline),
             "replacement Quick Look process")
    replacement_pid = next(pid for pid in ql_pids() - baseline if pid != reopened_pid)
    wait_for(lambda: reopened_pid not in ql_pids(), "replaced Quick Look A cleanup")
    wait_for(lambda: "quick look acceptance b" in capture_quicklook(replacement_pid, "quick-look-open-b"),
             "Quick Look native replacement preview B")

    # Escape the extension session through the live launcher window. SIGTERM
    # would bypass the host's session-drop cleanup and is only used in finally.
    osa('perform action "AXRaise" of window 1 of p')
    key(53)
    wait_for(lambda: not ql_window(replacement_pid) and replacement_pid not in ql_pids(),
             "session close Quick Look cleanup")
    assert gui.poll() is None, "extension close must leave the launcher running"
    gui.terminate(); gui.wait(timeout=10)

    # Keep a separate preview open to prove forced cleanup is scoped to this host.
    unrelated = subprocess.Popen(["/usr/bin/qlmanage", "-p", "--", str(fixture_b)],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait_for(lambda: bool(ql_window(unrelated.pid)), "unrelated Quick Look preview")
    baseline = ql_pids()
    STORAGE.unlink(missing_ok=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window after restart")
    wait_for(lambda: snapshot().get("mounted") is True, "Quick Look fixture remount")
    osa('perform action "AXRaise" of window 1 of p')
    key(40, command=True); key(36)
    wait_for(lambda: bool(ql_pids() - baseline), "Quick Look before forced termination")
    forced_pid = next(iter(ql_pids() - baseline))
    wait_for(lambda: "quick look acceptance a" in capture_quicklook(forced_pid, "quick-look-before-forced-exit"),
             "Quick Look preview before forced termination")
    gui.kill(); gui.wait(timeout=10)
    wait_for(lambda: not ql_window(forced_pid) and forced_pid not in ql_pids(),
             "forced host termination Quick Look cleanup")
    assert unrelated.poll() is None and ql_window(unrelated.pid), "unrelated preview must remain open"
    print(f"PASS native Quick Look toggle, replacement, session and forced-exit cleanup; artifacts {ARTIFACTS}", flush=True)
finally:
    release_modifiers()
    if gui is not None and gui.poll() is None:
        gui.terminate()
        gui.wait(timeout=10)
    if unrelated is not None and unrelated.poll() is None:
        unrelated.terminate()
        unrelated.wait(timeout=10)
    log.close()
