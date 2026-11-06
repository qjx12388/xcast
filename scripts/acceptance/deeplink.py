#!/usr/bin/env python3
"""Isolated macOS window acceptance for command deeplinks.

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
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-deeplink-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
FIXTURE, CALLBACK = ARTIFACTS / 'input-fixture', ARTIFACTS / 'window-helper'
for source, output in [('text-expansion-fixture.swift', FIXTURE), ('oauth-callback.swift', CALLBACK)]:
    subprocess.run(['swiftc', str(Path(__file__).with_name(source)), '-o', str(output)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)
original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'Deeplink Source'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({'name': 'deeplink-fixture', 'author': 'acceptance', 'type': 'module', 'commands': [
    {'name': name, 'title': title, 'mode': mode} for name, title, mode in [
        ('source', 'Deeplink Source', 'view'), ('target', 'Deeplink Target', 'view'),
        ('form', 'Deeplink Form', 'view'), ('background', 'Deeplink Background', 'no-view'),
        ('menu', 'Deeplink Menu', 'menu-bar')]]}))
EXTENSION.joinpath('dist/source.js').write_text("""
import React from 'react';
import {Detail,LocalStorage,LaunchType} from '@raycast/api';
import {createDeeplink,DeeplinkType} from '@raycast/utils';
export default function Command(){
 const [ready,setReady]=React.useState(false);
 React.useEffect(()=>{void LocalStorage.setItem('links',JSON.stringify({
  target:createDeeplink({command:'target',arguments:{query:'Ampersand & plus +'},context:{n:7},fallbackText:'Hello Deeplink'}),
  form:createDeeplink({command:'form',fallbackText:'Form Prefill'}),
  background:createDeeplink({command:'background',launchType:LaunchType.Background,context:{n:9}}),
  menu:createDeeplink({command:'menu',launchType:LaunchType.Background,context:{n:11}}),
  script:createDeeplink({type:DeeplinkType.ScriptCommand,command:'literal',arguments:['Literal $(echo unsafe) & plus +']})
 })).then(()=>setReady(true));},[]);
 return React.createElement(Detail,{markdown:ready?'DEEPLINK SOURCE READY':'Loading'});
}
""")
EXTENSION.joinpath('dist/target.js').write_text("""
import React from 'react';
import {List,LocalStorage} from '@raycast/api';
export default function Command(props){
 const [query,setQuery]=React.useState('');
 React.useEffect(()=>{void LocalStorage.setItem('target-props',JSON.stringify(props));},[]);
 return React.createElement(List,{filtering:false,onSearchTextChange:q=>{setQuery(q);void LocalStorage.setItem('search',q);}},
 React.createElement(List.Item,{title:'Arguments '+props.arguments.query}),
 React.createElement(List.Item,{title:'Context '+props.launchContext.n}),
 React.createElement(List.Item,{title:'Search '+query}));
}
""")
EXTENSION.joinpath('dist/form.js').write_text("""
import React from 'react';
import {Form,LocalStorage} from '@raycast/api';
export default function Command(){
 const [value,setValue]=React.useState('');
 return React.createElement(Form,null,
 React.createElement(Form.Checkbox,{id:'check',title:'Checkbox',label:'First nontext field'}),
 React.createElement(Form.TextField,{id:'text',title:'Text '+value,value,onChange:v=>{setValue(v);void LocalStorage.setItem('form-value',v);}}));
}
""")
EXTENSION.joinpath('dist/background.js').write_text("""
import {LocalStorage} from '@raycast/api';
export default async function Command(props){await LocalStorage.setItem('background-props',JSON.stringify(props));}
""")
EXTENSION.joinpath('dist/menu.js').write_text("""
import React from 'react';
import {MenuBarExtra,LocalStorage} from '@raycast/api';
export default function Command(props){
 React.useEffect(()=>{void LocalStorage.setItem('menu-props',JSON.stringify(props));},[]);
 return React.createElement(MenuBarExtra,{title:'DeepLink'},React.createElement(MenuBarExtra.Item,{title:'Context '+(props.launchContext?.n??0)}));
}
""")
SCRIPTS=ARTIFACTS/'scripts'
SCRIPTS.mkdir()
script=SCRIPTS/'literal.sh'
script.write_text('#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Deeplink Script\n# @raycast.mode fullOutput\n# @raycast.argument1 {"type":"text","placeholder":"Literal"}\nprintf "%s" "$1"\n')
script.chmod(0o700)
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


def capture(label, expected, extra=()):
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


def storage():
    try: return json.loads(STORAGE.read_text())
    except (FileNotFoundError, json.JSONDecodeError): return {}

def has_confirmation():
    result = subprocess.check_output(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
return exists sheet 1 of window 1 of targetProcess
end tell'''], text=True)
    return result.strip() == 'true'


def deliver(url, approve=True):
    subprocess.run([str(CALLBACK), str(gui.pid), url], check=True)
    if approve is None:
        return
    wait_for(has_confirmation, 'native command confirmation')
    if approve:
        osa('click button "Run Command" of sheet 1 of window 1 of targetProcess')
    else:
        osa('key code 53')
    wait_for(lambda: not has_confirmation(), 'confirmation dismissed')

try:
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    subprocess.run([str(BINARY), 'script-commands-add', str(SCRIPTS)], env=ENV, check=True)
    launch()
    capture('source', 'DEEPLINK SOURCE READY')
    links=json.loads(storage()['links'])
    deliver(links['target'], approve=False)
    capture('cancel-preserves-source', 'DEEPLINK SOURCE READY')
    assert 'target-props' not in storage() and 'search' not in storage()
    deliver(links['target'])
    capture('extension-arguments-context-search', 'Search Hello Deeplink', extra=('Arguments Ampersand & plus +','Context 7'))
    wait_for(lambda:storage().get('search')=='Hello Deeplink', 'search callback')
    props=json.loads(storage()['target-props'])
    assert props['arguments']=={'query':'Ampersand & plus +'} and props['launchContext']=={'n':7}
    deliver(links['background'])
    wait_for(lambda:'background-props' in storage(), 'background execution')
    props=json.loads(storage()['background-props'])
    assert props['launchType']=='background' and props['launchContext']=={'n':9}
    capture('background-preserves-view', 'Search Hello Deeplink')
    deliver(links['menu'])
    wait_for(lambda:json.loads(storage().get('menu-props','{}')).get('launchContext',{}).get('n')==11,'menu relaunch properties')
    assert json.loads(storage()['menu-props'])['launchType']=='background'
    print('PASS: background menu relaunch receives context',flush=True)
    deliver(links['form'])
    capture('form-first-text-field', 'Text Form Prefill')
    wait_for(lambda:storage().get('form-value')=='Form Prefill','form onChange')
    deliver(links['script'])
    capture('script-literal-arguments', 'Literal $(echo unsafe) & plus +')
    deliver('xcast://extensions/unknown/deeplink-fixture/target', approve=None)
    capture('unknown-identity-rejected', 'Deeplink failed:')
    assert not has_confirmation(), 'unknown identities must not reach confirmation'
    print(f'PASS: macOS URL events, confirmation/Escape cancellation, foreground/background/menu, args/context, prefill, literal script args and identity rejection; artifacts {ARTIFACTS}',flush=True)
finally:
    stop()
    subprocess.run([str(FIXTURE), 'source', original_source], check=False)
    log.close()
