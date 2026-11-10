#!/usr/bin/env python3
"""Real macOS status-item acceptance for MenuBarExtra.

This intentionally observes the native status item through System Events. The
React LocalStorage snapshot is only used to know when the callback completed;
the title and tooltip assertions come from the actual status item.
"""
import hashlib
import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import struct
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-menu-bar-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
# A monochrome transparent asset exercises the real template-image path.
def png_chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

pixels = b"".join(b"\x00" + b"".join(bytes((0, 0, 0, 255 if (x - 8.5) ** 2 + (y - 8.5) ** 2 < 49 else 0)) for x in range(18)) for y in range(18))
(EXTENSION / "template.png").write_bytes(b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", struct.pack(">IIBBBBB", 18, 18, 8, 6, 0, 0, 0)) + png_chunk(b"IDAT", zlib.compress(pixels)) + png_chunk(b"IEND", b""))
ready_pixels = b"".join(b"\x00" + bytes((0, 0, 0, 255)) * 12 for _ in range(18))
(EXTENSION / "template-ready.png").write_bytes(b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", struct.pack(">IIBBBBB", 12, 18, 8, 6, 0, 0, 0)) + png_chunk(b"IDAT", zlib.compress(ready_pixels)) + png_chunk(b"IEND", b""))
STATUS_IMAGES = ARTIFACTS / "native-status-images.jsonl"
STATUS_IMAGES.touch()
OBSERVER = ARTIFACTS / "menu-bar-observer.dylib"
subprocess.run(["xcrun", "--sdk", "macosx", "clang", "-dynamiclib", "-fobjc-arc",
                "-framework", "AppKit", str(Path(__file__).with_name("menu-bar-observer.m")),
                "-o", str(OBSERVER)], check=True)
HELPER = Path(__file__).with_name("text-expansion-fixture.swift")
WINDOW_HELPER = ARTIFACTS / "window-helper"
subprocess.run(["swiftc", str(HELPER), "-o", str(WINDOW_HELPER)], check=True)
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)

ENV = {
    **os.environ,
    "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
    "XCAST_DEV_LAUNCH": "Menu Bar Acceptance",
}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "menu-bar-extra-acceptance",
    "type": "module",
    "commands": [{"name": "menu", "title": "Menu Bar Acceptance", "mode": "menu-bar"}],
}))
EXTENSION.joinpath("dist/menu.js").write_text(r'''
import React from 'react';
import { Action, MenuBarExtra, LocalStorage } from '@raycast/api';

export default function Command() {
  const [loading, setLoading] = React.useState(true);
  const [toggles, setToggles] = React.useState(0);
  const [eventType, setEventType] = React.useState(null);
  const [sectionClicks, setSectionClicks] = React.useState(0);
  const [nestedClicks, setNestedClicks] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('snapshot', JSON.stringify({loading, toggles, eventType, sectionClicks, nestedClicks}));
  }, [loading, toggles, eventType, sectionClicks, nestedClicks]);
  const title = loading ? 'Menu Loading' : 'Menu Ready';
  const tooltip = loading ? 'Menu tooltip loading' : 'Menu tooltip ready';
  return React.createElement(MenuBarExtra, {title, tooltip,
    icon: loading ? 'template.png' : READY_ICON, isLoading: loading},
    React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Section)),
    React.createElement(MenuBarExtra.Item, {title: 'Toggle loading', tooltip: 'Toggle loading tooltip', icon: 'template.png',
      onAction: event => { setEventType(event.type); setLoading(value => !value); setToggles(value => value + 1); },
      alternate: React.createElement(MenuBarExtra.Item, {title: 'Toggle quietly', tooltip: 'Toggle quietly tooltip', icon: 'template-ready.png',
        onAction: event => { setEventType(event.type); setLoading(value => !value); setToggles(value => value + 10); }} )}),
    React.createElement(MenuBarExtra.Item, {title: 'Status ' + toggles}),
    React.createElement(MenuBarExtra.Section),
    React.createElement(MenuBarExtra.Section, {title: 'Combination Section'},
      React.createElement(MenuBarExtra.Item, {title: 'Section Action', icon: 'template.png',
        shortcut: {modifiers: ['cmd', 'shift'], key: 'j'},
        onAction: () => setSectionClicks(value => value + 1)}),
      React.createElement(MenuBarExtra.Item, {title: 'Disabled Action', disabled: true,
        onAction: () => setSectionClicks(value => value + 100)})),
    React.createElement(MenuBarExtra.Submenu, {title: 'Nested Menu'},
      React.createElement(MenuBarExtra.Item, {title: 'Nested Action', icon: 'template-ready.png',
        onAction: () => setNestedClicks(value => value + 1)}),
      React.createElement(MenuBarExtra.Separator),
      React.createElement(MenuBarExtra.Item, {title: 'Nested Disabled', disabled: true,
        onAction: () => setNestedClicks(value => value + 100)})),
    React.createElement(MenuBarExtra.Submenu, {title: 'Separator Sections'},
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'First'}),
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'Second'}),
      React.createElement(MenuBarExtra.Section, {title: 'Separator Heading'}, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'Last'}),
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator))),
    React.createElement(MenuBarExtra.Section));
}
'''.replace('READY_ICON', json.dumps('data:image/png;base64,' + base64.b64encode(
    (EXTENSION / 'template-ready.png').read_bytes()).decode())))

