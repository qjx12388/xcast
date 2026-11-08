#!/usr/bin/env python3
"""Opt-in native acceptance for the Raycast-compatible ActionPanel.

The fixture is deliberately public-SDK-only.  LocalStorage is the callback
oracle; screenshots and OCR retain evidence that the native overlay was
actually visible.  Normal mode needs a built XCast bundle plus macOS
Accessibility and Screen Recording grants.  ``--static`` never starts XCast.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from PIL import Image, ImageCms

ROOT = Path.cwd()
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-action-panel-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
EXTENSION.joinpath("assets").mkdir()
for name, color in (("extension", "#00ff00"), ("command", "#ff00ff")):
    Image.new("RGB", (32, 32), color).save(EXTENSION / f"assets/{name}.png")

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "action-panel-acceptance", "type": "module", "icon": "assets/extension.png",
    "commands": [{"name": "panel", "title": "Action Panel Acceptance", "mode": "view", "icon": "assets/command.png"},
                 {"name": "form", "title": "Action Search Form Acceptance", "mode": "view"},
                 {"name": "choice", "title": "Choice Form Acceptance", "mode": "view"},
                 {"name": "empty", "title": "Empty Form Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/panel.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Icon, List, LocalStorage, useActionPanel} from '@raycast/api';

const many = Array.from({length: 48}, (_, i) => i + 1);
async function bump(key) {
  const value = Number(await LocalStorage.getItem(key) ?? 0) + 1;
  await LocalStorage.setItem(key, String(value));
  return value;
}

export default function Command() {
  const [counts, setCounts] = React.useState({keyboardFirst: 0, keyboardSecond: 0,
    mouse: 0, submenuOpened: 0, nested: 0, override: 0, scroll: 0});
  const [overridden, setOverridden] = React.useState(false);
  const panel = useActionPanel();
  const run = key => async () => {
    const value = await bump(key);
    setCounts(previous => ({...previous, [key]: value}));
  };
  const override = async () => {
    await bump('overrideOpened');
    setOverridden(true);
  };
  React.useEffect(() => {
    const serialized = JSON.stringify({...counts, overridden});
    void LocalStorage.setItem('state', serialized);
    if (overridden) {
      panel.update(React.createElement(ActionPanel, {title: 'Override Actions'},
        React.createElement(Action, {title: 'Override Only Action', onAction: run('override')})));
    }
  }, [counts, overridden]);
    const actionPanel = React.createElement(ActionPanel, {title: 'Acceptance Panel Overlay'},
    React.createElement(Action, {title: 'Keyboard First', icon: Icon.Star, onAction: run('keyboardFirst')}),
    React.createElement(Action, {title: 'Keyboard Second', shortcut: {modifiers: ['cmd', 'shift'], key: 'return'}, onAction: run('keyboardSecond')}),
    React.createElement(Action, {title: 'Mouse Action', shortcut: {modifiers: [], key: 'h'}, style: Action.Style.Destructive, onAction: run('mouse')}),
    React.createElement(ActionPanel.Submenu, {title: 'Open Submenu',
      onOpen: () => setCounts(previous => ({...previous, submenuOpened: previous.submenuOpened + 1}))},
      React.createElement(Action, {title: 'Nested Action', onAction: run('nested')})),
    React.createElement(Action, {title: 'Override Actions', onAction: override}),
    React.createElement(ActionPanel.Section, {title: 'Overflow Actions'},
      many.map(number => React.createElement(Action, {key: number,
        shortcut: number >= 45 ? {modifiers: ['cmd'], key: ['a', 'c', 'x', 'v'][number - 45]} : undefined,
        title: `Scrollable Action ${String(number).padStart(2, '0')}` + (number === 48 ? ' with a deliberately long title that must stay on one line and preserve the popup width' : ''),
        onAction: run('scroll')}))));
  return React.createElement(List, {searchBarPlaceholder: 'Search extension content', filtering: false,
    onSearchTextChange: text => { void LocalStorage.setItem('mainQuery', text); }},
    React.createElement(List.Item, {title: 'ACTION PANEL READY', subtitle: overridden ? 'OVERRIDE READY' : 'NATIVE READY',
      actions: actionPanel}),
    React.createElement(List.Item, {title: `STATE keyboard=${counts.keyboardFirst + counts.keyboardSecond} mouse=${counts.mouse} submenu=${counts.nested} override=${counts.override}`}),
  );
}
''')

EXTENSION.joinpath("dist/form.js").write_text(r'''
import React from 'react';
import {Action, ActionPanel, Form, LocalStorage} from '@raycast/api';
export default function Command() {
  const [draft, setDraft] = React.useState('draft');
  const primaryCount = React.useRef(0);
  React.useEffect(() => { void LocalStorage.setItem('formDraft', draft); }, [draft]);
  return React.createElement(Form, {actions: React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'First Form Action', onAction: () => LocalStorage.setItem('formWrongAction', ++primaryCount.current)}),
    React.createElement(Action, {title: 'Save Draft', onAction: () => LocalStorage.setItem('formSubmitted', draft)}))},
    React.createElement(Form.TextField, {id: 'draft', title: 'Draft', value: draft, onChange: setDraft}));
}
''')

for kind in ("choice", "empty"):
    EXTENSION.joinpath(f"dist/{kind}.js").write_text('''
import React from 'react';
import {Action, ActionPanel, Form, LocalStorage} from '@raycast/api';
export default function Command() {
  const [checked, setChecked] = React.useState(false);
  const [option, setOption] = React.useState('one');
  const [count, setCount] = React.useState(0);
  React.useEffect(() => { void LocalStorage.setItem('%sState', JSON.stringify({checked, option, count})); }, [checked, option, count]);
  return React.createElement(Form, {actions: React.createElement(ActionPanel, null,
    React.createElement(Action, {title:'Count Action', shortcut:{modifiers:['cmd'],key:'d'}, onAction:()=>setCount(n=>n+1)}))},
    %s);
}
''' % (kind, "React.createElement(Form.Checkbox, {id:'checked',title:'Toggle',label:'Enabled',value:checked,onChange:setChecked}), React.createElement(Form.Dropdown, {id:'option',title:'Option',value:option,onChange:setOption}, React.createElement(Form.Dropdown.Item,{value:'one',title:'One'}), React.createElement(Form.Dropdown.Item,{value:'two',title:'Two'}))" if kind == "choice" else "null"))

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true", help="validate fixture without opening a window")
args = parser.parse_args()
if args.static:
    for source in ("panel.js", "form.js", "choice.js", "empty.js"):
        subprocess.run(["node", "--check", str(EXTENSION / "dist" / source)], check=True)
    source = EXTENSION.joinpath("dist/panel.js").read_text()
    for marker in ("useActionPanel", "ActionPanel.Submenu", "onOpen", "Scrollable Action", "LocalStorage"):
        assert marker in source, marker
    print(f"PASS static ActionPanel fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

for source, output in [("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", OCR)]:
    subprocess.run(["swiftc", str(ROOT / "docs/evidence/2026-11-08-phase-b-metadata-usb/wheel-session-helper.swift") if source == "text-expansion-fixture.swift" else str(ROOT / "scripts/acceptance" / source), "-o", str(output)], check=True)
subprocess.run([str(OCR), "--check"], check=True)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       # Keep startup-hook diagnostics without auto-launching the fixture.
       "XCAST_DEV_LAUNCH_DEBUG": "1"}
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
        return json.loads(json.loads(STORAGE.read_text()).get("state", "{}"))
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def osa(script):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
{script}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def key(code, command=False):
    modifier = " using {command down}" if command else ""
    osa(f"tell p to key code {code}{modifier}")


def release_modifiers():
    # A previous native acceptance can leave an alternate-menu modifier
    # logically down. Tap each modifier through the focused host process
    # before searching; this prevents Option-Space from dismissing the window
    # while the fixture text is being entered.
    for code in (58, 55, 59, 56):  # option, command, control, shift
        osa(f"tell p to key code {code}")


def click_window(x, y):
    # Raise the owned window before pointer input, as keyboard helpers do.
    osa('perform action "AXRaise" of window 1 of p')
    # Move before clicking so AppKit/GPUI receive the same pointer sequence as a user.
    subprocess.run([str(HELPER), "move-window", str(gui.pid), str(x), str(y)], check=True)
    time.sleep(.15)
    osa('perform action "AXRaise" of window 1 of p')
    subprocess.run([str(HELPER), "click-window", str(gui.pid), str(x), str(y)], check=True)


def open_panel():
    osa('perform action "AXRaise" of window 1 of p')
    key(40, command=True)  # Cmd-K
    time.sleep(.25)


def screen_text(label):
    image = ARTIFACTS / f"{label}.png"
    window = None
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        try:
            window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
            break
        except subprocess.CalledProcessError:
            time.sleep(.1)
    if not window:
        return ""
    try:
        subprocess.run(["screencapture", "-x", "-o", "-l", window, str(image)], check=True)
    except subprocess.CalledProcessError:
        return ""
    try:
        return subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8).lower()
    except subprocess.TimeoutExpired:
        return ""


def screen_text_content(label):
    """Read only the window content, excluding the persistent action footer.

    Vision's region coordinates are normalized from the bottom-left.  The
    footer is below the popup action rows. Excluding the bottom 9% avoids
    footer echoes; search-placeholder checks use the full capture separately.
    """
    image = ARTIFACTS / f"{label}.png"
    window = None
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        try:
            window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
            break
        except subprocess.CalledProcessError:
            time.sleep(.1)
    if not window:
        return ""
    try:
        subprocess.run(["screencapture", "-x", "-o", "-l", window, str(image)], check=True)
    except subprocess.CalledProcessError:
        return ""
    try:
        return subprocess.check_output(
            [str(OCR), "--read-region", str(image), "0,0.09,1,0.91"],
            text=True, timeout=8,
        ).lower()
    except subprocess.TimeoutExpired:
        return ""


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"
    def visible():
        text = screen_text(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)
    wait_for(visible, f"OCR {label}")


def capture_content(label, expected):
    """Assert action-list content, excluding footer echoes."""
    def visible():
        text = screen_text_content(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)
    wait_for(visible, f"content OCR {label}")


def capture_absent(label, forbidden):
    def absent():
        text = screen_text_content(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() not in compact for value in forbidden)
    wait_for(absent, f"OCR {label} still contains {forbidden!r}")


def footer_icon(label, expected):
    """Check rendered pixels independently of path resolution and OCR."""
    screen_text(label)
    with Image.open(ARTIFACTS / f"{label}.png") as image:
        width, height = image.size
        rgb = image.convert("RGB")
        if profile := image.info.get("icc_profile"):
            rgb = ImageCms.profileToProfile(rgb, ImageCms.ImageCmsProfile(io.BytesIO(profile)),
                                           ImageCms.createProfile("sRGB"))
        pixels = rgb.crop((0, int(height * .90), int(width * .35), height))
        counts = {"command": 0, "extension": 0}
        for count, (red, green, blue) in pixels.getcolors(pixels.width * pixels.height):
            counts["command"] += count if red > 190 and blue > 190 and green < 70 else 0
            counts["extension"] += count if green > 190 and red < 70 and blue < 70 else 0
    if expected:
        assert counts[expected] >= 50, (label, counts)
    assert all(count == 0 for name, count in counts.items() if name != expected), (label, counts)
    return counts


original_source = None
try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    release_modifiers()
    def root_ready():
        text = screen_text("root-ready")
        compact = "".join(text.split()).lower()
        return "searchappsandcommands" in compact

    wait_for(root_ready, "root command readiness")
    # The unfiltered root list is populated from SaaS/system entries, so the
    # extension is not necessarily visible or selected. Search it through the
    # same focused input a user would use, then launch exactly once.
    osa('tell p to keystroke ' + json.dumps("Action Panel Acceptance"))
    def command_ready():
        text = screen_text("root-result")
        compact = "".join(text.split()).lower()
        return "actionpanelacceptance" in compact and "action-panel-acceptance" in compact and "extension" in compact

    wait_for(command_ready, "root command search result")
    osa('perform action "AXRaise" of window 1 of p')
    key(36)
    wait_for(lambda: state().get("overridden") is False, "fixture mount")
    # The first glyph of the all-caps marker is occasionally dropped by the
    # native OCR helper ("ACTION" becomes "CTION").  Keep the initial check
    # anchored on the stable readiness marker and the unique overlay title;
    # the screenshot still retains the complete marker for manual inspection.
    capture_content("initial", ["NATIVE READY"])
    command_icon = footer_icon("command-icon", "command")

    trials = []
    for trial in range(24):
        open_panel()
        capture_content(f'wheel-{trial}-before', ['Keyboard First'])
        window_id = native_window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        subprocess.run([str(HELPER), "move-window-id", window_id, "430", "320"], check=True)
        time.sleep(.15)
        subprocess.run([str(HELPER), "scroll-window-id", window_id, "430", "320", "-4000"], check=True)
        time.sleep(.5)
        text = screen_text_content(f'wheel-{trial}-first')
        first = 'scrollable action 48' in text
        second = None
        if not first:
            subprocess.run([str(HELPER), "scroll-window-id", window_id, "430", "320", "-4000"], check=True)
            time.sleep(.5)
            second = 'scrollable action 48' in screen_text_content(f'wheel-{trial}-second')
        trials.append({'trial': trial, 'first': first, 'second': second})
        print(trials[-1], flush=True)
        (ARTIFACTS / 'result.json').write_text(json.dumps(trials, indent=2))
        key(53)
    print(f'Probe artifacts {ARTIFACTS}', flush=True)

finally:
    if gui is not None:
        release_modifiers()
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
