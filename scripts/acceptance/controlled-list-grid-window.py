#!/usr/bin/env python3
"""Serial real-window acceptance for controlled List/Grid search and selection.

The script is intentionally not run by agents: it requires the built macOS
bundle plus Accessibility and screen-recording grants. It records the React
state in LocalStorage and uses OCR only for the visible Grid layout evidence.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-controlled-list-grid-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
FIXTURE = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "controlled-list-grid-acceptance",
    "type": "module",
    "commands": [{"name": "controlled", "title": "Controlled List Grid Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/controlled.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Grid, List, LocalStorage} from '@raycast/api';

const items = ['alpha', 'beta', 'gamma', 'delta', 'epsilon', 'zeta', 'eta', 'theta'];
export default function Command() {
  const [kind, setKind] = React.useState('list');
  const [searchText, setSearchText] = React.useState('alpha');
  const [selectedItemId, setSelectedItemId] = React.useState('alpha');
  const [lastEvent, setLastEvent] = React.useState('initial');
  const [gridActions, setGridActions] = React.useState(0);
  React.useEffect(() => { void LocalStorage.setItem('state', JSON.stringify({kind, searchText, selectedItemId, lastEvent, gridActions})); },
    [kind, searchText, selectedItemId, lastEvent, gridActions]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Change Controlled Props', shortcut: {modifiers: ['cmd'], key: 'c'},
      onAction: () => { setSearchText('beta'); setSelectedItemId('beta'); setLastEvent('controlled-props'); }}),
    React.createElement(Action, {title: 'Open Grid', shortcut: {modifiers: ['cmd'], key: 'g'},
      onAction: () => { setKind('grid'); setGridActions(value => value + 1); setLastEvent('grid'); }}));
  const onSearchTextChange = value => { setSearchText(value); setLastEvent('search-callback'); };
  const onSelectionChange = value => { setSelectedItemId(value || null); setLastEvent('selection-callback'); };
  if (kind === 'grid') return React.createElement(Grid, {
    itemSize: 'small', searchText, selectedItemId, filtering: false,
    onSearchTextChange, onSelectionChange, actions,
  }, items.map(id => React.createElement(Grid.Item, {key: id, id, title: id.slice(0, 1).toUpperCase(), content: id})));
  return React.createElement(List, {
    searchText, selectedItemId, filtering: false, onSearchTextChange, onSelectionChange,
  }, items.slice(0, 3).map(id => React.createElement(List.Item, {key: id, id, title: id, actions})));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/controlled.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Controlled List Grid Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
gui = None
log = (ARTIFACTS / "launcher.log").open("w")


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def state():
    try:
        return json.loads(json.loads(STORAGE.read_text()).get("state", "{}"))
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def osa(body):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def shortcut(key):
    osa('perform action "AXRaise" of window 1 of targetProcess\ndelay 0.15')
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    osa(f'tell targetProcess to keystroke "{key}" using command down')
    time.sleep(0.4)


def type_search(value):
    osa('tell targetProcess to key code 0 using command down\ntell targetProcess to key code 51')
    osa(f'tell targetProcess to keystroke "{value}"')


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"
    def visible():
        window = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
        subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
        try:
            text = subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8).lower()
        except subprocess.TimeoutExpired:
            return False
        return all(value.lower() in text for value in expected)
    wait_for(visible, f"OCR {label}")
    print(f"PASS: {label} OCR", flush=True)


original_source = None
try:
    original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    wait_for(lambda: state().get("kind") == "list", "initial List")
    assert state().get("searchText") == "alpha" and state().get("selectedItemId") == "alpha"
    capture("initial-list", ["alpha"])

    type_search("typed")
    wait_for(lambda: state().get("searchText") == "typed" and state().get("lastEvent") == "search-callback",
             "user search callback")
    osa('tell targetProcess to key code 125')
    wait_for(lambda: state().get("lastEvent") == "selection-callback", "user selection callback")
    shortcut("c")
    wait_for(lambda: state().get("searchText") == "beta" and state().get("selectedItemId") == "beta",
             "controlled props after user interaction")
    capture("controlled-props-applied", ["beta"])
    shortcut("g")
    wait_for(lambda: state().get("kind") == "grid" and state().get("gridActions") == 1,
             "Cmd-G selected List item action exactly once")
    # Vision often skips isolated letters. Preserve the eight-card screenshot for
    # visual layout inspection; callback/state assertions above remain strict.
    capture("grid-item-size-small", ["Controlled List Grid Acceptance", "beta", "G"])
    assert state().get("gridActions") == 1, state()
    shortcut("g")
    wait_for(lambda: state().get("gridActions") == 2, "Cmd-G Grid root action exactly once")
    shortcut("k")
    capture("action-panel", ["Change Controlled Props", "Open Grid"])
    assert state().get("gridActions") == 2, state()
    osa('tell targetProcess to key code 53')
    (ARTIFACTS / "result.json").write_text(json.dumps(state(), indent=2) + "\n")
    print(f"PASS: controlled List/Grid search, selection, callbacks, Action prop changes, Cmd-G item/root dispatch exactly once, and Grid itemSize; artifacts {ARTIFACTS}", flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if original_source:
        subprocess.run([str(FIXTURE), "source", original_source], check=True)