subprocess.run(["node", "--check", str(EXTENSION / "dist/menu.js")], check=True)
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--static", action="store_true", help="Compile and validate fixtures without opening a window")
if parser.parse_args().static:
    print(f"PASS static MenuBarExtra fixtures; artifacts {ARTIFACTS}")
    raise SystemExit(0)

gui = None
backdrop = None
log = (ARTIFACTS / "launcher.log").open("w")
tooltip_failures = []


def reset_modifiers():
    """Leave the desktop in a neutral input state after any UI attempt."""
    script = '''tell application "System Events"
key code 53
key up option
key up command
key up control
key up shift
end tell'''
    subprocess.run(["osascript", "-e", script], check=False)


def wait_for(predicate, label, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.15)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def snapshot():
    try:
        raw = json.loads(STORAGE.read_text()).get("snapshot", "{}")
        return json.loads(raw)
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def native_template_image(title, width):
    for line in STATUS_IMAGES.read_text().splitlines():
        try:
            state = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (state.get("pid") == gui.pid and state.get("title") == title
                and state.get("hasImage") is True and state.get("isTemplate") is True
                and state.get("width") == width and state.get("height") == 18):
            return True
    return False


def native_menu_images():
    for line in STATUS_IMAGES.read_text().splitlines():
        try:
            state = json.loads(line)
        except json.JSONDecodeError:
            continue
        if state.get('pid') != gui.pid:
            continue
        items = {item['title']: item for item in state.get('items', [])}
        if all(items.get(title, {}).get('hasImage') is True
               and items[title].get('tooltip') == title + ' tooltip'
               for title in ['Toggle loading', 'Toggle quietly']):
            return True
    return False


def native_menu_combinations():
    for line in reversed(STATUS_IMAGES.read_text().splitlines()):
        try:
            state = json.loads(line)
        except json.JSONDecodeError:
            continue
        if state.get('pid') != gui.pid:
            continue
        items = {item['title']: item for item in state['items']}
        if not all(title in items for title in ['Combination Section', 'Section Action', 'Disabled Action', 'Nested Menu', 'Separator Sections']):
            continue
        nested = items['Nested Menu']['items']
        separators = items['Separator Sections']['items']
        section = items['Section Action']
        heading_index = next(index for index, item in enumerate(state['items'])
                             if item['title'] == 'Combination Section')
        return (not items['Combination Section']['enabled']
                and not state['items'][0]['separator'] and not state['items'][-1]['separator']
                and not any(left['separator'] and right['separator']
                            for left, right in zip(state['items'], state['items'][1:]))
                and heading_index > 0 and state['items'][heading_index - 1]['separator']
                and not state['items'][heading_index + 3]['separator']
                and section['enabled'] and section['hasImage'] and section['key'] == 'j'
                and section['modifiers'] == (1 << 20 | 1 << 17)
                and not items['Disabled Action']['enabled']
                and any(item['separator'] for item in state['items'])
                and len(nested) == 3 and nested[0]['title'] == 'Nested Action'
                and nested[0]['enabled'] and nested[0]['hasImage']
                and nested[1]['separator'] and not nested[2]['enabled']
                # Raycast preserves explicit separators, including leading,
                # trailing and adjacent section-boundary separators.
                and [('separator' if item['separator'] else item['title']) for item in separators]
                    == ['separator', 'First', 'separator', 'separator', 'Second',
                        'separator', 'Separator Heading', 'separator', 'Last', 'separator', 'separator'])
    return False


