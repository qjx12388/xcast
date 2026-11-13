#!/usr/bin/env python3
"""Cold-cache native application icons and resource refresh, without launching targets."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True, exist_ok=True)
(OUT / 'result.json').unlink(missing_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop'))


def run(*args, **kwargs):
    return subprocess.run(list(map(str, args)), capture_output=True, text=True, check=True, **kwargs).stdout.strip()


def frontmost(pid=None):
    body = 'unix id of first application process whose frontmost is true' if pid is None else f'set frontmost of first application process whose unix id is {pid} to true'
    return run('osascript', '-e', 'tell application "System Events" to ' + body)


original_pid = frontmost()
applications = Path.home() / 'Applications'
applications.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(prefix='xcast-icons-') as tmp, tempfile.TemporaryDirectory(prefix='xcast-icons-', dir=applications) as fixture:
    base = Path(tmp)
    data = base / 'data'
    data.mkdir()
    cache = base / 'cache'
    cache.mkdir()
    (data / 'language.json').write_text('"en"')
    (data / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
    app = Path(fixture) / 'XCast Never Launched Icon.app'
    resources = app / 'Contents/Resources'
    resources.mkdir(parents=True)
    (app / 'Contents/Info.plist').write_text('''<?xml version="1.0"?><plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.xcast.acceptance.icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Fixture</string></dict></plist>''')
    shutil.copy('/System/Applications/Calculator.app/Contents/Resources/AppIcon.icns', resources / 'Fixture.icns')
    ax, capture, probe = (base / name for name in ('ax', 'capture', 'probe'))
    run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax)
    run(ax, '--check')
    run('swiftc', ROOT / 'scripts/acceptance/text-expansion-fixture.swift', '-o', capture)
    # Inspect the exact production cache key without creating icons in the probe.
    (base / 'probe.rs').write_text('''#[path = %s] mod file_icon;
fn main() {
    for item in std::fs::read_dir(std::env::temp_dir().join("xcast-file-icons")).into_iter().flatten().flatten() {
        let path = item.path();
        if file_icon::is_current(&std::env::args().nth(1).unwrap(), path.to_str().unwrap()) { println!("{}", path.display()); }
    }
}
''' % json.dumps(str(ROOT / 'crates/xcast-desktop/src/file_icon.rs')))
    run('rustc', '--edition=2021', base / 'probe.rs', '-o', probe)
    env = {**os.environ, 'XCAST_DATA_DIR': str(data), 'TMPDIR': str(cache) + '/', 'XCAST_SAAS_KEYCHAIN_SERVICE': 'dev.xcast.acceptance.icons.' + uuid.uuid4().hex}
    for key in ('XCAST_DEV_LAUNCH', 'XCAST_LANGUAGE'):
        env.pop(key, None)
    log = (OUT / 'launcher.log').open('w')
    gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)

    def rows():
        result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
        return json.loads(result.stdout) if result.returncode == 0 else []

    def wait(check, label, timeout=30):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            assert gui.poll() is None, 'GUI exited'
            value = check()
            if value:
                return value
            time.sleep(.2)
        (OUT / 'failure.json').write_text(json.dumps(rows(), indent=2))
        raise AssertionError(label)

    def icon(source):
        value = run(probe, source, env=env)
        return Path(value) if value else None

    def capture_query(query, source, name):
        run(ax, gui.pid, 'set', 'input', query)
        wait(lambda: any(r.get('id') == 'entry:app:' + str(source) for r in rows()), 'search ' + query)
        image = wait(lambda: icon(source), 'GUI loaded ' + query)
        shutil.copy(image, OUT / (name + '-icon.png'))
        frontmost(gui.pid)
        time.sleep(.4)
        (OUT / (name + '.json')).write_text(json.dumps(rows(), indent=2))
        run('screencapture', '-x', '-o', '-l', run(capture, 'window', gui.pid), OUT / (name + '.png'))
        return image

    try:
        wait(lambda: any(r.get('id') == 'settings' for r in rows()), 'startup')
        for query, source, name in [
            ('Sublime Text', Path('/Applications/Sublime Text.app'), 'sublime'),
            ('IntelliJ IDEA', Path('/Applications/IntelliJ IDEA.app'), 'idea'),
        ]:
            assert source.is_dir(), source
            capture_query(query, source, name)
        before = capture_query('XCast Never Launched Icon', app, 'never-launched-before')
        before_hash = hashlib.sha256(before.read_bytes()).hexdigest()
        shutil.copy('/Applications/Sublime Text.app/Contents/Resources/Sublime Text.icns', resources / 'Fixture.icns')
        wait(lambda: icon(app), 'periodic resource invalidation', timeout=85)
        after = capture_query('XCast Never Launched Icon', app, 'never-launched-after')
        assert before != after, 'in-memory cache retained old resource'
        assert before_hash != hashlib.sha256(after.read_bytes()).hexdigest(), 'icon pixels did not change'
        (OUT / 'result.json').write_text(json.dumps({
            'passed': True, 'cold_cache': True, 'applications': ['Sublime Text', 'IntelliJ IDEA'],
            'never_launched_fixture': True, 'resource_refresh_without_restart': True,
            'input': 'per-process AX value; no keyboard input or target app launch',
            'executable_sha256': hashlib.sha256(BINARY.read_bytes()).hexdigest(),
        }, indent=2) + '\n')
    finally:
        gui.terminate()
        try:
            gui.wait(timeout=15)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait()
        log.close()
        try:
            frontmost(original_pid)
        except subprocess.CalledProcessError:
            pass
