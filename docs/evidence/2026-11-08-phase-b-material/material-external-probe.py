#!/usr/bin/env python3
"""Check live material response using owned windows on the external display.

Run from the repository root. Retains medians only, never live screen pixels.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

root = Path.cwd()
artifacts = Path(tempfile.mkdtemp(prefix='xcast-material-external-', dir='/tmp')).resolve()
helper = artifacts / 'window-helper'
subprocess.run(['swiftc', str(root / 'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(helper)], check=True)
screens = json.loads(subprocess.check_output([str(helper), 'screens'], text=True))
screen = next(screen for screen in screens if screen['x'] < 0)
reference = root / 'docs/evidence/2026-11-06-phase-b-continuation/comparison-fixture'
extension = artifacts / 'extension'
shutil.copytree(reference, extension)
shutil.copytree(extension / 'src', extension / 'dist')
manifest = json.loads((extension / 'package.json').read_text())
manifest['type'] = 'module'
(extension / 'package.json').write_text(json.dumps(manifest))
binary = root / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
env = {**os.environ, 'XCAST_DATA_DIR': str(artifacts / 'data')}
subprocess.run([str(binary), 'extension-add', str(extension)], env=env, check=True)
storage = artifacts / 'data/extensions' / hashlib.sha256(str(extension).encode()).hexdigest() / 'storage.json'
title = next(command['title'] for command in manifest['commands'] if command['name'] == 'controlled')
color = artifacts / 'color.txt'
gui = backdrop = None
try:
    backdrop = subprocess.Popen([str(helper), 'backdrop', str(color)], stdout=subprocess.PIPE, text=True)
    assert backdrop.stdout.readline().startswith('READY backdrop ')
    with (artifacts / 'launcher.log').open('w') as log:
        gui = subprocess.Popen([str(binary)], env={**env, 'XCAST_DEV_LAUNCH': title}, stdout=log, stderr=log)
        deadline = time.monotonic() + 20
        while True:
            try:
                state = json.loads(json.loads(storage.read_text())['state'])
                if state['kind'] == 'list' and state['searchText'] == 'alpha':
                    break
            except (OSError, ValueError, KeyError):
                pass
            assert time.monotonic() < deadline, 'controlled List did not initialize'
            time.sleep(.1)
        subprocess.run(['osascript', '-e', f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
set position of window 1 of p to {{{screen['x'] + 100}, {screen['y'] + 120}}}
perform action "AXRaise" of window 1 of p
end tell'''], check=True)
        levels = []
        for name in ['dark', 'light', 'dark']:
            color.write_text(name)
            time.sleep(1)
            levels.append(float(subprocess.check_output([str(helper), 'material-sample', str(gui.pid), str(backdrop.pid)], text=True)))
        assert levels[1] > levels[0] + 6, levels
        assert abs(levels[2] - levels[0]) <= 3, levels
        result = {'display': screen, 'backdropSequence': ['dark', 'light', 'dark'], 'medianLevels': levels,
                  'bundleSHA256': hashlib.sha256(binary.read_bytes()).hexdigest(),
                  'scope': 'Native background response only; no whole-window parity or blur-kernel equivalence.'}
        (artifacts / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print('PASS native material response', levels, artifacts)
finally:
    for process in [gui, backdrop]:
        if process is not None:
            process.terminate()
            process.wait(timeout=10)