def capture_menu(label, submenu=None):
    # Capture the owned menu rectangle over the synthetic all-display backdrop.
    nested = f'''perform action "AXPress" of menu item "{submenu}" of menuRef
delay 0.4
set menuRef to menu 1 of menu item "{submenu}" of menuRef''' if submenu else ''
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
repeat with barRef in menu bars of targetProcess
repeat with itemRef in menu bar items of barRef
  if name of itemRef is "⟳ Menu Loading" then
    key code 53
    perform action "AXPress" of itemRef
    delay 0.4
    set menuRef to menu 1 of itemRef
    {nested}
    set p to position of menuRef
    set s to size of menuRef
    return (item 1 of p as text) & "," & (item 2 of p as text) & "," & (item 1 of s as text) & "," & (item 2 of s as text)
  end if
end repeat
end repeat
error "owned menu not found"
end tell'''
    rectangle = subprocess.check_output(['osascript', '-e', script], text=True).strip()
    values = [int(value) for value in rectangle.split(',')]
    assert len(values) == 4 and all(value > 0 for value in values[2:]), rectangle
    assert backdrop is not None and backdrop.poll() is None
    image = ARTIFACTS / f'{label}.png'
    subprocess.run([str(WINDOW_HELPER), 'capture-owned', str(gui.pid), str(backdrop.pid), str(image), rectangle], check=True)
    text = subprocess.check_output([str(OCR), '--read', str(image)], text=True)
    expected = (['First', 'Second', 'Separator Heading', 'Last'] if submenu == 'Separator Sections'
                else ['Nested Action', 'Nested Disabled'] if submenu
                else ['Combination Section', 'Section Action', 'Disabled Action', 'Nested Menu'])
    assert all(value.lower() in text.lower() for value in expected), text
    (ARTIFACTS / f'{label}.ocr.txt').write_text(text)
    reset_modifiers()


def status_items():
    # Status items are owned by the real XCast process. Searching only this
    # process avoids accepting an unrelated menu-bar item with fixture text.
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set resultRows to ""
try
  repeat with barRef in menu bars of targetProcess
  repeat with itemRef in menu bar items of barRef
    set itemName to ""
    set itemHelp to ""
    try
      set itemName to name of itemRef
    end try
    try
      set itemHelp to help of itemRef
    end try
    set resultRows to resultRows & itemName & tab & itemHelp & linefeed
  end repeat
  end repeat
end try
return resultRows
end tell'''
    output = subprocess.check_output(["osascript", "-e", script], text=True)
    return [line.split("\t", 1) for line in output.splitlines() if line.strip()]


def native_status(expected_title, expected_help):
    for name, help_text in status_items():
        if name == expected_title and expected_help in help_text:
            return True
    return False


def menu_rows(option=False):
    option_down = "key down option" if option else ""
    option_up = "key up option" if option else ""
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
repeat with barRef in menu bars of targetProcess
repeat with itemRef in menu bar items of barRef
  if name of itemRef is "Menu Loading" or name of itemRef is "Menu Ready" or name of itemRef is "⟳ Menu Loading" then
    key code 53
    delay 0.1
    {option_down}
    perform action "AXPress" of itemRef
    delay 0.5
    set resultRows to ""
    repeat with menuItem in menu items of menu 1 of itemRef
      set itemName to ""
      set itemHelp to ""
      try
        set itemName to name of menuItem
      end try
      try
        set itemHelp to help of menuItem
      end try
      set resultRows to resultRows & itemName & tab & itemHelp & linefeed
    end repeat
    key code 53
    {option_up}
    return resultRows
  end if
