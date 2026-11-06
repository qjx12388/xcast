#!/usr/bin/env python3
"""Native acceptance fixture for ImageLike tooltip rendering.

This fixture is deliberately not run automatically: it requires a logged-in
macOS GUI session with Accessibility and Screen Recording permission.  It
checks that List icons and legacy accessories, Grid content images and Grid accessory icons expose
their Raycast tooltip text through the native host tooltip window.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-image-tooltip-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "image-tooltip-acceptance",
    "type": "module",
    "commands": [{"name": "tooltips", "title": "Image Tooltip Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/tooltips.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Color, Grid, Icon, List, LocalStorage} from '@raycast/api';

const stateKey = 'state';
export default function Command() {
  const [mode, setMode] = React.useState('list');
  React.useEffect(() => { void LocalStorage.setItem(stateKey, JSON.stringify({mode})); }, [mode]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Open Grid', shortcut: {modifiers: ['cmd'], key: 'g'},
      onAction: () => setMode('grid')}),
    React.createElement(Action, {title: 'Open List', shortcut: {modifiers: ['cmd'], key: 'l'},
      onAction: () => setMode('list')}));
  if (mode === 'grid') return React.createElement(Grid, {itemSize: 'medium', actions},
    React.createElement(Grid.Item, {
      id: 'grid-tooltip', title: 'Grid Tooltip Item', actions,
      content: {value: Icon.Circle, tooltip: 'GRID CONTENT TOOLTIP'},
      accessory: {icon: {value: Icon.Star, tintColor: Color.Orange, tooltip: 'GRID ACCESSORY TOOLTIP'}},
    }));
  return React.createElement(List, {actions}, React.createElement(List.Item, {
    id: 'list-tooltip', title: 'List Tooltip Item',
    icon: {value: Icon.Circle, tintColor: Color.Blue, tooltip: 'LIST ICON TOOLTIP'},
    accessoryIcon: {value: Icon.Star, tintColor: Color.Orange, tooltip: 'LIST LEGACY ACCESSORY TOOLTIP'},
    accessories: [{text: 'Hover icon'}],
  }));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/tooltips.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Image Tooltip Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
GUI = None
WINDOW_ID = None
LOG = (ARTIFACTS / "launcher.log").open("w")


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
set targetProcess to first application process whose unix id is {GUI.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"

    def visible():
        # GPUI tooltips render inside the launcher's platform window.
        subprocess.run(["screencapture", "-x", "-l", WINDOW_ID, str(image)], check=True)
        try:
            text = subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)

    wait_for(visible, f"OCR {label}", seconds=6)
    print(f"PASS: {label} OCR", flush=True)


def hover(label, expected, points):
    for x, y in points:
        subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, "550", "400"], check=True)
        time.sleep(.2)
        subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, str(x), str(y)], check=True)
        try:
            capture(label, expected)
            return
        except AssertionError:
            pass
    raise AssertionError(f"could not hover {label}; inspect {ARTIFACTS}")


parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true", help="validate fixture generation without opening a window")
if parser.parse_args().static:
    print(f"PASS static image tooltip fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

original_source = None
try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    GUI = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(GUI.pid)], capture_output=True).returncode == 0,
             "launcher window")
    WINDOW_ID = subprocess.check_output([str(HELPER), "window", str(GUI.pid)], text=True).strip()
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(HELPER), "click-window", str(GUI.pid), "300", "40"], check=True)
    wait_for(lambda: state().get("mode") == "list", "List mount")
    hover("list-icon-tooltip", ["LIST ICON TOOLTIP"], [(26, 126), (32, 126)])

    hover("list-legacy-accessory-tooltip", ["LIST LEGACY ACCESSORY TOOLTIP"], [(26, 149), (26, 153), (26, 145)])

    osa('tell targetProcess to keystroke "g" using command down')
    wait_for(lambda: state().get("mode") == "grid", "Grid transition")
    # Coordinates are relative to the CGWindow frame (without screenshot
    # shadows). The first medium card occupies the leftmost grid column.
    hover("grid-content-tooltip", ["GRID CONTENT TOOLTIP"], [(60, 155), (50, 160)])
    hover("grid-accessory-tooltip", ["GRID ACCESSORY TOOLTIP"], [(107, 231), (107, 236), (106, 240)])
    print(f"PASS image tooltip rendering for List/Grid; artifacts {ARTIFACTS}", flush=True)
finally:
    if GUI is not None:
        GUI.terminate()
        GUI.wait(timeout=10)
    LOG.close()
    if original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
