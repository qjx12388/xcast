#!/usr/bin/env python3
"""Real-window acceptance for native Form.DatePicker and Action.PickDate.

The fixture uses only deterministic dates and accepts the native NSDatePicker
with Return (and cancels with Escape).  It records callback values in the
extension's LocalStorage, so the assertions cover the host-to-React roundtrip
as well as the visible native modal.  Requires an unlocked macOS session with
Accessibility permission.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-date-picker-", dir="/tmp"))
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
WINDOW_HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(WINDOW_HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "date-picker-acceptance",
    "type": "module",
    "commands": [{"name": "dates", "title": "Date Picker Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/dates.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Form, LocalStorage} from '@raycast/api';

const DATE = '2026-11-02';
const DATE_TIME = '2026-11-02 14:30:00';
const MIN = new Date('2026-11-01T00:00:00');
const MAX = new Date('2026-11-03T23:59:59');
const pad = value => String(value).padStart(2, '0');
const localDate = value => `${value.getFullYear()}-${pad(value.getMonth() + 1)}-${pad(value.getDate())}`;
const localDateTime = value => `${localDate(value)} ${pad(value.getHours())}:${pad(value.getMinutes())}:${pad(value.getSeconds())}`;

export default function Command() {
  const [date, setDate] = React.useState(DATE);
  const [dateTime, setDateTime] = React.useState(DATE_TIME);
  const [picked, setPicked] = React.useState('none');
  const [dateChanges, setDateChanges] = React.useState(0);
  const [dateTimeChanges, setDateTimeChanges] = React.useState(0);
  const [pickedChanges, setPickedChanges] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('state', JSON.stringify({date, dateTime, picked, dateChanges, dateTimeChanges, pickedChanges}));
  }, [date, dateTime, picked, dateChanges, dateTimeChanges, pickedChanges]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action.PickDate, {title: 'Pick Action Date', type: Form.DatePicker.Type.Date,
      min: new Date('2026-11-02T00:00:00'), max: new Date('2026-11-02T00:00:00'),
      onChange: value => { setPicked(localDate(value)); setPickedChanges(n => n + 1); }}));
  return React.createElement(Form, {actions},
    React.createElement(Form.DatePicker, {id: 'date', title: 'Date', type: Form.DatePicker.Type.Date,
      value: new Date(`${date}T00:00:00`), min: MIN, max: MAX,
      onChange: value => { setDate(localDate(value)); setDateChanges(n => n + 1); }}),
    React.createElement(Form.DatePicker, {id: 'dateTime', title: 'Date Time', type: Form.DatePicker.Type.DateTime,
      value: new Date(dateTime.replace(' ', 'T')), min: MIN, max: MAX,
      onChange: value => { setDateTime(localDateTime(value)); setDateTimeChanges(n => n + 1); }}),
    React.createElement(Form.Description, {text: 'DATE PICKER READY'}));
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/dates.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Date Picker Acceptance"}
# The host canonicalizes extension roots before deriving the storage ID;
# macOS exposes /tmp as /private/tmp, so resolve the path here as well.
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION.resolve()).encode()).hexdigest() / "storage.json"
LOG = (ARTIFACTS / "launcher.log").open("w")
gui = None


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def state():
    try:
        raw = json.loads(STORAGE.read_text())
        return json.loads(raw.get("state", "{}"))
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def osa(body):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def key(code):
    osa(f"tell targetProcess to key code {code}")
    time.sleep(0.5)


def modal_visible(message):
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
repeat with candidate in windows of targetProcess
if exists (UI element {json.dumps(message)} of candidate) then return "yes"
end repeat
end tell
return "no"'''
    return subprocess.check_output(["osascript", "-e", script], text=True).strip() == "yes"


def select_calendar_day(day):
    """Click a day in the first week of the fixed November 2026 fixture."""
    osa('perform action "AXRaise" of window 1 of targetProcess')
    time.sleep(0.3)
    subprocess.run([str(WINDOW_HELPER), "click-window", str(gui.pid),
                    str(108 + (day - 1) * 19), "306", "--any-layer"], check=True)
    time.sleep(0.3)


def boundary(label):
    """Persist screenshot, OCR, and accessibility evidence for a transition."""
    image = ARTIFACTS / f"{label}.png"
    try:
        window = subprocess.check_output([str(WINDOW_HELPER), "window", str(gui.pid), "--any-layer"], text=True).strip()
        subprocess.run(["screencapture", "-x", "-o", "-l", window, str(image)], check=True)
    except subprocess.CalledProcessError as error:
        (ARTIFACTS / f"{label}.ocr.txt").write_text(f"Window capture failed: {error}\n")
        return
    try:
        ocr = subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        ocr = f"OCR snapshot failed: {error}\n"
    (ARTIFACTS / f"{label}.ocr.txt").write_text(ocr)
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set output to ""
repeat with candidate in windows of targetProcess
set output to output & "WINDOW: " & (name of candidate as text) & linefeed
repeat with itemRef in (entire contents of candidate)
try
set output to output & (role description of itemRef as text) & ":" & (name of itemRef as text) & linefeed
end try
end repeat
end repeat
return output
end tell'''
    try:
        dump = subprocess.check_output(["osascript", "-e", script], text=True, timeout=5)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        dump = f"AX snapshot failed: {error}\n"
    (ARTIFACTS / f"{label}.ax.txt").write_text(dump)


def ocr_present(message, label):
    """Capture and match rendered text; GPUI labels are not AX elements."""
    boundary(label)
    try:
        text = (ARTIFACTS / f"{label}.ocr.txt").read_text().lower()
    except OSError:
        return False
    return "".join(message.lower().split()) in "".join(text.split())


def focus_command():
    subprocess.run([str(WINDOW_HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    time.sleep(0.3)


try:
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(WINDOW_HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    osa('perform action "AXRaise" of window 1 of targetProcess')
    focus_command()
    wait_for(lambda: state().get("date") == "2026-11-02", "Date form initial state")
    boundary("01-initial-form")
    assert state().get("dateChanges") == 0 and state().get("dateTimeChanges") == 0

    # Form.DatePicker date-only: native dialog opens on the initial value and
    # accepts it; min/max are the surrounding selectable range.
    key(49)  # Space
    wait_for(lambda: modal_visible("Choose Date"), "native date modal")
    boundary("02-date-picker-before-accept")
    key(125)  # Move the selected day down to the min bound (Nov 1).
    key(36)  # Choose
    wait_for(lambda: state().get("dateChanges") == 1, "date callback")
    boundary("03-date-picker-after-accept")
    assert state().get("date") == "2026-11-01", state()
    print("PASS: native date picker changed and accepted date at min bound")

    # The calendar is a second interactive control bound to the same value.
    # Select the next day with the calendar and verify the React
    # callback receives the calendar selection, not the previous text value.
    key(49)
    wait_for(lambda: modal_visible("Choose Date"), "native calendar modal")
    boundary("03-calendar-before-selection")
    select_calendar_day(2)
    boundary("03-calendar-selected")
    key(36)
    wait_for(lambda: state().get("dateChanges") == 2, "calendar callback")
    assert state().get("date") == "2026-11-02", state()
    boundary("03-calendar-after-selection")
    print("PASS: native calendar changed the selected date")

    # Date-time: Escape must dismiss the native dialog without invoking the
    # React callback, then Return accepts the same initial date-time.
    key(125)  # Down to Date Time
    key(49)
    wait_for(lambda: modal_visible("Choose Date and Time"), "native date-time modal")
    key(53)  # Escape / Cancel
    wait_for(lambda: state().get("dateTimeChanges") == 0, "date-time cancel")
    key(49)
    wait_for(lambda: modal_visible("Choose Date and Time"), "native date-time modal retry")
    boundary("04-date-time-before-accept")
    key(36)
    wait_for(lambda: state().get("dateTimeChanges") == 1, "date-time callback")
    boundary("05-date-time-after-accept")
    assert state().get("dateTime") == "2026-11-02 14:30:00", state()
    print("PASS: native date-time picker cancel and accept")

    key(49)
    wait_for(lambda: modal_visible("Choose Date and Time"), "date-time calendar modal")
    boundary("05-date-time-calendar-before-selection")
    select_calendar_day(3)
    boundary("05-date-time-calendar-selected")
    key(36)
    wait_for(lambda: state().get("dateTimeChanges") == 2, "date-time calendar callback")
    boundary("05-date-time-calendar-after-selection")
    assert state().get("dateTime") == "2026-11-03 14:30:00", state()

    # Action.PickDate opens the native picker directly. Cmd-K opens the action
    # panel; Return invokes the action and immediately presents NSDatePicker.
    osa('keystroke "k" using command down')
    time.sleep(0.5)
    key(36)
    wait_for(lambda: modal_visible("Choose Date"), "Action.PickDate native modal")
    boundary("06-pick-date-picker-before-cancel")
    key(53)  # Escape / Cancel must not call onChange.
    wait_for(lambda: state().get("pickedChanges") == 0, "Action.PickDate cancel")
    boundary("07-pick-date-after-cancel")
    assert state().get("picked") == "none", state()

    # Reopen the action and accept. There is no intermediate Form and no
    # second SubmitForm/Return step: one native confirmation is sufficient.
    osa('keystroke "k" using command down')
    time.sleep(0.5)
    key(36)
    wait_for(lambda: modal_visible("Choose Date"), "Action.PickDate native modal retry")
    boundary("08-pick-date-picker-before-accept")
    key(36)
    wait_for(lambda: state().get("pickedChanges") == 1, "Action.PickDate callback")
    boundary("09-pick-date-after-accept")
    assert state().get("picked") == "2026-11-02", state()
    print(f"PASS: native Form.DatePicker and Action.PickDate acceptance; artifacts: {ARTIFACTS}")
finally:
    if gui is not None:
        boundary("99-final")
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    LOG.close()