end repeat
end repeat
error "XCast native MenuBarExtra status item not found"
end tell'''
    rows = [line.split("\t", 1) for line in subprocess.check_output(
        ["osascript", "-e", script], text=True
    ).splitlines() if line.strip()]
    (ARTIFACTS / ('alternate-menu.json' if option else 'primary-menu.json')).write_text(json.dumps(rows))
    return rows


def hover_tooltip(title, option=False):
    """Hover a real NSMenuItem and OCR the native AppKit tooltip window."""
    option_down = "key down option" if option else ""
    option_up = "key up option" if option else ""
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
repeat with barRef in menu bars of targetProcess
repeat with itemRef in menu bar items of barRef
  if name of itemRef is "Menu Loading" or name of itemRef is "Menu Ready" or name of itemRef is "⟳ Menu Loading" then
    key code 53
    delay 0.1
    {option_down}
    perform action "AXPress" of itemRef
    delay 0.5
    repeat with menuItem in menu items of menu 1 of itemRef
      if name of menuItem is "{title}" then
        set p to position of menuItem
        set s to size of menuItem
        return (item 1 of p as text) & " " & (item 2 of p as text) & " " & (item 1 of s as text) & " " & (item 2 of s as text)
      end if
    end repeat
  end if
end repeat
end repeat
error "native menu item not found"
end tell'''
    geometry = []
    for attempt in range(3):
        try:
            geometry = subprocess.check_output(["osascript", "-e", script], text=True).strip().split()
        except subprocess.CalledProcessError:
            geometry = []
        valid = len(geometry) == 4
        if valid:
            try:
                valid = all(float(value) > 0 for value in geometry[2:])
            except ValueError:
                valid = False
        if valid:
            break
        # A stale/closed AX menu can report the item at {0, 0, 0, 0}.
        # Reset the tracking session before reopening it for a bounded retry.
        subprocess.run(["osascript", "-e", 'tell application "System Events" to key code 53'], check=True)
        if option:
            subprocess.run(["osascript", "-e", 'tell application "System Events" to key up option'], check=True)
        if attempt < 2:
            time.sleep(0.2)
    if not valid:
        raise AssertionError(f"invalid geometry for {title!r} after 3 attempts: {geometry}")
    x, y, width, height = [float(value) for value in geometry]
    (ARTIFACTS / ("alternate-tooltip-geometry.json" if option else "primary-tooltip-geometry.json")).write_text(
        json.dumps({"title": title, "option": option, "x": x, "y": y,
                    "width": width, "height": height}, indent=2))
    # Preserve owned AX state before the hover tracking transition.
    ax_snapshot = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set resultRows to ""
try
  repeat with barRef in menu bars of targetProcess
    repeat with itemRef in menu bar items of barRef
      if name of itemRef is "Menu Loading" or name of itemRef is "Menu Ready" or name of itemRef is "⟳ Menu Loading" then
        repeat with menuItem in menu items of menu 1 of itemRef
          set itemDescription to ""
          set itemRole to ""
          set itemSubrole to ""
          set itemHelp to ""
          try
            set itemDescription to description of menuItem as text
          end try
          try
            set itemRole to role of menuItem as text
          end try
          try
            set itemSubrole to subrole of menuItem as text
          end try
          try
            set itemHelp to help of menuItem as text
          end try
          set resultRows to resultRows & (name of menuItem as text) & tab & ((value of menuItem) as text) & tab & itemDescription & tab & itemRole & tab & itemSubrole & tab & itemHelp & linefeed
        end repeat
      end if
    end repeat
  end repeat
