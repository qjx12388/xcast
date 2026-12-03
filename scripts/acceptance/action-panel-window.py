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
try:
    from PIL import Image, ImageCms
except ImportError as error:
    raise SystemExit(
        "Pillow (PIL) is required for action-panel-window.py footer icon pixel checks "
        "(install pillow or invoke with an interpreter that has Pillow, e.g. python3.14)"
    ) from error

OCR_TIMEOUT = 60

ROOT = Path(__file__).resolve().parents[2]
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
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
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


def return_to_root(label):
    key(53)
    # navigate_back restores the previous root search query; verify root search
    # is active, then clear the search bar before checking the placeholder.
    capture(f"{label}-returned", ["Open", "Extension"])
    osa('tell p to key code 0 using {command down}')
    key(51)
    capture(label, ["Search apps and commands"])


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
        return subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=OCR_TIMEOUT).lower()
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
            text=True, timeout=OCR_TIMEOUT,
        ).lower()
    except subprocess.TimeoutExpired:
        return ""


def capture(label, expected):
    image = ARTIFACTS / f"{label}.png"
    def visible():
        text = screen_text(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)
    wait_for(visible, f"OCR {label}", seconds=OCR_TIMEOUT + 15)


def capture_content(label, expected):
    """Assert action-list content, excluding footer echoes."""
    def visible():
        text = screen_text_content(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() in compact for value in expected)
    wait_for(visible, f"content OCR {label}", seconds=OCR_TIMEOUT + 15)


