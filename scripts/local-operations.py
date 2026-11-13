#!/usr/bin/env python3
"""Create private local demo roles and rehearse the real Docker extension lifecycle."""
import argparse
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PORTAL = '/v1/store/portal'


def run(*args, input=None):
    result = subprocess.run(args, cwd=ROOT, input=input, text=True, capture_output=True)
    if result.returncode:
        # Commands may print one-time tokens; never echo their output on failure.
        raise RuntimeError(f'{args[0]} command failed (exit {result.returncode})')
    return result.stdout.strip()


def save(path, state):
    temporary = path.with_suffix('.' + secrets.token_hex(6) + '.tmp')
    with os.fdopen(os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w') as file:
        json.dump(state, file, indent=2)
        file.flush()
        os.fsync(file.fileno())
    temporary.replace(path)


def api(base, path, token=None, method='GET', body=None, expected=(200, 201, 204)):
    headers = {'Content-Type': 'application/json'}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    request = urllib.request.Request(base + path, method=method, headers=headers, data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=30) as response:
            status, raw = response.status, response.read()
    except urllib.error.HTTPError as error:
        status, raw = error.code, error.read()
    if status not in expected:
        raise RuntimeError(f'{method} {path} returned {status}')
    return json.loads(raw) if raw else None


def decision(base, token, slug, release, status):
    return api(base, f'{PORTAL}/releases/containers/{slug}/{release["version"]}/decision', token, 'POST',
               {'status': status, 'reason': 'Local operations rehearsal', 'expected_revision': release['revision']})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=('setup', 'rehearse', 'status', 'self-test'))
    args = parser.parse_args()
    if args.command == 'self-test':
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'state.json'
            save(path, {'password': 'private'})
            assert path.stat().st_mode & 0o777 == 0o600
            save(path, {'phase': 2})
            assert json.loads(path.read_text()) == {'phase': 2}
            assert len(list(Path(temp).iterdir())) == 1
        print('PASS: atomic private demo state')
        return
    base = 'http://' + run('docker', 'compose', 'port', 'server', '8787')
    registry = run('docker', 'compose', 'exec', '-T', 'server', 'printenv', 'XCAST_OCI_PUBLIC_REGISTRY')
    if not registry.startswith(('localhost:', '127.0.0.1:')):
        raise ValueError('Demo only supports the local OCI gateway')
    directory = ROOT / 'secrets'
    directory.mkdir(mode=0o700, exist_ok=True)
    path = directory / 'local-operations.json'
    if not path.exists():
        namespace = secrets.token_hex(6)
        state = {'base': base, 'slug': 'local-demo-' + namespace, 'accounts': {
            role: {'email': f'xcast-demo-{namespace}-{role}@example.invalid', 'password': secrets.token_urlsafe(24)}
            for role in ('developer', 'reviewer', 'user')}, 'next_version': 2}
        save(path, state)
    state = json.loads(path.read_text())
    if state['base'] != base:
        raise ValueError('Demo server changed; do not send saved credentials to a different origin')
    if args.command == 'status':
        print(json.dumps({'console': base + '/store', 'slug': state['slug'], 'credentials': str(path), 'roles': {key: value['email'] for key, value in state['accounts'].items()}}, indent=2))
        return
    tokens = {}
    try:
        for role, account in state['accounts'].items():
            if not account.get('initialized'):
                run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'provision', account['email'])
                run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'set-password', account['email'], '--password-stdin', input=account['password'] + '\n' + account['password'] + '\n')
                account['initialized'] = True
                save(path, state)
            login = api(base, '/v1/login', method='POST', body={**{key: account[key] for key in ('email', 'password')}, 'device_name': 'Local operations rehearsal'})
            tokens[role] = login['token']
            account['id'] = login['account_id']
        run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'store-operator', state['accounts']['reviewer']['email'], 'grant')
        if not state.get('team'):
            teams = api(base, '/v1/teams', tokens['user'])
            team = next((item for item in teams if item['name'] == 'Local AI Demo'), None)
            state['team'] = (team or api(base, '/v1/teams', tokens['user'], 'POST', {'name': 'Local AI Demo'}))['id']
            save(path, state)
        api(base, PORTAL + '/profile', tokens['developer'], 'PUT', {'display_name': 'Local Demo Developer', 'website': '', 'support_url': ''})
        releases = api(base, PORTAL + '/releases', tokens['developer'])['items']
        by_version = {item['version']: item for item in releases if item['name'] == state['slug'] and item['kind'] == 'containers'}
        versions = ['1.0.0', '1.1.0'] if args.command == 'setup' else [f'1.{state["next_version"]}.0']
        with tempfile.TemporaryDirectory(prefix='xcast-demo-docker-') as temp:
            run('docker', '--config', temp, 'login', registry, '--username', 'xcast', '--password-stdin', input=tokens['developer'])
            for version in versions:
                release = by_version.get(version)
                if release is None:
                    repository = f'{registry}/publishers/{state["accounts"]["developer"]["id"]}/{state["slug"]}'
                    image = repository + ':' + version
                    run('docker', 'build', '-f', 'extensions/runtime/Dockerfile', '-t', image, '--label', 'org.xcast.demo.version=' + version, 'extensions')
                    run('docker', '--config', temp, 'push', image)
                    digests = json.loads(run('docker', 'image', 'inspect', image, '--format', '{{json .RepoDigests}}'))
                    digest = next(value for value in digests if value.startswith(repository + '@sha256:'))
                    api(base, f'/v1/store/containers/{state["slug"]}/versions/{version}', tokens['developer'], 'POST',
                        {'name': state['slug'], 'publisher_account_id': state['accounts']['developer']['id'], 'version': version, 'image': digest, 'min_xcast_version': '0.1.0'})
                    release = next(item for item in api(base, PORTAL + '/releases', tokens['developer'])['items'] if item['name'] == state['slug'] and item['version'] == version)
                if version == '1.0.0' and release['status'] == 'pending':
                    decision(base, tokens['reviewer'], state['slug'], release, 'approved')
                elif args.command == 'rehearse':
                    if release['status'] == 'pending':
                        decision(base, tokens['reviewer'], state['slug'], release, 'approved')
                    release = next(item for item in api(base, PORTAL + '/releases', tokens['developer'])['items'] if item['name'] == state['slug'] and item['version'] == version)
                    report = api(base, PORTAL + '/reports', tokens['user'], 'POST', {'kind': 'containers', 'name': state['slug'], 'version': version, 'category': 'broken', 'reason': 'Local rehearsal: demonstrate review and recovery'})
                    decision(base, tokens['reviewer'], state['slug'], release, 'withdrawn')
                    release['revision'] += 1
                    decision(base, tokens['reviewer'], state['slug'], release, 'approved')
                    for disabled in (True, False):
                        release = next(item for item in api(base, PORTAL + '/releases', tokens['reviewer'])['items'] if item['name'] == state['slug'] and item['version'] == version)
                        api(base, f'{PORTAL}/releases/containers/{state["slug"]}/{version}/safety', tokens['reviewer'], 'POST', {'scope': 'version', 'disabled': disabled, 'reason': 'Local security rehearsal', 'expected_revision': release['safety']['revision']})
                    api(base, f'{PORTAL}/reports/{report["id"]}/decision', tokens['reviewer'], 'POST', {'status': 'resolved', 'reason': 'Local rehearsal completed', 'expected_revision': report['revision']})
                    state['next_version'] += 1
                    save(path, state)
        print(json.dumps({'console': base + '/store', 'slug': state['slug'], 'versions': versions, 'credentials': str(path), 'team': state['team'], 'rehearsed': args.command == 'rehearse'}))
    finally:
        for token in tokens.values():
            api(base, '/v1/tokens/current', token, 'DELETE', expected=(204,))


if __name__ == '__main__':
    main()
