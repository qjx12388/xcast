#!/usr/bin/env python3
"""With a Raycast Search Emoji result selected, observe Copy Unicode safely.

Run from the XCast repository: python3 scripts/acceptance/raycast-copy-unicode.py 'U+21'
The script uses the repository clipboard helper to preserve all pasteboard items.
Avoid concurrent clipboard activity. Review the selection before running.
"""
import base64
import importlib.util
import pathlib
import shutil
import subprocess
import sys
import time

if len(sys.argv) != 2:
    raise SystemExit('usage: raycast-copy-unicode.py EXPECTED_TEXT')
helper = pathlib.Path(__file__).resolve().parent / 'clipboard-formats.py'
spec = importlib.util.spec_from_file_location('clipboard_formats', helper)
clipboard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(clipboard)
before = clipboard.board({'op': 'read'})
backup = clipboard.durable_backup(before)
owned = None
try:
    subprocess.run(['osascript', '-e', 'tell application "System Events" to tell process "Raycast" to key code 8 using {option down, shift down, command down}'], check=True)
    time.sleep(1)
    after = clipboard.board({'op': 'read'})
    stable = clipboard.board({'op': 'read'})
    decoded = [{kind: base64.b64decode(value) for kind, value in item} for item in after['items']]
    if after != stable or after['count'] != before['count'] + 1 or len(decoded) != 1 or decoded[0].get('org.nspasteboard.source') != b'com.raycast.macos':
        raise RuntimeError('clipboard ownership uncertain; retained backup ' + str(backup))
    owned = after
    print('types:', list(decoded[0]))
    text = decoded[0].get('public.utf8-plain-text', b'').decode('utf-8')
    print('copied:', repr(text))
    if text != sys.argv[1]:
        raise AssertionError('unexpected Unicode representation')
finally:
    if owned is not None:
        if clipboard.board({'op': 'read'}) != owned:
            raise RuntimeError('clipboard changed; retained backup ' + str(backup))
        result = clipboard.board({'op': 'write', 'expected': owned['count'], 'items': before['items']})
        restored = clipboard.board({'op': 'read'})
        if restored['count'] != result['count'] or restored['items'] != before['items']:
            raise RuntimeError('clipboard restore mismatch; retained backup ' + str(backup))
        shutil.rmtree(backup)
        print('clipboard restored and verified')
