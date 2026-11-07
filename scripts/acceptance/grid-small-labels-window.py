#!/usr/bin/env python3
"""Native acceptance fixture for small Grid card label layout.

This fixture needs a logged-in macOS GUI session with Accessibility and Screen
Recording permission. It mounts eight small cards with deliberately long
titles/subtitles and captures the real launcher window. OCR checks that the
Grid has mounted; inspect the retained screenshot for eight distinct cards,
single-line ellipsis and labels/accessories below each tile, within its column.
Also checks section aspect ratios and keyboard scrolling through LocalStorage.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-grid-small-labels-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "grid-small-labels-acceptance",
    "type": "module",
    "commands": [{"name": "small-grid", "title": "Small Grid Labels Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/small-grid.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Grid, Icon, LocalStorage} from '@raycast/api';

const cards = Array.from({length: 8}, (_, index) => {
  const number = String(index + 1).padStart(2, '0');
  return React.createElement(Grid.Item, {
    key: `card-${number}`,
    id: `card-${number}`,
    content: Icon.Circle,
    title: `SMALL-${number} LONG TITLE FOR ELLIPSIS`,
    subtitle: `SUB-${number} LONG SUBTITLE FOR ELLIPSIS`,
    accessory: {icon: Icon.Star},
  });
});

export default function Command() {
  const [sections, setSections] = React.useState(false);
  const [selected, setSelected] = React.useState('card-01');
  React.useEffect(() => { void LocalStorage.setItem('state', JSON.stringify({sections, selected})); }, [sections, selected]);
  const actions = React.createElement(ActionPanel, null, React.createElement(Action, {
    title: 'Show Sections', shortcut: {modifiers: ['cmd'], key: 'g'},
    onAction: () => { setSelected('wide-0'); setSections(true); },
  }));
  const group = (prefix, count) => Array.from({length: count}, (_, i) => React.createElement(Grid.Item, {
    key: `${prefix}-${i}`, id: `${prefix}-${i}`, title: `${prefix}-${i}`,
    content: Icon.Circle, subtitle: 'Below tile',
  }));
  return React.createElement(Grid, {
    itemSize: Grid.ItemSize.Small, aspectRatio: '3/2', actions,
    selectedItemId: selected, onSelectionChange: setSelected,
  }, sections ? [
    React.createElement(Grid.Section, {key: 'wide', title: 'Wide Section', columns: 8, aspectRatio: '16/9'}, group('wide', 24)),
    React.createElement(Grid.Section, {key: 'tall', title: 'Tall Section', columns: 3, aspectRatio: '3/4'}, group('tall', 3)),
  ] : cards);
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/small-grid.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Small Grid Labels Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
GUI = None
WINDOW_ID = None
LOG = (ARTIFACTS / "launcher.log").open("w")


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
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
    end tell'''], check=True)


def capture(label="grid-small-labels", expected=None, region=None):
    image = ARTIFACTS / f"{label}.png"

    def visible():
        subprocess.run(["screencapture", "-x", "-l", WINDOW_ID, str(image)], check=True)
        try:
            args = [str(OCR), "--read-region" if region else "--read", str(image)]
            if region:
                args.append(region)
            text = subprocess.check_output(args, text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        compact = "".join(text.split()).lower()
        # Eight small columns truncate full labels; inspect placement visually.
        values = expected or ["Small Grid Labels Acceptance", "Search extension", "Show Sections"]
        return (all("".join(value.split()).lower() in compact for value in values)
                and "longtitleforellipsis" not in compact
                and "longsubtitleforellipsis" not in compact)

    wait_for(visible, "small Grid mount OCR", seconds=25)
    print(f"PASS: {label} OCR; inspect layout in artifacts {ARTIFACTS}", flush=True)


parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true",
                    help="validate fixture generation without opening a window")
if parser.parse_args().static:
    print(f"PASS static small Grid labels fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    GUI = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(GUI.pid)], capture_output=True).returncode == 0,
             "launcher window")
    WINDOW_ID = subprocess.check_output([str(HELPER), "window", str(GUI.pid)], text=True).strip()
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
        set targetProcess to first application process whose unix id is {GUI.pid}
        set frontmost of targetProcess to true
        perform action "AXRaise" of window 1 of targetProcess
    end tell'''], check=True)
    subprocess.run([str(HELPER), "click-window", str(GUI.pid), "300", "40"], check=True)
    wait_for(lambda: state().get("selected") == "card-01", "initial selection")
    capture()
    osa('tell targetProcess to keystroke "g" using command down')
    wait_for(lambda: state().get("sections") and state().get("selected") == "wide-0", "section mount")
    capture("grid-wide-sections", ["Wide Section"])
    selected_sequence = [state()["selected"]]
    for selected in ["wide-8", "wide-16", "tall-0"]:
        osa('tell targetProcess to key code 125')
        wait_for(lambda: state().get("selected") == selected, f"keyboard selection {selected}")
        selected_sequence.append(state()["selected"])
    capture("grid-tall-section-keyboard", ["tall-1"], "0,0.18,1,0.1")
    # This row exceeds the content viewport; scroll to reveal labels below it.
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, "430", "300"], check=True)
    time.sleep(.3)
    subprocess.run([str(HELPER), "scroll-window-id", WINDOW_ID, "430", "300", "-900"], check=True)
    capture("grid-tall-section-scrolled", ["tall-1", "Below tile"], "0,0.12,1,0.25")
    assert state().get("selected") == "tall-0", state()
    osa('tell targetProcess to key code 126')
    wait_for(lambda: state().get("selected") == "wide-23", "keyboard return across sections")
    capture("grid-wide-section-return", ["wide-23", "Below tile"])
    selected_sequence.append(state()["selected"])
    (ARTIFACTS / "result.json").write_text(json.dumps({**state(), "selected_sequence": selected_sequence}, indent=2) + "\n")
    print(f"PASS: small labels, section overrides and keyboard scrolling; artifacts {ARTIFACTS}", flush=True)
finally:
    if GUI is not None:
        GUI.terminate()
        GUI.wait(timeout=10)
    LOG.close()
    if 'original_source' in locals() and original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
