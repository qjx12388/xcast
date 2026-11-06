#!/usr/bin/env python3
"""Isolated macOS window acceptance for cached functions and generated icons.

Run scripts/bundle-macos.sh first. Requires existing Accessibility/screen grants.
Retains screenshots; stops only its own process and restores the input source.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-icons-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
FIXTURE, CALLBACK = ARTIFACTS / 'input-fixture', ARTIFACTS / 'window-helper'
for source, output in [('text-expansion-fixture.swift', FIXTURE), ('oauth-callback.swift', CALLBACK)]:
    subprocess.run(['swiftc', str(Path(__file__).with_name(source)), '-o', str(output)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)
original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'Utils Icons Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({'name': 'utils-icons', 'type': 'module', 'commands': [
    {'name': 'icons', 'title': 'Utils Icons Acceptance', 'mode': 'view'}]}))
EXTENSION.joinpath('dist/icons.js').write_text('''
import React from 'react';
import {Action,ActionPanel,Color,List,LocalStorage} from '@raycast/api';
import {withCache,getAvatarIcon,getFavicon,getProgressIcon} from '@raycast/utils';
const cached=withCache(async()=>{
  const count=(await LocalStorage.getItem('count')??0)+1;
  await LocalStorage.setItem('count',count);
  return {count,date:new Date('2026-01-01'),bytes:Buffer.from('OK')};
});
export default function Command(){
  const [result,setResult]=React.useState(),[progress,setProgress]=React.useState(.25);
  React.useEffect(()=>{void cached().then(setResult);},[]);
  const title=result?`Cache ${result.count} ${result.date.getUTCFullYear()} ${result.bytes.toString()}`:'Loading';
  const actions=React.createElement(ActionPanel,null,React.createElement(Action,{title:'Clear and Recompute',onAction:async()=>{
    cached.clearCache();setResult(await cached());setProgress(.75);
  }}));
  return React.createElement(List,null,
    React.createElement(List.Item,{title,icon:getProgressIcon(progress,Color.Blue),actions}),
    React.createElement(List.Item,{title:'Complete green ring',icon:getProgressIcon(1,Color.Green)}),
    React.createElement(List.Item,{title:'Empty ring',icon:getProgressIcon(0)}),
    React.createElement(List.Item,{title:'Gradient avatar AL',icon:getAvatarIcon('Ada Lovelace')}),
    React.createElement(List.Item,{title:'Flat avatar TU',icon:getAvatarIcon('Test User',{gradient:false,background:'#5385D9'})}),
    React.createElement(List.Item,{title:'Offline favicon fallback',icon:getFavicon('http://[')}));
}
''')
gui = None
log = (ARTIFACTS / 'launcher.log').open('w')


def wait_for(predicate, label, seconds=20):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f'{label}; inspect {ARTIFACTS}')


def osa(body):
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def launch():
    global gui
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(gui.pid)], capture_output=True).returncode == 0, 'window creation')
    osa('perform action "AXRaise" of window 1 of targetProcess')


def capture(label, expected, extra=('Gradient avatar AL', 'Flat avatar TU')):
    osa('perform action "AXRaise" of window 1 of targetProcess')
    path = ARTIFACTS / f'{label}.png'

    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
        result = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
        return all(text in result for text in [expected, *extra])

    wait_for(visible, label)
    time.sleep(.5)  # Let asynchronous SVG images finish before retaining the image.
    assert visible()
    print(f'PASS: {label}', flush=True)


def stop():
    global gui
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
        gui = None


try:
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    launch()
    capture('initial-quarter-ring', 'Cache 1 2026 OK')
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)
    osa('tell targetProcess to key code 36')
    capture('recomputed-three-quarter-ring', 'Cache 2 2026 OK')
    stop()
    launch()
    capture('restarted-persistent-cache', 'Cache 2 2026 OK')
    # The sixth row is below the viewport; select it before checking its icon.
    osa('tell targetProcess to key code 125 using command down')
    for _ in range(5):
        osa('tell targetProcess to key code 125')
    capture('favicon-fallback', 'Offline favicon fallback', extra=())
    assert json.loads(STORAGE.read_text())['count'] == 2
    print(f'PASS: cached Date/Buffer, action invalidation, restart persistence and icon screenshots; artifacts {ARTIFACTS}', flush=True)
finally:
    stop()
    subprocess.run([str(FIXTURE), 'source', original_source], check=False)
    log.close()
