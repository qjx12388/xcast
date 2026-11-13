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
import urllib.parse
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
artifacts = Path(tempfile.mkdtemp(prefix='xcast-managed-acceptance-'))
data = Path(tempfile.mkdtemp(prefix='xcast-managed-data-'))
env = dict(os.environ, XCAST_DATA_DIR=str(data))
# Opt in only when running a binary rebuilt with the archived temporary probe.
# Production builds do not emit these markers. The probe checks presence, not value.
if os.environ.get('XCAST_ACCEPTANCE_UPGRADE_DIAGNOSTICS') == '1':
    env['XCAST_DEBUG_MANAGED_UPGRADE'] = '1'
else:
    env.pop('XCAST_DEBUG_MANAGED_UPGRADE', None)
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
    try:
        result = subprocess.run([str(artifacts / 'ax'), str(gui.pid)], capture_output=True, text=True, timeout=3)
    except subprocess.TimeoutExpired:
        return []
    return json.loads(result.stdout) if result.returncode == 0 else []



def sample_timeout_processes():
    """Capture only fixed stack markers; never retain process lists or raw samples."""
    markers = {
        'upgrade_with': 'upgrade_with', 'lock': 'container_runtime::lock',
        'docker_command': 'container_runtime::Docker::command',
        'clone_volume': 'clone_volume', 'start_new': 'start_new',
        'verify': 'container_runtime::Docker::verify',
        'catalog_request': 'remote_extensions::Client::extensions',
        'flock': 'flock', 'try_recv': 'try_recv',
        'network_wait': 'kevent', 'sleep': 'nanosleep',
    }
    result = {}
    try:
        trace = subprocess.run(['sample', str(gui.pid), '1'], capture_output=True, text=True, timeout=6)
        result['sampled_stack_markers'] = {name: symbol in trace.stdout for name, symbol in markers.items()}
        result['sample_succeeded'] = trace.returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        result['sample_succeeded'] = False
    # Restrict the process search to descendants of this acceptance GUI. `comm`
    # excludes arguments; neither it nor PIDs nor sample output are persisted.
    try:
        listing = subprocess.run(['ps', '-axo', 'pid=,ppid=,comm='], capture_output=True,
                                 text=True, timeout=3, check=True)
        processes = []
        for line in listing.stdout.splitlines():
            fields = line.strip().split(None, 2)
            if len(fields) == 3 and fields[0].isdigit() and fields[1].isdigit():
                processes.append((int(fields[0]), int(fields[1]), os.path.basename(fields[2])))
        descendants = {gui.pid}
        while True:
            extended = descendants | {pid for pid, parent, _ in processes if parent in descendants}
            if extended == descendants:
                break
            descendants = extended
        docker_pids = [pid for pid, _, executable in processes
                       if pid in descendants and executable == 'docker']
        result['docker_child_count'] = len(docker_pids)
        child_markers = {'network_wait': 'netpoll', 'syscall_wait': 'syscall',
                         'goroutine_wait': 'gopark', 'process_wait': 'wait4'}
        samples = []
        for pid in docker_pids[:2]:
            try:
                trace = subprocess.run(['sample', str(pid), '1'], capture_output=True, text=True, timeout=6)
                samples.append({'sample_succeeded': trace.returncode == 0,
                                'markers': {name: symbol in trace.stdout
                                            for name, symbol in child_markers.items()}})
            except (OSError, subprocess.TimeoutExpired):
                samples.append({'sample_succeeded': False})
        result['docker_child_samples'] = samples
    except (OSError, subprocess.TimeoutExpired, subprocess.CalledProcessError):
        result['docker_child_count'] = None
    return result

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
    try:
        wait(lambda: has('Install Container…'), 'connection list')
    except AssertionError:
        observation = sample_timeout_processes()
        try:
            run('osascript', '-e', 'tell application "System Events"\n'
                f'set p to first application process whose unix id is {gui.pid}\n'
                'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell', timeout=3)
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline and not has('Install Container…'):
                time.sleep(.2)
            observation['raise_revealed_connection_list'] = has('Install Container…')
        except (subprocess.TimeoutExpired, subprocess.CalledProcessError, OSError):
            observation['raise_revealed_connection_list'] = None
        (artifacts / 'connection-list-observation.json').write_text(json.dumps(observation, indent=2) + '\n')
        raise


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


