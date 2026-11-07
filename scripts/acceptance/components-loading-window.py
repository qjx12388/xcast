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
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-components-loading-window-', dir='/tmp')).resolve()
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
       'XCAST_DEV_LAUNCH': 'Components State Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({
    'name': 'components-loading-acceptance',
    'type': 'module',
    'commands': [{'name': 'components', 'title': 'Components State Acceptance', 'mode': 'view'}],
}))

# Keep the fixture deliberately close to normal Raycast React code.  The
# action panel is recreated for every component, which catches stale action
# registrations when the host replaces a view.
EXTENSION.joinpath('dist/components.js').write_text(r'''
import React from 'react';
import { Action, ActionPanel, Detail, Form, Grid, List, LocalStorage } from '@raycast/api';

function Actions({setComponent, setLoading, setCallbackCount, setLastAction}) {
  const callback = () => {
    setCallbackCount(value => value + 1);
    setLastAction('callback');
  };
  const select = component => () => { setComponent(component); setLastAction(component); };
  return React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'List', shortcut: {modifiers: ['cmd'], key: '1'}, onAction: select('list')}),
    React.createElement(Action, {title: 'Grid', shortcut: {modifiers: ['cmd'], key: '2'}, onAction: select('grid')}),
    React.createElement(Action, {title: 'Detail', shortcut: {modifiers: ['cmd'], key: '3'}, onAction: select('detail')}),
    React.createElement(Action, {title: 'Form', shortcut: {modifiers: ['cmd'], key: '4'}, onAction: select('form')}),
    React.createElement(Action, {title: 'Toggle Loading', shortcut: {modifiers: ['cmd'], key: 'l'}, onAction: () => setLoading(value => !value)}),
    React.createElement(Action, {title: 'Callback', shortcut: {modifiers: ['cmd'], key: 'a'}, onAction: callback}),
  );
}

export default function Command() {
  const [component, setComponent] = React.useState('list');
  const [loading, setLoading] = React.useState(true);
  const [callbackCount, setCallbackCount] = React.useState(0);
  const [lastAction, setLastAction] = React.useState('initial');
  React.useEffect(() => {
    void LocalStorage.setItem('snapshot', JSON.stringify({component, loading, callbackCount, lastAction}));
  }, [component, loading, callbackCount, lastAction]);
  const actions = React.createElement(Actions, {setComponent, setLoading, setCallbackCount, setLastAction});
  const label = component.toUpperCase() + ' CALLBACKS ' + ['ZERO', 'ONE', 'TWO', 'THREE', 'FOUR'][callbackCount] + ' LAST ' + lastAction;
  if (component === 'grid') return React.createElement(Grid, {isLoading: loading, columns: 2, actions}, React.createElement(Grid.Item, {title: label, subtitle: 'Grid'}));
  if (component === 'detail') return React.createElement(Detail, {isLoading: loading, markdown: '# ' + label, actions});
  if (component === 'form') return React.createElement(Form, {isLoading: loading, actions}, React.createElement(Form.Description, {title: label, text: 'Form'}));
  return React.createElement(List, {isLoading: loading}, React.createElement(List.Item, {title: label, subtitle: 'List', actions}));
}
''')

subprocess.run(['node', '--check', str(EXTENSION / 'dist/components.js')], check=True)

gui = None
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
    if snapshot().get('component') == 'grid':
        # The default two-column square row exceeds the compact viewport.
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run([str(FIXTURE), 'move-window-id', window, '430', '300'], check=True)
        time.sleep(.3)
        delta = '900' if any(value.startswith('Loading') for value in expected) else '-900'
        subprocess.run([str(FIXTURE), 'scroll-window-id', window, '430', '300', delta], check=True)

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
    global gui
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(gui.pid)], capture_output=True).returncode == 0,
             'window creation')
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)


try:
    original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    launch()
    wait_for(lambda: snapshot().get('component') == 'list' and snapshot().get('loading') is True,
             'initial List loading state')
    capture('list-loading', ['Loading…'])
    shortcut('l')
    wait_for(lambda: snapshot().get('loading') is False, 'List loading toggle')
    capture('list-ready', ['LIST', 'CALLBACKS ZERO'], ['Loading…'])

    callback_count = 0
    for key, name in [('2', 'grid'), ('3', 'detail'), ('4', 'form')]:
        shortcut(key)
        wait_for(lambda name=name: snapshot().get('component') == name and snapshot().get('loading') is False,
                 f'{name} switch')
        capture(f'{name}-ready', [name.upper(), f'CALLBACKS {['ZERO', 'ONE', 'TWO', 'THREE', 'FOUR'][callback_count]}'])
        # Exercise the loading prop on every component, not just the initial
        # List.  This catches component-specific host render regressions.
        shortcut('l')
        wait_for(lambda: snapshot().get('loading') is True, f'{name} loading toggle on')
        capture(f'{name}-loading', ['Loading…'])
        shortcut('l')
        wait_for(lambda: snapshot().get('loading') is False, f'{name} loading toggle off')
        capture(f'{name}-ready-after-loading', [name.upper(), f'CALLBACKS {['ZERO', 'ONE', 'TWO', 'THREE', 'FOUR'][callback_count]}'], ['Loading…'])
        shortcut('a')
        callback_count += 1
        wait_for(lambda: snapshot().get('callbackCount') == callback_count and snapshot().get('lastAction') == 'callback',
                 f'{name} callback')
        capture(f'{name}-callback', [name.upper(), f'CALLBACKS {['ZERO', 'ONE', 'TWO', 'THREE', 'FOUR'][callback_count]}', 'LAST CALLBACK'])

    # A component replacement must retain both callback state and the loading
    # contract.  Toggle while on Form, switch back to List, and clear it.
    shortcut('l')
    wait_for(lambda: snapshot().get('loading') is True, 'Form loading toggle')
    capture('form-loading', ['Loading…'])
    shortcut('1')
    wait_for(lambda: snapshot().get('component') == 'list' and snapshot().get('loading') is True,
             'List retains loading state')
    capture('list-loading-after-navigation', ['Loading…'])
    shortcut('l')
    wait_for(lambda: snapshot().get('loading') is False, 'final loading toggle')
    capture('list-final', ['LIST', f'CALLBACKS {['ZERO', 'ONE', 'TWO', 'THREE', 'FOUR'][callback_count]}', 'LAST LIST'], ['Loading…'])
    (ARTIFACTS / 'result.json').write_text(json.dumps(snapshot(), indent=2) + '\n')
    print(f'PASS: component switching, React loading, action callbacks and LocalStorage state; artifacts {ARTIFACTS}', flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if 'original_source' in globals():
        subprocess.run([str(FIXTURE), 'source', original_source], check=True)
