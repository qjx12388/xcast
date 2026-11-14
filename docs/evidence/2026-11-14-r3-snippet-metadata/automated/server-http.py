#!/usr/bin/env python3
"""Disposable PostgreSQL and HTTP validation; requires docker and a built xcast-server."""
import hashlib, json, os, secrets, socket, subprocess, time, urllib.error, urllib.request, uuid
from pathlib import Path

root = Path(__file__).resolve().parents[4]
binary = root / 'target/debug/xcast-server'
name = 'xcast-sharing-test-' + uuid.uuid4().hex[:12]
password = secrets.token_hex(24)
container = None
server = None

def run(args, **kw):
    return subprocess.run(args, check=True, text=True, capture_output=True, **kw).stdout.strip()

def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]

def req(method, path, token=None, data=None):
    headers = {}
    if token: headers['Authorization'] = 'Bearer ' + token
    body = None
    if data is not None:
        body = json.dumps(data).encode()
        headers['Content-Type'] = 'application/json'
    request = urllib.request.Request(base + path, data=body, method=method, headers=headers)
    try:
        response = urllib.request.urlopen(request, timeout=5)
    except urllib.error.HTTPError as e:
        response = e
    with response:
        raw = response.read()
        assert response.headers.get('Cache-Control') == 'no-store'
        return response.status, json.loads(raw) if raw else None

def check(condition, label):
    if not condition: raise AssertionError(label)
    print('PASS', label, flush=True)

try:
    run(['docker','run','-d','--rm','--name',name,'-e','POSTGRES_PASSWORD='+password,'-e','POSTGRES_DB=xcast_test','-p','127.0.0.1::5432','postgres:17-alpine'])
    container = name
    mapped = run(['docker','port',name,'5432/tcp'])
    dbport = int(mapped.rsplit(':',1)[1])
    for _ in range(100):
        if subprocess.run(['docker','exec',name,'pg_isready','-U','postgres'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode == 0: break
        time.sleep(.2)
    else: raise RuntimeError('PostgreSQL did not start')
    port = free_port()
    base = 'http://127.0.0.1:' + str(port)
    env = dict(os.environ, DATABASE_URL=f'postgres://postgres:{password}@127.0.0.1:{dbport}/xcast_test', XCAST_BIND=f'127.0.0.1:{port}')
    server = subprocess.Popen([str(binary)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(100):
        if server.poll() is not None: raise RuntimeError('server exited before startup')
        try:
            with socket.create_connection(('127.0.0.1',port),timeout=.2): break
        except OSError: time.sleep(.2)
    else: raise RuntimeError('server did not start')
    owner, member, outsider, team = [str(uuid.uuid4()) for _ in range(4)]
    tokens = [secrets.token_hex(32) for _ in range(3)]
    hashes = [hashlib.sha256(t.encode()).hexdigest() for t in tokens]
    sql = f"""INSERT INTO accounts(id,email) VALUES ('{owner}','owner@example.invalid'),('{member}','member@example.invalid'),('{outsider}','outsider@example.invalid');
INSERT INTO api_tokens(token_hash,account_id) VALUES ('{hashes[0]}','{owner}'),('{hashes[1]}','{member}'),('{hashes[2]}','{outsider}');
INSERT INTO teams(id,name) VALUES ('{team}','Isolated test');
INSERT INTO team_members(team_id,account_id,role) VALUES ('{team}','{owner}','owner'),('{team}','{member}','member');"""
    run(['docker','exec','-i',name,'psql','-U','postgres','-d','xcast_test','-v','ON_ERROR_STOP=1'],input=sql)
    v1 = f'/v1/teams/{team}/shared'; v2 = f'/v2/teams/{team}/shared'
    entry = {'id':'synthetic','kind':'snippet','title':'Hello','subtitle':'','target':'Hello world'}
    document = {'version':2,'entry':entry,'metadata':{'tags':['work','hello'],'snippet_keyword':'greet'}}
    check(req('POST',v2,None,document)[0] == 401,'unauthenticated publish rejected')
    check(req('POST',v2,tokens[2],document)[0] == 403,'nonmember publish rejected')
    status, published = req('POST',v2,tokens[0],document)
    check(status == 201 and set(published) == {'id','publisher_id','document'}, 'v2 publish returns expected envelope')
    item = published['id']; expected = json.loads(json.dumps(document)); expected['entry']['id'] = item
    check(published['publisher_id'] == owner and published['document'] == expected,'publish preserves exact metadata and assigns ID')
    check(req('GET',v2+'/'+item,tokens[1]) == (200,expected),'member gets exact v2 document')
    status, listing = req('GET',v2,tokens[1]); check(status == 200 and listing == [published], 'member lists exact v2 document')
    check(req('GET',v2,tokens[2])[0] == 403 and req('GET',v2+'/'+item,tokens[2])[0] == 403,'nonmember reads rejected')
    check(req('GET',v1,tokens[1])[0] == 409 and req('GET',v1+'/'+item,tokens[1])[0] == 409,'legacy reads require client update')
    bad = dict(entry, metadata={'tags':['discard-me']})
    check(req('POST',v1,tokens[0],bad)[0] == 400,'legacy rejects unknown metadata field')
    future = dict(document,version=99)
    invalid = dict(document,metadata={'tags':['work'],'snippet_keyword':'bad keyword'})
    check(req('POST',v2,tokens[0],future)[0] == 400 and req('POST',v2,tokens[0],invalid)[0] == 400,'future and malformed documents rejected')
    check(len(req('GET',v2,tokens[0])[1]) == 1,'invalid requests insert no rows')
    status, old = req('POST',v1,tokens[1],entry)
    check(status == 201 and old['entry']['id'] == old['id'],'legacy publish succeeds')
    check(req('GET',v1,tokens[0])[0] == 409, 'mixed legacy and v2 catalog requires update without partial listing')
    check(req('GET',v2+'/'+old['id'],tokens[0]) == (200,old['entry']), 'v2 reads legacy record without alteration')
    check(req('DELETE',v2+'/'+item,tokens[1])[0] == 404,'nonpublisher member cannot revoke')
    check(req('DELETE',v2+'/'+item,tokens[0])[0] == 204 and req('GET',v2+'/'+item,tokens[0])[0] == 404,'publisher revokes item')
    check(req('DELETE',v2+'/'+old['id'],tokens[0])[0] == 204,'team owner revokes member item')
finally:
    if server:
        server.terminate()
        try: server.wait(timeout=5)
        except subprocess.TimeoutExpired: server.kill(); server.wait()
    if container:
        subprocess.run(['docker','rm','-f',container],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
