#!/usr/bin/env python3
"""Real Docker/native OAuth loop with an owned loopback provider; no real account."""
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlsplit
import uuid
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve(); OUT.mkdir(parents=True, exist_ok=True)
(OUT/'oauth-result.json').unlink(missing_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT/'target/debug/xcast-desktop'))
name = 'xcast-oauth-acceptance-'+uuid.uuid4().hex
access = uuid.uuid4().hex; refresh = uuid.uuid4().hex; code = uuid.uuid4().hex
events = []; errors = []; authorization = {}; fail_revoke = True
class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        path=urlsplit(self.path).path
        if path.startswith('/api'):
            assert self.headers.get('Authorization')=='Bearer '+access
            events.append(path)
            if path=='/api/redirect': self.send_response(302); self.send_header('Location','http://127.0.0.1:1/'); self.end_headers(); return
            status=401 if path=='/api/me' and events.count('/api/me')==1 else 200
            body=json.dumps({'token':access} if path=='/api/echo' else {'ok':True}).encode()
            self.send_response(status); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body); return
        if path != '/auth':
            self.send_error(404); return
        try:
            params = parse_qs(urlsplit(self.path).query)
            assert params['client_id'] == ['fixture-client'] and params['code_challenge_method'] == ['S256']
            authorization.update(params)
            target = params['redirect_uri'][0]+'?'+urlencode({'code':code,'state':params['state'][0]})
            self.send_response(302); self.send_header('Location',target); self.end_headers(); events.append('authorize')
        except Exception as e: errors.append(repr(e)); self.send_error(400)
    def do_POST(self):
        try:
            params = parse_qs(self.rfile.read(int(self.headers['Content-Length'])).decode())
            assert params['client_id'] == ['fixture-client']
            if self.path == '/token':
                if params['grant_type'] == ['authorization_code']:
                    challenge = base64.urlsafe_b64encode(hashlib.sha256(params['code_verifier'][0].encode()).digest()).decode().rstrip('=')
                    assert [challenge] == authorization['code_challenge']
                    assert params['code'] == [code] and params['redirect_uri'] == authorization['redirect_uri']
                    events.append('exchange-pkce')
                else:
                    assert params['grant_type'] == ['refresh_token'] and params['refresh_token'] == [refresh]
                    events.append('refresh')
                body = json.dumps({'access_token':access,'refresh_token':refresh,'expires_in':3600,'token_type':'Bearer'}).encode()
            else:
                assert self.path == '/revoke' and params['token'][0] in [refresh,access]
                events.append('revoke-'+params['token_type_hint'][0])
                if fail_revoke: self.send_error(503); return
                body=b'{}'
            self.send_response(200); self.send_header('Content-Type','application/json'); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
        except Exception as e: errors.append(repr(e)); self.send_error(400)
server=ThreadingHTTPServer(('127.0.0.1',0),Handler)
threading.Thread(target=server.serve_forever,daemon=True).start()
provider={'id':'fixture','clientId':'fixture-client','authorizationEndpoint':f'http://127.0.0.1:{server.server_port}/auth',
          'tokenEndpoint':f'http://127.0.0.1:{server.server_port}/token','revocationEndpoint':f'http://127.0.0.1:{server.server_port}/revoke','scopes':['read'],
          'api':[{'origin':f'http://127.0.0.1:{server.server_port}','pathPrefix':'/api','methods':['GET']}]}
def run(*args, **kwargs):
    result=subprocess.run(list(map(str,args)),capture_output=True,text=True,**kwargs)
    if result.returncode: raise RuntimeError(result.stderr.strip() or result.stdout.strip())
    return result.stdout.strip()
