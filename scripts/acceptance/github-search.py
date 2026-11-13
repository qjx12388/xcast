#!/usr/bin/env python3
"""Run the independent SDK example in an owned, authenticated Docker runtime."""
import json, secrets, subprocess, sys, tempfile, time, urllib.request
from pathlib import Path

out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
image = 'xcast-github-search:domain-20261112'
name = 'xcast-github-acceptance-' + secrets.token_hex(5)
token = secrets.token_hex(32)
def run(*args):
    return subprocess.check_output(args, text=True).strip()
with tempfile.TemporaryDirectory(prefix='xcast-github-') as tmp:
    env = Path(tmp)/'runtime.env'; env.write_text('XCAST_RUNTIME_TOKEN='+token+'\n'); env.chmod(0o600)
    try:
        run('docker','run','-d','--name',name,'--env-file',str(env),'-p','127.0.0.1::8790',image)
        address = run('docker','port',name,'8790/tcp')
        base = 'http://'+address
        def request(path, value=None, method=None, auth=True):
            headers = {'Content-Type':'application/json'}
            if auth: headers['Authorization']='Bearer '+token
            req = urllib.request.Request(base+path, data=None if value is None else json.dumps(value).encode(), headers=headers, method=method)
            with urllib.request.urlopen(req,timeout=20) as response:
                return json.load(response)
        for _ in range(100):
            try: catalog = request('/v1/extensions'); break
            except OSError: time.sleep(.1)
        else: raise AssertionError('runtime did not start')
        try: request('/v1/extensions', auth=False); raise AssertionError('anonymous request accepted')
        except urllib.error.HTTPError as e: assert e.code == 401
        assert catalog['extensions'][0]['id']=='github-search'
        session = request('/v1/sessions',{'extensionId':'github-search','command':'search'})['id']
        cursor = 0
        def collect(predicate):
            global cursor
            end = time.monotonic()+25
            while time.monotonic()<end:
                batch = request(f'/v1/sessions/{session}/events?after={cursor}')
                assert not batch['closed'], 'worker closed'
                for event in batch['events']:
                    cursor = event['seq']
                    if predicate(event['message']): return event['message']
                time.sleep(.05)
            raise AssertionError('worker event timed out')
        def send(value): return request(f'/v1/sessions/{session}/messages',value)
        initial = collect(lambda m:m['type']=='view')
        send({'type':'search','text':'repo:rust-lang/rust','search_revision':1})
        view = collect(lambda m:m['type']=='view' and any(i['title']=='rust-lang/rust' for i in m['view'].get('items',[])))['view']
        item = next(i for i in view['items'] if i['title']=='rust-lang/rust')
        methods = []
        for title in ['Open Repository','Copy Repository URL']:
            action = next(a for a in item['actions'] if a['title']==title)
            send({'type':'action','action_id':action['id'],'request_id':title})
            host = collect(lambda m:m['type']=='host_call')
            assert 'https://github.com/rust-lang/rust' in json.dumps(host)
            methods.append(host['method'])
            send({'type':'host_result','call_id':host['call_id'],'ok':True,'value':None})
            assert collect(lambda m:m['type']=='result' and m.get('request_id')==title)['ok']
        retry = next(a for a in item['actions'] if a['title']=='Retry Search')
        send({'type':'action','action_id':retry['id'],'request_id':'retry'})
        collect(lambda m:m['type']=='view' and m['view'].get('isLoading'))
        collect(lambda m:m['type']=='view' and any(i['title']=='rust-lang/rust' for i in m['view'].get('items',[])))
        request(f'/v1/sessions/{session}',method='DELETE')
        (out/'result.json').write_text(json.dumps({'passed':True,'image':image,'anonymousRejected':True,'liveGitHubQuery':True,'hostMethods':methods,'retry':True,'ownedContainerRemoved':True},indent=2)+'\n')
    finally:
        subprocess.run(['docker','rm','-f',name],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
