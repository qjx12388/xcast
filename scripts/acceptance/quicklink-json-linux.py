#!/usr/bin/env python3
"""Disposable X11 quicklink-transfer acceptance with a simulated portal response.

Run under dbus-run-session and Xvfb; requires cc, gio-2.0, xdotool and import.
Only the chooser response is simulated: launcher review/confirm/export are real.
"""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

# Read only the constant: importing the acceptance script would execute its run.
import ast
portal_source = Path(__file__).with_name('snippet-json-linux.py').read_text()
portal_module = ast.parse(portal_source)
PORTAL = next(ast.literal_eval(node.value) for node in portal_module.body
              if isinstance(node, ast.Assign) and any(
                  isinstance(target, ast.Name) and target.id == 'PORTAL' for target in node.targets))

binary = Path(sys.argv[1]).resolve()
evidence = Path(os.environ['XCAST_QUICKLINK_JSON_EVIDENCE'])
evidence.mkdir(parents=True, exist_ok=True)

def run(*args):
    return subprocess.check_output(args, text=True).strip()

def wait(check, label, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check(): return
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)

def key(value):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '100', value)
    time.sleep(.5)

def search(value):
    key('ctrl+a')
    run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
    time.sleep(.5)

with tempfile.TemporaryDirectory(prefix='xcast-quicklink-json-linux-') as directory:
    root = Path(directory)
    profile = root / 'data'
    profile.mkdir()
    selected = root / 'selected-path'
    ready = root / 'portal-ready'
    source = root / 'portal.c'
    source.write_text(PORTAL)
    flags = run('pkg-config', '--cflags', '--libs', 'gio-2.0').split()
    subprocess.run(['cc', str(source), '-o', str(root / 'portal'), *flags], check=True)
    env = dict(os.environ, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE='en', XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'), XCAST_PORTAL_SELECTION=str(selected), XCAST_PORTAL_READY=str(ready))
    fixture = [
        {'name': 'Unicode 雪', 'link': 'https://example.com/search?q={query}', 'iconName': 'star', 'openWith': 'Browser'},
        {'name': 'Second link', 'link': 'https://example.org/{query}'},
        {'name': 'Unicode 雪', 'link': 'https://example.com/search?q={query}', 'iconName': 'star', 'openWith': 'Browser'},
    ]
    source_json = root / 'quicklinks.json'
    source_json.write_text(json.dumps(fixture, ensure_ascii=False))
    invalid = root / 'invalid.json'
    invalid.write_text('[{"name": "bad", "link": 42}]')
    output = root / 'export.json'
    portal = subprocess.Popen([str(root / 'portal')], env=env)
    process = None
    try:
        wait(ready.exists, 'simulated portal ready')
        with (evidence / 'linux-gui-launcher.log').open('w') as log:
            process = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
            def find_window():
                result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(process.pid), '--name', 'XCast'], capture_output=True, text=True)
                if process.poll() is not None: raise RuntimeError('launcher exited')
                return result.stdout.splitlines()
            wait(find_window, 'launcher window')
            window = find_window()[0]
            run('xdotool', 'windowfocus', '--sync', window)
            time.sleep(1.5)
            def snapshot(name): run('import', '-window', window, str(evidence / ('linux-gui-' + name + '.png')))
            def rows():
                with sqlite3.connect(profile / 'xcast.sqlite') as db:
                    return db.execute("SELECT id,title,target FROM entries WHERE kind='quicklink' ORDER BY title").fetchall()
            def metadata():
                with sqlite3.connect(profile / 'xcast.sqlite') as db:
                    return db.execute("SELECT e.title,m.icon,m.application FROM entries e JOIN quicklink_metadata m ON e.id=m.id WHERE e.kind='quicklink' ORDER BY e.title").fetchall()
            def choose(path, command):
                selected.write_text(str(path))
                search(command)
                key('Return')
                time.sleep(2)
            choose(source_json, 'Import Quicklinks')
            assert rows() == [], 'review modified database'
            snapshot('review')
            key('Escape')
            assert rows() == [], 'cancel modified database'
            snapshot('review-cancelled')
            choose(source_json, 'Import Quicklinks')
            snapshot('confirm-before')
            key('ctrl+Return')
            try:
                wait(lambda: len(rows()) == 2, 'confirmed import')
            except AssertionError:
                snapshot('confirm-failed')
                raise
            assert {r[1]: r[2] for r in rows()} == {item['name']: item['link'] for item in fixture}
            assert ('Unicode 雪', 'star', 'Browser') in metadata()
            snapshot('imported')
            process.terminate()
            process.wait(timeout=10)
            process = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
            wait(find_window, 'launcher window after restart')
            window = find_window()[0]
            run('xdotool', 'windowfocus', '--sync', window)
            time.sleep(1.5)
            assert len(rows()) == 2 and ('Unicode 雪', 'star', 'Browser') in metadata()
            search('Unicode')
            snapshot('search-imported')
            before = rows()
            before_metadata = metadata()
            choose(invalid, 'Import Quicklinks')
            assert rows() == before and metadata() == before_metadata, 'invalid import modified database'
            snapshot('invalid')
            choose(output, 'Export Quicklinks')
            snapshot('disclosure')
            key('ctrl+Return')
            wait(output.exists, 'new export file')
            exported = json.loads(output.read_text())
            assert sorted(exported, key=lambda item: item['name']) == sorted(fixture[:2], key=lambda item: item['name'])
            assert rows() == before and metadata() == before_metadata
            tagged_output = root / 'tagged-export.json'
            with sqlite3.connect(profile / 'xcast.sqlite') as db:
                db.execute('INSERT INTO content_tags(id,tags) VALUES(?,?)', (before[0][0], '["fixture-tag"]'))
            choose(tagged_output, 'Export Quicklinks')
            key('ctrl+Return')
            time.sleep(2)
            snapshot('tagged-export-error')
            assert not tagged_output.exists() and rows() == before and metadata() == before_metadata, 'tagged export lost data or wrote a partial file'
            result = {'passed': True, 'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'picker': 'simulated XDG portal response', 'review_cancel_without_writes': True, 'import_unicode_template_and_duplicate_skipping': True, 'invalid_no_writes': True, 'export_json_roundtrip': True, 'tagged_export_rejected_without_data_loss': True}
            (evidence / 'linux-gui-result.json').write_text(json.dumps(result, indent=2) + '\n')
            print(json.dumps(result), flush=True)
    finally:
        if process and process.poll() is None:
            process.terminate(); process.wait(timeout=10)
        portal.terminate(); portal.wait(timeout=10)