with tempfile.TemporaryDirectory(prefix='xco-',dir='/tmp') as tmp:
    base=Path(tmp); data=base/'data'; data.mkdir(); gui=None; service=None
    (data/'language.json').write_text('"en"'); (data/'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F17"}')
    extension=base/'extension'; (extension/'dist').mkdir(parents=True)
    manifest={'name':'oauth-acceptance','title':'OAuth Acceptance','commands':[{'name':'check','title':'OAuth Acceptance','mode':'view'}],
              'xcastPermissions':['oauth'],'xcastOAuth':[provider]}
    (extension/'package.json').write_text(json.dumps(manifest))
    (extension/'dist/check.js').write_text('''import React from 'react';
import {Action,ActionPanel,Detail,OAuth} from '@xcast/sdk';
const provider=PROVIDER;
export default function Command(){
 const [status,setStatus]=React.useState('Ready');
 async function signIn(){try{
  setStatus('Signing in');
  const client=new OAuth.HostClient({providerId:provider.id});
  await client.connect(); if(!(await client.status()).connected)throw new Error('Not connected');
  const raw=new OAuth.PKCEClient({providerName:'Fixture',providerId:provider.id,redirectMethod:OAuth.RedirectMethod.Loopback});
  try{await raw.getTokens();throw new Error('Raw token leak')}catch(e){if(!e.message.includes('oauth.raw-tokens'))throw e}
  const api=provider.api[0].origin;
  const response=await client.request({url:api+'/api/me'});
  if(response.status!==200||!JSON.parse(response.body).ok)throw new Error('API failed');
  for(const request of [{url:api+'/outside'},{url:'http://127.0.0.1:1/api'},{url:api+'/api/me',method:'POST'},{url:api+'/api/redirect'},{url:api+'/api/echo'}]){
    try{await client.request(request);throw new Error('Forbidden request accepted')}catch(e){if(e.message==='Forbidden request accepted')throw e}
  }
  try{await client.disconnect();throw new Error('Expected revocation failure')}catch(e){if(!e.message.includes('revocation failed'))throw e}
  if((await client.status()).connected)throw new Error('Disconnect did not block');
  try{await client.request({url:api+'/api/me'});throw new Error('Disconnected request accepted')}catch(e){if(e.message==='Disconnected request accepted')throw e}
  setStatus('OAuth lifecycle passed');
 }catch(e){setStatus('Error: '+e.message)}}
 return React.createElement(Detail,{markdown:status,actions:React.createElement(ActionPanel,null,React.createElement(Action,{title:'Sign In',onAction:signIn}))});
}
'''.replace('PROVIDER',json.dumps(provider)))
    for folder in ['bridge','runtime','sdk']:
        (base/folder).mkdir()
        for source in (ROOT/'extensions'/folder).glob('*.mjs'): shutil.copy2(source,base/folder/source.name)
    (base/'Dockerfile').write_text('FROM xcast-capabilities-example-test:latest\nCOPY bridge/ /app/bridge/\nCOPY runtime/ /app/runtime/\nCOPY sdk/ /app/sdk/\nCOPY extension/ /app/extension/\n')
    helper=base/'helper'; run('swiftc',ROOT/'scripts/acceptance/text-expansion-fixture.swift','-o',helper)
    ax=base/'ax'; run('swiftc',ROOT/'scripts/acceptance/native-ax.swift','-o',ax); run(ax,'--check')
    def rows(pid=None):
        result=subprocess.run([str(ax),str(pid or gui.pid)],capture_output=True,text=True)
        return json.loads(result.stdout) if result.returncode==0 else []
    def has(key): return any(key in [r.get('id'),r.get('title'),r.get('label')] for r in rows())
    def wait(test):
        end=time.monotonic()+35
        while time.monotonic()<end:
            assert gui.poll() is None,'GUI exited'
            if test(): return
            time.sleep(.1)
        raise AssertionError(json.dumps(rows(),ensure_ascii=False))
    def press(key): run(ax,gui.pid,'press',key)
    def sign_in():
        press('actions'); wait(lambda:has('Sign In')); press('Sign In')
    def answer(label):
        def child_dialog():
            children=subprocess.run(['pgrep','-P',str(gui.pid)],capture_output=True,text=True).stdout.split()
            for pid in children:
                if any(r.get('title')==label and 'AXPress' in r.get('actions',[]) for r in rows(pid)):
                    run(ax,pid,'press',label); return True
                capture=subprocess.run([str(helper),'window',pid,'--any-layer'],capture_output=True,text=True)
                if capture.returncode==0:
                    time.sleep(1)
                    image=OUT/('oauth-prompt-'+label.lower()+'.png')
                    run('screencapture','-x','-o','-l',capture.stdout.strip(),image)
                    size=run('sips','-g','pixelWidth','-g','pixelHeight',image)
                    # Calibrated from this owned NSAlert capture; refuse changed geometry.
                    assert 'pixelWidth: 1364' in size and 'pixelHeight: 1236' in size,'recalibrate owned permission dialog'
                    run(helper,'click-window-id',capture.stdout.strip(),400 if label=='Deny' else 282,513)
                    print('Answered',label,'via calibrated owned-window mouse click',flush=True)
                    return True
            return False
        wait(child_dialog)
    try:
        run('docker','build','-t',name,base)
        token=uuid.uuid4().hex+uuid.uuid4().hex
        run('docker','run','-d','--name',name,'--read-only','--tmpfs','/tmp','--tmpfs','/data:uid=1000,gid=1000',
            '--cap-drop=ALL','--security-opt=no-new-privileges','-p','127.0.0.1::8790','-e','XCAST_RUNTIME_TOKEN='+token,name)
        port=run('docker','port',name,'8790/tcp').rsplit(':',1)[1]
        url=f'http://127.0.0.1:{port}/'
        deadline=time.monotonic()+20
        while True:
            try:
                with urlopen(Request(url+'v1/extensions',headers={'Authorization':'Bearer '+token}),timeout=1) as response:
                    assert response.status==200; break
            except Exception:
                if time.monotonic()>deadline: raise
                time.sleep(.1)
        identity=url+':'+hashlib.sha256(token.encode()).hexdigest()
        namespace='/__xcast_remote_oauth__/'+hashlib.sha256(json.dumps([identity,manifest['name'],provider],separators=(',',':')).encode()).hexdigest()
        service='xcast.oauth.'+hashlib.sha256(namespace.encode()).hexdigest()
        env={**os.environ,'XCAST_DATA_DIR':str(data),'XCAST_EXTENSIONS_URL':url,'XCAST_EXTENSIONS_TOKEN':token,'XCAST_SAAS_KEYCHAIN_SERVICE':'dev.xcast.oauth.acceptance.'+uuid.uuid4().hex}
        env.pop('XCAST_DEV_LAUNCH',None)
        run(BINARY,'docker-extensions','refresh',env=env)
        with (OUT/'oauth-launcher.log').open('w') as log:
            gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
            wait(lambda:has('settings')); run(ax,gui.pid,'set','input','OAuth Acceptance')
            def selected():
                state=rows()
                return any(r.get('id')=='input' and r.get('value')=='OAuth Acceptance' for r in state) and any(r.get('label','').startswith('OAuth Acceptance') and r.get('selected') for r in state)
            wait(selected)
            entry=next(r['id'] for r in rows() if r.get('selected') and r.get('id','').startswith('entry:'))
            print('Opening extension',flush=True)
            press(entry); wait(lambda:'Ready' in json.dumps(rows())); sign_in(); answer('Deny'); wait(lambda:'OAuth access denied' in json.dumps(rows()))
            assert not events,'denied authorization reached provider'
            sign_in(); answer('Allow'); wait(lambda:'OAuth lifecycle passed' in json.dumps(rows())); wait(lambda:'revoke-refresh_token' in events)
            assert not errors,errors
            assert events == ['authorize','exchange-pkce','/api/me','refresh','/api/me','/api/redirect','/api/echo','revoke-refresh_token'],events
            gui.terminate(); gui.wait(timeout=15)
            gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
            wait(lambda:has('settings')); run(ax,gui.pid,'set','input','Extension Authorizations')
            wait(lambda:any(r.get('id')=='entry:xcast:oauth-accounts' and r.get('selected') for r in rows()))
            press('entry:xcast:oauth-accounts'); wait(lambda:'revocation pending' in json.dumps(rows()))
            (OUT/'oauth-pending.json').write_text(json.dumps(rows(),ensure_ascii=False,indent=2)+'\n')
            fail_revoke=False
            press('actions'); wait(lambda:has('Retry Provider Revocation')); press('Retry Provider Revocation')
            wait(lambda:has('No extension authorizations'))
            assert events[-2:]==['revoke-refresh_token','revoke-access_token'],events
            (OUT/'oauth-complete.json').write_text(json.dumps(rows(),ensure_ascii=False,indent=2)+'\n')
            (OUT/'oauth-result.json').write_text(json.dumps({'passed':True,'provider':'owned loopback fixture','real_docker':True,
                'native_deny_then_allow':True,'pkce_browser_callback_exchange':True,'host_api_refresh':True,'raw_tokens_denied':True,'request_rules_redirect_echo_denied':True,'disconnect_blocks_use':True,'revocation_retry_survives_restart':True,'refresh_and_access_revoked':True,
                'executable_sha256':hashlib.sha256(BINARY.read_bytes()).hexdigest()},indent=2)+'\n')
    finally:
        if not (OUT/'oauth-result.json').exists():
            (OUT/'oauth-failure.json').write_text(json.dumps({'events':events,'provider_errors':errors},indent=2)+'\n')
        if gui and gui.poll() is None: gui.terminate(); gui.wait(timeout=15)
        if 'env' in locals(): subprocess.run(['security','delete-generic-password','-s',env['XCAST_SAAS_KEYCHAIN_SERVICE'],'-a','oauth-authorization-index-v1'],capture_output=True)
        if service: subprocess.run(['security','delete-generic-password','-s',service,'-a','fixture'],capture_output=True)
        subprocess.run(['docker','rm','-f',name],capture_output=True)
        subprocess.run(['docker','image','rm',name],capture_output=True)
        server.shutdown()
