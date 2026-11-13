#!/usr/bin/env python3
"""Serial real Pinyin acceptance: physical keycodes, owned captures, SDK oracles."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-ime-", dir="/tmp")).resolve()
HELPER = ARTIFACTS / "helper"
AX = ARTIFACTS / "ax"
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/native-ax.swift"), "-o", str(AX)], check=True)
subprocess.run([str(AX), "--check-input"], check=True)
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/text-expansion-fixture.swift"), "-o", str(HELPER)], check=True)

def native(*args):
    return subprocess.check_output([str(HELPER), *map(str, args)], text=True).strip()

original_source = native("source")
source = "com.apple.inputmethod.SCIM.ITABC"
assert source in native("sources").splitlines(), "enable system Simplified Chinese Pinyin first"
extension = ARTIFACTS / "extension"
(extension / "dist").mkdir(parents=True)
(extension / "package.json").write_text(json.dumps({"name": "ime-fixture", "type": "module", "commands": [
    {"name": "ime", "title": "Real IME Acceptance", "mode": "view"}]}))
(extension / "dist/ime.js").write_text('''
import React from 'react';
import {Action, ActionPanel, Form, List, LocalStorage} from '@raycast/api';
export default function Command() {
 const [form, setForm] = React.useState(false);
 const [query, setQuery] = React.useState('');
 const [draft, setDraft] = React.useState('');
 const [count, setCount] = React.useState(0);
 React.useEffect(() => { void LocalStorage.setItem('state', JSON.stringify({form,query,draft,count})); }, [form,query,draft,count]);
 const actions = React.createElement(ActionPanel, null,
   React.createElement(Action, {title:'你好 Action', onAction:()=>setCount(n=>n+1)}),
   React.createElement(Action, {title:'Open Form', shortcut:{modifiers:['cmd','shift'],key:'f'}, onAction:()=>setForm(true)}));
 if(form) return React.createElement(Form, {actions}, React.createElement(Form.TextField, {id:'draft', title:'IME Draft', value:draft, onChange:setDraft}));
 return React.createElement(List, {filtering:false, searchText:query, onSearchTextChange:setQuery},
   React.createElement(List.Item, {id:'ime', title:'REAL IME FIXTURE', subtitle:'Synthetic text only', actions}));
}
''')
subprocess.run(["node", "--check", str(extension / "dist/ime.js")], check=True)
env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"), "XCAST_DEV_LAUNCH": "Real IME Acceptance"}
subprocess.run([str(BINARY), "extension-add", str(extension)], env=env, check=True)
storage = ARTIFACTS / "data/extensions" / hashlib.sha256(str(extension).encode()).hexdigest() / "storage.json"
log = (ARTIFACTS / "launcher.log").open("w")
gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)
observations = []

def state():
    try:
        return json.loads(json.loads(storage.read_text())["state"])
    except (OSError, ValueError, KeyError):
        return {}

def wait(predicate, label):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}: {state()}")

def osa(body):
    subprocess.run(["osascript", "-e", f'tell application "System Events"\nset p to first process whose unix id is {gui.pid}\nset frontmost of p to true\n{body}\nend tell'], check=True, stdout=subprocess.DEVNULL)

def key(code, modifiers=None):
    if modifiers:
        osa(f'tell p to key code {code} using {{{modifiers}}}')
    else:
        native("key-code", code, "--session-tap")
    time.sleep(.25)

def snapshot(label):
    window = native("window", gui.pid)
    subprocess.run(["screencapture", "-x", "-o", "-l", window, str(ARTIFACTS / f"{label}.png")], check=True)
    for index, candidate in enumerate(json.loads(native("ime-windows"))):
        subprocess.run(["screencapture", "-x", "-o", "-l", str(candidate), str(ARTIFACTS / f"{label}-candidate-{index}.png")], check=True)
    observations.append({"label": label, "state": state(), "source": native("source")})
    (ARTIFACTS / "result.json").write_text(json.dumps(observations, ensure_ascii=False, indent=2))

def compose():
    native("source", source)
    native("source", "com.apple.keylayout.ABC")
    # Switch inside the focused application so its NSTextInputContext activates Pinyin.
    key(49, "control down")
    assert native("source") == source, "Ctrl+Space did not activate Pinyin"
    native("key-code", 45, 34, 4, 0, 31, "--session-tap")  # n i h a o; no Unicode override
    time.sleep(.5)

try:
    wait(lambda: bool(state()), "fixture startup")
    osa('perform action "AXRaise" of window 1 of p')
    native("click-window", gui.pid, 300, 40)
    time.sleep(.3)
    native("source", "com.apple.keylayout.ABC")
    native("type", "prefix-", "--session-tap")
    wait(lambda: state().get("query") == "prefix-", "ASCII prefix")
    compose()
    snapshot("main-composing")
    assert state()["count"] == 0
    key(49)  # Pinyin Space chooses the first Chinese candidate
    snapshot("main-committed")
    wait(lambda: state().get("query") == "prefix-你好", "Pinyin commit")
    assert state()["count"] == 0, "IME commit dispatched the action"
    key(36)
    wait(lambda: state().get("count") == 1, "post-commit action")
    key(40, "command down")
    compose()
    snapshot("actions-composing")
    assert state()["count"] == 1
    key(36)  # Pinyin Return commits the romanization, without dispatch
    snapshot("actions-romanization")
    assert state()["count"] == 1
    key(0, "command down")
    key(51)
    compose()
    key(49)
    snapshot("actions-committed")
    assert state()["count"] == 1
    key(36)
    wait(lambda: state().get("count") == 2, "Chinese filtered action")
    assert state()["query"] == "prefix-你好", "action search changed main query"
    key(40, "command down")
    compose()
    key(51)  # delete within composition
    snapshot("actions-backspace")
    key(53)  # cancel composition; panel must remain
    snapshot("actions-cancelled")
    assert state()["count"] == 2
    key(53)  # close actions
    key(3, "command down, shift down")
    wait(lambda: state().get("form") is True, "open form")
    time.sleep(.7)  # React storage precedes the host's Form snapshot.
    snapshot("form-initial")
    compose()
    snapshot("form-composing")
    key(49)
    wait(lambda: state().get("draft") == "你好", "Form Pinyin commit")
    assert state()["count"] == 2
    snapshot("form-committed")
    print("PASS real Pinyin main/ActionPanel/Form commit, cancellation, backspace and dispatch guards", ARTIFACTS)
finally:
    try:
        gui.terminate()
        try:
            gui.wait(timeout=10)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait()
    finally:
        try:
            native("source", original_source)
        finally:
            log.close()
