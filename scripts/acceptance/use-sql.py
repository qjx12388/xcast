#!/usr/bin/env python3
"""Owned sandbox → host → SQLite → GPUI acceptance, including native approval."""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-sql-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
DATABASE = ARTIFACTS / 'fixture.sqlite'
with sqlite3.connect(DATABASE) as connection:
    connection.executescript("CREATE TABLE items(id INTEGER, title TEXT); INSERT INTO items VALUES(1,'FIRST'),(2,'SECOND');")
FIXTURE, CALLBACK = ARTIFACTS / 'input-fixture', ARTIFACTS / 'window-helper'
for source, output in [('text-expansion-fixture.swift', FIXTURE), ('oauth-callback.swift', CALLBACK)]:
    subprocess.run(['swiftc', str(Path(__file__).with_name(source)), '-o', str(output)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)
original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'SQL Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({'name': 'sql-acceptance', 'type': 'module', 'commands': [
    {'name': 'sql', 'title': 'SQL Acceptance', 'mode': 'view'}]}))
EXTENSION.joinpath('dist/sql.js').write_text('''
import React from 'react';
import { readFile } from 'node:fs/promises';
import { Action, ActionPanel, List, LocalStorage } from '@raycast/api';
import { executeSQL, useSQL } from '@raycast/utils';
const database=DATABASE;
export default function Command(){
  const [query,setQuery]=React.useState('SELECT id,title FROM items ORDER BY id');
  const [helper,setHelper]=React.useState('READY');
  const hook=useSQL(database,query,{permissionPriming:'Read only this isolated acceptance database.',onError:()=>{}});
  React.useEffect(()=>{void readFile(database).then(()=>LocalStorage.setItem('direct','ALLOWED'))
    .catch(e=>LocalStorage.setItem('direct',e.code));},[]);
  React.useEffect(()=>{void LocalStorage.setItem('snapshot',JSON.stringify({data:hook.data,
    loading:hook.isLoading,error:hook.error?.message,helper}));},[hook.data,hook.isLoading,hook.error,helper]);
  const actions=React.createElement(ActionPanel,null,
    React.createElement(Action,{title:'Retry',shortcut:{modifiers:['cmd'],key:'r'},onAction:hook.revalidate}),
    React.createElement(Action,{title:'Filter',shortcut:{modifiers:['cmd'],key:'f'},onAction:()=>setQuery('SELECT id,title FROM items WHERE id=2')}),
    React.createElement(Action,{title:'Mutate',shortcut:{modifiers:['cmd'],key:'m'},onAction:()=>hook.mutate(Promise.resolve(),{
      optimisticUpdate:v=>[...v,{id:3,title:'OPTIMISTIC'}],shouldRevalidateAfter:false})}),
    React.createElement(Action,{title:'Direct Helper',shortcut:{modifiers:['cmd'],key:'d'},onAction:async()=>{
      const rows=await executeSQL(database,'SELECT count(*) AS n FROM items');setHelper('ROWS '+rows[0].n);}}),
    React.createElement(Action,{title:'Reject Write',shortcut:{modifiers:['cmd'],key:'w'},onAction:async()=>{
      try{await executeSQL(database,'DELETE FROM items');setHelper('WRITE ALLOWED');}
      catch(e){setHelper('WRITE DENIED');}}}));
  if(hook.permissionView)return hook.permissionView;
  return React.createElement(List,null,
    React.createElement(List.Item,{title:'DATA '+(hook.data??[]).map(v=>v.title).join(' '),actions}),
    React.createElement(List.Item,{title:'ERROR '+(hook.error?.message??'NONE')}),
    React.createElement(List.Item,{title:'HELPER '+helper}));
}
'''.replace('DATABASE', json.dumps(str(DATABASE))))
subprocess.run(['node', '--check', str(EXTENSION / 'dist/sql.js')], check=True)
gui = None
log = (ARTIFACTS / 'launcher.log').open('w')


def wait_for(predicate, label, seconds=20):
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
    return json.loads(stored().get('snapshot', '{}'))


def osa(body, pid=None):
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {pid or gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def shortcut(letter):
    osa('perform action "AXRaise" of window 1 of targetProcess')
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)
    osa(f'tell targetProcess to keystroke "{letter}" using command down')


def alert_pid():
    for line in subprocess.check_output(['ps', '-axo', 'pid=,ppid=,args='], text=True).splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[1] == str(gui.pid) and parts[2].startswith('/usr/bin/osascript ') and 'Allow database read?' in parts[2]:
            return int(parts[0])
    return None


def confirm(approve):
    wait_for(alert_pid, 'owned database approval')
    pid = alert_pid()
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(pid), '--any-layer'], capture_output=True).returncode == 0, 'native approval window')
    time.sleep(.5)
    window = subprocess.check_output([str(FIXTURE), 'window', str(pid), '--any-layer'], text=True).strip()
    path = ARTIFACTS / f'approval-{time.monotonic_ns()}.png'
    subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
    text = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
    assert 'Allow database read?' in text and 'sql-acceptance' in text and 'fixture.sqlite' in text
    osa(f'tell targetProcess to key code {36 if approve else 53}', pid)
    wait_for(lambda: alert_pid() is None, 'approval dismissed')


def capture(label, expected):
    osa('perform action "AXRaise" of window 1 of targetProcess')
    path = ARTIFACTS / f'{label}.png'
    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
        text = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
        return all(value in text for value in expected)
    wait_for(visible, label)
    print(f'PASS: {label}', flush=True)


try:
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), 'window', str(gui.pid)], capture_output=True).returncode == 0, 'window creation')
    confirm(False)
    wait_for(lambda: 'cancelled' in snapshot().get('error', ''), 'cancel rejects SQL')
    assert not snapshot().get('data')
    capture('cancelled-no-data', ['DATA', 'database read was cancelled'])
    shortcut('r')
    confirm(True)
    wait_for(lambda: snapshot().get('data') == [{'id': 1, 'title': 'FIRST'}, {'id': 2, 'title': 'SECOND'}], 'typed query rows')
    capture('approved-rows', ['DATA FIRST SECOND', 'ERROR NONE'])
    wait_for(lambda: stored().get('direct'), 'direct sandbox file denial')
    assert stored()['direct'] != 'ALLOWED'
    shortcut('m')
    wait_for(lambda: len(snapshot().get('data', [])) == 3, 'optimistic mutation')
    capture('optimistic-update', ['DATA FIRST SECOND OPTIMISTIC'])
    shortcut('f')
    wait_for(lambda: snapshot().get('data') == [{'id': 2, 'title': 'SECOND'}], 'query change without new grant')
    capture('query-changed', ['DATA SECOND'])
    shortcut('d')
    wait_for(lambda: snapshot().get('helper') == 'ROWS 2', 'executeSQL helper')
    shortcut('w')
    wait_for(lambda: snapshot().get('helper') == 'WRITE DENIED', 'write prevention')
    capture('write-denied', ['DATA SECOND', 'HELPER WRITE DENIED'])
    with sqlite3.connect(DATABASE) as connection:
        assert connection.execute('SELECT count(*) FROM items').fetchone()[0] == 2
    osa('tell targetProcess to key code 53')
    print(f'PASS: cancel/allow, sandbox denial, typed rows, mutation, query changes, helper and write denial; artifacts {ARTIFACTS}', flush=True)
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    subprocess.run([str(FIXTURE), 'source', original_source], check=False)
    log.close()
