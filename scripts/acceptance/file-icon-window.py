#!/usr/bin/env python3
"""Native-window evidence for Raycast's ``{ fileIcon: path }`` contract.

The fixture deliberately uses a text file and an application bundle rather
than image files.  XCast must ask NSWorkspace for each file-type icon.  An
invalid path has a normal Raycast fallback icon.  Screenshots are retained as
visual evidence; OCR is used only to prove the fixture is the captured
window, never to claim that an icon's pixels are correct.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-file-icon-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
HELPER = ARTIFACTS / 'window-helper'
OCR = ARTIFACTS / 'ocr-helper'
subprocess.run(['swiftc', str(Path(__file__).with_name('text-expansion-fixture.swift')), '-o', str(HELPER)], check=True)
subprocess.run(['swiftc', str(Path(__file__).with_name('oauth-callback.swift')), '-o', str(OCR)], check=True)
subprocess.run([str(OCR), '--check'], check=True)

text_file = ARTIFACTS / 'fixture.txt'
text_file.write_text('not an image; NSWorkspace must provide the TXT icon\n')
app_path = Path('/System/Applications/Calculator.app')
if not app_path.exists():
    app_path = Path('/Applications/Calculator.app')
if not app_path.exists():
    raise AssertionError('macOS Calculator.app fixture is unavailable')
missing_file = ARTIFACTS / 'does-not-exist.xcast'

ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'),
       'XCAST_DEV_LAUNCH': 'File Icon Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({
    'name': 'file-icon-acceptance', 'type': 'module',
    'commands': [{'name': 'file-icons', 'title': 'File Icon Acceptance', 'mode': 'view'}],
}))

def js_string(value):
    return json.dumps(str(value))

EXTENSION.joinpath('dist/file-icons.js').write_text(f'''\
import React from 'react';
import {{Icon, List, LocalStorage}} from '@raycast/api';
const txt = {{fileIcon: {js_string(text_file)}}};
const app = {{fileIcon: {js_string(app_path)}}};
const invalid = {{fileIcon: {js_string(missing_file)}, fallback: Icon.Document}};
export default function Command() {{
  React.useEffect(() => {{ void LocalStorage.setItem('snapshot', JSON.stringify({{mounted: true}})); }}, []);
  return React.createElement(List, {{searchBarPlaceholder: 'File icon native evidence'}},
    React.createElement(List.Item, {{title: 'TXT FILE ICON', subtitle: 'NSWorkspace text-file representative', icon: txt}}),
    React.createElement(List.Item, {{title: 'APP FILE ICON', subtitle: 'NSWorkspace application representative', icon: app}}),
    React.createElement(List.Item, {{title: 'INVALID FILE ICON FALLBACK', subtitle: 'fallback must render when path is absent', icon: invalid}}));
}}
''')
subprocess.run(['node', '--check', str(EXTENSION / 'dist/file-icons.js')], check=True)

gui = None
log = (ARTIFACTS / 'launcher.log').open('w')

def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f'{label}; inspect {ARTIFACTS}')

def snapshot():
    try:
        return json.loads(json.loads(STORAGE.read_text()).get('snapshot', '{}'))
    except (FileNotFoundError, json.JSONDecodeError):
        return {}

def activate_window():
    # The launcher may have mounted the extension while another app is frontmost.
    # Raise and click inside the real window before taking evidence so the
    # backing surface is freshly painted rather than a stale search frame.
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
perform action "AXRaise" of window 1 of targetProcess
end tell'''], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([str(HELPER), 'click-window', str(gui.pid), '300', '40'], check=True)

def capture():
    image = ARTIFACTS / 'file-icons.png'
    activate_window()
    deadline = time.monotonic() + 25
    last_text = ''
    while time.monotonic() < deadline:
        window = subprocess.check_output([str(HELPER), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(image)], check=True)
        # OCR proves the screenshot belongs to this fixture. It is intentionally
        # not used as evidence for icon pixels, shape, or native file-type output.
        try:
            last_text = subprocess.check_output([str(OCR), '--read', str(image)], text=True, timeout=8)
        except subprocess.TimeoutExpired:
            continue
        compact = ''.join(last_text.split()).lower()
        if all(''.join(title.split()).lower() in compact
               for title in ('TXT FILE ICON', 'APP FILE ICON', 'INVALID FILE ICON FALLBACK')):
            if image.stat().st_size < 4096:
                raise AssertionError(f'native screenshot unexpectedly empty: {image}')
            return image
        time.sleep(.2)
    raise AssertionError(f'fixture titles missing from native screenshot; OCR={last_text!r}; inspect {ARTIFACTS}')

try:
    original_source = subprocess.check_output([str(HELPER), 'source'], text=True).strip()
    subprocess.run([str(HELPER), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), 'window', str(gui.pid)], capture_output=True).returncode == 0,
             'launcher window')
    wait_for(lambda: snapshot().get('mounted') is True, 'file icon fixture mount')
    image = capture()
    print(f'PASS native FileIcon fixture and invalid fallback screenshot evidence: {image}', flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    log.close()
    if 'original_source' in globals():
        subprocess.run([str(HELPER), 'source', original_source], check=True)
