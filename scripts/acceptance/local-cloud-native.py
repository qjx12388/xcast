#!/usr/bin/env python3
"""Verify persisted locales/cloud settings and real signed OCI install/update in native UI.
Uses the local Compose service and an existing pushed demo image. Own fixtures only.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'))


def run(*args, **kw):
    result = subprocess.run([str(a) for a in args], check=True, capture_output=True, text=True, **kw)
    return result.stdout.strip()


def sql(statement):
    return run('docker', 'compose', 'exec', '-T', 'postgres', 'psql', '-v', 'ON_ERROR_STOP=1', '-U', 'xcast', '-d', 'xcast', '-Atc', statement)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--image', default='localhost:5002/xcast/docker-demo:1.0.0')
    args = parser.parse_args()
    output = args.output.resolve(); output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    (output / 'failure.json').unlink(missing_ok=True)
    unique = uuid.uuid4().hex
    slug = 'native-' + unique
    runtime_id = account = operator_account = None
    gui = None
    checks = []
    tag = initial_tag = None
    archive_slug = slug + '-worker'
    with tempfile.TemporaryDirectory(prefix='xcast-native-cloud-') as directory:
        temp = Path(directory); data = temp / 'data'; data.mkdir()
        env = {k:v for k,v in os.environ.items() if not k.startswith(('XCAST_SYNC_', 'XCAST_STORE_', 'XCAST_EXTENSION_RUNTIME')) and k not in ('XCAST_LANGUAGE', 'XCAST_DEV_LAUNCH')}
        env.update(XCAST_DATA_DIR=str(data), XCAST_SAAS_KEYCHAIN_SERVICE='dev.xcast.acceptance.' + unique)
        config = temp / 'docker'; config.mkdir(mode=0o700)
        (config/'config.json').write_text(json.dumps({'auths':{'xcast-fixture.invalid':{'auth':'eDpm'}}}))
        (config/'config.json').chmod(0o600)
        env['DOCKER_CONFIG'] = str(config)
        (data / 'launcher-settings.json').write_text(json.dumps({'hotkey':'ctrl+alt+meta+F19'}))
        (data / 'language.json').write_text('"en"')
        ax = temp / 'ax'; capture = temp / 'capture'
        run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax)
        run('swiftc', ROOT / 'scripts/acceptance/text-expansion-fixture.swift', '-o', capture)
        run(ax, '--check')
        catalog = json.loads((ROOT / 'crates/xcast-desktop/locales/messages.json').read_text())
        def translated(key, lang): return key if lang == 'en' else catalog[key][['zh-CN','zh-TW','ja'].index(lang)]
        def tree():
            result = subprocess.run([str(ax),str(gui.pid)], capture_output=True, text=True)
            return json.loads(result.stdout) if result.returncode == 0 else []
        def find(label): return next((r for r in tree() if r.get('id') == label or r.get('label') == label), {})
        def wait(predicate, label, seconds=90):
            end = time.monotonic() + seconds
            while time.monotonic() < end:
                assert gui.poll() is None, 'GUI exited'
                value = predicate()
                if value: return value
                time.sleep(.15)
            (output / 'failure.json').write_text(json.dumps([r for r in tree() if not r.get('id','').startswith('entry:app:')],ensure_ascii=False,indent=2))
            raise AssertionError(label)
        def press(label): run(ax, gui.pid, 'press', label)
        def field(index, value):
            label = 'field:' + str(index); run(ax,gui.pid,'set',label,value)
            wait(lambda: find(label).get('value') == value, label)
        def start():
            nonlocal gui
            gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)
            wait(lambda: find('settings'), 'root')
            run('osascript','-e',f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true')
        def stop():
            nonlocal gui
            gui.terminate(); gui.wait(timeout=15); gui = None
        def snapshot(name):
            time.sleep(.3)
            (output / (name+'.json')).write_text(json.dumps([r for r in tree() if not r.get('id','').startswith('entry:app:')],ensure_ascii=False,indent=2)+'\n')
            wid = run(capture,'window',gui.pid)
            run('screencapture','-x','-o','-l',wid,output/(name+'.png'))
        def command(id, query):
            run(ax,gui.pid,'set','input',query)
            wait(lambda: find('entry:xcast:'+id), id)
            press('entry:xcast:'+id)
        def open_store():
            command('extension-store','Extension Store')
            wait(lambda: find(slug), 'signed container in native store')
            press(slug)
        try:
            with (output / 'gui.log').open('w') as log:
                start()
                press('settings'); wait(lambda:find('item:1'),'settings')
                press('item:1');wait(lambda:find('field:0'),'cloud form')
                field(0,'http://remote.example');press('submit');wait(lambda:'HTTPS origin' in find('status').get('label',''),'invalid cloud error')
                assert not (data/'cloud.json').exists(), 'unsafe HTTP saved'
                public_key = run('docker','compose','exec','-T','server','xcast-server','store-public-key').splitlines()[-1]
                field(0,'http://127.0.0.1:8787');field(1,public_key);press('submit')
                wait(lambda:find('item:0'),'cloud settings saved')
                assert json.loads((data/'cloud.json').read_text()) == {'url':'http://127.0.0.1:8787','store_public_key':public_key}
                checks.append('native cloud validation and persistence without environment URL')
                for lang,option in [('zh-CN',2),('zh-TW',3),('ja',4),('en',1)]:
                    press('item:0');wait(lambda:find('field:2'),'general language field')
                    press('field:2');wait(lambda:find('option:4'),'language options');press('option:'+str(option))
                    wait(lambda:find('field:2').get('value')==lang and not find('option:0'),'language selected');press('submit')
                    wait(lambda:find('item:0').get('label')==translated('General',lang),'translated settings')
                    assert json.loads((data/'language.json').read_text()) == lang
                    snapshot('settings-'+lang)
                    press('back');wait(lambda:find('settings'),'root after locale')
                    query = translated('Docker Extensions',lang)
                    run(ax,gui.pid,'set','input',query)
                    wait(lambda:find('entry:xcast:docker-extensions').get('label')==query,'localized builtin search')
                    stop();start();press('settings');wait(lambda:find('item:0').get('label')==translated('General',lang),'locale restart')
                    checks.append(lang+' settings, search and restart')
                press('item:0');wait(lambda:find('field:2'),'system language');press('field:2');wait(lambda:find('option:0'),'system option');press('option:0')
                wait(lambda:find('field:2').get('value')=='system' and not find('option:0'),'system selected');press('submit')
                wait(lambda:json.loads((data/'language.json').read_text())=='system','follow system saved')
                checks.append('follow system preference')
                stop();(data/'language.json').write_text('"en"');start()
                provision = run('docker','compose','exec','-T','server','xcast-server','provision',slug+'@example.invalid')
                account = str(uuid.UUID(provision.split('Account: ')[1].splitlines()[0]))
                token = provision.split('Token (shown once): ')[1].strip()
                provision_ops = run('docker','compose','exec','-T','server','xcast-server','provision',slug+'-ops@example.invalid')
                operator_account = str(uuid.UUID(provision_ops.split('Account: ')[1].splitlines()[0]))
                operator_token = provision_ops.split('Token (shown once): ')[1].strip()
                run('docker','compose','exec','-T','server','xcast-server','store-operator',slug+'-ops@example.invalid','grant')
                repo = 'localhost:5002/publishers/' + account + '/' + slug
                initial_tag, tag = repo + ':1.0.0', repo + ':2.0.0'
                run('docker','login','localhost:5002','--username','xcast','--password-stdin',input=token,env=env)
                run('docker','tag',args.image,initial_tag)
                run('docker','push',initial_tag,env=env)
                image = next(d for d in json.loads(run('docker','image','inspect',initial_tag,'--format','{{json .RepoDigests}}')) if d.startswith(repo+'@'))
                publish_env = {**env,'XCAST_STORE_URL':'http://127.0.0.1:8787','XCAST_STORE_TOKEN':token}
                def publish(version,digest):
                    run('python3',ROOT/'scripts/publish-extension.py','--image',digest,'--name',slug,'--version',version,'--min-version','0.1.0',env=publish_env)
                    req = urllib.request.Request('http://127.0.0.1:8787/v1/store/portal/releases/containers/'+slug+'/'+version+'/decision',
                        data=json.dumps({'status':'approved','reason':'Inspected native acceptance fixture','expected_revision':0}).encode(),
                        headers={'Content-Type':'application/json','Authorization':'Bearer '+operator_token}, method='POST')
                    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req,timeout=10) as response:
                        assert response.status == 200
                publish('1.0.0',image)
                open_store();wait(lambda:find('field:1').get('value')==image,'pinned install form');snapshot('container-install');press('submit')
                wait(lambda:find('settings') and find('status').get('label','').startswith('Connected'), 'install discovery',180)
                runtimes=json.loads((data/'extension-runtime.json').read_text())['runtimes'];runtime_id=runtimes[0]['id']
                assert run('docker','inspect','--format','{{.Config.Image}}','xcast-runtime-'+runtime_id)==image
                run(ax,gui.pid,'set','input','Hello from Docker')
                prefix='entry:remote-extension:'+runtime_id+':'
                wait(lambda:any(r.get('id','').startswith(prefix) for r in tree()),'Docker command')
                entry=next(r['id'] for r in tree() if r.get('id','').startswith(prefix))
                press(entry);wait(lambda:find('Hello from Docker'),'container view');snapshot('container-running')
                checks.append('signed OCI digest native install and command rendering')
                stop()
                run('docker','build','-t',tag,'-',input='FROM '+image+'\nLABEL xcast.acceptance="'+unique+'"\n')
                run('docker','push',tag,env=env)
                next_image=next(d for d in json.loads(run('docker','image','inspect',tag,'--format','{{json .RepoDigests}}')) if d.startswith(repo+'@'))
                assert next_image!=image
                publish('2.0.0',next_image)
                start();open_store();wait(lambda:find('field:0').get('value')==next_image,'pinned upgrade form');snapshot('container-update');press('submit')
                wait(lambda:find('settings') and find('status').get('label','').startswith('Connected'),'upgrade discovery',240)
                assert run('docker','inspect','--format','{{.Config.Image}}','xcast-runtime-'+runtime_id)==next_image
                stop();start()
                persisted=json.loads((data/'extension-runtime.json').read_text())['runtimes'][0]
                assert persisted['id']==runtime_id and persisted.get('pending_image') is None
                checks.append('signed real OCI update and restart persistence')
                def safety(kind, name, version, scope, disabled, revision):
                    req = urllib.request.Request('http://127.0.0.1:8787/v1/store/portal/releases/'+kind+'/'+name+'/'+version+'/safety',
                        data=json.dumps({'scope':scope,'disabled':disabled,'reason':'Native safety acceptance incident','expected_revision':revision}).encode(),
                        headers={'Content-Type':'application/json','Authorization':'Bearer '+operator_token},method='POST')
                    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req,timeout=10) as response:
                        assert response.status == 200
                def key(code, modifiers=''):
                    run('osascript','-e','tell application "System Events"\n'+f'set p to first application process whose unix id is {gui.pid}\nset frontmost of p to true\ntell p to key code {code}{modifiers}\nend tell')
                def runtime_action(label):
                    command('docker-extensions','Docker Extensions')
                    wait(lambda:find(label) or find('status').get('label')=='Docker connection status loaded','Docker status')
                    for _ in range(8):
                        if any(r.get('label')==slug and r.get('selected') for r in tree()): break
                        key(125)
                    else: raise AssertionError('select store runtime')
                    key(40,' using {command down}')
                    wait(lambda:find(label),label);press(label)
                # Disable only the retained old version, then attempt a real rollback.
                safety('containers',slug,'1.0.0','version',True,0)
                stop();start()  # A fresh process must fetch safety before rollback.
                started_at=run('docker','inspect','--format','{{.State.StartedAt}}','xcast-runtime-'+runtime_id)
                runtime_action('Roll Back Container')
                wait(lambda:find('Restore Previous Container and Data'),'rollback confirmation');key(36)
                wait(lambda:'Native safety acceptance incident' in find('status').get('label',''),'disabled rollback rejected')
                assert run('docker','inspect','--format','{{.Config.Image}}','xcast-runtime-'+runtime_id)==next_image
                assert run('docker','inspect','--format','{{.State.Running}}','xcast-runtime-'+runtime_id)=='true'
                assert run('docker','inspect','--format','{{.State.StartedAt}}','xcast-runtime-'+runtime_id)==started_at, 'denied rollback interrupted active container'
                snapshot('safety-rollback-denied');checks.append('disabled retained version cannot roll back; active version preserved')
                # Run an archive view through the real host, then disable while it is open.
                archive = temp/'worker';(archive/'dist').mkdir(parents=True)
                (archive/'package.json').write_text(json.dumps({'name':archive_slug,'title':'Safety Worker Fixture','version':'1.0.0','commands':[{'name':'screen','title':'Safety Worker View','mode':'view'}]}))
                (archive/'dist/package.json').write_text('{"type":"module"}')
                (archive/'dist/screen.js').write_text("import React from 'react';import {Detail} from '@raycast/api';export default function(){return React.createElement(Detail,{markdown:'Safety worker active'});}")
                run('python3',ROOT/'scripts/publish-extension.py',archive,'--min-version','0.1.0',env=publish_env)
                req=urllib.request.Request('http://127.0.0.1:8787/v1/store/portal/releases/extensions/'+archive_slug+'/1.0.0/decision',data=json.dumps({'status':'approved','reason':'Inspected worker fixture','expected_revision':0}).encode(),headers={'Content-Type':'application/json','Authorization':'Bearer '+operator_token},method='POST')
                with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req,timeout=10) as response: assert response.status==200
                run(BINARY,'extension-store','install',archive_slug,env=publish_env)
                stop();start()
                run(ax,gui.pid,'set','input','Safety Worker View')
                wait(lambda:any(r.get('id','').startswith('entry:extension:') and r.get('label')=='Safety Worker View' for r in tree()),'worker command')
                press(next(r['id'] for r in tree() if r.get('id','').startswith('entry:extension:') and r.get('label')=='Safety Worker View'))
                wait(lambda:find('Safety worker active'),'archive running');snapshot('safety-worker-running')
                def worker_pids():
                    return {int(row.split(None, 2)[0]) for row in run('ps','-axo','pid=,ppid=,command=').splitlines()
                            if len(row.split(None, 2)) == 3 and int(row.split(None, 2)[1]) == gui.pid
                            and 'worker.mjs' in row and archive_slug in row}
                workers = worker_pids()
                assert workers, 'archive worker process missing'
                disabled_at = time.monotonic()
                safety('extensions',archive_slug,'1.0.0','version',True,0)
                wait(lambda:'Native safety acceptance incident' in find('status').get('label',''),'running archive stopped',85)
                assert not find('Safety worker active')
                assert not (workers & worker_pids()), 'disabled worker still running'
                (output/'worker-process.json').write_text(json.dumps({'result':'passed','worker_pids':sorted(workers),'observed_seconds_before_exit':round(time.monotonic()-disabled_at,2)},indent=2)+'\n')
                snapshot('safety-worker-stopped');checks.append('running archive worker stopped after signed refresh')
                container='xcast-runtime-'+runtime_id
                volume=run('docker','inspect','--format','{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}',container)
                run('docker','exec',container,'sh','-c','printf preserved > /data/safety-marker')
                safety('containers',slug,'2.0.0','package',True,0)
                wait(lambda:run('docker','inspect','--format','{{.State.Running}}',container)=='false','running container stopped',85)
                assert run('docker','inspect','--format','{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}',container)==volume
                snapshot('safety-container-stopped')
                runtime_action('Restart or Recover Container')
                wait(lambda:'Native safety acceptance incident' in find('status').get('label',''),'disabled recovery rejected')
                assert run('docker','inspect','--format','{{.State.Running}}',container)=='false'
                safety('containers',slug,'2.0.0','package',False,1)
                stop();start()
                assert run('docker','inspect','--format','{{.State.Running}}',container)=='false','restore restarted without user action'
                runtime_action('Restart or Recover Container')
                wait(lambda:find('status').get('label','').startswith('Connected'),'manual recovery after restore',180)
                assert run('docker','exec',container,'cat','/data/safety-marker')=='preserved'
                checks.append('package suspension stops running container, blocks recovery, retains data; restore requires manual start')
                (output/'result.json').write_text(json.dumps({'result':'passed','checks':checks,'executable_sha256':hashlib.sha256(BINARY.read_bytes()).hexdigest()},indent=2)+'\n')
                print('PASS: '+', '.join(checks),flush=True)
        finally:
            if gui is not None: stop()
            if runtime_id:
                containers=run('docker','ps','-a','--format','{{.Names}}').splitlines()
                for container in containers:
                    if container == 'xcast-runtime-'+runtime_id or container.startswith('xcast-runtime-'+runtime_id+'-'):
                        subprocess.run(['docker','rm','-f',container],capture_output=True)
                volumes=run('docker','volume','ls','--format','{{.Name}}').splitlines()
                for volume in volumes:
                    if volume.startswith('xcast-runtime-'+runtime_id): subprocess.run(['docker','volume','rm',volume],capture_output=True)
            if operator_account:
                sql("DELETE FROM store_audit WHERE name='"+operator_account+"' OR actor_account_id='"+operator_account+"'; DELETE FROM accounts WHERE id='"+operator_account+"';")
            if account:
                sql("DELETE FROM store_restrictions WHERE publisher_account_id='"+account+"'; DELETE FROM store_reports WHERE release_id IN (SELECT id FROM store_releases WHERE name='"+archive_slug+"'); DELETE FROM store_releases WHERE name='"+archive_slug+"'; DELETE FROM store_audit WHERE name='"+archive_slug+"'; DELETE FROM store_versions WHERE name='"+archive_slug+"'; DELETE FROM store_packages WHERE name='"+archive_slug+"';")
                sql("DELETE FROM store_reports WHERE release_id IN (SELECT id FROM store_releases WHERE name='"+slug+"'); DELETE FROM store_releases WHERE name='"+slug+"'; DELETE FROM store_audit WHERE name='"+slug+"' OR actor_account_id='"+account+"'; DELETE FROM store_publishers WHERE account_id='"+account+"';")
                sql("BEGIN; DELETE FROM store_container_versions WHERE name='"+slug+"'; DELETE FROM store_container_packages WHERE name='"+slug+"'; DELETE FROM accounts WHERE id='"+account+"'; COMMIT;")
            for image_tag in (tag,initial_tag):
                if image_tag: subprocess.run(['docker','image','rm',image_tag],capture_output=True)


if __name__=='__main__': main()