def fixture_catalog_ready():
    try:
        saved = json.loads((data / 'extension-runtime.json').read_text())['runtimes']
        runtime = next(item for item in saved if item['id'] == runtime_id)
        url = urllib.parse.urlsplit(runtime['url'])
        if url.scheme != 'http' or url.hostname != '127.0.0.1' or not url.port:
            return None
        request = urllib.request.Request(f'http://127.0.0.1:{url.port}/v1/extensions',
                                         headers={'Authorization': 'Bearer ' + runtime['token']})
        with urllib.request.urlopen(request, timeout=2) as response:
            payload = json.loads(response.read(4 * 1024 * 1024 + 1))
            return response.status == 200 and isinstance(payload.get('extensions'), list)
    except Exception:
        return False



try:
    run('docker', 'image', 'inspect', base)
    build = artifacts / 'build'
    build.mkdir()
    (build / 'cp').write_text('#!/bin/sh\nsleep 65\nexec /bin/cp-real "$@"\n')
    (build / 'Dockerfile').write_text('FROM ' + base + '\nUSER root\nRUN mv /bin/cp /bin/cp-real\nCOPY --chmod=755 cp /bin/cp\nUSER node\n')
    run('docker', 'build', '-q', '-t', images[0], build)
    run('docker', 'tag', base, images[1])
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
        set_field('Container image', images[0])
        key(36)
        wait(lambda: status_contains('Connected ·'), 'install slow-copy image', 120)
        runtime_id = connections()[0]['id']
        container = 'xcast-runtime-' + runtime_id
        run('docker', 'exec', container, 'sh', '-c', 'printf version-one > /data/xcast-acceptance-marker')
        original_volume = mounted_volume()
        original_hash = run('docker', 'exec', container, 'sha256sum', '/data/xcast-acceptance-marker').stdout.split()[0]
        open_connections()
        wait(lambda: has('Docker connection status loaded'), 'managed status')
        selected_action('Upgrade Container…')
        wait(lambda: has('New image'), 'upgrade form')
        set_field('New image', images[1])
        started = time.monotonic()
        key(36)
        def slow_upgrade_finished():
            current_rows = rows()
            connected = any('Connected ·' in str(r.get('label', '')) for r in current_rows)
            interval = 5 if time.monotonic() - started >= 60 else 20
            if time.monotonic() - slow_upgrade_finished.last >= interval:
                slow_upgrade_finished.last = time.monotonic()
                try:
                    state = run('docker', 'ps', '-a', '--filter', 'label=org.xcast.runtime=' + runtime_id,
                                '--format', '{{.Names}}\t{{.State}}', timeout=3).stdout.splitlines()
                    states = []
                    for row in state:
                        container_name, separator, status = row.partition('\t')
                        if not separator or status not in ('created', 'running', 'paused', 'restarting', 'exited', 'dead'):
                            continue
                        role = ('current' if container_name == container else
                                'previous' if container_name == container + '-previous' else
                                'copy' if container_name.startswith(container + '-copy-') else 'other')
                        states.append({'role': role, 'state': status})
                    docker_status = 'ok'
                except (subprocess.TimeoutExpired, subprocess.CalledProcessError):
                    states = []
                    docker_status = 'unavailable'
                labels = [str(r.get('label', '')) for r in current_rows]
                with (artifacts / 'slow-stages.log').open('a') as stage_log:
                    stage_log.write(json.dumps({'elapsed_seconds': round(slow_upgrade_finished.last - started, 1),
                                                'connected': connected,
                                                'upgrading': any('Upgrading' in label for label in labels),
                                                'connecting': any('Connecting to extension runtime' in label for label in labels),
                                                'operation_failed': any('Container operation failed' in label for label in labels),
                                                'connection_failed': any('connection failed' in label.lower() for label in labels),
                                                'ax_rows': len(current_rows), 'docker_status': docker_status,
                                                'container_states': states,
                                                'authenticated_catalog_ready': fixture_catalog_ready()
                                                    if time.monotonic() - started >= 65 else None}) + '\n')
            return connected
        slow_upgrade_finished.last = 0
        try:
            wait(slow_upgrade_finished, 'slow upgrade', 180)
        except AssertionError:
            try:
                observed_image = run('docker', 'inspect', '--format', '{{.Config.Image}}', container, timeout=3).stdout.strip()
                observed_volume = run('docker', 'inspect', '--format',
                                      '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}',
                                      container, timeout=3).stdout.strip()
                outcome = {'current_image_is_target': observed_image == images[1],
                           'current_volume_changed': observed_volume != original_volume if observed_volume else None}
            except (subprocess.TimeoutExpired, subprocess.CalledProcessError):
                outcome = {'current_image_is_target': None, 'current_volume_changed': None}
            outcome.update(sample_timeout_processes())
            debug_file = artifacts / 'gui.log'
            before = debug_file.read_text(errors='replace') if debug_file.exists() else ''
            prefix = '[DEBUG-upgrade-timeout] '
            if prefix in before and 'worker-send-ok' in before and 'ui-received' not in before:
                try:
                    run('osascript', '-e', 'tell application "System Events"\n'
                        f'set p to first application process whose unix id is {gui.pid}\n'
                        'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell',
                        timeout=3)
                    deadline = time.monotonic() + 5
                    while time.monotonic() < deadline:
                        after = debug_file.read_text(errors='replace')
                        if 'ui-received' in after:
                            break
                        time.sleep(.2)
                    outcome['raise_woke_receiver'] = 'ui-received' in after
                except (subprocess.TimeoutExpired, subprocess.CalledProcessError, OSError):
                    outcome['raise_woke_receiver'] = None
            with (artifacts / 'slow-stages.log').open('a') as stage_log:
                stage_log.write(json.dumps({'timeout_observation': outcome}) + '\n')
            # Keep the original 180-second failure, but observe a possible late
            # completion before cleanup so a slow operation is distinguishable
            # from one that remains stuck. Reuse the fixed, redacted stage sampler.
            observation_deadline = time.monotonic() + 60
            completed_late = False
            while time.monotonic() < observation_deadline:
                if slow_upgrade_finished():
                    completed_late = True
                    break
                time.sleep(min(5, max(0, observation_deadline - time.monotonic())))
            with (artifacts / 'slow-stages.log').open('a') as stage_log:
                stage_log.write(json.dumps({'post_timeout_completed': completed_late,
                                            'elapsed_seconds': round(time.monotonic() - started, 1)}) + '\n')
            raise
        elapsed = time.monotonic() - started
        assert elapsed >= 65, elapsed
        assert mounted_volume() != original_volume
        assert run('docker', 'exec', container, 'sha256sum', '/data/xcast-acceptance-marker').stdout.split()[0] == original_hash
        passed('slow copy exceeds 60 seconds and preserves data hash')
        orphan = container + '-data-orphan-' + run_id
        other = container + '-data-other-' + run_id
        external = container + '-data-external-' + run_id
        for volume in (orphan, other, external):
            run('docker', 'volume', 'create', '--label', 'org.xcast.runtime=' + runtime_id, volume)
        run('docker', 'create', '--name', container + '-fixture-reference', '--label', 'org.xcast.runtime=' + runtime_id,
            '--mount', 'type=volume,src=' + external + ',dst=/data,volume-nocopy', images[1])
        def open_volumes():
            open_connections()
            wait(lambda: has('Docker connection status loaded'), 'managed status for retained volumes')
            selected_action('Manage Retained Data…')
            wait(lambda: has(orphan) and has(other), 'retained volume list')
            assert not has(original_volume) and not has(mounted_volume()) and not has(external)
        def delete_action():
            for _ in range(8):
                if any(r.get('label') == orphan and r.get('selected') for r in rows()):
                    break
                key(125)
            else:
                raise AssertionError('select orphan volume')
            key(40, ' using {command down}')
            wait(lambda: has('Permanently Delete Volume…'), 'delete action')
            press('Permanently Delete Volume…')
            wait(lambda: has('Permanently Delete Retained Data'), 'delete confirmation')
        open_volumes()
        delete_action()
        key(53)
        wait(lambda: has('Search'), 'cancel deletion')
        for volume in (orphan, other, external, original_volume, mounted_volume()):
            run('docker', 'volume', 'inspect', volume)
        passed('cancel deletion preserves all fixture volumes')
        open_volumes()
        delete_action()
        key(36)
        wait(lambda: not has(orphan) and has(other), 'deleted orphan removed from list', 120)
        assert subprocess.run(['docker', 'volume', 'inspect', orphan], capture_output=True).returncode != 0
        for volume in (other, external, original_volume, mounted_volume()):
            run('docker', 'volume', 'inspect', volume)
        passed('delete removes only selected unreferenced volume; referenced volumes excluded')
    (artifacts / 'result.json').write_text(json.dumps({'result': 'passed', 'checks': checks, 'executable_sha256': sha, 'slow_copy_elapsed_seconds': elapsed}, indent=2) + '\n')
    print('PASS managed volume UI; artifacts', artifacts)
