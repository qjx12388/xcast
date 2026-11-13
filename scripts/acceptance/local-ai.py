#!/usr/bin/env python3
"""Own loopback fixtures and native AX actions; never contacts a model provider."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True, exist_ok=True)
(OUT / 'result.json').unlink(missing_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop'))
requests, errors = [], []
release, slow_started = threading.Event(), threading.Event()

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        assert self.path == '/v1/models'
        data = b'{"data":[{"id":"fixture-model"}]}'
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_POST(self):
        try:
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            protocol = 'anthropic' if self.path == '/v1/messages' else 'openai'
            assert self.path in ('/v1/messages', '/v1/chat/completions')
            assert self.headers.get('x-api-key' if protocol == 'anthropic' else 'Authorization') == ('fixture-secret' if protocol == 'anthropic' else 'Bearer fixture-secret')
            requests.append({'protocol': protocol, 'body': body})
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            slow = 'slow fixture' in json.dumps(body['messages'][-1])
            def event(value):
                self.wfile.write(('data: ' + json.dumps(value) + '\n\n').encode())
                self.wfile.flush()
            for chunk in (['partial ', 'LATE-RESPONSE'] if slow else ['Local reply ', str(len(requests))]):
                if chunk == 'LATE-RESPONSE':
                    slow_started.set()
                    release.wait(timeout=40)
                event({'type': 'content_block_delta', 'index': 0, 'delta': {'type': 'text_delta', 'text': chunk}} if protocol == 'anthropic' else {'choices': [{'delta': {'content': chunk}}]})
            if protocol == 'anthropic': event({'type': 'message_stop'})
            else: self.wfile.write(b'data: [DONE]\n\n'); self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError): pass
        except Exception as error: errors.append(repr(error))

server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
def run(*args, env=None, input=None):
    return subprocess.run(list(map(str, args)), check=True, capture_output=True, text=True, env=env, input=input).stdout.strip()

with tempfile.TemporaryDirectory(prefix='xcast-local-ai-') as temp:
    base = Path(temp)
    ax = base / 'ax'
    run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax)
    run(ax, '--check')
    try:
        for protocol in ('openai', 'anthropic'):
            data = base / protocol
            data.mkdir()
            (data / 'language.json').write_text('"en"')
            (data / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
            (data / 'file-search.json').write_text(json.dumps([str(base)]))
            service = 'dev.xcast.acceptance.' + uuid.uuid4().hex
            env = {**os.environ, 'XCAST_DATA_DIR': str(data), 'XCAST_SAAS_KEYCHAIN_SERVICE': service, 'XCAST_LANGUAGE': 'en'}
            for key in ('XCAST_DEV_LAUNCH', 'XCAST_SYNC_URL', 'XCAST_SYNC_TOKEN', 'XCAST_FILE_SEARCH_ROOTS'):
                env.pop(key, None)
            config = Path(run(BINARY, 'ai-provider', 'init', env=env))
            assert config.stat().st_mode & 0o777 == 0o600
            settings = {'protocol': protocol, 'base_url': f'http://127.0.0.1:{server.server_port}/v1', 'model': 'fixture-model', 'api_key': 'fixture-secret'}
            config.write_text(json.dumps(settings))
            assert json.loads(run(BINARY, 'ai-provider', 'models', env=env)) == ['fixture-model']
            attachment = base / 'reference.txt'
            attachment.write_text('Reference: local fixture only.\n')
            cli = run(BINARY, 'ai-provider', 'ask', str(attachment), env=env, input='Describe reference')
            assert 'Local reply' in cli and 'reference.txt' in cli
            assert 'Reference: local fixture only.' in json.dumps(requests[-1]['body'])
            with (OUT / (protocol + '-launcher.log')).open('w') as log:
                gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)
                def rows():
                    result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
                    return json.loads(result.stdout) if result.returncode == 0 else []
                def find(key):
                    return next((row for row in rows() if key in (row.get('id'), row.get('label'), row.get('title'))), {})
                def wait(test):
                    end = time.monotonic() + 30
                    while time.monotonic() < end:
                        assert gui.poll() is None, 'GUI exited'
                        if test(): return
                        time.sleep(.1)
                    (OUT / 'failure.json').write_text(json.dumps({'ax': rows(), 'errors': errors, 'requests': requests}, ensure_ascii=False, indent=2))
                    raise AssertionError('Native AI acceptance timed out; see failure.json')
                def press(key): run(ax, gui.pid, 'press', key)
                def set_(key, value):
                    run(ax, gui.pid, 'set', key, value)
                    wait(lambda: find(key).get('value') == value)
                def action(title):
                    press('actions'); wait(lambda: find(title)); press(title)
                try:
                    wait(lambda: find('settings'))
                    set_('input', 'AI Commands')
                    wait(lambda: find('entry:xcast:ai-commands').get('selected'))
                    press('entry:xcast:ai-commands')
                    wait(lambda: find('field:1'))
                    assert not requests[-1]['body'].get('tools')
                    press('field:0'); wait(lambda: find('Summarize')); press('Summarize')
                    wait(lambda: find('field:0').get('value') == 'Summarize')
                    set_('field:1', 'native fixture')
                    set_('field:2', 'Input preview sample')
                    press('field:4')
                    wait(lambda: find('field:4').get('value') in (True, 'true'))
                    (OUT / (protocol + '-form.json')).write_text(json.dumps(rows(), ensure_ascii=False, indent=2))
                    count = len(requests)
                    press('submit')
                    wait(lambda: len(requests) == count + 1 and 'Local reply' in json.dumps(rows()) and find('status').get('label') != 'Generating AI response…')
                    body = requests[-1]['body']
                    assert body.get('tools') and 'Input preview sample' in json.dumps(body['messages'])
                    assert 'Summarize' in json.dumps(body['messages'])
                    action('Continue Conversation…'); wait(lambda: find('field:1'))
                    set_('field:1', 'follow up')
                    press('field:4')
                    wait(lambda: find('field:4').get('value') in (False, 'false'))
                    press('submit')
                    wait(lambda: len(requests) == count + 2 and 'Local reply' in json.dumps(rows()) and find('status').get('label') != 'Generating AI response…')
                    assert not requests[-1]['body'].get('tools')
                    assert 'native fixture' in json.dumps(requests[-1]['body']['messages'])
                    action('Retry Last Reply')
                    wait(lambda: len(requests) == count + 3 and find('status').get('label') != 'Generating AI response…')
                    assert requests[-1]['body'] == requests[-2]['body']
                    slow_started.clear(); release.clear()
                    action('Continue Conversation…'); wait(lambda: find('field:1'))
                    set_('field:1', 'slow fixture'); press('submit')
                    wait(lambda: slow_started.is_set() and 'partial' in json.dumps(rows()))
                    action('Stop Generating'); release.set(); time.sleep(.5)
                    assert 'LATE-RESPONSE' not in json.dumps(rows())
                    (OUT / (protocol + '-stopped.json')).write_text(json.dumps(rows(), ensure_ascii=False, indent=2))
                    history = (data / 'ai-conversations.json').read_text()
                    assert all(text not in history for text in ('native fixture', 'fixture-secret', 'Input preview sample'))
                finally:
                    release.set()
                    if gui.poll() is None: gui.terminate(); gui.wait(timeout=15)
                    subprocess.run(['security', 'delete-generic-password', '-s', service, '-a', 'ai-history-key:' + hashlib.sha256(str(data / 'ai-conversations.json').encode()).hexdigest()], capture_output=True)
        assert not errors, errors
        (OUT / 'failure.json').unlink(missing_ok=True)
        (OUT / 'result.json').write_text(json.dumps({'passed': True, 'protocols': ['openai', 'anthropic'], 'provider': 'owned loopback fixture only', 'cli_models_attachments': True, 'native_dropdown_edit_checkbox': True, 'follow_up_and_retry': True, 'stop_discards_late_chunk': True, 'encrypted_history': True, 'executable_sha256': hashlib.sha256(BINARY.read_bytes()).hexdigest()}, indent=2) + '\n')
    finally:
        release.set(); server.shutdown()
