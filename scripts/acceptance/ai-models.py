#!/usr/bin/env python3
"""Verify real server model policy and quota against owned loopback fixtures."""
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve(); OUT.mkdir(parents=True, exist_ok=True)
(OUT/'result.json').unlink(missing_ok=True)
BINARY = ROOT/'target/debug/xcast-server'
requests = []
class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_POST(self):
        requests.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
        body=b'data: {"choices":[{"delta":{"content":"owned reply"}}]}\n\ndata: [DONE]\n\n'
        self.send_response(200); self.send_header('Content-Type','text/event-stream'); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
provider=ThreadingHTTPServer(('127.0.0.1',0),Provider)
threading.Thread(target=provider.serve_forever,daemon=True).start()
def sql(statement):
    result=subprocess.run(['docker','compose','exec','-T','postgres','psql','-v','ON_ERROR_STOP=1','-U','xcast','-d','xcast','-Atc',statement],cwd=ROOT,check=True,capture_output=True,text=True,timeout=30)
    return result.stdout.strip()
config={}
for line in (ROOT/'.env').read_text().splitlines():
    if line.strip() and not line.lstrip().startswith('#') and '=' in line:
        key,value=line.split('=',1); config[key.strip()]=value.strip().strip('\"\'')
with socket.socket() as reservation:
    reservation.bind(('127.0.0.1',0)); port=reservation.getsockname()[1]
base=f'http://127.0.0.1:{port}'
env={**os.environ,'DATABASE_URL':f"postgres://xcast:{urllib.parse.quote(config['POSTGRES_PASSWORD'],safe='')}@127.0.0.1:{config.get('XCAST_POSTGRES_PORT','5432')}/xcast",'XCAST_BIND':f'127.0.0.1:{port}',
     'XCAST_AI_ENDPOINT':f'http://127.0.0.1:{provider.server_port}/chat','XCAST_AI_MODEL':'fixture-fast','XCAST_AI_MODELS':'fixture-careful,fixture-fast'}
for key in ('XCAST_STORE_SIGNING_KEY_FILE','XCAST_AI_API_KEY'): env.pop(key,None)
account=None; team=None; server=None
opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
def request(path,token=None,data=None):
    headers={'Content-Type':'application/json'}
    if token: headers['Authorization']='Bearer '+token
    req=urllib.request.Request(base+path,headers=headers,data=None if data is None else json.dumps(data).encode())
    try:
        with opener.open(req,timeout=10) as response: return response.status,response.read()
    except urllib.error.HTTPError as error: return error.code,error.read()
try:
    result=subprocess.run([str(BINARY),'provision',f'ai-models-{uuid.uuid4().hex}@example.invalid'],env=env,check=True,capture_output=True,text=True,timeout=30)
    account=str(uuid.UUID(result.stdout.split('Account: ')[1].splitlines()[0])); token=result.stdout.split('Token (shown once): ')[1].splitlines()[0]
    with (OUT/'server.log').open('w') as log:
        server=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
        for _ in range(100):
            assert server.poll() is None,'owned server exited'
            try:
                if request('/health')[0]==200: break
            except OSError: pass
            time.sleep(.1)
        else: raise AssertionError('owned server not ready')
        assert request('/v1/ai/models')[0]==401
        status,body=request('/v1/ai/models',token)
        assert status==200 and json.loads(body)=={'models':['fixture-fast','fixture-careful']}
        status,body=request('/v1/teams',token,{'name':'Owned AI policy fixture'})
        assert status==201; team=str(uuid.UUID(json.loads(body)['id']))
        path=f'/v1/teams/{team}/ai/chat'; prompt={'messages':[{'role':'user','content':'owned prompt'}]}
        usage=lambda:sql(f"SELECT COALESCE(SUM(requests),0) FROM ai_usage WHERE team_id='{team}'")
        assert usage()=='0'
        assert request(path,token,{**prompt,'model':'unapproved-model'})[0]==400
        assert usage()=='0' and not requests,'unknown model consumed quota or reached provider'
        for selected,expected in [('fixture-careful','fixture-careful'),(None,'fixture-fast')]:
            status,body=request(path,token,{**prompt,**({'model':selected} if selected else {})})
            assert status==200 and b'owned reply' in body and b'[DONE]' in body
            assert requests[-1]['model']==expected and requests[-1]['stream'] is True
        assert usage()=='2'
        (OUT/'result.json').write_text(json.dumps({'passed':True,'anonymous_rejected':True,'model_list_order_and_dedup':True,'selected_model_forwarded':True,'default_model_forwarded':True,'unknown_model_rejected_before_quota_and_provider':True,'sse_forwarded':True,'provider':'owned loopback fixture','executable_sha256':hashlib.sha256(BINARY.read_bytes()).hexdigest()},indent=2)+'\n')
finally:
    if server and server.poll() is None: server.terminate(); server.wait(timeout=15)
    provider.shutdown()
    if team: sql(f"DELETE FROM teams WHERE id='{team}'")
    if account: sql(f"DELETE FROM accounts WHERE id='{account}'")