end try
return resultRows
end tell'''
    snapshot_output = subprocess.check_output(["osascript", "-e", ax_snapshot], text=True)
    (ARTIFACTS / ("alternate-tooltip-before-move.txt" if option else "primary-tooltip-before-move.txt")).write_text(snapshot_output)
    # Keep System Events' Option key held through the hover.  Transferring
    # modifier ownership to a second process causes AppKit to dismiss the
    # tracked alternate menu before its tooltip timer can fire.
    # A same-coordinate mouseMoved event is not guaranteed to retrigger
    # AppKit's menu-item tracking (especially when primary/alternate rows have
    # identical geometry). Move outside the menu first, then back over the
    # target while retaining System Events' Option state for alternates.
    try:
        expected_text = "Toggle quietly tooltip" if option else "Toggle loading tooltip"
        text = ""
        # AppKit can occasionally miss the first tracking transition. Retry
        # one complete menu session, including a fresh open and geometry read,
        # while preserving the exact tooltip assertion.
        for attempt in range(2):
            if attempt:
                subprocess.run(["osascript", "-e", 'tell application "System Events" to key code 53'], check=True)
                if option:
                    subprocess.run(["osascript", "-e", 'tell application "System Events" to key up option'], check=True)
                time.sleep(0.2)
                reopened = subprocess.check_output(["osascript", "-e", script], text=True).strip().split()
                if len(reopened) != 4 or any(float(value) <= 0 for value in reopened[2:]):
                    raise AssertionError(f"invalid retry geometry for {title!r}: {reopened}")
                x, y, width, height = [float(value) for value in reopened]
            hover_x = x + width / 2
            hover_y = y + height / 2
            leave_args = [str(WINDOW_HELPER), "move-point", str(max(0.0, x - 30)), str(hover_y)]
            return_args = [str(WINDOW_HELPER), "move-point", str(hover_x), str(hover_y)]
            if option:
                leave_args.append("--option")
                return_args.append("--option")
            subprocess.run(leave_args, check=True)
            time.sleep(0.15)
            subprocess.run(return_args, check=True)
            time.sleep(3.0)
            ocr_image = ARTIFACTS / ("alternate-tooltip-ocr.png" if option else "primary-tooltip-ocr.png")
            screens = json.loads(subprocess.check_output([str(WINDOW_HELPER), "screens"], text=True))
            screen = next(screen for screen in screens if screen['x'] <= x < screen['x'] + screen['width']
                          and screen['y'] <= y < screen['y'] + screen['height'])
            left, top = max(screen['x'], x - 360), max(screen['y'], y - 220)
            right = min(screen['x'] + screen['width'], x + width + 360)
            bottom = min(screen['y'] + screen['height'], y + height + 220)
            rectangle = ','.join(str(round(value)) for value in (left, top, right - left, bottom - top))
            captured = subprocess.run([str(WINDOW_HELPER), 'capture-owned', str(gui.pid), str(backdrop.pid),
                                       str(ocr_image), rectangle], text=True, capture_output=True)
            if captured.returncode:
                print(f'RETRY owned tooltip capture: {captured.stderr.strip() or "menu closed before capture"}', flush=True)
                continue
            print(captured.stdout, end='', flush=True)
            text = subprocess.check_output([str(OCR), "--read", str(ocr_image)], text=True, timeout=8)
            if expected_text in text:
                break
        if expected_text not in text:
            tooltip_failures.append({
                "title": title,
                "option": option,
                "artifact": str(ocr_image),
            })
    finally:
        subprocess.run(["osascript", "-e", 'tell application "System Events" to key code 53'], check=True)
        if option:
            subprocess.run(["osascript", "-e", 'tell application "System Events" to key up option'], check=True)


def click_status_menu(title, option=False, submenu=None, keyboard=False):
    expected = "Toggle quietly" if option else title
    # The preceding tooltip hover can leave AppKit closing its tracking session.
    # Wait for a fresh menu before clicking instead of trusting one AX snapshot.
    wait_for(lambda: any(name == (submenu or expected) for name, _ in menu_rows(option)),
             f"native menu item {expected!r} visible before click")
    option_down = "key down option" if option else ""
    option_up = "key up option" if option else ""
    nested = f'''perform action "AXPress" of menu item "{submenu}" of menuRef
    delay 0.3
    set menuRef to menu 1 of menu item "{submenu}" of menuRef''' if submenu else ''
    activation = 'keystroke "j" using {command down, shift down}' if keyboard else 'click menuItem'
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
repeat with barRef in menu bars of targetProcess
repeat with itemRef in menu bar items of barRef
  if name of itemRef is "Menu Loading" or name of itemRef is "Menu Ready" or name of itemRef is "⟳ Menu Loading" then
    {option_down}
    perform action "AXPress" of itemRef
    delay 0.3
    set menuRef to menu 1 of itemRef
    {nested}
    repeat with menuItem in menu items of menuRef
      if name of menuItem is "{expected}" then
        {activation}
        {option_up}
        return
      end if
    end repeat
    {option_up}
  end if
end repeat
end repeat
error "XCast native MenuBarExtra menu item not found"
end tell'''
    subprocess.run(["osascript", "-e", script], check=True)


