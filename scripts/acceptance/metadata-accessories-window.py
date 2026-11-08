#!/usr/bin/env python3
"""Native acceptance fixture for Detail metadata and List presentation contracts.

The fixture intentionally uses only the public Raycast-compatible React API. It
records callback assertions in LocalStorage, while screenshots/OCR prove the
native rendering of icons, semantic colors, links, tag chips and tooltips.
Run on a logged-in macOS GUI session after building the XCast bundle.
"""
import hashlib
import json
import os
import argparse
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-metadata-accessories-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
EXTENSION.joinpath("assets").mkdir()
EXTENSION.joinpath("assets/square.svg").write_text(
    '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">'
    '<path fill="white" d="M0 0h64v64H0z"/></svg>')
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
for source, output in [("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", OCR)]:
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Metadata Accessories Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "metadata-accessories-acceptance", "type": "module",
    "commands": [{"name": "metadata", "title": "Metadata Accessories Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/metadata.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Color, Icon, Image, List, LocalStorage} from '@raycast/api';

export default function Command() {
  const [selected, setSelected] = React.useState('metadata-item');
  const [tagClicks, setTagClicks] = React.useState(0);
  const [rootClicks, setRootClicks] = React.useState(0);
  const [empty, setEmpty] = React.useState(false);
  const [emptyClicks, setEmptyClicks] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('state', JSON.stringify({selected, tagClicks, rootClicks, empty, emptyClicks}));
  }, [selected, tagClicks, rootClicks, empty, emptyClicks]);
  const rootAction = () => setRootClicks(value => value + 1);
  return React.createElement(List, {
    isShowingDetail: true, selectedItemId: selected, onSelectionChange: setSelected,
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Auto Focus Root', autoFocus: true,
        shortcut: {modifiers: ['cmd'], key: 'r'}, onAction: rootAction}),
      React.createElement(Action, {title: 'Destructive Root', style: Action.Style.Destructive,
        onAction: rootAction}),
      React.createElement(Action, {title: 'Show Empty', shortcut: {modifiers: ['cmd'], key: 'e'},
        onAction: () => setEmpty(true)})),
  }, empty ? React.createElement(List.EmptyView, {
    title: 'EMPTY ACCESSORIES',
    description: 'Empty action fallback',
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Empty Action', shortcut: {modifiers: ['cmd'], key: 'n'},
        onAction: () => setEmptyClicks(value => value + 1)})),
  }) : React.createElement(List.Item, {
    id: 'metadata-item',
    title: {value: 'Metadata Acceptance', tooltip: 'ITEM TITLE TOOLTIP'},
    subtitle: {value: 'Accessory Acceptance', tooltip: 'ACCESSORY TOOLTIP'},
    accessories: [
      {icon: {source: Icon.Checkmark, tintColor: Color.Green}, tooltip: 'ICON ACCESSORY TOOLTIP'},
      {text: {value: 'READY', color: Color.Green}, tooltip: 'TEXT ACCESSORY TOOLTIP'},
      {tag: {value: 'BETA', color: Color.Orange}, tooltip: 'TAG ACCESSORY TOOLTIP'},
      {date: new Date('2026-11-05T00:00:00Z'), tooltip: 'DATE ACCESSORY TOOLTIP'},
    ],
    detail: React.createElement(List.Item.Detail, {
      markdown: '# Metadata Acceptance',
      metadata: React.createElement(List.Item.Detail.Metadata, null,
        React.createElement(List.Item.Detail.Metadata.Label, {
          title: 'Status', icon: {source: 'missing.svg', fallback: 'square.svg',
            mask: Image.Mask.Circle, tintColor: Color.Blue},
          text: {value: 'Ready', color: Color.Green},
        }),
        React.createElement(List.Item.Detail.Metadata.TagList, {title: 'Actions'},
          React.createElement(List.Item.Detail.Metadata.TagList.Item, {text: 'PLAIN'}),
          React.createElement(List.Item.Detail.Metadata.TagList.Item, {
            text: 'CLICK TAG', color: Color.Orange,
            icon: {source: 'missing.svg', fallback: 'square.svg',
              mask: Image.Mask.RoundedRectangle, tintColor: Color.Orange},
            onAction: () => setTagClicks(value => value + 1),
          })),
        React.createElement(List.Item.Detail.Metadata.Link, {
          title: 'Documentation', text: 'https://example.invalid/docs',
          target: 'https://example.invalid/docs',
        }),
      ),
    }),
  }), ...(!empty ? ['first', 'second', 'third', 'fourth'].map(name => React.createElement(List.Item, {
    key: name, id: ['first', 'second'].includes(name) ? name : undefined, title: `${name.toUpperCase()} LONG ROW`,
    detail: React.createElement(List.Item.Detail, {
      markdown: `# ${name.toUpperCase()} TOP\n\n` + Array.from({length: 30}, (_, i) => `${name} paragraph ${i}\n\n`).join('') + `${name.toUpperCase()} BOTTOM`,
    }),
  })).concat(React.createElement(List.Item, {key: 'blank', id: 'blank', title: 'BLANK ROW'})) : []));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/metadata.js")], check=True)

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true",
                    help="validate the generated fixture without opening a window")
