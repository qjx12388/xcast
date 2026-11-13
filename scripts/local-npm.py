#!/usr/bin/env python3
"""Publish the SDK only to a loopback Verdaccio, then install it outside the checkout."""
import argparse
import base64
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]


def run(*args, cwd=ROOT, input=None):
    result = subprocess.run(args, cwd=cwd, input=input, text=True, capture_output=True)
    if result.returncode:
        raise RuntimeError(f'{args[0]} failed: {result.stderr[-2000:]}')
    return result.stdout


def loopback(value):
    url = urllib.parse.urlsplit(value)
    if url.scheme != 'http' or url.hostname not in ('localhost', '127.0.0.1', '::1') or url.username or url.password or url.path not in ('', '/') or url.query or url.fragment:
        raise ValueError('Local npm registry must be a loopback HTTP origin')
    return value.rstrip('/')


def private_write(path, value):
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w') as file:
        file.write(value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--registry', help='existing loopback Verdaccio; otherwise start Compose npm')
    args = parser.parse_args()
    if args.registry:
        registry = loopback(args.registry)
    else:
        run('docker', 'compose', '--profile', 'ecosystem', 'up', '-d', 'npm')
        mapping = run('docker', 'compose', 'port', 'npm', '4873').strip()
        registry = loopback('http://' + mapping)
    for attempt in range(60):
        try:
            with urllib.request.urlopen(registry + '/-/ping', timeout=2):
                break
        except OSError:
            if attempt == 59:
                raise RuntimeError('Local npm registry did not become ready') from None
            time.sleep(1)
    ROOT.joinpath('secrets').mkdir(mode=0o700, exist_ok=True)
    credentials = ROOT / 'secrets/local-npm.json'
    if not credentials.exists():
        private_write(credentials, json.dumps({'name': 'xcast-' + secrets.token_hex(6), 'password': secrets.token_urlsafe(32), 'registry': registry}))
    account = json.loads(credentials.read_text())
    if account['registry'] != registry:
        raise ValueError('Registry changed; use a separate credential file rather than reusing a password')
    data = json.dumps({**account, 'email': account['name'] + '@example.invalid', 'type': 'user'}).encode()
    basic = base64.b64encode((account['name'] + ':' + account['password']).encode()).decode()
    request = urllib.request.Request(registry + '/-/user/org.couchdb.user:' + account['name'], data=data, method='PUT', headers={'Content-Type': 'application/json', 'Authorization': 'Basic ' + basic})
    with urllib.request.urlopen(request, timeout=10) as response:
        token = json.load(response)['token']
    out = ROOT / 'target/local-sdk'
    out.mkdir(parents=True, exist_ok=True)
    packed = json.loads(run('npm', 'pack', '--json', '--pack-destination', str(out), cwd=ROOT / 'extensions/sdk'))[0]
    package = out / packed['filename']
    with tempfile.TemporaryDirectory(prefix='xcast-sdk-install-') as temp:
        temp = Path(temp)
        config = temp / '.npmrc'
        private_write(config, f'registry={registry}/\n//{urllib.parse.urlsplit(registry).netloc}/:_authToken={token}\n')
        metadata_url = registry + '/@xcast%2fsdk/' + packed['version']
        try:
            with urllib.request.urlopen(metadata_url, timeout=10) as response:
                existing = json.load(response)
        except urllib.error.HTTPError as error:
            if error.code != 404:
                raise
            existing = None
        if existing:
            if existing['dist']['integrity'] != packed['integrity']:
                raise RuntimeError('This version already exists with different content; bump the SDK version')
        else:
            run('npm', 'publish', str(package), '--ignore-scripts', '--registry', registry, '--userconfig', str(config))
        (temp / 'package.json').write_text(json.dumps({'name': 'sdk-clean-install', 'private': True, 'type': 'module', 'dependencies': {'@xcast/sdk': packed['version']}}))
        run('npm', 'install', '--ignore-scripts', '--registry', registry, cwd=temp)
        run('node', '--input-type=module', '-e', "import {createExtension} from " + json.dumps((ROOT / 'scripts/create-extension.mjs').as_uri()) + "; await createExtension(process.argv[1], 'scaffold-check', process.argv[2]);", str(temp), registry)
        scaffold = json.loads((temp / 'scaffold-check/package.json').read_text())
        assert scaffold['dependencies']['@xcast/sdk'] == packed['version']
        assert (temp / 'scaffold-check/package-lock.json').exists()
        run('node', '--input-type=module', '-e', "import {List,Clipboard} from '@xcast/sdk'; import {getProgressIcon} from '@xcast/sdk/utils'; if(typeof List!=='function'||typeof Clipboard.copy!=='function'||typeof getProgressIcon!=='function')throw Error('SDK exports failed')", cwd=temp)
        (temp / 'check.mts').write_text("import React from 'react'; import {List,Action,Clipboard} from '@xcast/sdk'; React.createElement(List.Item,{title:'ok'}); React.createElement(Action,{title:'Copy',onAction:()=>Clipboard.copy('ok')});\n// @ts-expect-error a title is required\nReact.createElement(List.Item,{});\n")
        run('tsc', '--noEmit', '--strict', '--module', 'NodeNext', '--target', 'ES2022', str(temp / 'check.mts'), cwd=temp)
        (temp / 'dist').mkdir()
        manifest = json.loads((temp / 'package.json').read_text())
        manifest.update({'commands': [{'name': 'hello', 'mode': 'view', 'title': 'SDK check'}]})
        (temp / 'package.json').write_text(json.dumps(manifest))
        (temp / 'dist/hello.js').write_text("import React,{useState} from 'react'; import {List} from '@xcast/sdk'; import {getProgressIcon} from '@xcast/sdk/utils'; export default function Command(){const [title]=useState('Independent SDK');return React.createElement(List,null,React.createElement(List.Item,{title,icon:getProgressIcon(.5)}));}")
        invoke = json.dumps({'type': 'invoke', 'command': 'hello', 'request_id': 'sdk-check'}) + '\n'
        def check(output):
            events = [json.loads(line) for line in output.splitlines()]
            assert any(item.get('type') == 'view' and 'Independent SDK' in json.dumps(item) for item in events), events
            assert any(item.get('type') == 'result' and item.get('ok') is True for item in events), events
        check(run('node', str(ROOT / 'extensions/runtime/worker.mjs'), str(temp), input=invoke))
        with tempfile.TemporaryDirectory(prefix='.sdk-check-', dir=ROOT / 'extensions') as fixture:
            fixture = Path(fixture)
            for name in ('package.json', 'package-lock.json', 'dist'):
                source = temp / name
                shutil.copytree(source, fixture / name) if source.is_dir() else shutil.copy2(source, fixture / name)
            # BuildKit host networking reaches the loopback-only registry on Docker Desktop/OrbStack.
            docker_registry = registry
            run('docker', 'build', '--network=host', '-f', 'extensions/runtime/Dockerfile', '-t', 'xcast-sdk-check:local', '--build-arg', 'XCAST_EXTENSION=' + fixture.name, '--build-arg', 'npm_config_registry=' + docker_registry, '--build-arg', 'npm_config_replace_registry_host=always', 'extensions')
            check(run('docker', 'run', '--rm', '-i', '--network=none', '-e', 'NODE_ENV=development', '--entrypoint', 'node', 'xcast-sdk-check:local', '/app/runtime/worker.mjs', '/app/extension', input=invoke))
    (out / 'result.json').write_text(json.dumps({'registry': registry, 'package': str(package), 'integrity': packed['integrity'], 'clean_install': True, 'typecheck': True, 'host_worker': True, 'docker_worker': True}, indent=2) + '\n')
    print(json.dumps({'registry': registry, 'sdk': packed['version'], 'result': str(out / 'result.json'), 'credentials': str(credentials)}))


if __name__ == '__main__':
    main()
