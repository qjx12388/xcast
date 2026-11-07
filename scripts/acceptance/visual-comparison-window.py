#!/usr/bin/env python3
"""Capture the archived synthetic Raycast fixture in XCast, serially.

Requires a built debug bundle and Accessibility/screen recording permission.
The fixed reference source is reused unchanged so visual comparisons stay useful.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
REFERENCE = ROOT / 'docs/evidence/2026-11-06-phase-b-continuation/comparison-fixture'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-visual-comparison-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
for source in (REFERENCE / 'src').glob('*.js'):
    shutil.copy(source, EXTENSION / 'dist' / source.name)
shutil.copytree(REFERENCE / 'assets', EXTENSION / 'assets')
manifest = json.loads((REFERENCE / 'package.json').read_text())
manifest['type'] = 'module'
(EXTENSION / 'package.json').write_text(json.dumps(manifest))
HELPER = ARTIFACTS / 'window-helper'
OCR = ARTIFACTS / 'ocr-helper'
for source, target in [('text-expansion-fixture.swift', HELPER), ('oauth-callback.swift', OCR)]:
    subprocess.run(['swiftc', str(ROOT / 'scripts/acceptance' / source), '-o', str(target)], check=True)
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data')}
STORAGE = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
subprocess.run([str(BINARY), 'extension-add', str(EXTENSION)], env=ENV, check=True)
results = {}
gui = None

def osa(body):
    subprocess.run(['osascript', '-e', f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)

def key(code, modifiers=''):
    osa(f'tell targetProcess to key code {code} {modifiers}')
    time.sleep(.2)

def capture(label, expected):
    image = ARTIFACTS / f'xcast-{label}.png'
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        window = subprocess.run([str(HELPER), 'window', str(gui.pid)], text=True, capture_output=True)
        if window.returncode == 0:
            # A background GPUI window can retain its launch frame until it is
            # activated. Raise the owned window before interpreting its pixels.
            osa('perform action "AXRaise" of window 1 of targetProcess')
            subprocess.run(['screencapture', '-x', '-o', '-l', window.stdout.strip(), str(image)], check=True)
            text = subprocess.check_output([str(OCR), '--read', str(image)], text=True)
            if label == 'grid':
                # Vision groups sparse full-window labels unreliably. Read the
                # actual search and tile regions, keeping their pixels intact.
                with Image.open(image) as raw:
                    width, height = raw.size
                    for region, bounds in [('search', (.04, .02, .30, .12)), ('labels', (.01, .30, .99, .38))]:
                        crop = ARTIFACTS / f'grid-{region}.png'
                        raw.crop(tuple(round(value * (width if i % 2 == 0 else height)) for i, value in enumerate(bounds))).save(crop)
                        text += '\n' + subprocess.check_output([str(OCR), '--read', str(crop)], text=True)
            if all(value.lower() in text.lower() for value in expected):
                (ARTIFACTS / f'xcast-{label}.ocr.txt').write_text(text)
                results[label] = {'expected': expected, 'ocr': text}
                print(f'PASS {label}', flush=True)
                return
        time.sleep(.2)
    raise AssertionError(f'{label} missing {expected}; inspect {ARTIFACTS}')

def wait_for_grid():
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        try:
            state = json.loads(json.loads(STORAGE.read_text())['state'])
            if state['kind'] == 'grid' and state['searchText'] == 'alpha' and state['selectedItemId'] == 'alpha':
                results['grid-state'] = state
                return
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            pass
        time.sleep(.1)
    raise AssertionError(f'controlled Grid state not confirmed; inspect {ARTIFACTS}')

def compare_samples():
    references = REFERENCE.parent / 'screenshots'
    for label, reference in [('dates', 'dates'), ('metadata', 'metadata'), ('panel-root', 'panel'),
                             ('panel-submenu', 'panel-submenu'), ('panel-scroll', 'panel-scroll'),
                             ('list', 'list'), ('grid', 'grid')]:
        with Image.open(references / f'raycast-{reference}.png') as raw:
            reference_image = raw.crop((56, 56, 806, 531)) if label == 'dates' else raw.copy()
        with Image.open(ARTIFACTS / f'xcast-{label}.png') as raw:
            current = raw.resize((750, 475), Image.Resampling.LANCZOS)
        assert reference_image.size == (750, 475), (label, reference_image.size)
        pair = Image.new('RGB', (1500, 500), '#ffffff')
        pair.paste(reference_image, (0, 25))
        pair.paste(current, (750, 25))
        draw = ImageDraw.Draw(pair)
        draw.text((8, 6), 'Raycast retained reference', fill='black')
        draw.text((758, 6), 'XCast current bundle', fill='black')
        pair.save(ARTIFACTS / f'comparison-{label}.png')

original_source = subprocess.check_output([str(HELPER), 'source'], text=True).strip()
try:
    subprocess.run([str(HELPER), 'source', 'com.apple.keylayout.ABC'], check=True)
    for command in manifest['commands']:
        with (ARTIFACTS / f'{command["name"]}.log').open('w') as log:
            gui = subprocess.Popen([str(BINARY)], env={**ENV, 'XCAST_DEV_LAUNCH': command['title']}, stdout=log, stderr=subprocess.STDOUT)
            try:
                capture(command['name'] if command['name'] != 'controlled' else 'list', {
                    'dates': ['DATE PICKER READY', '2026-11-02'], 'metadata': ['Metadata'],
                    'panel': ['ACTION PANEL READY'], 'controlled': ['alpha', 'beta', 'gamma'],
                }[command['name']])
                osa('perform action "AXRaise" of window 1 of targetProcess\ndelay 0.2')
                subprocess.run([str(HELPER), 'click-window', str(gui.pid), '300', '30'], check=True)
                if command['name'] == 'controlled':
                    key(5, 'using command down')
                    wait_for_grid()
                    capture('grid', ['alpha', 'G'])
                elif command['name'] == 'panel':
                    key(40, 'using command down')
                    capture('panel-root', ['Keyboard First', 'Open Submenu'])
                    for _ in range(3): key(125)
                    key(36)
                    capture('panel-submenu', ['Nested Action'])
                    # Escape closes the overlay first, then pops the submenu.
                    key(53)
                    key(53)
                    key(40, 'using command down')
                    for _ in range(52): key(125)
                    capture('panel-scroll', ['Scrollable Action 48'])
            finally:
                gui.terminate()
                gui.wait(timeout=10)
                gui = None
    compare_samples()
    print(f'PASS visual samples; inspect comparisons at {ARTIFACTS}', flush=True)
finally:
    if gui:
        gui.terminate()
        gui.wait(timeout=10)
    subprocess.run([str(HELPER), 'source', original_source], check=True)
    (ARTIFACTS / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
