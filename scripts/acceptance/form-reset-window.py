#!/usr/bin/env python3
"""Real-window acceptance for ``useForm`` values, errors and reset().

The fixture uses only the public Raycast API.  LocalStorage is the state
oracle, while the screenshot/OCR assertion proves that the native Form fields
were reset as well.  ``--static`` validates the fixture without starting the
host or sending input events.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-form-reset-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
FIXTURE = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "form-reset-acceptance", "type": "module",
    "commands": [{"name": "form-reset", "title": "Form Reset Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/form-reset.js").write_text(r'''
import React from 'react';
import { Action, ActionPanel, Form, LocalStorage } from '@raycast/api';
import { FormValidation, useForm } from '@raycast/utils';

export default function Command() {
  const form = useForm({
    initialValues: { first: 'Alpha', second: 'Beta' },
    validation: { first: FormValidation.Required, second: FormValidation.Required },
    onSubmit: async values => {
      await LocalStorage.setItem('submitted', JSON.stringify(values));
    },
  });
  const firstError = form.itemProps.first.error;
  const secondError = form.itemProps.second.error;
  React.useEffect(() => {
    void LocalStorage.setItem('values', JSON.stringify(form.values));
    void LocalStorage.setItem('errors', JSON.stringify({first: firstError, second: secondError}));
  }, [form.values, firstError, secondError]);
  React.useEffect(() => {
    form.setValidationError('first', 'Required acceptance error');
  }, []);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {
      title: 'Reset Form', shortcut: { modifiers: ['cmd'], key: 'r' },
      onAction: () => form.reset(),
    }),
    React.createElement(Action, {
      title: 'Mark Error', shortcut: { modifiers: ['cmd'], key: 'e' },
      onAction: () => form.setValidationError('first', 'Required acceptance error'),
    }),
    React.createElement(Action.SubmitForm, {title: 'Submit', onSubmit: form.handleSubmit}),
  );
  return React.createElement(Form, {actions},
    React.createElement(Form.TextField, {title: 'First', defaultValue: 'Alpha', ...form.itemProps.first}),
    React.createElement(Form.TextField, {title: 'Second', defaultValue: 'Beta', ...form.itemProps.second}),
  );
}
''')

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true", help="check fixture without opening XCast")
args = parser.parse_args()
if args.static:
    subprocess.run(["node", "--check", str(EXTENSION / "dist/form-reset.js")], check=True)
    source = EXTENSION.joinpath("dist/form-reset.js").read_text()
    for marker in ("useForm", "first", "second", "form.reset", "LocalStorage", "setValidationError"):
        assert marker in source, marker
    print(f"PASS static Form reset fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

# DEVELOPER_DIR is intentionally inherited from the caller.  It selects the
# same SDK as the host build on machines with more than one Xcode installed.
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Form Reset Acceptance"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
gui = None
log = (ARTIFACTS / "launcher.log").open("w")


def wait_for(predicate, label, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def stored_item(name):
    try:
        raw = json.loads(STORAGE.read_text()).get(name)
        return json.loads(raw) if isinstance(raw, str) else raw
    except (FileNotFoundError, json.JSONDecodeError, TypeError):
        return None


def osa(script):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
{script}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def click(x, y):
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), str(x), str(y)], check=True)


def replace_field(y, text):
    # Form fields are vertically ordered; these coordinates are relative to
    # the XCast window and deliberately go through CGEvent keyboard input.
    click(330, y)
    osa('tell p to key code 0 using command down')  # Cmd+A
    subprocess.run([str(FIXTURE), "type", text], check=True)


def screenshot_text(label):
    image = ARTIFACTS / f"{label}.png"
    window = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    return subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8)


def assert_reset_ocr():
    def check():
        try:
            text = screenshot_text("reset-form")
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return False
        compact = "".join(text.split()).lower()
        return "alpha" in compact and "beta" in compact and "requiredacceptanceerror" not in compact
    wait_for(check, "OCR reset values and cleared error")
    print("PASS: native Form displays Alpha/Beta and no validation error", flush=True)


try:
    original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "window creation")
    osa('perform action "AXRaise" of window 1 of p')
    click(330, 90)
    wait_for(lambda: stored_item("values") == {"first": "Alpha", "second": "Beta"}, "initial values")
    # The first action-installed error verifies reset clears errors, not only
    # the text values.  Wait for it before changing either native field.
    wait_for(lambda: stored_item("errors") == {"first": "Required acceptance error"}, "initial validation error")
    screenshot_text("initial-form")
    replace_field(90, "Changed First")
    # The validation message disappears after editing; navigate by field order.
    osa('tell p to key code 125')
    osa('tell p to key code 0 using command down')
    subprocess.run([str(FIXTURE), "type", "Changed Second"], check=True)
    wait_for(lambda: stored_item("values") == {"first": "Changed First", "second": "Changed Second"},
             "both keyboard-edited values")
    osa('tell p to keystroke "e" using command down')
    wait_for(lambda: stored_item("errors") == {"first": "Required acceptance error"}, "error before reset")
    screenshot_text("edited-form")
    # Cmd+R invokes the public Action shortcut in the native action panel.
    click(330, 90)
    osa('tell p to keystroke "r" using command down')
    wait_for(lambda: stored_item("values") == {"first": "Alpha", "second": "Beta"}, "form.reset values")
    wait_for(lambda: stored_item("errors") == {}, "form.reset errors")
    assert_reset_ocr()
    print(f"PASS: useForm keyboard edits, reset(), LocalStorage and native OCR; artifacts {ARTIFACTS}", flush=True)
finally:
    if gui is not None:
        gui.terminate()
        try:
            gui.wait(timeout=10)
        except subprocess.TimeoutExpired:
            gui.send_signal(signal.SIGKILL)
            gui.wait(timeout=5)
    log.close()
    if 'original_source' in globals():
        subprocess.run([str(FIXTURE), "source", original_source], check=True)
