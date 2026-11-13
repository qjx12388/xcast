#!/usr/bin/env python3
"""Exercise managed container lifecycle through native accessibility controls."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
artifacts = Path(tempfile.mkdtemp(prefix='xcast-managed-acceptance-'))
data = Path(tempfile.mkdtemp(prefix='xcast-managed-data-'))
env = dict(os.environ, XCAST_DATA_DIR=str(data))
for name in ('XCAST_EXTENSIONS_URL', 'XCAST_EXTENSIONS_TOKEN', 'XCAST_DEV_LAUNCH'):
    env.pop(name, None)
run_id = uuid.uuid4().hex[:12]
base = 'xcast-registry-acceptance-97705656:latest'
images = [f'xcast-managed-test-{run_id}:{version}' for version in ('one', 'two', 'bad')]
checks = []
gui = None
runtime_id = None
sha = hashlib.file_digest(BINARY.open('rb'), 'sha256').hexdigest()


def run(*args, **kw):
    return subprocess.run([str(a) for a in args], env=env, check=True, capture_output=True, text=True, **kw)


def rows():
    result = subprocess.run([str(artifacts / 'ax'), str(gui.pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def wait(predicate, description, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(.2)
    (artifacts / 'failure-ax.json').write_text(json.dumps(
        [r for r in rows() if not str(r.get('id', '')).startswith('entry:app:')], indent=2) + '\n')
    raise AssertionError(description)


def has(label):
    return any(r.get('label') == label for r in rows())


def press(label):
    run(artifacts / 'ax', gui.pid, 'press', label)


def set_field(label, value):
    run(artifacts / 'ax', gui.pid, 'set', label, value)
    wait(lambda: any(r.get('label') == label and r.get('value') == value for r in rows()), label + ' value')


def key(code, modifiers=''):
    run('osascript', '-e', 'tell application "System Events"\n'
        f'set p to first application process whose unix id is {gui.pid}\n'
        'set frontmost of p to true\n'
        f'tell p to key code {code}{modifiers}\nend tell')


def passed(name):
    checks.append(name)
    (artifacts / 'result.json').write_text(json.dumps({'result': 'running', 'checks': checks, 'executable_sha256': sha}, indent=2) + '\n')


def connections():
    return json.loads(run(BINARY, 'docker-extensions', 'connections').stdout)


def open_connections():
    run(artifacts / 'ax', gui.pid, 'set', 'input', 'Docker Extensions')
    wait(lambda: any(r.get('id') == 'input' and r.get('value') == 'Docker Extensions' for r in rows()), 'search value')
    wait(lambda: any(r.get('id') == 'entry:xcast:docker-extensions' for r in rows()), 'Docker Extensions command')
    press('entry:xcast:docker-extensions')
    wait(lambda: has('Install Container…'), 'connection list')


def selected_action(label):
    for _ in range(8):
        if any(r.get('label') == 'Managed fixture' and r.get('selected') for r in rows()):
            break
        key(125)
    else:
        raise AssertionError('select managed connection')
    key(40, ' using {command down}')
    wait(lambda: has(label), label + ' action')
    press(label)


def inspect_image():
    return run('docker', 'inspect', '--format', '{{.Config.Image}}', 'xcast-runtime-' + runtime_id).stdout.strip()


def mounted_volume():
    mounts = json.loads(run('docker', 'inspect', '--format', '{{json .Mounts}}', 'xcast-runtime-' + runtime_id).stdout)
    return next(mount['Name'] for mount in mounts if mount['Destination'] == '/data' and mount['Type'] == 'volume')


def owned_volumes():
    return set(run('docker', 'volume', 'ls', '-q', '--filter', 'label=org.xcast.runtime=' + runtime_id).stdout.splitlines())


def status_contains(text):
    return any(text in str(r.get('label', '')) for r in rows())


try:
    run('docker', 'image', 'inspect', base)
    run('docker', 'tag', base, images[0])
    run('docker', 'tag', base, images[1])
    build = artifacts / 'build'
    build.mkdir()
    (build / 'Dockerfile').write_text('FROM ' + base + '\nENTRYPOINT ["/bin/sh", "-c", "printf failed > /data/xcast-acceptance-marker; printf attempted > /data/xcast-failed-only; exit 1"]\n')
    run('docker', 'build', '-q', '-t', images[2], build)
    run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', artifacts / 'ax')
    run(artifacts / 'ax', '--check')
    with (artifacts / 'gui.log').open('w') as log:
        gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT)
        wait(lambda: any(r.get('role') == 'AXWindow' for r in rows()), 'launcher window')
        run('osascript', '-e', 'tell application "System Events"\n'
            f'set p to first application process whose unix id is {gui.pid}\n'
            'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell')
        open_connections()
        press('Install Container…')
        wait(lambda: has('Connection name') and has('Container image'), 'install form')
        set_field('Connection name', 'Managed fixture')
        set_field('Container image', 'invalid image')
        key(36)
        wait(lambda: status_contains('Container operation failed:'), 'invalid image failure')
        pending = json.loads((data / 'extension-runtime.json').read_text())['runtimes']
        assert len(pending) == 1 and pending[0]['pending_image'] == 'invalid image'
        runtime_id = pending[0]['id']
        key(53)
        open_connections()
        wait(lambda: has('Managed fixture'), 'pending connection')
        selected_action('Retry Installation…')
        wait(lambda: has('Container image'), 'retry form')
        set_field('Container image', images[0])
        key(36)
        wait(lambda: status_contains('Connected ·'), 'installation and discovery', 120)
        assert inspect_image() == images[0]
        assert 'Hello from Docker' in run(BINARY, 'list').stdout
        assert 'pending_image' not in json.loads((data / 'extension-runtime.json').read_text())['runtimes'][0]
        passed('native install, persistent retry and discovery')
        run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'sh', '-c', 'printf v1 > /data/xcast-acceptance-marker')
        original_volume = mounted_volume()
        container = 'xcast-runtime-' + runtime_id
        run('docker', 'stop', container)
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'stopped managed status')
        selected_action('Restart or Recover Container')
        wait(lambda: status_contains('Connected ·'), 'restart stopped container', 120)
        assert inspect_image() == images[0] and mounted_volume() == original_volume
        assert run('docker', 'exec', container, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        passed('restart stopped container preserves original volume and bytes')
        run('docker', 'stop', container)
        run('docker', 'rename', container, container + '-previous')
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'interrupted managed status')
        selected_action('Restart or Recover Container')
        wait(lambda: status_contains('Connected ·'), 'recover previous container name', 120)
        assert inspect_image() == images[0] and mounted_volume() == original_volume
        assert run('docker', 'exec', container, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        assert subprocess.run(['docker', 'inspect', container + '-previous'], capture_output=True).returncode != 0
        passed('recover previous-only container restores name, volume and bytes')
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status')
        selected_action('Upgrade Container…')
        wait(lambda: has('New image'), 'upgrade form')
        set_field('New image', images[1])
        key(36)
        wait(lambda: status_contains('Connected ·'), 'upgrade and discovery', 120)
        assert inspect_image() == images[1]
        assert mounted_volume() != original_volume
        assert run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'sh', '-c', 'printf v2 > /data/xcast-acceptance-marker; printf new > /data/xcast-v2-only')
        passed('native upgrade clones version 1 data into a distinct volume')
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status')
        selected_action('Roll Back Container')
        wait(lambda: has('Restore Previous Container and Data'), 'rollback confirmation')
        key(53)
        wait(lambda: has('Search'), 'cancel rollback confirmation')
        assert inspect_image() == images[1]
        assert mounted_volume() != original_volume
        assert run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'cat', '/data/xcast-acceptance-marker').stdout == 'v2'
        run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'test', '-e', '/data/xcast-v2-only')
        passed('cancel rollback preserves current container and data')
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status after cancel')
        selected_action('Roll Back Container')
        wait(lambda: has('Restore Previous Container and Data'), 'rollback confirmation')
        key(36)
        wait(lambda: status_contains('Connected ·'), 'rollback and discovery', 120)
        assert inspect_image() == images[0]
        assert mounted_volume() == original_volume
        assert run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'test', '!', '-e', '/data/xcast-v2-only')
        passed('native rollback restores version 1 bytes and removes version 2 changes')
        volumes_before_failure = owned_volumes()
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status')
        selected_action('Upgrade Container…')
        wait(lambda: has('New image'), 'failure upgrade form')
        set_field('New image', images[2])
        key(36)
        wait(lambda: status_contains('Container operation failed:'), 'upgrade failure', 120)
        assert inspect_image() == images[0]
        assert mounted_volume() == original_volume
        assert run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        run('docker', 'exec', 'xcast-runtime-' + runtime_id, 'test', '!', '-e', '/data/xcast-failed-only')
        failed_volumes = owned_volumes() - volumes_before_failure
        assert len(failed_volumes) == 1
        failed_volume = failed_volumes.pop()
        assert run('docker', 'run', '--rm', '--network', 'none', '--read-only', '--entrypoint', '/bin/sh',
                   '--mount', 'type=volume,src=' + failed_volume + ',dst=/data,readonly', images[0],
                   '-c', 'cat /data/xcast-acceptance-marker; cat /data/xcast-failed-only').stdout == 'failedattempted'
        passed('failed upgrade modifies only its snapshot and restores original container and bytes')
        key(53)
        wait(lambda: has('Search'), 'return to search after failed upgrade')
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status before interrupted upgrade')
        selected_action('Upgrade Container…')
        wait(lambda: has('New image'), 'interrupted upgrade form')
        set_field('New image', images[1])
        key(36)
        wait(lambda: status_contains('Connected ·'), 'prepare interrupted upgrade', 120)
        run('docker', 'stop', container)
        run('docker', 'rename', container, container + '-older')
        run('docker', 'create', '--name', container, '--label', 'org.xcast.runtime=' + runtime_id,
            '--mount', 'type=volume,src=' + failed_volume + ',dst=/data,volume-nocopy', images[2])
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'interrupted upgrade status')
        selected_action('Restart or Recover Container')
        wait(lambda: status_contains('Container operation failed:'), 'failed recovery preserves backups', 120)
        for suffix in ('-previous', '-older'):
            assert run('docker', 'inspect', '--format', '{{index .Config.Labels "org.xcast.runtime"}}',
                       container + suffix).stdout.strip() == runtime_id
        assert run('docker', 'run', '--rm', '--network', 'none', '--read-only', '--entrypoint', '/bin/sh',
                   '--mount', 'type=volume,src=' + original_volume + ',dst=/data,readonly', images[0],
                   '-c', 'cat /data/xcast-acceptance-marker').stdout == 'v1'
        passed('failed recovery preserves previous and older backups')
        key(53)
        wait(lambda: has('Install Container…'), 'close action panel after recovery failure')
        selected_action('Roll Back Container')
        wait(lambda: has('Restore Previous Container and Data'), 'interrupted rollback confirmation')
        key(36)
        wait(lambda: status_contains('Connected ·'), 'rollback interrupted upgrade', 120)
        assert inspect_image() == images[0] and mounted_volume() == original_volume
        assert run('docker', 'exec', container, 'cat', '/data/xcast-acceptance-marker').stdout == 'v1'
        assert 'Hello from Docker' in run(BINARY, 'list').stdout
        passed('rollback unhealthy current restores previous volume and bytes')
    (artifacts / 'result.json').write_text(json.dumps({'result': 'passed', 'checks': checks, 'executable_sha256': sha}, indent=2) + '\n')
    print('PASS managed Docker UI; artifacts', artifacts)
except Exception as error:
    (artifacts / 'result.json').write_text(json.dumps({'result': 'failed', 'checks': checks, 'error': str(error), 'executable_sha256': sha}, indent=2) + '\n')
    print('FAIL managed Docker UI; artifacts', artifacts)
    raise
finally:
    if gui and gui.poll() is None:
        gui.terminate()
        gui.wait(timeout=5)
    if runtime_id is None and (data / 'extension-runtime.json').exists():
        saved = json.loads((data / 'extension-runtime.json').read_text()).get('runtimes', [])
        if len(saved) == 1:
            runtime_id = str(uuid.UUID(saved[0]['id']))
    if runtime_id:
        label = 'label=org.xcast.runtime=' + runtime_id
        for container in run('docker', 'ps', '-aq', '--filter', label).stdout.splitlines():
            run('docker', 'rm', '-f', container)
        for volume in run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.splitlines():
            run('docker', 'volume', 'rm', volume)
        assert not run('docker', 'ps', '-aq', '--filter', label).stdout.strip(), 'test containers remain'
        assert not run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.strip(), 'test volumes remain'
        result_path = artifacts / 'result.json'
        result = json.loads(result_path.read_text())
        result['cleanup'] = {'runtime_id': runtime_id, 'labelled_containers': 0, 'labelled_volumes': 0}
        result_path.write_text(json.dumps(result, indent=2) + '\n')
    for image in images:
        subprocess.run(['docker', 'image', 'rm', image], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.rmtree(data, ignore_errors=True)