try:
    reset_modifiers()
    backdrop = subprocess.Popen([str(WINDOW_HELPER), 'backdrop'], stdout=subprocess.PIPE, text=True)
    assert backdrop.stdout.readline().startswith('READY backdrop '), 'synthetic backdrop failed'
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env={**ENV,
        "DYLD_INSERT_LIBRARIES": str(OBSERVER),
        "XCAST_ACCEPTANCE_STATUS_IMAGES": str(STATUS_IMAGES)},
        stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run(
        [str(WINDOW_HELPER), "window", str(gui.pid)], capture_output=True
    ).returncode == 0, "launcher window")
    wait_for(lambda: snapshot().get("loading") is True, "initial loading state")
    wait_for(lambda: native_status("⟳ Menu Loading", "Menu tooltip loading"),
             "native loading title/tooltip")
    wait_for(lambda: native_template_image("⟳ Menu Loading", 18),
             "native initial NSImage.isTemplate and dimensions")
    wait_for(native_menu_images, "native primary and alternate NSMenuItem images/toolTip properties")
    wait_for(lambda: any(name == "Toggle loading" for name, _ in menu_rows()),
             "native primary item")
    hover_tooltip("Toggle loading")
    print("PASS native MenuBarExtra loading title and tooltip", flush=True)

    click_status_menu("Toggle loading")
    wait_for(lambda: snapshot().get("loading") is False and snapshot().get("toggles") == 1 and snapshot().get("eventType") == "left-click",
             "toggle callback")
    wait_for(lambda: native_status("Menu Ready", "Menu tooltip ready"),
             "native ready title/tooltip")
    wait_for(lambda: native_template_image("Menu Ready", 12),
             "native replacement image retains NSImage.isTemplate and changes dimensions")
    print("PASS native MenuBarExtra loading-to-ready update and callback", flush=True)

    wait_for(lambda: any(name == "Toggle quietly" for name, _ in menu_rows(option=True)),
             "native Option alternate item")
    hover_tooltip("Toggle quietly", option=True)
    click_status_menu("Toggle quietly", option=True)
    wait_for(lambda: snapshot().get("toggles") == 11 and snapshot().get("loading") is True and snapshot().get("eventType") == "left-click",
             "alternate callback")
    print("PASS native MenuBarExtra Option alternate callback", flush=True)

    wait_for(native_menu_combinations, "native section/disabled/shortcut/submenu combinations")
    capture_menu('combination-menu')
    capture_menu('combination-submenu', 'Nested Menu')
    capture_menu('separator-sections', 'Separator Sections')
    click_status_menu('Section Action')
    wait_for(lambda: snapshot().get('sectionClicks') == 1, 'section callback')
    click_status_menu('Nested Action', submenu='Nested Menu')
    wait_for(lambda: snapshot().get('nestedClicks') == 1, 'submenu callback')
    click_status_menu('Section Action', keyboard=True)
    wait_for(lambda: snapshot().get('sectionClicks') == 2, 'Cmd-Shift-J callback')
    click_status_menu('Disabled Action')
    time.sleep(.3)
    assert snapshot().get('sectionClicks') == 2, 'disabled item dispatched a callback'
    reset_modifiers()
    click_status_menu('Nested Disabled', submenu='Nested Menu')
    time.sleep(.3)
    assert snapshot().get('nestedClicks') == 1, 'disabled submenu item dispatched a callback'
    reset_modifiers()
    print('PASS native section/submenu callbacks, Cmd-Shift-J and disabled-item click guards', flush=True)

    # AX checks titles/callbacks; the test-only observer independently reads the
    # actual status button's NSImage properties inside this isolated process.
    print(f"PASS native NSImage.isTemplate on initial/replacement icons; observations {STATUS_IMAGES}", flush=True)
    (ARTIFACTS / "result.json").write_text(json.dumps({
        "statusTitleAndHelp": True, "primaryAndAlternateCallbacks": True,
        "initialAndReplacementTemplateImages": True, "nativeItemImagesAndTooltipProperties": True,
        "itemTooltipOCR": not tooltip_failures, "tooltipFailures": tooltip_failures,
        "sectionDisabledShortcutAndSubmenu": True, "shortcutCallback": True,
        "separatorOnlySections": True,
        "disabledItemClickGuards": True, "snapshot": snapshot(),
    }, indent=2))
    if tooltip_failures:
        details = "\n".join(
            f"{failure['title']!r} option={failure['option']}: "
            f"OCR artifact {failure['artifact']}"
            for failure in tooltip_failures
        )
        raise AssertionError(f"native tooltip OCR missing after callback checks:\n{details}")
finally:
    reset_modifiers()
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    if backdrop is not None:
        backdrop.terminate()
        backdrop.wait(timeout=10)
    log.close()