if parser.parse_args().static:
    print(f"PASS static metadata accessories fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

gui = None
WINDOW_ID = None
log = (ARTIFACTS / "launcher.log").open("w")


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


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"
    def visible():
        # Tooltip windows are separate native windows; always capture the
        # launcher window cached before hover, never whichever window is topmost.
        subprocess.run(["screencapture", "-x", "-l", WINDOW_ID, str(image)], check=True)
        try:
            # Full-window Vision OCR merges this tooltip with the heading behind it.
            command = ([str(OCR), "--read-region", str(image), "0.29,0.72,0.27,0.08"]
                       if label == "accessory-tooltip" else [str(OCR), "--read", str(image)])
            text = subprocess.check_output(command, text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)
    wait_for(visible, f"OCR {label}")


def detail_text(label):
    return subprocess.check_output([str(OCR), "--read-region", str(ARTIFACTS / f"{label}.png"),
                                    "0.41,0.22,0.52,0.62"], text=True, timeout=8)


def key(code):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to key code {code}
end tell'''], check=True)


try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "window creation")
    WINDOW_ID = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window 1 of p
end tell'''], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    wait_for(lambda: state().get("tagClicks") == 0, "metadata mount")
    capture("metadata-visible", ["Metadata Acceptance", "READY", "PLAIN", "CLICK TAG", "Documentation"])
    left_text = subprocess.check_output([str(OCR), "--read-region", str(ARTIFACTS / "metadata-visible.png"),
                                        "0,0,0.38,1"], text=True, timeout=8)
    assert "BETA" not in left_text, "narrow detail list must clip trailing accessories"
    subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, "480", "300"], check=True)
    time.sleep(.2)
    subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, "203", "82"], check=True)
    # Let GPUI's delayed tooltip settle before capturing it.
    time.sleep(1.3)
    capture("accessory-tooltip", ["ICON ACCESSORY TOOLTIP"])
    # Centers measured in the content frame of the 2x owned-window capture.
    subprocess.run([str(HELPER), "move-window-id", WINDOW_ID, "604", "338"], check=True)
    subprocess.run([str(HELPER), "click-window-id", WINDOW_ID, "604", "338"], check=True)
    time.sleep(.3)
    assert state().get("tagClicks") == 0, "plain tag must not inherit adjacent callback"
    subprocess.run([str(HELPER), "click-window-id", WINDOW_ID, "680", "338"], check=True)
    wait_for(lambda: state().get("tagClicks") == 1, "TagList.Item.onAction callback")
    assert "PLAIN" in detail_text("metadata-visible"), "metadata must be in the right pane"
    for name, selected in [("first", "first"), ("second", "second"),
                           ("third", "auto:3"), ("fourth", "auto:4")]:
        key(125)
        wait_for(lambda: state().get("selected") == selected, f"selection {name}")
        capture(f"{name}-top", [f"{name.upper()} TOP"])
        assert f"{name.upper()} TOP" in detail_text(f"{name}-top"), "new detail must start at top"
        left_before = subprocess.check_output([str(OCR), "--read-region", str(ARTIFACTS / f"{name}-top.png"),
                                               "0.08,0.22,0.31,0.54"], text=True, timeout=8)
        for _ in range(4):
            subprocess.run([str(HELPER), "scroll-window-id", WINDOW_ID, "480", "300", "-900"], check=True)
            time.sleep(.1)
        capture(f"{name}-bottom", [f"{name.upper()} BOTTOM"])
        assert f"{name.upper()} BOTTOM" in detail_text(f"{name}-bottom"), "detail must scroll independently"
        left_after = subprocess.check_output([str(OCR), "--read-region", str(ARTIFACTS / f"{name}-bottom.png"),
                                              "0.08,0.22,0.31,0.54"], text=True, timeout=8)
        assert left_before.strip() and left_before == left_after, "detail scrolling must leave the list unchanged"
        assert state().get("selected") == selected, "detail scrolling must preserve selection"
        print(f"PASS {name} selected={selected}: TOP -> BOTTOM; left list unchanged", flush=True)
    key(125)
    wait_for(lambda: state().get("selected") == "blank", "blank detail selection")
    capture("blank-detail", ["BLANK ROW"])
    assert not detail_text("blank-detail").strip(), "missing detail must clear the right pane"
    for _ in range(5):
        key(126)
    wait_for(lambda: state().get("selected") == "metadata-item", "return to metadata")
    capture("metadata-return", ["PLAIN", "CLICK TAG", "Documentation"])
    assert "PLAIN" in detail_text("metadata-return"), "returning detail must be visible"

    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to keystroke "k" using command down
end tell'''], check=True)
    capture("metadata-actions", ["Auto Focus Root", "Destructive Root"])
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to key code 53
end tell'''], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to keystroke "r" using command down
end tell'''], check=True)
    wait_for(lambda: state().get("rootClicks") == 1, "root autoFocus action callback")
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to keystroke "e" using command down
end tell'''], check=True)
    wait_for(lambda: state().get("empty") is True, "empty fallback view")
    capture("empty-fallback", ["EMPTY ACCESSORIES", "Empty action fallback"])
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to keystroke "n" using command down
end tell'''], check=True)
    wait_for(lambda: state().get("emptyClicks") == 1, "empty action callback")
    (ARTIFACTS / "result.json").write_text(json.dumps(state(), indent=2) + "\n")
    print(f"PASS split List/detail, selection and independent detail scrolling; metadata accessories/icons/colors/tags/links/tooltips; TagList, root and empty callbacks; artifacts {ARTIFACTS}", flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if "original_source" in globals():
        subprocess.run([str(HELPER), "source", original_source], check=False)
