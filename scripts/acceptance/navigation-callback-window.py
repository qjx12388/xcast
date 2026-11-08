#!/usr/bin/env python3
"""Native acceptance for Action.Push/useNavigation and onPop callbacks.

This is an opt-in macOS test: it needs the ad-hoc XCast bundle, an unlocked
desktop, and Accessibility/screen-recording grants.  The fixture records the
callback state in LocalStorage; OCR is only used to retain visible-window
evidence.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-navigation-callback-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "navigation-callback-acceptance", "type": "module",
    "commands": [{"name": "navigation", "title": "Navigation Callback Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/navigation.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Detail, List, LocalStorage, useNavigation} from '@raycast/api';

function Page({setState}) {
  const navigation = useNavigation();
  return React.createElement(Detail, {
    markdown: '# PUSHED PAGE\n\nPUSH CALLBACK OK',
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Pop Page', shortcut: {modifiers: ['cmd'], key: 'b'},
        onAction: () => navigation.pop()})),
  });
}

export default function Command() {
  const [state, setState] = React.useState('ROOT');
  React.useEffect(() => { void LocalStorage.setItem('state', state); }, [state]);
  const page = React.createElement(Page, {setState});
  return React.createElement(List, null,
    React.createElement(List.Item, {title: state === 'ROOT' ? 'ROOT PAGE' : 'RETURNED PAGE',
      subtitle: state === 'ROOT' ? 'NAVIGATION READY' : 'POP CALLBACK OK',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.Push, {title: 'Push Page', shortcut: {modifiers: ['cmd'], key: 'p'},
          target: page, onPush: () => setState('PUSHED'), onPop: () => setState('RETURNED')}))
    }));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/navigation.js")], check=True)

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true", help="validate the generated fixture without opening a window")
if parser.parse_args().static:
    print(f"PASS static navigation callback fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Navigation Callback Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
gui = None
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
        return json.loads(STORAGE.read_text()).get("state")
    except (FileNotFoundError, json.JSONDecodeError):
        return None


def activate():
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
tell p to keystroke "p" using command down
end tell'''], check=True, stdout=subprocess.DEVNULL)


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"
    def visible():
        window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
        try:
            text = subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        return "".join(expected.split()).lower() in "".join(text.split()).lower()
    wait_for(visible, f"{expected!r} missing from {label}")


try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    wait_for(lambda: state() == "ROOT", "root view")
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window 1 of p
end tell'''], check=True, stdout=subprocess.DEVNULL)
    capture("root", "ROOT PAGE")
    activate()
    wait_for(lambda: state() == "PUSHED", "onPush callback")
    capture("pushed", "PUSHED PAGE")
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
tell p to keystroke "k" using command down
end tell'''], check=True, stdout=subprocess.DEVNULL)
    capture("detail-actions", "Search for actions")
    subprocess.run([str(HELPER), "key-code", "53"], check=True)
    capture("detail-actions-closed", "PUSHED PAGE")
    subprocess.run([str(HELPER), "move-window", str(gui.pid), "24", "32"], check=True)
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "24", "32"], check=True)
    wait_for(lambda: state() == "RETURNED", "header back button onPop callback")
    capture("header-returned", "POP CALLBACK OK")
    activate()
    wait_for(lambda: state() == "PUSHED", "second onPush callback")
    capture("pushed-again", "PUSHED PAGE")
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
tell p to keystroke "b" using command down
end tell'''], check=True, stdout=subprocess.DEVNULL)
    wait_for(lambda: state() == "RETURNED", "onPop callback")
    capture("returned", "POP CALLBACK OK")
    print(f"PASS: Action.Push, onPush, Detail action panel, header back button, useNavigation.pop and onPop; artifacts {ARTIFACTS}")
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if "original_source" in globals():
        subprocess.run([str(HELPER), "source", original_source], check=True)