def capture_absent(label, forbidden):
    def absent():
        text = screen_text_content(label)
        compact = "".join(text.split()).lower()
        return all("".join(value.split()).lower() not in compact for value in forbidden)
    wait_for(absent, f"OCR {label} still contains {forbidden!r}", seconds=OCR_TIMEOUT + 15)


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

    wait_for(root_ready, "root command readiness", seconds=OCR_TIMEOUT + 30)
    # The unfiltered root list is populated from SaaS/system entries, so the
    # extension is not necessarily visible or selected. Search it through the
    # same focused input a user would use, then launch exactly once.
    osa('tell p to keystroke ' + json.dumps("Action Panel Acceptance"))
    def command_ready():
        text = screen_text("root-result")
        compact = "".join(text.split()).lower()
        return "actionpanelacceptance" in compact and "action-panel-acceptance" in compact and "extension" in compact

    wait_for(command_ready, "root command search result", seconds=OCR_TIMEOUT + 15)
    osa('perform action "AXRaise" of window 1 of p')
    key(36)
    wait_for(lambda: state().get("overridden") is False, "fixture mount")
    # The first glyph of the all-caps marker is occasionally dropped by the
    # native OCR helper ("ACTION" becomes "CTION").  Keep the initial check
    # anchored on the stable readiness marker and the unique overlay title;
    # the screenshot still retains the complete marker for manual inspection.
    capture_content("initial", ["NATIVE READY"])
    command_icon = footer_icon("command-icon", "command")

    # AppKit may consume the first pointer click for activation after keyboard
    # launch. Focus the owned header before testing the Actions button itself.
    click_window(300, 30)
    click_window(680, 452)
    capture_content("opened", ["Keyboard First", "Keyboard Second"])
    # The left side of the main list must remain visible at the same position.
    def list_text(label):
        return subprocess.check_output([str(OCR), "--read-region", str(ARTIFACTS / f"{label}.png"),
                                        "0.02,0.78,0.46,0.09"], text=True, timeout=OCR_TIMEOUT).strip()
    initial_list = list_text("initial")
    assert "PANEL READY" in initial_list, initial_list
    assert initial_list == list_text("opened"), "popup moved or covered the left list"
    print("PASS main list remains in place behind popup", flush=True)
    click_window(80, 310)
    capture_absent("outside-closed", ["Keyboard Second"])
    open_panel()
    # The footer keeps echoing the selected ActionPanel title after the
    # overlay is dismissed.  Use a list-only item as the absence oracle.
    key(53); capture_absent("escape-closed", ["Keyboard Second"])
    open_panel(); key(125); key(36)
    wait_for(lambda: state().get("keyboardSecond") == 1, "Down/Return second action")
    open_panel(); key(36)
    wait_for(lambda: state().get("keyboardFirst") == 1, "Return first action")
    osa('tell p to key code 36 using {command down, shift down}')
    wait_for(lambda: state().get("keyboardSecond") == 2, "Cmd-Shift-Return shortcut")
    open_panel()
    osa('tell p to key code 36 using {command down, shift down}')
    wait_for(lambda: state().get("keyboardSecond") == 3, "shortcut while panel is open")
    assert state().get("keyboardFirst") == 1, "modified Return ran the selected action"
    capture_absent("shortcut-closed", ["Keyboard Second"])

    # Coordinates are relative to the owned window frame; target the row center.
    for attempt in range(3):
        label = "mouse" if attempt == 0 else f"mouse-{attempt + 1}"
        open_panel(); capture_content(f"{label}-before", ["Mouse Action"])
        click_window(479, 224)
        screen_text_content(f"{label}-after")
        wait_for(lambda: state().get("mouse") == attempt + 1, "mouse action callback")

    open_panel()
    for _ in range(3): key(125)
    key(36)
    wait_for(lambda: state().get("submenuOpened") == 1, "submenu onOpen callback")
    capture_content("submenu", ["Open Submenu", "Nested Action"])
    key(53); capture_absent("submenu-panel-closed", ["Nested Action"])
    open_panel(); capture_content("submenu-panel-reopened", ["Nested Action"])
    key(36); wait_for(lambda: state().get("nested") == 1, "nested action callback")
    # Some host versions close the panel after a nested action; others keep
    # it visible while the submenu snapshot is reconciled. Only send the
    # modal Escape when the unique overlay heading is still on screen.
    nested_after_action = screen_text_content("nested-after-action")
    if any(marker in nested_after_action for marker in ("keyboard first", "nested action")):
        key(53); capture_absent("nested-panel-closed", ["Nested Action", "Keyboard Second"])
    key(53); capture_content("submenu-closed", ["NATIVE READY"])

    # Check the native panel viewport before useActionPanel replaces its list.
    open_panel()
    capture_content("wheel-before", ["Keyboard First", "Open Submenu"])
    window_id = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
    subprocess.run([str(HELPER), "move-window-id", window_id, "430", "320"], check=True)
    time.sleep(.15)
    subprocess.run([str(HELPER), "scroll-window-id", window_id, "430", "320", "-4000"], check=True)
    capture_content("wheel-bottom", ["Scrollable Action 48"])
    # Keyboard navigation brings selection back into view after pointer scrolling.
    for _ in range(52): key(125)
    capture_content("scrollable", ["Scrollable Action 48"])
    key(125); capture_content("wrapped-first", ["Keyboard First"])
    osa('tell p to key code 48 using {shift down}')
    capture_content("shift-tab-last", ["Scrollable Action 48"])
    key(48); capture_content("tab-first", ["Keyboard First"])
    key(126); capture_content("wrapped-last", ["Scrollable Action 48"])
    key(36)
    wait_for(lambda: state().get("scroll") == 1, "last scroll action callback")
    capture_absent("scrollable-closed", ["Scrollable Action 48", "Keyboard Second"])

    # Action search must preserve the main query and dispatch original indices.
    def type_text(text):
        osa('tell p to keystroke ' + json.dumps(text))

    def main_query():
        return json.loads(STORAGE.read_text()).get("mainQuery", "")

    type_text("preserved")
    wait_for(lambda: main_query() == "preserved", "main query before action search")
    open_panel(); type_text("sEcOnD")
    capture_content("search-second", ["Keyboard Second", "sEcOnD"])
    capture_absent("search-second-only", ["Keyboard First", "Mouse Action"])
    assert main_query() == "preserved", "action query leaked into main search"
    key(36)
    wait_for(lambda: state().get("keyboardSecond") == 4, "filtered original-index dispatch")
    type_text(" action")
    wait_for(lambda: main_query() == "preserved action", "focus restored after action")

    open_panel(); type_text("no-suc")
    osa('tell p to key code 49 using {option down}')
    time.sleep(.25)
    type_text("h-action")
    capture_content("search-empty", ["No matching actions"])
    assert "return:" not in screen_text("search-empty"), "empty results advertised a stale Return action"
    before_empty = state()
    for code in (36, 125, 126, 48): key(code)
    assert state() == before_empty, "empty results executed a stale action"
    assert main_query() == "preserved action", "empty navigation changed main input"
    osa('tell p to key code 0 using {command down}')
    key(51)
    capture_content("search-cleared", ["Keyboard First", "Keyboard Second"])
    key(53); type_text(" escape")
    wait_for(lambda: main_query() == "preserved action escape", "focus restored after Escape")

    open_panel(); type_text("mouse")
    capture_content("search-mouse", ["Mouse Action"])
    capture_absent("search-mouse-filtered", ["Keyboard First", "Keyboard Second"])
    click_window(80, 310)
    capture_absent("search-outside-closed", ["Mouse Action"])
    type_text(" outside")
    wait_for(lambda: main_query() == "preserved action escape outside", "focus restored after outside click")

    open_panel(); type_text("Scrollable Action 48")
    capture_content("search-last", ["Scrollable Action 48"])
    key(125); key(126); key(36)
    wait_for(lambda: state().get("scroll") == 2, "filtered last original-index dispatch")
    assert main_query() == "preserved action escape outside", "main query changed during action search"
    open_panel(); capture_content("search-reopened-clear", ["Scrollable Action 48"])
    capture("search-reopened-placeholder", ["Search"])
    type_text("Keyboard"); capture_content("search-reopened-filter", ["Keyboard First", "Keyboard Second"])
    osa('tell p to key code 0 using {command down}')
    key(51)
    type_text("Submenu"); key(36)
    wait_for(lambda: state().get("submenuOpened") == 2, "filtered submenu dispatch")
    capture_content("search-submenu-reset", ["Nested Action"])
    capture("search-submenu-placeholder", ["Search"])
    key(53); key(53)
    capture_content("search-main-preserved", ["preserved action escape outside", "NATIVE READY"])
    # The SDK's secondary default coexists with this action's custom Cmd-Shift-Return.
    key(36, command=True)
    wait_for(lambda: state().get("keyboardSecond") == 5, "List default Cmd-Return")
    open_panel()
    capture("default-shortcuts", ["Search for actions", "Keyboard Second"])
    key(36, command=True)
    wait_for(lambda: state().get("keyboardSecond") == 6, "List default Cmd-Return with panel open")
    assert state().get("keyboardFirst") == 1, "secondary default ran the primary action"

    open_panel()
    type_text("Override Actions")
    capture_content("override-before-submit", ["Override Actions"])
    key(36); wait_for(lambda: state().get("overridden") is True, "useActionPanel override")
    open_panel(); capture_content("override", ["Override Only Action"])
    key(36); wait_for(lambda: state().get("override") == 1, "override callback")
    return_to_root("back-to-root")
    type_text("Action Search Form Acceptance")
    capture("form-root-result", ["Action Search Form Acceptance", "extension"])
    key(36)
    def storage_value(key):
        return json.loads(STORAGE.read_text()).get(key)
    wait_for(lambda: storage_value("formDraft") == "draft", "form initial draft")
    capture_content("form-initial", ["Draft"])
    extension_icon = footer_icon("extension-icon", "extension")
    type_text(" edited")
    wait_for(lambda: storage_value("formDraft") == "draft edited", "edited form text")
    open_panel(); type_text("Save")
    capture_content("form-search", ["Save Draft", "draft edited"])
    capture_absent("form-filtered", ["First Form Action"])
    assert storage_value("formDraft") == "draft edited", "action search edited form draft"
    key(36)
    wait_for(lambda: storage_value("formSubmitted") == "draft edited", "filtered form action")
    assert storage_value("formWrongAction") is None, "filtered form ran first action"
    type_text(" retained")
    wait_for(lambda: storage_value("formDraft") == "draft edited retained", "form focus restored")
    capture_content("form-restored", ["draft edited retained"])
    osa('tell p to key code 36 using {command down, shift down}')
    wait_for(lambda: storage_value("formSubmitted") == "draft edited retained", "Form default Cmd-Shift-Return")
    assert storage_value("formWrongAction") is None, "Form secondary default ran the primary action"
    # Save Draft only writes LocalStorage: no React snapshot can repair stale selection.
    capture("form-after-secondary", ["First Form Action"])
    key(36)
    wait_for(lambda: storage_value("formWrongAction") == 1, "Return primary after snapshot-free secondary")
    open_panel()
    capture("form-default-shortcuts", ["First Form Action", "Save Draft"])
    key(36, command=True)
    wait_for(lambda: storage_value("formWrongAction") == 2, "Form default Cmd-Return primary")
    assert storage_value("formDraft") == "draft edited retained", "Form default edited the draft"
    result = {**state(), "mainQuery": main_query(), "formSubmitted": storage_value("formSubmitted"),
              "formDraft": storage_value("formDraft"), "formWrongAction": storage_value("formWrongAction")}
    for kind in ("choice", "empty"):
        return_to_root(f"{kind}-root")
        type_text(f"{kind.title()} Form Acceptance")
        capture(f"{kind}-command", [f"{kind.title()} Form Acceptance", "extension"])
        key(36)
        def form_state():
            value = storage_value(f"{kind}State")
            return json.loads(value) if value else {}
        wait_for(lambda: form_state().get("count") == 0, f"{kind} form mounted")
        time.sleep(.5)
        if kind == "choice":
            key(49)
            wait_for(lambda: form_state().get("checked") is True, "choice-only checkbox keyboard focus")
        osa('tell p to keystroke "d" using command down')
        wait_for(lambda: form_state().get("count") == 1, f"{kind} form shortcut")
        open_panel()
        capture_content(f"{kind}-actions", ["Count Action"])
        key(36)
        wait_for(lambda: form_state().get("count") == 2, f"{kind} form action dispatch")
        result[f"{kind}Form"] = form_state()
    return_to_root("diagnostics-root")
    type_text("Developer Diagnostics")
    capture("diagnostics-command", ["Developer Diagnostics"])
    key(36)
    capture("diagnostics", ["Developer Diagnostics", "Escape to return to search"])
    result["footerIcons"] = {"commandOverride": command_icon, "manifestFallback": extension_icon,
                             "hostCleared": footer_icon("host-icon-cleared", None)}
    (ARTIFACTS / "result.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS: ActionPanel search, preserved List/Form input, Cmd-K/Escape, keyboard, mouse, submenu, override, and overflow; artifacts {ARTIFACTS}")
finally:
    if gui is not None:
        release_modifiers()
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
