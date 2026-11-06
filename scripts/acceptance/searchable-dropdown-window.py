#!/usr/bin/env python3
"""Real-window acceptance for searchable Raycast dropdown compatibility.

This fixture intentionally launches through ``XCAST_DEV_LAUNCH``; it does not
press Return to select the command.  LocalStorage is the authoritative source
for callback assertions, while screenshots and Vision OCR prove the visible
popup/form/list content.  It requires an unlocked macOS session with
Accessibility and screen-recording permission and is not run automatically.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-searchable-dropdown-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
WINDOW_HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
source_dir = Path(__file__).with_name("text-expansion-fixture.swift")
ocr_source = Path(__file__).with_name("oauth-callback.swift")
subprocess.run(["swiftc", str(source_dir), "-o", str(WINDOW_HELPER)], check=True)
subprocess.run(["swiftc", str(ocr_source), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "searchable-dropdown-acceptance",
    "type": "module",
    "commands": [{"name": "dropdowns", "title": "Searchable Dropdown Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/dropdowns.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Color, Form, Icon, List, LocalStorage} from '@raycast/api';

export default function Command() {
  const [page, setPage] = React.useState('form');
  const [region, setRegion] = React.useState('cn');
  const [tags, setTags] = React.useState(['cool']);
  const [category, setCategory] = React.useState('all');
  const [lastEvent, setLastEvent] = React.useState('initial');
  React.useEffect(() => {
    void LocalStorage.setItem('state', JSON.stringify({page, region, tags, category, lastEvent}));
  }, [page, region, tags, category, lastEvent]);

  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Open List Dropdowns', shortcut: {modifiers: ['cmd'], key: 'l'},
      onAction: () => { setPage('list'); setLastEvent('page-list'); }}));

  if (page === 'list') return React.createElement(List, {
    searchBarAccessory: React.createElement(List.Dropdown, {id: 'category', tooltip: 'Category', value: category,
      onChange: value => { setCategory(value); setLastEvent('list-dropdown-onChange'); }},
      React.createElement(List.Dropdown.Item, {value: 'all', title: 'All', icon: Icon.Circle, keywords: ['everything']}),
      React.createElement(List.Dropdown.Item, {value: 'books', title: 'Books', icon: Icon.Book, keywords: ['reading']})),
  }, React.createElement(List.Item, {title: category === 'books' ? 'LIST BOOKS SELECTED' : 'LIST ALL SELECTED',
    subtitle: 'LIST DROPDOWN CALLBACK', icon: {source: Icon.Book, tintColor: Color.Blue}}));

  return React.createElement(Form, {actions},
    React.createElement(Form.Dropdown, {id: 'region', title: 'Region', value: region,
      onChange: value => { setRegion(value); setLastEvent('form-dropdown-onChange'); }},
      React.createElement(Form.Dropdown.Item, {value: 'us', title: 'United States', icon: Icon.Globe, keywords: ['america', 'north']}),
      React.createElement(Form.Dropdown.Item, {value: 'cn', title: 'China', icon: Icon.Globe, keywords: ['asia', 'east']})),
    React.createElement(Form.TagPicker, {id: 'tags', title: 'Tags', value: tags,
      onChange: value => { setTags(value); setLastEvent('tagpicker-onChange'); }},
      React.createElement(Form.TagPicker.Item, {value: 'warm', title: 'Warm', icon: Icon.Sun, keywords: ['heat']}),
      React.createElement(Form.TagPicker.Item, {value: 'cool', title: 'Cool', icon: Icon.Snowflake, keywords: ['chill']})),
    React.createElement(Form.Description, {text: 'FORM DROPDOWN READY'}));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/dropdowns.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Searchable Dropdown Acceptance"}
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


def keys(body):
    osa(body)
    time.sleep(0.35)


def key(name):
    key_codes = {"space": 49, "down": 125, "up": 126, "enter": 36, "escape": 53}
    if name in key_codes:
        keys(f"tell targetProcess to key code {key_codes[name]}")
    else:
        keys(f'tell targetProcess to keystroke "{name}"')


def type_text(value):
    # The fixture forces ABC below so keystroke text is deterministic.
    keys(f'tell targetProcess to keystroke {json.dumps(value)}')


def screenshot(label, popup_only=False):
    image = ARTIFACTS / f"{label}.png"
    window = subprocess.check_output([str(WINDOW_HELPER), "window", str(gui.pid)], text=True).strip()
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    try:
        region = "0.08,0.58,0.85,0.105" if label.startswith("list-") else "0.08,0.64,0.85,0.11"
        command = [str(OCR), "--read-region", str(image), region] if popup_only else [str(OCR), "--read", str(image)]
        text = subprocess.check_output(command, text=True, timeout=8)
    except subprocess.TimeoutExpired as error:
        raise AssertionError(f"OCR {label} timed out; inspect {ARTIFACTS}") from error
    return text


def capture(label, expected=(), forbidden=(), popup_only=False):
    def visible():
        text = screenshot(label, popup_only).lower()
        return all(value.lower() in text for value in expected) and not any(value.lower() in text for value in forbidden)
    wait_for(visible, f"OCR {label}")
    print(f"PASS: {label} OCR", flush=True)


def click(x, y):
    subprocess.run([str(WINDOW_HELPER), "click-window", str(gui.pid), str(x), str(y)], check=True)
    time.sleep(0.4)


original_source = None
try:
    original_source = subprocess.check_output([str(WINDOW_HELPER), "source"], text=True).strip()
    subprocess.run([str(WINDOW_HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(WINDOW_HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    osa('perform action "AXRaise" of window 1 of targetProcess')
    click(300, 40)
    wait_for(lambda: state().get("page") == "form", "Form mount")
    capture("form-initial", ["FORM DROPDOWN READY", "Region", "Tags"])

    # Form.Dropdown: open, prove icon-bearing options are visible, then use a
    # real mouse click to select China and observe the React callback state.
    key("space")
    capture("form-dropdown-options", ["United States", "China"], ["europe"])
    click(310, 175)
    wait_for(lambda: state().get("region") == "cn" and state().get("lastEvent") == "form-dropdown-onChange",
             "Form.Dropdown mouse onChange")

    # Search by keyword and use Down/Up/Enter.  The popup itself must expose
    # the matching title, not merely update an off-screen React state.
    key("space")
    type_text("america")
    # The selected value remains visible in the form below the popup. Scope
    # negative assertions to the popup so it cannot be mistaken for an option.
    capture("form-dropdown-keyword-filter", ["United States"], ["China"], popup_only=True)
    key("down")
    key("up")
    key("enter")
    wait_for(lambda: state().get("region") == "us" and state().get("lastEvent") == "form-dropdown-onChange",
             "Form.Dropdown keyboard onChange")

    # Escape closes the popup without changing the callback value.
    key("space")
    type_text("north")
    key("escape")
    capture("form-dropdown-escape", ["FORM DROPDOWN READY"])

    # Move to TagPicker, search a keyword, and select with Enter.
    key("down")
    key("space")
    type_text("heat")
    capture("tagpicker-keyword-filter", ["Warm"], ["Cool"], popup_only=True)
    key("enter")
    wait_for(lambda: "warm" in state().get("tags", []) and state().get("lastEvent") == "tagpicker-onChange",
             "TagPicker keyboard onChange")

    # Action shortcut switches to List without an extra Return.  Its search
    # accessory is opened with Space, filtered by keyword, then mouse-selected.
    keys('tell targetProcess to keystroke "l" using command down')
    wait_for(lambda: state().get("page") == "list", "List transition")
    key("space")
    type_text("reading")
    capture("list-dropdown-keyword-filter", ["Books"], ["All"], popup_only=True)
    click(310, 145)
    wait_for(lambda: state().get("category") == "books" and state().get("lastEvent") == "list-dropdown-onChange",
             "List.Dropdown mouse onChange")
    capture("list-dropdown-selected", ["LIST BOOKS SELECTED", "LIST DROPDOWN CALLBACK"])
    print(f"PASS: Form.Dropdown, Form.TagPicker, List.Dropdown searchable callbacks and visible filters; artifacts {ARTIFACTS}", flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if original_source:
        subprocess.run([str(WINDOW_HELPER), "source", original_source], check=True)
