#!/usr/bin/env python3
"""Real-window acceptance for React component switching, loading and callbacks.

This is intentionally a standalone fixture: it exercises the host through the
same extension boundary as an installed Raycast command and records its state
in LocalStorage so assertions do not depend on OCR alone.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-presentation-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
FIXTURE = ARTIFACTS / 'window-helper'
CALLBACK = ARTIFACTS / 'ocr-helper'
source_dir = Path(__file__).with_name('text-expansion-fixture.swift')
ocr_source = Path(__file__).with_name('oauth-callback.swift')
subprocess.run(['swiftc', str(source_dir), '-o', str(FIXTURE)], check=True)
subprocess.run(['swiftc', str(ocr_source), '-o', str(CALLBACK)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)

ENV = {**os.environ,
       'XCAST_DATA_DIR': str(ARTIFACTS / 'data'),
       'XCAST_DEV_LAUNCH': 'Presentation Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({
    'name': 'presentation-acceptance',
    'type': 'module',
    'commands': [{'name': 'components', 'title': 'Presentation Acceptance', 'mode': 'view'}],
}))

# Keep the fixture deliberately close to normal Raycast React code.  The
# action panel is recreated for every component, which catches stale action
# registrations when the host replaces a view.
EXTENSION.joinpath('dist/components.js').write_text(r'''
import React from 'react';
import {Action, ActionPanel, Color, Icon, List, LocalStorage} from '@raycast/api';
export default function Command() {
  const [empty, setEmpty] = React.useState(false);
  React.useEffect(() => { void LocalStorage.setItem('snapshot', JSON.stringify({empty})); }, [empty]);
  return React.createElement(List, {actions: React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Toggle Empty', shortcut: {modifiers: ['cmd'], key: 'e'}, onAction: () => setEmpty(value => !value)}))},
    React.createElement(List.EmptyView, {title: 'PRESENTATION EMPTY', description: 'Empty icon below search', icon: {source: Icon.Heart, tintColor: Color.Orange}}),
    !empty && React.createElement(List.Item, {title: {value: 'PRESENTATION TITLE', tooltip: 'TITLE TOOLTIP ACCEPTED'},
      subtitle: {value: 'PRESENTATION SUBTITLE', tooltip: 'SUBTITLE TOOLTIP ACCEPTED'},
      accessoryIcon: {source: Icon.Checkmark, tintColor: Color.Green}}));
}
''')

subprocess.run(['node', '--check', str(EXTENSION / 'dist/components.js')], check=True)

gui = None
main_window = None
log = (ARTIFACTS / 'launcher.log').open('w')


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f'{label}; inspect {ARTIFACTS}')


def stored():
    try:
        return json.loads(STORAGE.read_text())
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def snapshot():
    try:
        return json.loads(stored().get('snapshot', '{}'))
    except json.JSONDecodeError:
        return {}


def osa(body):
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def shortcut(key):
    # AppleScript keystrokes are interpreted through the active input source;
    # keep the command shortcut on the same ABC layout and restore focus after
    # OCR or another app has taken it.
    osa('perform action "AXRaise" of window 1 of targetProcess\ndelay 0.15')
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)
    osa(f'tell targetProcess to keystroke "{key}" using command down')


def capture(label, expected=(), forbid=()):
    image = ARTIFACTS / f'{label}.png'

    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(image)], check=True)
        try:
            text = subprocess.check_output([str(CALLBACK), '--read', str(image)], text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        compact = ''.join(text.split()).lower()
        lines = [line.strip().lower().rstrip('.…') for line in text.splitlines()]
        return all((value.lower().rstrip('.…') in lines if value.startswith('Loading') else ''.join(value.split()).lower() in compact) for value in expected) and not any(
            (value.lower().rstrip('.…') in lines if value.startswith('Loading') else ''.join(value.split()).lower() in compact) for value in forbid)

    wait_for(visible, f'OCR {label}')
    print(f'PASS: {label} OCR', flush=True)


def launch():
    global gui, main_window
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(gui.pid)], capture_output=True).returncode == 0,
             'window creation')
    osa('perform action "AXRaise" of window 1 of targetProcess')
    main_window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)


try:
    original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    launch()
    wait_for(lambda: snapshot().get('empty') is False, 'presentation mount')
    capture('list-title-accessory', ['PRESENTATION TITLE', 'PRESENTATION SUBTITLE'])
    # Window coordinates are stable in this isolated 640px launcher. Hover the
    # real title/subtitle; the evidence is native rendered tooltip text.
    subprocess.run([str(FIXTURE), 'move-window-id', main_window, '90', '126'], check=True)
    capture('title-tooltip', ['TITLE TOOLTIP ACCEPTED'])
    subprocess.run([str(FIXTURE), 'move-window-id', main_window, '500', '300'], check=True)
    time.sleep(.3)
    subprocess.run([str(FIXTURE), 'move-window-id', main_window, '90', '166'], check=True)
    capture('subtitle-tooltip', ['SUBTITLE TOOLTIP ACCEPTED'])
    shortcut('e')
    wait_for(lambda: snapshot().get('empty') is True, 'empty toggle')
    capture('empty-icon', ['PRESENTATION EMPTY'])
    print(f'PASS native tooltips; icon screenshots require visual inspection: {ARTIFACTS}', flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if 'original_source' in globals():
        subprocess.run([str(FIXTURE), 'source', original_source], check=True)
