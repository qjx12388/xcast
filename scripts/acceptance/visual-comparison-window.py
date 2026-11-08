#!/usr/bin/env python3
"""Capture the archived synthetic Raycast fixture in XCast, serially.

Requires a built debug bundle and Accessibility/screen recording permission.
The fixed reference source is reused unchanged so visual comparisons stay useful.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time

from PIL import Image, ImageCms, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
REFERENCE = ROOT / 'docs/evidence/2026-11-06-phase-b-continuation/comparison-fixture'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-visual-comparison-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'
(EXTENSION / 'dist').mkdir(parents=True)
for source in (REFERENCE / 'src').glob('*.js'):
    shutil.copy(source, EXTENSION / 'dist' / source.name)
shutil.copytree(REFERENCE / 'assets', EXTENSION / 'assets')
manifest = json.loads((REFERENCE / 'package.json').read_text())
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--only', choices=[command['name'] for command in manifest['commands']],
                    help='capture one fixture so acceptance can follow the plan order')
arguments = parser.parse_args()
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
backdrop = None
backdrop_color = ARTIFACTS / 'backdrop-color.txt'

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
            # Exclude all foreign windows before capture; material fidelity is measured separately.
            assert backdrop is not None and backdrop.poll() is None
            subprocess.run([str(HELPER), 'capture-owned', str(gui.pid), str(backdrop.pid), str(image)], check=True)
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

def material_sample():
    probe = subprocess.run([str(HELPER), 'material-sample', str(gui.pid), str(backdrop.pid)],
                           text=True, capture_output=True, timeout=30)
    if probe.returncode:
        print(f'UNVERIFIED material probe: {probe.stderr.strip() or "ownership/geometry check rejected"}', flush=True)
        return None
    return float(probe.stdout)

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

def normalized_srgb(raw):
    image = raw.convert('RGB')
    if profile := raw.info.get('icc_profile'):
        image = ImageCms.profileToProfile(image, ImageCms.ImageCmsProfile(io.BytesIO(profile)),
                                         ImageCms.createProfile('sRGB'))
    return image.resize((750, 475), Image.Resampling.LANCZOS)

def visual_metrics(image, label):
    # Fixed regions belong to the unchanged synthetic reference at 750 x 475.
    arrow = [(x, y) for y in range(15, 52) for x in range(17, 38)
             if min(image.getpixel((x, y))) > 85]
    assert arrow, 'back chevron is missing'
    bounds = [min(x for x, _ in arrow), min(y for _, y in arrow),
              max(x for x, _ in arrow), max(y for _, y in arrow)]
    metrics = {'backBounds': bounds}
    if label == 'list':
        start = next(x for x in range(350, 600) if min(image.getpixel((x, 449))) > 45)
        glyphs = [image.getpixel((x, y)) for y in range(441, 456)
                  for x in range(start + 14, start + 154)
                  if min(image.getpixel((x, y))) > 155]
        assert len(glyphs) > 20, 'primary action label is missing or too dim'
        metrics.update(footerStart=start,
                       primaryBrightness=statistics.mean(min(pixel) for pixel in glyphs),
                       primaryChroma=statistics.mean(max(pixel) - min(pixel) for pixel in glyphs))
        cap = [(x, y) for x in range(603, 632) for y in range(435, 463)
               if min(image.getpixel((x, y))) > 70]
        assert cap, 'primary Return keycap is missing'
        metrics['keycapSize'] = [max(x for x, _ in cap) - min(x for x, _ in cap) + 1,
                                max(y for _, y in cap) - min(y for _, y in cap) + 1]
    else:
        edge = statistics.median(min(image.getpixel((x, 65))) for x in range(136, 161))
        interior = statistics.median(min(image.getpixel((x, 90))) for x in range(136, 161))
        selected = image.getpixel((17, 100))
        assert min(selected) > 150, 'selected Grid border is missing'
        metrics.update(unselectedBorderContrast=edge - interior,
                       selectedBorderChroma=max(selected) - min(selected))
    return metrics

def check_visual_alignment(reference, current, label):
    expected, actual = visual_metrics(reference, label), visual_metrics(current, label)
    assert all(abs(a - b) <= 2 for a, b in zip(expected['backBounds'], actual['backBounds'])), (label, expected, actual)
    if label == 'list':
        assert abs(actual['footerStart'] - expected['footerStart']) <= 5, (expected, actual)
        assert abs(actual['primaryBrightness'] - expected['primaryBrightness']) <= 12, (expected, actual)
        assert actual['primaryChroma'] <= expected['primaryChroma'] + 3, (expected, actual)
        assert all(abs(a - b) <= 1 for a, b in zip(actual['keycapSize'], expected['keycapSize'])), (expected, actual)
    else:
        assert abs(actual['unselectedBorderContrast'] - expected['unselectedBorderContrast']) <= 2, (expected, actual)
        assert actual['selectedBorderChroma'] <= expected['selectedBorderChroma'] + 3, (expected, actual)
    return {'reference': expected, 'current': actual}

def selected_shortcut_contrast(image):
    return statistics.median(max(min(image.getpixel((x, y))) for x in range(704, 711))
                             - min(image.getpixel((700, y))) for y in range(233, 241))

def compare_samples():
    references = REFERENCE.parent / 'screenshots'
    for label, reference, command in [('metadata', 'metadata', 'metadata'),
                                     ('panel-root', 'panel', 'panel'),
                                     ('panel-submenu', 'panel-submenu', 'panel'),
                                     ('panel-scroll', 'panel-scroll', 'panel'),
                                     ('dates', 'dates', 'dates'), ('list', 'list', 'controlled'),
                                     ('grid', 'grid', 'controlled')]:
        if arguments.only and arguments.only != command:
            continue
        with Image.open(references / f'raycast-{reference}.png') as raw:
            reference_image = raw.crop((56, 56, 806, 531)) if label == 'dates' else raw
            assert reference_image.size == (750, 475), (label, reference_image.size)
            reference_image = normalized_srgb(reference_image)
        with Image.open(ARTIFACTS / f'xcast-{label}.png') as raw:
            current = normalized_srgb(raw)
        pair = Image.new('RGB', (1500, 500), '#ffffff')
        pair.paste(reference_image, (0, 25))
        pair.paste(current, (750, 25))
        draw = ImageDraw.Draw(pair)
        draw.text((8, 6), 'Raycast retained reference', fill='black')
        draw.text((758, 6), 'XCast current bundle', fill='black')
        pair.save(ARTIFACTS / f'comparison-{label}.png')
        if label in ('list', 'grid'):
            results[f'{label}-visual-metrics'] = check_visual_alignment(reference_image, current, label)
            if label == 'list':
                # Blank areas must share the extension material; opaque children make dark patches.
                levels = {name: statistics.median(min(pixel) for pixel in current.crop(box).getdata())
                          for name, box in {'search': (420, 22, 650, 40),
                                            'unselectedRow': (400, 112, 650, 130),
                                            'body': (400, 235, 650, 255),
                                            'selectedRow': (400, 74, 650, 90)}.items()}
                assert all(abs(levels[name] - levels['body']) <= 3
                           for name in ('search', 'unselectedRow')), levels
                assert levels['selectedRow'] - levels['body'] >= 6, levels
                results['list-surface-continuity'] = levels
        elif label in ('panel-root', 'panel-submenu', 'panel-scroll'):
            if label == 'panel-root':
                contrasts = [selected_shortcut_contrast(image) for image in (reference_image, current)]
                assert min(contrasts) >= 20 and abs(contrasts[0] - contrasts[1]) <= 12, contrasts
                results['selected-shortcut-border-contrast'] = dict(zip(('reference', 'current'), contrasts))
            bounds = []
            top, bottom = {'panel-root': (225, 250), 'panel-submenu': (385, 415),
                           'panel-scroll': (390, 420)}[label]
            for image in (reference_image, current):
                pixels = [(x, y) for y in range(top, bottom) for x in range(400, 600)
                          if min(image.getpixel((x, y))) > 155]
                assert pixels, ('ActionPanel first action missing', label)
                bounds.append([min(x for x, y in pixels), min(y for x, y in pixels),
                               max(x for x, y in pixels), max(y for x, y in pixels)])
            tolerances = (4, 2, 4, 2) if label == 'panel-scroll' else (2, 2, 2, 2)
            assert all(abs(a - b) <= limit for a, b, limit in zip(*bounds, tolerances)), (label, bounds)
            results[f'{label}-text-bounds'] = dict(zip(('reference', 'current'), bounds))
            if label == 'panel-scroll':
                fragments = []
                for image in (reference_image, current):
                    pixels = [(x, y) for y in range(184, 199) for x in range(405, 550)
                              if min(image.getpixel((x, y))) > 155]
                    assert len(pixels) >= 30, 'preceding action must remain visible at the panel top edge'
                    fragments.append([min(y for x, y in pixels), max(y for x, y in pixels)])
                assert all(abs(a - b) <= 2 for a, b in zip(*fragments)), fragments
                results['panel-scroll-top-fragment'] = dict(zip(('reference', 'current'), fragments))
        elif label == 'metadata':
            dividers = []
            for image in (reference_image, current):
                x = max(range(278, 291), key=lambda x: min(image.getpixel((x, 420))))
                contrast = min(min(image.getpixel((x, y))) - min(image.getpixel((x - 4, y)))
                               for y in (200, 380, 420, 440, 450))
                assert contrast >= 6, ('Metadata divider must continue below the body', x, contrast)
                dividers.append({'x': x, 'minimumContrast': contrast})
            assert abs(dividers[0]['x'] - dividers[1]['x']) <= 2, dividers
            assert abs(dividers[0]['minimumContrast'] - dividers[1]['minimumContrast']) <= 4, dividers
            results['metadata-divider'] = dict(zip(('reference', 'current'), dividers))
            headings = []
            for image in (reference_image, current):
                pixels = [(x, y) for y in range(70, 115) for x in range(298, 700)
                          if min(image.getpixel((x, y))) > 140]
                assert pixels, 'Metadata heading missing'
                headings.append([min(x for x, y in pixels), min(y for x, y in pixels),
                                 max(x for x, y in pixels), max(y for x, y in pixels)])
            assert all(abs(a - b) <= 3 for a, b in zip(*headings)), headings
            results['metadata-heading'] = dict(zip(('reference', 'current'), headings))

original_source = subprocess.check_output([str(HELPER), 'source'], text=True).strip()
try:
    backdrop = subprocess.Popen([str(HELPER), 'backdrop', str(backdrop_color)],
                                stdout=subprocess.PIPE, text=True)
    assert backdrop.stdout.readline().startswith('READY backdrop '), 'synthetic backdrop failed'
    subprocess.run([str(HELPER), 'source', 'com.apple.keylayout.ABC'], check=True)
    for command in manifest['commands']:
        if arguments.only and arguments.only != command['name']:
            continue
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
                    dark_level = material_sample()
                    backdrop_color.write_text('light')
                    time.sleep(1)
                    capture('list-light-backdrop', ['alpha', 'beta', 'gamma'])
                    light_level = material_sample()
                    # The probe is cropped before capture, never written, and emits only a median.
                    # Allowlisted PNGs flatten material and cannot establish this response.
                    accepted = dark_level is not None and light_level is not None
                    if accepted:
                        assert 3 <= light_level - dark_level <= 45, (dark_level, light_level)
                        assert light_level < 85, light_level
                    results['native-material'] = {
                        'dark': dark_level, 'light': light_level, 'aggregateResponseAccepted': accepted,
                        'probePoints': [350, 1], 'imageRetained': False,
                        'scope': 'aggregate translucency only; pre/post occlusion checks cannot exclude transient interference',
                        'pendingReason': None if accepted else 'ownership/occlusion/geometry guard rejected the probe',
                    }
                    if accepted:
                        print(f'PASS aggregate native material: {dark_level:.1f} -> {light_level:.1f}', flush=True)
                    backdrop_color.write_text('dark')
                    time.sleep(1)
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
                    capture('panel-reopened', ['Keyboard First', 'Open Submenu'])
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
    if backdrop:
        backdrop.terminate()
        backdrop.wait(timeout=10)
    subprocess.run([str(HELPER), 'source', original_source], check=True)
    (ARTIFACTS / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
