#!/usr/bin/env python3
"""Owned native-window checks for search settings and bounded AI conversations."""
import json
import hashlib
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
OUT = Path(sys.argv[1]).resolve(); OUT.mkdir(parents=True, exist_ok=True)
(OUT/'result.json').unlink(missing_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/debug/xcast-desktop'))
team = str(uuid.uuid4()); requests = []; errors = []
release = threading.Event(); slow_started = threading.Event()
class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        assert self.path in ('/v1/teams','/v1/ai/models')
        body = json.dumps({'models':['fixture-fast','fixture-careful']} if self.path.endswith('/models') else [{'id':team,'name':'Acceptance team'}]).encode()
        self.send_response(200); self.send_header('Content-Type','application/json'); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_POST(self):
        try:
            assert self.path == f'/v1/teams/{team}/ai/chat'
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            requests.append(body)
            self.send_response(200); self.send_header('Content-Type','text/event-stream'); self.end_headers()
            slow = body['messages'][-1]['content'] == 'slow request'
            for chunk in (['partial ', 'LATE-RESPONSE'] if slow else ['Reply ', str(len(requests))]):
                if chunk == 'LATE-RESPONSE':
                    slow_started.set(); release.wait(timeout=120)
                self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':chunk}}]})+'\n\n').encode()); self.wfile.flush(); time.sleep(.25)
            self.wfile.write(b'data: [DONE]\n\n'); self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError): pass
        except Exception as e: errors.append(repr(e))
server=ThreadingHTTPServer(('127.0.0.1',0),Handler)
threading.Thread(target=server.serve_forever,daemon=True).start()

