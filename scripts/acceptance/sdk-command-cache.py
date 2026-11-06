#!/usr/bin/env python3
"""Isolated real-window launchCommand, cached hooks and utility icon acceptance.

Requires the development bundle and existing Accessibility/screen grants. Only
controls the owned launcher and its osascript children; retains its artifacts.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-command-cache-', dir='/tmp')).resolve()
SOURCE, TARGET = ARTIFACTS / 'source', ARTIFACTS / 'target'
FIXTURE, CALLBACK = ARTIFACTS / 'input-fixture', ARTIFACTS / 'window-helper'
for source, output in [('text-expansion-fixture.swift', FIXTURE), ('oauth-callback.swift', CALLBACK)]:
    subprocess.run(['swiftc', str(Path(__file__).with_name(source)), '-o', str(output)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)
original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'SDK Cache Source'}
for directory, name, commands in [
    (SOURCE, 'sdk-source', [('source', 'SDK Cache Source', 'view')]),
    (TARGET, 'sdk-target', [('target', 'SDK Cache Target', 'view'), ('background', 'SDK Background', 'no-view'), ('menu', 'SDK Menu', 'menu-bar')]),
]:
    (directory / 'dist').mkdir(parents=True)
    (directory / 'package.json').write_text(json.dumps({'name': name, 'author': 'acceptance', 'type': 'module',
        'commands': [{'name': n, 'title': t, 'mode': m} for n, t, m in commands]}))
SOURCE.joinpath('dist/source.js').write_text("""
import React from 'react';
import {Action,ActionPanel,List,LocalStorage,launchCommand,LaunchType,Color} from '@raycast/api';
import {useCachedState,useCachedPromise,getAvatarIcon,getProgressIcon} from '@raycast/utils';
export default function Command(){
 const [count,setCount]=useCachedState('count',0,{cacheNamespace:'acceptance',cacheWriteDebounce:60000});
 const cached=useCachedPromise(()=>Promise.resolve([1]),[],{execute:false,initialData:[1],cacheWriteDebounce:60000});
 const [status,setStatus]=React.useState('READY');
 React.useEffect(()=>{void LocalStorage.setItem('snapshot',JSON.stringify({count,data:cached.data,status}));},[count,cached.data,status]);
 const run=async(name,type)=>{try{await launchCommand({name,type,extensionName:'sdk-target',ownerOrAuthorName:'acceptance',
  arguments:{query:'Cross & plus +'},context:{count},fallbackText:'Cross Prefill'});setStatus('LAUNCHED '+name);}catch(e){setStatus('CANCELLED');}};
 const actions=React.createElement(ActionPanel,null,
  React.createElement(Action,{title:'Increment',shortcut:{modifiers:['cmd'],key:'i'},onAction:()=>setCount(v=>v+1)}),
  React.createElement(Action,{title:'Mutate',shortcut:{modifiers:['cmd'],key:'m'},onAction:()=>cached.mutate(Promise.resolve(),{optimisticUpdate:v=>[...v,2],shouldRevalidateAfter:false})}),
  React.createElement(Action,{title:'Foreground',shortcut:{modifiers:['cmd'],key:'f'},onAction:()=>run('target',LaunchType.UserInitiated)}),
  React.createElement(Action,{title:'Background',shortcut:{modifiers:['cmd'],key:'b'},onAction:()=>run('background',LaunchType.Background)}),
  React.createElement(Action,{title:'Menu',shortcut:{modifiers:['cmd'],key:'u'},onAction:()=>run('menu',LaunchType.Background)}));
 return React.createElement(List,null,
  React.createElement(List.Item,{title:'COUNT '+count,icon:getAvatarIcon('SDK Cache'),actions}),
  React.createElement(List.Item,{title:'DATA '+cached.data.join(' '),icon:getProgressIcon(.75,Color.Green),actions}),
  React.createElement(List.Item,{title:'STATUS '+status,actions}));
}
""")
TARGET.joinpath('dist/target.js').write_text("""
import React from 'react';
import {List,LocalStorage} from '@raycast/api';
export default function Command(props){
 const [query,setQuery]=React.useState('');
 React.useEffect(()=>{void LocalStorage.setItem('target-props',JSON.stringify(props));},[]);
 return React.createElement(List,{filtering:false,onSearchTextChange:q=>{setQuery(q);void LocalStorage.setItem('search',q);}},
  React.createElement(List.Item,{title:'Arguments '+props.arguments.query}),
  React.createElement(List.Item,{title:'Context '+props.launchContext.count}),
  React.createElement(List.Item,{title:'Search '+query}));
}
""")
TARGET.joinpath('dist/background.js').write_text("""
import {LocalStorage} from '@raycast/api';
export default async function Command(props){await LocalStorage.setItem('background-props',JSON.stringify(props));}
""")
TARGET.joinpath('dist/menu.js').write_text("""
import React from 'react';
import {MenuBarExtra,LocalStorage} from '@raycast/api';
export default function Command(props){
 React.useEffect(()=>{void LocalStorage.setItem('menu-props',JSON.stringify(props));},[]);
 return React.createElement(MenuBarExtra,{title:'SDKCache'},React.createElement(MenuBarExtra.Item,{title:'Count '+(props.launchContext?.count??0)}));
}
""")
gui = None
log = (ARTIFACTS / 'launcher.log').open('w')


def wait_for(predicate, label, seconds=20):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f'{label}; inspect {ARTIFACTS}')


def osa(body, pid=None):
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {pid or gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def key(code, command=False):
    osa(f'tell targetProcess to key code {code}' + (' using {command down}' if command else ''))
    time.sleep(.2)


def launch():
    global gui
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(gui.pid)], capture_output=True).returncode == 0, 'window creation')
    osa('perform action "AXRaise" of window 1 of targetProcess')


def capture(label, *expected):
    osa('perform action "AXRaise" of window 1 of targetProcess')
    path = ARTIFACTS / f'{label}.png'

    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
        result = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
        return all(text in result for text in expected)

    wait_for(visible, label)
    time.sleep(.5)
    assert visible()
    print(f'PASS: {label}', flush=True)


def stop():
    global gui
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
        gui = None


def storage(directory):
    path = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(directory).encode()).hexdigest() / 'storage.json'
    try:
        return json.loads(path.read_text())
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


def snapshot():
    return json.loads(storage(SOURCE).get('snapshot', '{}'))


def alert_pid():
    processes = subprocess.check_output(['ps', '-axo', 'pid=,ppid=,args='], text=True)
    for line in processes.splitlines():
        values = line.split(None, 2)
        if len(values) == 3 and values[1] == str(gui.pid) and values[2].startswith('/usr/bin/osascript ') and 'Allow command launch?' in values[2]:
            return int(values[0])
    return None


def confirm(approve):
    wait_for(alert_pid, 'owned native approval alert')
    pid = alert_pid()
    # Match its command line as well as parent: menu-bar scripts are also children.
    # Its modal window is at layer 8 and is absent from its AX window list.
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(pid), '--any-layer'], capture_output=True).returncode == 0, 'native approval window')
    time.sleep(.5)  # Finish the modal-window opening animation.
    window = subprocess.check_output([str(FIXTURE), 'window', str(pid), '--any-layer'], text=True).strip()
    path = ARTIFACTS / f'approval-{time.monotonic_ns()}.png'
    subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
    text = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
    assert 'Allow command launch?' in text and 'sdk-target' in text
    osa(f'tell targetProcess to key code {36 if approve else 53}', pid)
    wait_for(lambda: alert_pid() is None, 'native approval dismissed')


try:
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    for directory in [SOURCE, TARGET]:
        subprocess.run([str(BINARY), 'extension-add', str(directory)], env=ENV, check=True)
    launch()
    capture('initial-icons', 'COUNT', 'DATA 1', 'STATUS READY')
    assert snapshot()['count'] == 0
    key(3, True)
    confirm(False)
    capture('cancel-preserves-source', 'STATUS CANCELLED', 'COUNT')
    assert snapshot()['count'] == 0
    assert 'target-props' not in storage(TARGET)
    key(34, True)
    key(46, True)
    wait_for(lambda: snapshot().get('count') == 1 and snapshot().get('data') == [1, 2], 'pending cache changes')
    capture('optimistic-cache-and-state', 'COUNT 1', 'DATA 1 2')
    key(3, True)
    confirm(True)
    capture('cross-extension-foreground', 'Arguments Cross & plus +', 'Context 1', 'Search Cross Prefill')
    wait_for(lambda: storage(TARGET).get('search') == 'Cross Prefill', 'fallback callback')
    props = json.loads(storage(TARGET)['target-props'])
    assert props['arguments'] == {'query': 'Cross & plus +'} and props['launchContext'] == {'count': 1}
    # A successful foreground navigation closes/unmounts the source before 60s.
    stop()
    launch()
    capture('cache-restored-after-restart', 'COUNT 1', 'DATA 1 2')
    key(11, True)
    confirm(True)
    wait_for(lambda: 'background-props' in storage(TARGET), 'background execution')
    props = json.loads(storage(TARGET)['background-props'])
    assert props['launchType'] == 'background' and props['launchContext'] == {'count': 1}
    capture('background-preserves-source', 'COUNT 1', 'DATA 1 2')
    key(32, True)
    confirm(True)
    wait_for(lambda: json.loads(storage(TARGET).get('menu-props', '{}')).get('launchContext', {}).get('count') == 1, 'menu launch')
    capture('menu-preserves-source', 'COUNT 1', 'DATA 1 2')
    key(34, True)
    wait_for(lambda: snapshot().get('count') == 2, 'next cache value')
    key(32, True)
    confirm(True)
    wait_for(lambda: json.loads(storage(TARGET).get('menu-props', '{}')).get('launchContext', {}).get('count') == 2, 'menu relaunch replaces session')
    capture('menu-relaunch-preserves-source', 'COUNT 2')
    key(53)
    time.sleep(1.2)
    stop()
    launch()
    capture('escape-flush-restored', 'COUNT 2', 'DATA 1 2')
    print(f'PASS: command consent/cancellation, exact launch properties, foreground/background/menu, debounce cleanup/restart, utility icons; artifacts {ARTIFACTS}', flush=True)
finally:
    stop()
    subprocess.run([str(FIXTURE), 'source', original_source], check=False)
    log.close()
