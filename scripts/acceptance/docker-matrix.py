#!/usr/bin/env python3
"""Exercise actual Rust remote/lifecycle modules against isolated Docker containers."""
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / 'scripts/acceptance'
run_id = uuid.uuid4().hex[:12]
images = [f'xcast-matrix-{run_id}:{tag}' for tag in ('no-shell', 'healthy', 'second')]
ids = [str(uuid.uuid4()) for _ in range(3)]
checks = []
children = []
artifacts = Path(tempfile.mkdtemp(prefix='xcast-docker-matrix-'))
data = artifacts / 'data'
data.mkdir()
env = dict(os.environ, XCAST_DATA_DIR=str(data), CARGO_TARGET_DIR=str(ROOT / 'target'))


def run(*args, check=True, timeout=180, **kwargs):
    return subprocess.run([str(x) for x in args], env=env, text=True, capture_output=True, check=check, timeout=timeout, **kwargs)


def expect_error(result, message):
    assert result.returncode != 0 and message in result.stderr, (result.returncode, result.stderr)


def passed(name):
    checks.append(name)
    print('PASS', name, flush=True)


def result(status, error=None):
    (artifacts / 'result.json').write_text(json.dumps({'result': status, 'checks': checks, 'error': error}, indent=2) + '\n')


try:
    project = artifacts / 'harness'
    project.mkdir()
    (project / 'Cargo.toml').write_text(f'''[package]
name = "xcast-docker-matrix-harness"
version = "0.1.0"
edition = "2021"
[workspace]
[[bin]]
name = "xcast-docker-matrix-harness"
path = {json.dumps(str(SCRIPTS / 'docker-matrix-harness.rs'))}
[dependencies]
anyhow = "1"
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
reqwest = {{ version = "0.12", default-features = false, features = ["blocking", "json", "rustls-tls"] }}
uuid = {{ version = "1", features = ["v4", "serde"] }}
libc = "0.2"
base64 = "0.22"
sha2 = "0.10"
xcast-core = {{ path = {json.dumps(str(ROOT / 'crates/xcast-core'))} }}
''')
    run('cargo', 'build', '--offline', '--manifest-path', project / 'Cargo.toml', timeout=600)
    harness = ROOT / 'target/debug/xcast-docker-matrix-harness'
    build = artifacts / 'build'
    build.mkdir()
    shutil.copy(SCRIPTS / 'docker-matrix-fixture.js', build / 'matrix.js')
    (build / 'Dockerfile').write_text('FROM node:22-bookworm-slim\nCOPY matrix.js /matrix.js\nENTRYPOINT ["node", "/matrix.js"]\n')
    run('docker', 'build', '-q', '-t', images[1], build)
    run('docker', 'tag', images[1], images[2])
    (build / 'Dockerfile').write_text(f'FROM {images[1]}\nRUN rm /bin/sh\n')
    run('docker', 'build', '-q', '-t', images[0], build)
    tokenless = run(harness, 'install', ids[0], images[0], '0', check=False)
    expect_error(tokenless, 'invalid runtime port')
    passed('install rejects explicit port 0')
    run(harness, 'install', ids[0], images[0])
    name = 'xcast-runtime-' + ids[0]
    inspect = json.loads(run('docker', 'inspect', name).stdout)[0]
    port = inspect['NetworkSettings']['Ports']['8790/tcp'][0]['HostPort']
    run(harness, 'interactive', ids[0], f'http://127.0.0.1:{port}')
    messages = [json.loads(line) for line in run('docker', 'logs', name).stdout.splitlines() if line.startswith('{')]
    kinds = ['toast_action', 'link', 'metadata_link', 'pop', 'load_more', 'dropdown', 'focus']
    for kind in kinds:
        assert sum(m.get('type') == kind for m in messages) == 1, (kind, messages)
    passed('all seven controls individually reach the real container via host dispatch')
    methods = ['sql_query', 'http_fetch', 'ai_ask', 'apple_script', 'oauth_authorize']
    for method in methods:
        answers = [m for m in messages if m.get('type') == 'host_result' and m.get('call_id') == method]
        assert len(answers) == 1 and answers[0].get('ok') is False and answers[0].get('error') == ('OAuth permission is not declared' if method.startswith('oauth_') else 'host operation is not permitted'), (method, answers)
    passed('five undeclared host operations rejected through actual host dispatch')
    expect_error(run(harness, 'install', ids[0], images[1], check=False), 'Docker runtime already exists with another image')
    passed('existing runtime rejects different image')
    volume = next(m['Name'] for m in inspect['Mounts'] if m['Destination'] == '/data')
    run('docker', 'run', '--rm', '--user', '0', '--entrypoint', '/bin/sh', '-v', f'{volume}:/data', images[1], '-c', 'printf intact > /data/marker')
    failed = run(harness, 'upgrade', ids[0], images[1], check=False)
    expect_error(failed, 'data snapshot (image requires /bin/sh and cp -a)')
    after = json.loads(run('docker', 'inspect', name).stdout)[0]
    assert after['State']['Running'] and after['Config']['Image'] == images[0]
    assert run('docker', 'run', '--rm', '--user', '0', '--entrypoint', '/bin/sh', '-v', f'{volume}:/data:ro', images[1], '-c', 'cat /data/marker').stdout == 'intact'
    passed('missing /bin/sh during clone fails and restores old running container and data')
    run(harness, 'install', ids[1], images[1])
    lock_path = data / 'container-locks' / ids[1]
    with lock_path.open('r+') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        commands = [('install', images[1]), ('upgrade', images[2]), ('rollback',)]
        children = [subprocess.Popen([str(harness), cmd[0], ids[1], *cmd[1:]], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) for cmd in commands]
        time.sleep(1)
        assert all(child.poll() is None for child in children), 'operations did not all wait for held runtime lock'
        fcntl.flock(lock, fcntl.LOCK_UN)
        outcomes = [child.communicate(timeout=180) for child in children]
    assert all(child.returncode == 0 or 'no previous' in err.lower() or 'no rollback' in err.lower() for child, (_, err) in zip(children, outcomes)), outcomes
    current = json.loads(run('docker', 'inspect', 'xcast-runtime-' + ids[1]).stdout)[0]
    assert current['State']['Running'] and current['Config']['Image'] in images[1:]
    passed('concurrent install, upgrade and rollback block on cross-process flock and leave a running owned container')
    result('passed')
    print('ARTIFACTS', artifacts, flush=True)
except Exception as error:
    result('failed', repr(error))
    print('FAIL', repr(error), 'ARTIFACTS', artifacts, flush=True)
    raise
finally:
    for child in children:
        if child.poll() is None:
            child.terminate()
            try:
                child.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.communicate()
    for runtime_id in ids:
        label = 'label=org.xcast.runtime=' + runtime_id
        for container in run('docker', 'ps', '-aq', '--filter', label, check=False).stdout.splitlines():
            run('docker', 'rm', '-f', container, check=False)
        for volume in run('docker', 'volume', 'ls', '-q', '--filter', label, check=False).stdout.splitlines():
            run('docker', 'volume', 'rm', volume, check=False)
        assert not run('docker', 'ps', '-aq', '--filter', label).stdout.strip()
        assert not run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.strip()
    for image in images:
        run('docker', 'image', 'rm', image, check=False)
    result_path = artifacts / 'result.json'
    if result_path.exists():
        recorded = json.loads(result_path.read_text())
        recorded['cleanup'] = {'labelled_containers_removed': True, 'labelled_volumes_removed': True}
        result_path.write_text(json.dumps(recorded, indent=2) + '\n')