def run(*args): return subprocess.run(list(map(str,args)),check=True,capture_output=True,text=True).stdout.strip()
with tempfile.TemporaryDirectory(prefix='xcast-config-ai-') as tmp:
    base=Path(tmp); data=base/'data'; data.mkdir()
    (data/'language.json').write_text('"en"')
    (data/'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
    (data/'file-search.json').write_text(json.dumps([str(base)]))
    ax=base/'ax'; run('swiftc',ROOT/'scripts/acceptance/native-ax.swift','-o',ax); run(ax,'--check')
    capture_helper=base/'capture'; run('swiftc',ROOT/'scripts/acceptance/text-expansion-fixture.swift','-o',capture_helper)
    env={**os.environ,'XCAST_DATA_DIR':str(data),'XCAST_SYNC_URL':f'http://127.0.0.1:{server.server_port}',
         'XCAST_SYNC_TOKEN':'owned-acceptance-token','XCAST_SAAS_KEYCHAIN_SERVICE':'dev.xcast.acceptance.'+uuid.uuid4().hex}
    env.pop('XCAST_DEV_LAUNCH',None); env.pop('XCAST_FILE_SEARCH_ROOTS',None)
    log=(OUT/'launcher.log').open('w'); gui=None
    def rows():
        result=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True)
        return json.loads(result.stdout) if result.returncode==0 else []
    def find(key): return next((r for r in rows() if key in [r.get('id'),r.get('label'),r.get('title')]),{})
    def wait(test):
        end=time.monotonic()+30
        while time.monotonic()<end:
            assert gui.poll() is None,'GUI exited'
            if test(): return
            time.sleep(.1)
        (OUT/'failure.json').write_text(json.dumps({'requests':requests,'errors':errors,'ax':rows()},ensure_ascii=False,indent=2))
        try: capture('failure')
        except Exception: pass
        raise AssertionError(json.dumps({'request_count':len(requests),'ax':rows()},ensure_ascii=False))
    def press(key): run(ax,gui.pid,'press',key)
    def set_(key,value):
        run(ax,gui.pid,'set',key,value)
        wait(lambda:find(key).get('value')==value)
    def action(title):
        press('actions'); wait(lambda:find(title)); press(title)
    def command(query,key):
        set_('input',query)
        def ready():
            state=rows()
            return any(r.get('id')=='input' and r.get('value')==query for r in state) and any(r.get('id')=='entry:'+key and r.get('selected') for r in state)
        wait(ready); press('entry:'+key)
    def start():
        global gui
        gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
        wait(lambda:find('settings'))
    def capture(name):
        (OUT/(name+'.json')).write_text(json.dumps(rows(),ensure_ascii=False,indent=2))
        window=run(capture_helper,'window',gui.pid)
        run('screencapture','-x','-o','-l',window,OUT/(name+'.png'))
    try:
        start(); press('settings'); wait(lambda:find('item:0')); set_('input','File Search'); wait(lambda:find('File Search')); press('item:0')
        wait(lambda:'Search Directories' in json.dumps(rows())); capture('file-settings')
        action('Reset to Home Directory'); wait(lambda:str(Path.home()) in json.dumps(rows()))
        assert json.loads((data/'file-search.json').read_text())==[str(Path.home().resolve())]
        press('back'); wait(lambda:find('item:0')); press('back'); wait(lambda:find('settings'))
        command('SaaS AI','xcast:saas-ai'); wait(lambda:find('No conversations yet')); action('New Conversation…')
        wait(lambda:find('field:2')); press('field:2'); wait(lambda:find('fixture-careful')); press('fixture-careful')
        wait(lambda:find('field:2').get('value')=='fixture-careful' and find('field:1'))
        set_('field:1','first request'); press('submit')
        wait(lambda:'Reply 1' in json.dumps(rows())); wait(lambda:find('status').get('label')!='Asking team AI…')
        capture('first-reply'); action('Continue Conversation…'); wait(lambda:find('field:1'))
        assert team not in json.dumps(rows()),'internal team ID exposed'
        set_('field:1','follow up'); press('submit'); wait(lambda:'Reply 2' in json.dumps(rows()))
        wait(lambda:find('status').get('label')!='Asking team AI…')
        wait(lambda:len(requests)==2); assert requests[0]['model']==requests[1]['model']=='fixture-careful'
        assert [m['role'] for m in requests[1]['messages']]==['user','assistant','user']
        assert requests[1]['messages'][1]['content']=='Reply 1'; capture('follow-up')
        action('Continue Conversation…'); wait(lambda:find('field:1')); set_('field:1','slow request'); press('submit')
        wait(lambda:slow_started.is_set() and 'partial' in json.dumps(rows())); action('Stop Generating')
        wait(lambda:not find('action:0') and find('status').get('label')!='Asking team AI…')
        release.set(); time.sleep(.7); assert 'LATE-RESPONSE' not in json.dumps(rows()),'stale chunk changed stopped view'
        capture('stopped'); action('Retry Last Reply')
        wait(lambda:len(requests)==4 and find('status').get('label')!='Asking team AI…')
        assert requests[3]['messages']==requests[2]['messages'],'retry duplicated prompt or retained partial response'
        assert requests[3]['model']=='fixture-careful'
        capture('retried'); gui.terminate(); gui.wait(timeout=15)
        start(); command('SaaS AI','xcast:saas-ai'); wait(lambda:find('item:0'))
        assert 'Acceptance team' in json.dumps(rows()) and team not in json.dumps(rows())
        capture('restored-history'); press('item:0'); wait(lambda:'Reply 2' in json.dumps(rows())); action('Delete Conversation')
        wait(lambda:find('No conversations yet'))
        encrypted=json.loads((data/'ai-conversations.json').read_text()); assert 'ciphertext' in encrypted and 'conversations' not in encrypted
        assert not any(secret in (data/'ai-conversations.json').read_text() for secret in ['first request','follow up','Reply 1','Reply 2'])
        action('Use AI Without Saving History'); wait(lambda:(data/'ai-conversations.disabled').exists())
        before=(data/'ai-conversations.json').read_bytes()
        action('New Conversation…'); wait(lambda:find('field:1')); set_('field:1','unsaved private prompt'); press('submit')
        wait(lambda:'Reply 5' in json.dumps(rows())); wait(lambda:find('status').get('label')!='Asking team AI…')
        assert (data/'ai-conversations.json').read_bytes()==before
        gui.terminate(); gui.wait(timeout=15); start(); command('SaaS AI','xcast:saas-ai'); wait(lambda:find('No conversations yet'))
        action('Clear All AI History'); wait(lambda:not (data/'ai-conversations.json').exists())
        action('Enable Conversation History'); wait(lambda:not (data/'ai-conversations.disabled').exists())
        assert not (data/'ai-conversations.json').exists()
        capture('cleared-private-history')
        assert not errors,errors
        (OUT/'result.json').write_text(json.dumps({'passed':True,'native_file_settings_reset_persists':True,'ai_stream':True,'selected_model_preserved':True,'retry_replaces_last_turn':True,'follow_up_context':True,'stop_discards_late_chunk':True,'restart_history':True,'delete_history':True,'team_ids_hidden':True,'encrypted_history':True,'no_history_survives_restart':True,'clear_all':True,'provider':'owned loopback SSE fixture','executable_sha256':hashlib.sha256(BINARY.read_bytes()).hexdigest()},indent=2)+'\n')
    finally:
        release.set()
        if gui and gui.poll() is None: gui.terminate(); gui.wait(timeout=15)
        log.close(); server.shutdown()
        subprocess.run(['security','delete-generic-password','-s',env['XCAST_SAAS_KEYCHAIN_SERVICE'],'-a','ai-history-key:'+hashlib.sha256(str(data/'ai-conversations.json').encode()).hexdigest()],capture_output=True)