except Exception as error:
    (artifacts / 'result.json').write_text(json.dumps({'result': 'failed', 'checks': checks, 'error': str(error), 'executable_sha256': sha}, indent=2) + '\n')
    print('FAIL managed volume UI; artifacts', artifacts)
    raise
finally:
    if gui and gui.poll() is None:
        gui.terminate()
        gui.wait(timeout=5)
    debug_log = artifacts / 'gui.log'
    if debug_log.exists():
        stages = {'worker-start', 'upgrade-return-ok', 'upgrade-return-error', 'worker-before-send',
                  'worker-send-ok', 'worker-send-failed', 'ui-received', 'ui-update-enter', 'ui-update-end'}
        events = []
        for line in debug_log.read_text(errors='replace').splitlines():
            prefix = '[DEBUG-upgrade-timeout] '
            if line.startswith(prefix):
                parts = line[len(prefix):].split()
                if len(parts) == 2 and parts[0].isdigit() and parts[1] in stages:
                    events.append({'time_ms': int(parts[0]), 'stage': parts[1]})
        (artifacts / 'debug-stages.json').write_text(json.dumps(events, indent=2) + '\n')
    if runtime_id is None and (data / 'extension-runtime.json').exists():
        saved = json.loads((data / 'extension-runtime.json').read_text()).get('runtimes', [])
        if len(saved) == 1:
            runtime_id = str(uuid.UUID(saved[0]['id']))
    if runtime_id:
        label = 'label=org.xcast.runtime=' + runtime_id
        for item in run('docker', 'ps', '-aq', '--filter', label).stdout.splitlines():
            run('docker', 'rm', '-f', item)
        for item in run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.splitlines():
            run('docker', 'volume', 'rm', item)
        assert not run('docker', 'ps', '-aq', '--filter', label).stdout.strip()
        assert not run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.strip()
        result_path = artifacts / 'result.json'
        result = json.loads(result_path.read_text())
        result['cleanup'] = {'runtime_id': runtime_id, 'labelled_containers': 0, 'labelled_volumes': 0}
        result_path.write_text(json.dumps(result, indent=2) + '\n')
    for image in images:
        subprocess.run(['docker', 'image', 'rm', image], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.rmtree(data, ignore_errors=True)
