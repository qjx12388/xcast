#!/usr/bin/env python3
"""End-to-end process bridge acceptance in an isolated XCast window.

This deliberately exercises the untrusted extension -> host -> native process
boundary, including the native approval dialog, timeout, and AbortSignal.
"""
import ast
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-process-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
CALLBACK = ARTIFACTS / "ocr-helper"
for source, output in (("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", CALLBACK)):
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
# Launch through the same search/Enter path a user uses.  The debug auto-launch
# hook can start the worker before the view session is attached, leaving a
# search overlay over a mounted extension (and making keyboard acceptance
# nondeterministic).
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "process-acceptance", "type": "module",
    "commands": [{"name": "process", "title": "Process Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/process.js").write_text(r'''
import React from 'react';
import { Action, ActionPanel, List, LocalStorage } from '@raycast/api';
import { runAppleScript, useExec } from '@raycast/utils';

function save(status, extra = {}) {
  return LocalStorage.setItem('snapshot', JSON.stringify({status, ...extra}));
}
export default function Command() {
  const [enabled, setEnabled] = React.useState(false);
  const [execArgs, setExecArgs] = React.useState(['WAIT']);
  const [status, setStatus] = React.useState('READY');
  React.useEffect(() => { void save('READY'); }, []);
  const exec = useExec('/bin/echo', execArgs, {execute: enabled, onData: value => {
    setStatus(String(value).trim()); void save('EXEC OK', {data: String(value).trim()});
  }, onError: error => { setStatus('EXEC ERROR'); void save('EXEC ERROR', {error: error.message}); }});
  const execute = () => { setExecArgs(['EXEC OK']); setEnabled(true); void save('EXEC STARTED'); };
  const retry = () => { exec.revalidate(); void save('EXEC RETRY'); };
  const apple = async () => { setStatus('APPLE RUNNING'); void save('APPLE RUNNING');
    try { const value = await runAppleScript('return "APPLE OK"'); setStatus(String(value).trim()); await save('APPLE OK', {data: String(value).trim()}); }
    catch (error) { setStatus('APPLE ERROR'); await save('APPLE ERROR', {error: error.message}); }
  };
  const timeout = async () => { setStatus('TIMEOUT RUNNING'); void save('TIMEOUT RUNNING');
    try { await runAppleScript('delay 2\nreturn "late"', {timeout: 20}); await save('TIMEOUT FAILED'); setStatus('TIMEOUT FAILED'); }
    catch (error) { setStatus(error.timedOut ? 'TIMEOUT OK' : 'TIMEOUT ERROR'); await save(error.timedOut ? 'TIMEOUT OK' : 'TIMEOUT ERROR', {error: error.message}); }
  };
  const cancel = async () => { const controller = new AbortController(); setStatus('CANCEL RUNNING'); void save('CANCEL RUNNING');
    const timer = setTimeout(() => controller.abort(), 40);
    try { await runAppleScript('delay 2\nreturn "late"', {signal: controller.signal}); await save('CANCEL FAILED'); setStatus('CANCEL FAILED'); }
    catch (error) { setStatus(error.name === 'AbortError' ? 'CANCEL OK' : 'CANCEL ERROR'); await save(error.name === 'AbortError' ? 'CANCEL OK' : 'CANCEL ERROR', {error: error.message}); }
    finally { clearTimeout(timer); }
  };
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title:'Run useExec', shortcut:{modifiers:['cmd'],key:'e'}, onAction:execute}),
    React.createElement(Action, {title:'Retry useExec', shortcut:{modifiers:['cmd'],key:'r'}, onAction:retry}),
    React.createElement(Action, {title:'Run AppleScript', shortcut:{modifiers:['cmd'],key:'a'}, onAction:apple}),
    React.createElement(Action, {title:'Timeout', shortcut:{modifiers:['cmd'],key:'t'}, onAction:timeout}),
    React.createElement(Action, {title:'Cancel', shortcut:{modifiers:['cmd'],key:'c'}, onAction:cancel}));
  return React.createElement(List, null, React.createElement(List.Item, {title: status, actions}));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/process.js")], check=True)
ast.parse(Path(__file__).read_text())
gui = None
log = (ARTIFACTS / "launcher.log").open("w")

def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate(): return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def stored():
    try: return json.loads(STORAGE.read_text())
    except (FileNotFoundError, json.JSONDecodeError): return {}

def snapshot():
    try: return json.loads(stored().get("snapshot", "{}"))
    except json.JSONDecodeError: return {}

def osa(body, pid=None):
    target = pid or gui.pid
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {target}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)

def shortcut(letter):
    focus_window()
    osa(f'tell targetProcess to keystroke "{letter}" using command down')

def focus_window():
    """Raise and click the owned window immediately before sending a shortcut."""
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0, "owned window")
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)

def window_text(label):
    window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
    image = ARTIFACTS / f"{label}.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    return subprocess.check_output([str(CALLBACK), "--read", str(image)], text=True)

def wait_ready():
    def ready():
        try:
            text = window_text("ready")
            # The title in the search bar is not sufficient: it is visible
            # while the worker is still mounting. Require the persisted React
            # mount marker and the rendered item text.
            return snapshot().get("status") == "READY" and "READY" in text
        except (subprocess.CalledProcessError, FileNotFoundError):
            return False
    wait_for(ready, "extension ready window")

def alert_pid():
    for line in subprocess.check_output(["ps", "-axo", "pid=,ppid=,args="], text=True).splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[1] == str(gui.pid) and parts[2].startswith("/usr/bin/osascript ") and any(s in parts[2] for s in ("Allow extension execution?", "Run extension", "Allow process")):
            return int(parts[0])
    return None

def confirm(approve):
    try:
        wait_for(alert_pid, "native process approval")
    except AssertionError as error:
        try:
            diagnostic = window_text("approval-missing")
        except Exception:
            diagnostic = "<OCR unavailable>"
        raise AssertionError(f"{error}; main-window OCR={diagnostic!r}") from error
    pid = alert_pid()
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(pid), "--any-layer"], capture_output=True).returncode == 0, "approval window")
    time.sleep(.4)
    window = subprocess.check_output([str(HELPER), "window", str(pid), "--any-layer"], text=True).strip()
    image = ARTIFACTS / f"approval-{time.monotonic_ns()}.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    text = subprocess.check_output([str(CALLBACK), "--read", str(image)], text=True)
    assert any(s in text for s in ("Allow extension execution", "Run extension", "Allow process")), text
    # The trusted dialog identifies the installed directory, not manifest.name.
    assert EXTENSION.parent.name.replace("-", "") in text.replace("-", "").replace("\n", "").replace(" ", ""), text
    osa(f'tell targetProcess to key code {36 if approve else 53}', pid)
    wait_for(lambda: alert_pid() is None, "approval dismissed")

def capture(label, expected):
    focus_window()
    image = ARTIFACTS / f"{label}.png"
    def visible():
        window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
        text = subprocess.check_output([str(CALLBACK), "--read", str(image)], text=True)
        return all(value in text for value in expected)
    try:
        wait_for(visible, label)
    except AssertionError as error:
        try:
            diagnostic = subprocess.check_output([str(CALLBACK), "--read", str(image)], text=True)
        except Exception:
            diagnostic = "<OCR unavailable>"
        raise AssertionError(f"{error}; OCR={diagnostic!r}") from error
    print(f"PASS: {label}", flush=True)

try:
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0, "window creation")
    focus_window()
    subprocess.run([str(HELPER), "type", "Process Acceptance"], check=True)
    osa('tell targetProcess to key code 36')
    wait_ready()
    shortcut('e'); confirm(False)
    wait_for(lambda: snapshot().get("status") == "EXEC ERROR", "rejected useExec")
    capture("rejected", ["EXEC ERROR"])
    shortcut('r'); confirm(True)
    wait_for(lambda: snapshot().get("status") == "EXEC OK", "approved useExec")
    capture("exec", ["EXEC OK"])
    shortcut('a'); confirm(True)
    wait_for(lambda: snapshot().get("status") == "APPLE OK", "AppleScript")
    capture("apple", ["APPLE OK"])
    shortcut('t'); confirm(True)
    wait_for(lambda: snapshot().get("status") == "TIMEOUT OK", "timeout")
    capture("timeout", ["TIMEOUT OK"])
    shortcut('c'); confirm(True)
    wait_for(lambda: snapshot().get("status") == "CANCEL OK", "cancel")
    capture("cancel", ["CANCEL OK"])
    print(f"PASS: useExec reject/allow, AppleScript, timeout, cancellation; artifacts {ARTIFACTS}", flush=True)
finally:
    if gui is not None:
        pending = alert_pid()
        if pending:
            try: os.kill(pending, 15)
            except ProcessLookupError: pass
        gui.terminate(); gui.wait(timeout=10)
    subprocess.run([str(HELPER), "source", original_source], check=False)
    log.close()
