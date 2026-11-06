#!/usr/bin/env python3
"""Real sandbox/host/local-HTTP/window acceptance for useFetch. No account needed."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-fetch-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
FIXTURE, CALLBACK = ARTIFACTS / 'input-fixture', ARTIFACTS / 'window-helper'
for source, output in [('text-expansion-fixture.swift', FIXTURE), ('oauth-callback.swift', CALLBACK)]:
    subprocess.run(['swiftc', str(Path(__file__).with_name(source)), '-o', str(output)], check=True)
subprocess.run([str(CALLBACK), '--check'], check=True)
original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
gate, slow_gate = threading.Event(), threading.Event()
gate.set()
state = {'fail': False, 'paths': [], 'posts': [], 'slow': False}


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def respond(self, body, status=200, content_type='application/json'):
        body = body.encode()
        self.send_response(status)
        self.send_header('Content-Type', content_type)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        state['paths'].append(self.path)
        parsed = urlparse(self.path)
        if parsed.path == '/text':
            self.respond('PLAIN TEXT', content_type='text/plain')
            return
        query = parse_qs(parsed.query)
        if query.get('q') == ['slow']:
            state['slow'] = True
            slow_gate.wait(12)
        gate.wait(12)
        if state['fail']:
            state['fail'] = False
            self.respond('{"error":"temporarily_unavailable"}', status=503)
        else:
            label = query.get('q', [''])[0].upper()
            page = query.get('cursor', ['first'])[0]
            self.respond(json.dumps({'items': [label or page.upper()], 'next': 'second' if page == 'first' else None}))

    def do_POST(self):
        body = self.rfile.read(int(self.headers['Content-Length'])).decode()
        state['posts'].append({'body': body, 'authorization': self.headers.get('Authorization')})
        self.respond(json.dumps({'value': json.loads(body)['value']}))


server = ThreadingHTTPServer(('127.0.0.1', 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f'http://127.0.0.1:{server.server_port}'
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'Fetch Acceptance'}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({'name': 'fetch-acceptance', 'type': 'module', 'commands': [
    {'name': 'fetch', 'title': 'Fetch Acceptance', 'mode': 'view'}]}))
EXTENSION.joinpath('dist/fetch.js').write_text('''
import React from 'react';
import { Action, ActionPanel, List, LocalStorage } from '@raycast/api';
import { useFetch } from '@raycast/utils';
const base = BASE;
export default function Command() {
  const [query,setQuery]=React.useState('');
  const hook=useFetch(({cursor})=>`${base}/pages?q=${query}&cursor=${cursor??'first'}`,{
    initialData:[],keepPreviousData:true,cacheWriteDebounce:60000,
    mapResult:v=>({data:v.items,hasMore:!!v.next,cursor:v.next})
  });
  const text=useFetch(`${base}/text`);
  const post=useFetch(`${base}/post`,{method:'POST',headers:{Authorization:'Bearer fixture'},
    body:JSON.stringify({value:'POST OK'}),parseResponse:async response=>(await response.json()).value});
  React.useEffect(()=>{void fetch(`${base}/forbidden`).then(()=>LocalStorage.setItem('direct','ALLOWED'))
    .catch(error=>LocalStorage.setItem('direct',String(error.cause?.code??error.code??error)));},[]);
  React.useEffect(()=>{void LocalStorage.setItem('snapshot',JSON.stringify({data:hook.data,
    loading:hook.isLoading,error:hook.error?.message,text:text.data,post:post.data}));},
    [hook.data,hook.isLoading,hook.error,text.data,post.data]);
  const actions=React.createElement(ActionPanel,null,
    React.createElement(Action,{title:'More',shortcut:{modifiers:['cmd'],key:'l'},onAction:hook.pagination.onLoadMore}),
    React.createElement(Action,{title:'Reload',shortcut:{modifiers:['cmd'],key:'r'},onAction:hook.revalidate}),
    React.createElement(Action,{title:'Slow Search',shortcut:{modifiers:['cmd'],key:'s'},onAction:()=>setQuery('slow')}),
    React.createElement(Action,{title:'Fast Search',shortcut:{modifiers:['cmd'],key:'f'},onAction:()=>setQuery('fast')}));
  return React.createElement(List,{isLoading:hook.isLoading},
    React.createElement(List.Item,{title:'DATA '+hook.data.join(' '),actions}),
    React.createElement(List.Item,{title:'ERROR '+(hook.error?.message??'NONE')}),
    React.createElement(List.Item,{title:'TEXT '+(text.data??'LOADING')}),
    React.createElement(List.Item,{title:'POST '+(post.data??'LOADING')}));
}
'''.replace('BASE', json.dumps(base)))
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
    subprocess.run([str(FIXTURE), 'click-window', str(gui.pid), '300', '40'], check=True)


def shortcut(letter):
    osa(f'tell targetProcess to keystroke "{letter}" using command down')


def capture(label, expected):
    path = ARTIFACTS / f'{label}.png'
    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(path)], check=True)
        text = subprocess.check_output([str(CALLBACK), '--read', str(path)], text=True)
        return all(value in text for value in expected)
    wait_for(visible, label)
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
    wait_for(lambda: snapshot().get('post') == 'POST OK' and snapshot().get('data') == ['FIRST'], 'initial host fetch')
    capture('json-text-post', ['DATA FIRST', 'TEXT PLAIN TEXT', 'POST POST OK'])
    assert state['posts'][0] == {'body': '{"value":"POST OK"}', 'authorization': 'Bearer fixture'}
    wait_for(lambda: stored().get('direct'), 'direct network denial')
    assert stored()['direct'] != 'ALLOWED' and '/forbidden' not in state['paths']
    shortcut('l')
    wait_for(lambda: snapshot().get('data') == ['FIRST', 'SECOND'], 'cursor pagination')
    capture('cursor-pagination', ['DATA FIRST SECOND'])
    state['fail'] = True
    shortcut('r')
    wait_for(lambda: '503' in snapshot().get('error', ''), 'HTTP error')
    capture('error-preserves-data', ['DATA FIRST SECOND', 'HTTP 503'])
    shortcut('r')
    wait_for(lambda: snapshot().get('data') == ['FIRST'] and not snapshot().get('error'), 'retry recovery')
    capture('retry-recovered', ['DATA FIRST', 'ERROR NONE'])
    osa('tell targetProcess to key code 53')
    time.sleep(.5)  # Leave the command so unmount flushes its 60-second debounce.
    stop()
    gate.clear()
    launch()
    wait_for(lambda: snapshot().get('data') == ['FIRST'] and snapshot().get('loading'), 'first-page cache restoration')
    capture('first-page-restored', ['DATA FIRST', 'ERROR NONE'])
    assert snapshot()['data'] == ['FIRST']
    gate.set()
    wait_for(lambda: not snapshot().get('loading'), 'restart revalidation')
    shortcut('s')
    wait_for(lambda: state['slow'], 'slow request started')
    shortcut('f')
    wait_for(lambda: snapshot().get('data') == ['FAST'] and not snapshot().get('loading'), 'new request wins')
    slow_gate.set()
    time.sleep(.5)
    assert snapshot()['data'] == ['FAST']
    capture('stale-response-suppressed', ['DATA FAST', 'ERROR NONE'])
    osa('tell targetProcess to key code 53')
    print(f'PASS: sandbox/host HTTP, headers/body, custom parser, JSON/text, cursor paging, error/retry, cache restart and cancellation; artifacts {ARTIFACTS}', flush=True)
finally:
    gate.set()
    slow_gate.set()
    stop()
    server.shutdown()
    server.server_close()
    subprocess.run([str(FIXTURE), 'source', original_source], check=False)
    log.close()
