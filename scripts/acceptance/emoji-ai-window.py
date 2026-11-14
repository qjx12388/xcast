#!/usr/bin/env python3
"""Opt-in macOS picker acceptance against an isolated loopback AI provider.

Requires an unlocked desktop and Accessibility permission. Clipboard ownership is
checked before restoration; a concurrent external clipboard change is retained.
"""
import hashlib
import importlib.util
import json
import os
import re
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

root = Path(__file__).resolve().parents[2]
binary = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root / 'target/release/xcast-desktop'))
out = Path(tempfile.mkdtemp(prefix='xcast-emoji-ai-', dir='/tmp'))
print('evidence:', out, flush=True)
spec = importlib.util.spec_from_file_location('clipboard_formats', root / 'scripts/acceptance/clipboard-formats.py')
f = importlib.util.module_from_spec(spec)
spec.loader.exec_module(f)
ax = out / 'ax'
contents = out / 'XCast Emoji AI Acceptance.app/Contents'
(contents / 'MacOS').mkdir(parents=True)
(contents / 'Info.plist').write_text('''<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.xcast.emoji-ai-acceptance</string><key>CFBundleName</key><string>XCast Emoji AI Acceptance</string><key>CFBundleExecutable</key><string>fixture</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>''')
fixture_bin = contents / 'MacOS/fixture'
subprocess.run(['swiftc', str(root / 'scripts/acceptance/native-ax.swift'), '-o', str(ax)], check=True)
subprocess.run(['swiftc', str(root / 'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(fixture_bin)], check=True)
subprocess.run([str(ax), '--check-input'], check=True)
f.check_unlocked_session()

# A deterministic mock is used only on loopback. Requests are kept in memory, not logged.
requests = []
request_lock = threading.Lock()
provider_mode = {"rocket_failure": False, "rocket_delay": False}
release_rocket = threading.Event()
release_loading = threading.Event()
class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        length = int(self.headers.get('Content-Length', '0'))
        if self.path != '/v1/chat/completions' or not 0 < length <= 32768:
            self.send_error(400)
            return
        body = json.loads(self.rfile.read(length))
        messages = body.get('messages', [])
        with request_lock:
            requests.append(body)
        prompt = ' '.join(str(message.get('content', '')) for message in messages)
        if 'xcastaiload' in prompt:
            release_loading.wait(timeout=60)
            values = ['🚀', '👍']
        elif 'xcastaislow' in prompt:
            time.sleep(3)
            values = ['❄️']
        elif 'xcastaifail' in prompt:
            self.send_error(503)
            return
        elif 'xcastaiinvalid' in prompt:
            values = ['🚀', 'not-a-catalog-value']
        elif 'xcastaifresh' in prompt or 'xcastaitone' in prompt:
            values = ['👍']
        elif 'rocket' in prompt and provider_mode['rocket_failure']:
            self.send_error(503)
            return
        elif 'rocket' in prompt:
            if provider_mode['rocket_delay']:
                release_rocket.wait(timeout=60)
            values = ['❤️', '🚀']
        else:
            values = ['🚀', '👍']
        payload = json.dumps(values, ensure_ascii=False)
        event = json.dumps({'choices': [{'delta': {'content': payload}}]}, ensure_ascii=False)
        wire = ('data: ' + event + '\n\ndata: [DONE]\n\n').encode()
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.send_header('Content-Length', str(len(wire)))
            self.end_headers()
            self.wfile.write(wire)
        except (BrokenPipeError, ConnectionResetError):
            pass

provider = ThreadingHTTPServer(('127.0.0.1', 0), Provider)
threading.Thread(target=provider.serve_forever, daemon=True).start()
data = out / 'data'
data.mkdir()
(data / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
config = data / 'ai-provider.json'
config.write_text(json.dumps({'protocol': 'openai', 'base_url': f'http://127.0.0.1:{provider.server_port}/v1', 'model': 'fixture', 'api_key': ''}))
config.chmod(0o600)
# Preserve a pre-existing keyword to verify append, not replacement.
with sqlite3.connect(data / 'xcast.sqlite') as db:
    db.execute('CREATE TABLE emoji_preferences (id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)')
    db.execute('INSERT INTO emoji_preferences VALUES(1, ?)', (json.dumps({'custom_keywords': {'🚀': 'existing words'}}, ensure_ascii=False),))
env = {**os.environ, 'XCAST_DATA_DIR': str(data), 'XCAST_LANGUAGE': 'en'}
gui = fixture = None
backup = f.board({'op': 'read'})
backup_dir = f.durable_backup(backup)
owned, owned_items = backup['count'], backup['items']
wrote = False


def tree():
    if not gui or gui.poll() is not None:
        return []
    result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def wait(predicate, label, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(label + ' ' + json.dumps(tree(), ensure_ascii=False))


def has(text):
    return any(text in str(row) for row in tree())


def act(op, label, *args):
    subprocess.run([str(ax), str(gui.pid), op, label, *args], check=True, stdout=subprocess.DEVNULL)


def key(code, modifiers=''):
    subprocess.run(['osascript', '-e', f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {modifiers}'], check=True)


def results():
    return [row for row in tree() if str(row.get('id', '')).startswith(('entry:emoji:', 'entry:emoji-ai:'))]


def selected():
    return next((row['id'] for row in results() if row.get('selected')), None)


def loading_selected():
    return any(row.get('id') == 'emoji-ai-loading' and row.get('selected') for row in tree())


def usage():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))


def assert_loading_actions_noop():
    before_usage, before_prefs = usage(), prefs()
    check_owned()
    for modifiers in ('', 'using command down'):
        key(36, modifiers)
        wait(loading_selected, 'loading tile remains selected after Enter')
        check_owned()
        assert usage() == before_usage and prefs() == before_prefs, 'loading action changed usage or preferences'


def category(value, index):
    act('press', 'emoji-category')
    wait(lambda: has('All Categories') and has(value), 'category menu')
    for _ in range(index):
        key(125)
    key(36)
    wait(lambda: any(row.get('id') == 'emoji-category' and row.get('value') == value for row in tree()), 'category ' + value)


def prefs():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return json.loads(db.execute('SELECT value FROM emoji_preferences WHERE id=1').fetchone()[0])


def count_requests():
    with request_lock:
        return len(requests)


def snippets():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return db.execute("SELECT id,title,target FROM entries WHERE kind='snippet' ORDER BY id").fetchall()


def field(index):
    return next((row for row in tree() if row.get('id') == f'field:{index}'), {})


def snippet_keywords():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return dict(db.execute('SELECT id, keyword FROM snippet_keywords'))


def sync_items():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return db.execute('SELECT * FROM sync_items ORDER BY rowid').fetchall()


def input_value():
    return next((row.get('value') for row in tree() if row.get('id') == 'input'), None)


def picker_hidden():
    return subprocess.run([str(fixture_bin), 'window', str(gui.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode != 0


def browse_reset():
    rows = tree()
    return (any(row.get('id') == 'input' and row.get('value') == '' for row in rows)
            and not any(str(row.get('id', '')).startswith('entry:emoji-ai:') for row in rows)
            and any('Offline catalog · up to 500 results' in str(row) for row in rows))


def check_owned():
    current = f.board({'op': 'read'})
    if current['count'] != owned or current['items'] != owned_items:
        raise RuntimeError('Clipboard changed outside acceptance; current clipboard retained')


def adopt(value):
    global owned, owned_items
    expected = [[['public.utf8-plain-text', f.encoded(value)]]]
    first, second = f.board({'op': 'read'}), f.board({'op': 'read'})
    if first != second or first['count'] != owned + 1 or first['items'] != expected:
        raise RuntimeError('Clipboard write was not uniquely attributable to acceptance; current clipboard retained')
    owned, owned_items = first['count'], first['items']


def wait_write(value):
    expected = [[['public.utf8-plain-text', f.encoded(value)]]]
    def ready():
        try:
            current = f.board({'op': 'read'})
            return current['count'] == owned + 1 and current['items'] == expected
        except subprocess.CalledProcessError:
            return False
    wait(ready, 'expected clipboard write')
    adopt(value)


def screenshot(name):
    assert f.front_pid() == gui.pid
    window = next(row for row in tree() if row.get('role') == 'AXWindow')
    x, y, width, height = (round(n) for n in window['frame'])
    assert width > 0 and height > 0
    subprocess.run(['screencapture', '-x', '-R', f'{x},{y},{width},{height}', str(out / name)], check=True)


def start(picker=True):
    global gui
    with (out / 'gui.log').open('a') as log:
        gui = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=subprocess.STDOUT)
    wait(lambda: any(row.get('id') == 'input' for row in tree()), 'launcher input')
    if not picker:
        return
    act('set', 'input', 'Search Emoji & Symbols')
    wait(lambda: any(row.get('id') == 'entry:xcast:emoji-symbols' for row in tree()), 'picker command')
    act('focus', 'input')
    key(36)
    wait(lambda: bool(results()), 'picker browse')


def stop():
    global gui
    if gui and gui.poll() is None:
        gui.terminate()
        gui.wait(timeout=8)
    gui = None


def query(value):
    act('set', 'input', value)


def find(value, ai=False):
    identifier = ('entry:emoji-ai:' if ai else 'entry:emoji:') + value
    wait(lambda: selected() == identifier, 'selected ' + identifier)


def reopen_picker():
    subprocess.run(['osascript', '-e', 'tell application "Finder" to activate', '-e', 'tell application "System Events" to key code 106 using {control down, option down, command down}'], check=True)
    wait(lambda: not picker_hidden() and any(row.get('id') == 'input' for row in tree()), 'reopen picker')


def copy(value, ai=False):
    global wrote
    find(value, ai)
    check_owned()
    wrote = True
    key(36, 'using command down')
    wait_write(value)
    wait(picker_hidden, 'ordinary copy hides picker')
    reopen_picker()


def set_flag(id, flag, value):
    if prefs().get(flag, False) != value:
        act('press', id)
    wait(lambda: prefs().get(flag, False) == value, 'setting ' + flag)


def editor_front():
    subprocess.run(['osascript', '-e', f'tell application "System Events"\nset p to first application process whose unix id is {fixture.pid}\nset frontmost of p to true\ndelay 0.3\nperform action "AXRaise" of window 1 of p\nend tell'], check=True)
    subprocess.run([str(fixture_bin), 'click-window', str(fixture.pid), '330', '130'], check=True)
    focused = subprocess.check_output(['osascript', '-e', f'tell application "System Events"\nset p to first application process whose unix id is {fixture.pid}\nset element to value of attribute "AXFocusedUIElement" of p\nreturn role of element\nend tell'], text=True).strip()
    assert focused == 'AXTextArea' and f.front_pid() == fixture.pid


try:
    if os.environ.get('XCAST_SNIPPET_COPY_PROBE') == '1':
        templates = {
            'dynamic': '{date}|{time}|{clipboard}|{uuid}',
            'arguments': '{argument name="Literal"}|{argument name="Default" default="{clipboard}"}|{argument name="UUID" default="{uuid}"}',
            'private': '{argument name="Literal"}|{clipboard}',
            'large': 'XCast large copy ' + 'αb' * 10000,
        }
        with sqlite3.connect(data / 'xcast.sqlite') as db:
            db.execute("CREATE TABLE IF NOT EXISTS entries (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, subtitle TEXT NOT NULL DEFAULT '', target TEXT NOT NULL, updated_at INTEGER NOT NULL DEFAULT (unixepoch()))")
            db.executemany("INSERT INTO entries(id,kind,title,target) VALUES (?,'snippet',?,?)", [('copy-' + name, 'Copy probe ' + name, value) for name, value in templates.items()])

        def write_board(items):
            global owned, owned_items, wrote
            check_owned()
            wrote = True
            result = f.board({'op': 'write', 'expected': owned, 'items': items})
            current = f.board({'op': 'read'})
            if current['count'] != result['count'] or current['items'] != items:
                raise RuntimeError('Test clipboard write could not be verified; current clipboard retained')
            owned, owned_items = current['count'], current['items']

        def open_snippet(name):
            query('Copy probe ' + name)
            wait(lambda: any(row.get('id') == 'entry:copy-' + name and row.get('selected') for row in tree()), 'snippet selected ' + name)
            key(36)

        def reopen_launcher():
            subprocess.run(['osascript', '-e', 'tell application "Finder" to activate', '-e', 'tell application "System Events" to key code 106 using {control down, option down, command down}'], check=True)
            wait(lambda: not picker_hidden() and input_value() is not None, 'reopen launcher')

        write_board([[['public.utf8-plain-text', f.encoded('XCast clipboard fixture')]]])
        start(False)
        open_snippet('dynamic')
        def dynamic_write():
            current = f.board({'op': 'read'})
            if current['count'] != owned + 1 or len(current['items']) != 1 or len(current['items'][0]) != 1:
                return False
            kind, value = current['items'][0][0]
            if kind != 'public.utf8-plain-text':
                return False
            import base64
            decoded = base64.b64decode(value).decode('utf-8')
            if not re.fullmatch(r'\d{4}-\d{2}-\d{2}\|\d{2}:\d{2}:\d{2}\|XCast clipboard fixture\|[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}', decoded):
                return False
            adopt(decoded)
            return True
        wait(dynamic_write, 'dynamic snippet copy')
        wait(picker_hidden, 'dynamic copy hides launcher')
        reopen_launcher()
        open_snippet('arguments')
        wait(lambda: any(row.get('id') == 'argument:0' for row in tree()), 'argument form')
        act('set', 'input', '{uuid}')
        key(36, 'using command down')
        wait_write('{uuid}|{clipboard}|{uuid}')
        wait(picker_hidden, 'argument copy hides launcher')
        reopen_launcher()
        # Both an empty pasteboard and an owned private marker must be rejected.
        for items in ([], [[['public.utf8-plain-text', f.encoded('XCast private fixture')], ['org.nspasteboard.ConcealedType', f.encoded('')]]]):
            write_board(items)
            open_snippet('private')
            wait(lambda: any(row.get('id') == 'argument:0' for row in tree()), 'clipboard argument form')
            act('set', 'input', 'retained')
            key(36, 'using command down')
            wait(lambda: has('clipboard') or has('Clipboard'), 'unavailable clipboard error')
            assert any(row.get('id') == 'argument:0' for row in tree()) and input_value() == 'retained'
            check_owned()
            key(53)
            wait(lambda: not any(row.get('id') == 'argument:0' for row in tree()), 'cancel clipboard argument form')
        open_snippet('large')
        wait_write(templates['large'])
        wait(picker_hidden, 'large copy hides launcher')
        assert {row[1].removeprefix('Copy probe '): row[2] for row in snippets()} == templates
        result = {'passed': True, 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'dynamic_tokens': True, 'argument_defaults_literal': True, 'unavailable_and_private_clipboard_retain_form_and_clipboard': True, 'large_plain_copy': True, 'templates_unchanged': True}
        (out / 'snippet-copy-probe.json').write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps(result), flush=True)
        raise SystemExit(0)
    if os.environ.get('XCAST_SNIPPET_BODY_PROBE') == '1':
        start()
        set_flag('emoji-ai-toggle', 'ai_results', True)
        query('xcastaibodyprobe')
        find('🚀', ai=True)
        probe_results = []
        for variant in ('ax-immediate', 'ax-synchronized', 'keyboard'):
            name = 'Probe ' + variant
            body = 'First line\nSecond line' + ('' if variant == 'keyboard' else ' ❤️')
            before = snippets()
            key(1, 'using command down')
            wait(lambda: field(0).get('focused') and field(1).get('value') == '🚀', 'probe snippet form')
            act('set', 'field:0', name)
            wait(lambda: field(0).get('value') == name, 'probe name committed')
            key(48)
            wait(lambda: field(1).get('focused'), 'probe body focus')
            before_body = field(1)
            if variant == 'keyboard':
                key(0, 'using command down')
                subprocess.run(['osascript', '-e', f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to keystroke "First line"'], check=True)
                key(36)
                subprocess.run(['osascript', '-e', f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to keystroke "Second line"'], check=True)
                wait(lambda: field(1).get('value') == body, 'keyboard body visible')
            else:
                act('set', 'field:1', body)
                if variant == 'ax-synchronized':
                    wait(lambda: field(1).get('value') == body and field(1).get('focused'), 'AX body visible before Tab')
            key(48)
            wait(lambda: field(2).get('focused'), 'probe keyword focus')
            after_body = field(1)
            key(36, 'using command down')
            wait(lambda: len(snippets()) == len(before) + 1, 'probe snippet saved')
            find('🚀', ai=True)
            saved = next(row for row in snippets() if row[1] == name)
            probe_results.append({'variant': variant, 'before_focused': before_body.get('focused'), 'before_value': before_body.get('value'), 'after_tab_focused': after_body.get('focused'), 'after_tab_value': after_body.get('value'), 'expected': body, 'saved': saved[2], 'passed': saved[2] == body})
        result = {'sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'probe': probe_results}
        (out / 'snippet-body-probe.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
        print(json.dumps(result, ensure_ascii=False), flush=True)
        if not all(row['passed'] for row in probe_results):
            raise AssertionError('snippet body probe failed')
        raise SystemExit(0)
    start()
    assert prefs().get('ai_results', False) is False
    # Horizontal movement crosses a visual row, then clamps at the first item.
    query('technologist')
    wait(lambda: len(results()) > 8, 'multiple local grid rows')
    local_grid = [row['id'] for row in results()]
    wait(lambda: selected() == local_grid[0], 'first local grid item')
    key(123)
    assert selected() == local_grid[0], 'left clamps at global start'
    for expected in local_grid[1:9]:
        key(124)
        wait(lambda: selected() == expected, 'right across grid row')
    key(123)
    wait(lambda: selected() == local_grid[7], 'left crosses grid row')
    query('xcastaiautomatic')
    wait(lambda: not results(), 'disabled no-match')
    time.sleep(1)
    assert count_requests() == 0, 'disabled AI must never contact provider'
    assert has('sends searches to your configured AI provider'), 'opt-in must disclose provider query use'
    set_flag('emoji-ai-toggle', 'ai_results', True)
    query('xcastaiload')
    wait(loading_selected, 'no-local loading tile selected')
    assert_loading_actions_noop()
    screenshot('loading.png')
    release_loading.set()
    find('🚀', ai=True)
    screenshot('ai-results.png')
    assert selected() == 'entry:emoji-ai:🚀'
    # Unicode copy and ordinary copy with keyword saving disabled do not learn.
    check_owned()
    wrote = True
    key(8, 'using {command down, option down, shift down}')
    wait_write('U+1F680')
    assert prefs()['custom_keywords']['🚀'] == 'existing words'
    copy('🚀', ai=True)
    assert prefs()['custom_keywords']['🚀'] == 'existing words'
    # Copy each section exactly as displayed without teaching the search query.
    set_flag('emoji-ai-save-toggle', 'save_ai_keywords', True)
    query('rocket')
    find('🚀')
    keywords_before_bulk = dict(prefs()['custom_keywords'])
    local_values = [row['id'].removeprefix('entry:emoji:') for row in results() if row['id'].startswith('entry:emoji:')]
    assert local_values and local_values[0] == '🚀'
    check_owned()
    key(8, 'using {command down, control down}')
    wrote = True
    wait_write(' '.join(local_values))
    wait(picker_hidden, 'local section copy hides picker')
    assert prefs()['custom_keywords'] == keywords_before_bulk, 'local section copy learned a keyword'
    stop()
    start()
    query('rocket')
    find('🚀')
    key(48)
    find('❤️', ai=True)
    ai_values = [row['id'].removeprefix('entry:emoji-ai:') for row in results() if row['id'].startswith('entry:emoji-ai:')]
    assert ai_values == ['❤️', '🚀']
    check_owned()
    key(8, 'using {command down, control down}')
    wrote = True
    wait_write(' '.join(ai_values))
    wait(picker_hidden, 'AI section copy hides picker')
    assert prefs()['custom_keywords'] == keywords_before_bulk, 'AI section copy learned a keyword'
    stop()
    start()
    query('rocket')
    find('🚀')
    key(48)
    find('❤️', ai=True)
    # A canceled snippet returns to the exact AI selection and does not persist.
    category('Flags', 9)
    find('❤️', ai=True)
    before_snippets = snippets()
    key(1, 'using command down')
    wait(lambda: field(0).get('value') == '❤️' and field(1).get('value') == '❤️' and field(2).get('value') == '', 'AI snippet form draft')
    wait(lambda: field(0).get('focused') and field(0).get('selection') == [0, 2], 'new snippet name selected')
    key(53)
    find('❤️', ai=True)
    assert input_value() == 'rocket' and snippets() == before_snippets
    assert any(row.get('id') == 'emoji-category' and row.get('value') == 'Flags' for row in tree())
    # Two equal names create separate snippets and never teach emoji keywords.
    for count in (1, 2):
        key(1, 'using command down')
        wait(lambda: field(0).get('value') == '❤️' and field(1).get('value') == '❤️', 'AI snippet form')
        key(36, 'using command down')
        wait(lambda: len(snippets()) == len(before_snippets) + count, 'snippet saved')
        find('❤️', ai=True)
    added_snippets = [row for row in snippets() if row not in before_snippets]
    assert len(added_snippets) == 2 and len({row[0] for row in added_snippets}) == 2
    assert all(row[1:] == ('❤️', '❤️') for row in added_snippets)
    # Save a multiline body and keyword, then reject invalid and duplicate
    # keywords atomically while retaining the editor and its draft.
    key(1, 'using command down')
    wait(lambda: field(0).get('focused'), 'new snippet name focus')
    act('set', 'field:0', 'XCast acceptance multiline')
    key(48)
    wait(lambda: field(1).get('focused'), 'Tab moves name to body')
    act('set', 'field:1', 'First line\nSecond line ❤️')
    wait(lambda: field(1).get('value') == 'First line\nSecond line ❤️' and field(1).get('focused'), 'multiline body visible before Tab')
    key(48)
    wait(lambda: field(2).get('focused'), 'Tab moves body to keyword')
    act('set', 'field:2', ';xcastacceptance')
    key(36, 'using command down')
    wait(lambda: len(snippets()) == len(before_snippets) + 3, 'multiline snippet saved')
    find('❤️', ai=True)
    saved_snippet = next(row for row in snippets() if row[1] == 'XCast acceptance multiline')
    assert saved_snippet[2] == 'First line\nSecond line ❤️'
    assert snippet_keywords()[saved_snippet[0]] == ';xcastacceptance'
    key(1, 'using command down')
    wait(lambda: field(0).get('focused'), 'validation editor')
    act('set', 'field:0', 'XCast rejected snippet')
    wait(lambda: field(0).get('value') == 'XCast rejected snippet', 'validation name draft')
    act('set', 'field:1', 'rejected body')
    wait(lambda: field(1).get('value') == 'rejected body', 'validation body draft')
    for keyword in ('x', ';xcastacceptance'):
        before_state = (snippets(), snippet_keywords(), sync_items())
        act('set', 'field:2', keyword)
        wait(lambda: field(2).get('value') == keyword, 'validation keyword draft')
        key(36, 'using command down')
        expected_error = 'keyword must' if keyword == 'x' else 'keyword is already assigned'
        wait(lambda: any(row.get('id') == 'status' and expected_error in row.get('label', '').lower() for row in tree()), 'keyword validation error')
        wait(lambda: field(0).get('value') == 'XCast rejected snippet' and field(1).get('value') == 'rejected body' and field(2).get('value') == keyword, 'validation retains draft')
        assert (snippets(), snippet_keywords(), sync_items()) == before_state, 'rejected save mutated stored state'
    key(53)
    find('❤️', ai=True)
    assert prefs()['custom_keywords'] == keywords_before_bulk, 'snippet creation learned a keyword'
    category('All Categories', 0)
    # Local and AI copies of the same glyph have distinct learning behavior.
    set_flag('emoji-ai-save-toggle', 'save_ai_keywords', True)
    query('')
    wait(browse_reset, 'browse reset after snippet')
    query('rocket')
    find('🚀')
    before = count_requests()
    time.sleep(.6)
    assert count_requests() == before, 'direct matches must not automatically send AI requests'
    copy('🚀')
    assert 'rocket' not in prefs()['custom_keywords']['🚀'].split(), 'local result learned query'
    key(48)
    find('❤️', ai=True)
    wait(lambda: any(row['id'] == 'entry:emoji:🚀' for row in results()) and any(row['id'] == 'entry:emoji-ai:🚀' for row in results()), 'both local and AI duplicate')
    assert any(row.get('id') == 'emoji-results-heading' for row in tree())
    assert any(row.get('id') == 'emoji-ai-results-heading' for row in tree())
    assert count_requests() > before
    # The local and AI sections form one horizontal sequence with shared endpoints.
    combined = [row['id'] for row in results()]
    ai_index = combined.index('entry:emoji-ai:❤️')
    assert ai_index > 0 and combined[ai_index - 1].startswith('entry:emoji:')
    key(123)
    wait(lambda: selected() == combined[ai_index - 1], 'left crosses into local section')
    key(124)
    find('❤️', ai=True)
    for expected in combined[ai_index + 1:]:
        key(124)
        wait(lambda: selected() == expected, 'right through AI section')
    key(124)
    assert selected() == combined[-1], 'right clamps at global end'
    for expected in reversed(combined[ai_index:-1]):
        key(123)
        wait(lambda: selected() == expected, 'left through AI section')
    key(124)  # Right moves from the first AI result to its duplicate rocket.
    copy('🚀', ai=True)
    wait(lambda: 'rocket' in prefs()['custom_keywords']['🚀'].split(), 'AI duplicate learns query')
    # Copy a specific tone from the AI result; the dispatched variant is learned,
    # while the saved default tone remains untouched.
    query('xcastaitone')
    find('👍', ai=True)
    previous_tone = prefs().get('default_skin_tone')
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        before_tone = dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))
    check_owned()
    key(8, 'using {command down, option down}')
    wait(lambda: has('👍🏽'), 'copy tone submenu')
    for _ in range(3): key(125)
    key(36)
    wrote = True
    wait_write('👍🏽')
    wait(picker_hidden, 'tone copy hides picker')
    wait(lambda: 'xcastaitone' in prefs()['custom_keywords'].get('👍🏽', ''), 'tone copy learns selected variant')
    assert prefs().get('default_skin_tone') == previous_tone, 'tone copy changed default'
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        after_tone = dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))
    expected_tone = dict(before_tone)
    expected_tone['emoji:👍🏽'] = expected_tone.get('emoji:👍🏽', 0) + 1
    assert after_tone == expected_tone, 'tone copy records dispatched variant once'
    reopen_picker()
    query('rocket')
    find('🚀')
    key(48)
    find('❤️', ai=True)
    # Every Tab refreshes, and local results remain visible on provider failure.
    provider_mode['rocket_failure'] = True
    before = count_requests()
    key(48)
    wait(lambda: count_requests() > before and has('AI suggestions unavailable'), 'refresh failure')
    assert any(row['id'] == 'entry:emoji:🚀' for row in results()), 'failure removed local results'
    provider_mode['rocket_failure'] = False
    before = count_requests()
    key(48)
    wait(lambda: count_requests() > before, 'retry request')
    find('❤️', ai=True)
    # Category filters local rows but preserves AI order without another request.
    ai_before = [row['id'] for row in results() if row['id'].startswith('entry:emoji-ai:')]
    local_before = [row['id'] for row in results() if row['id'].startswith('entry:emoji:')]
    before = count_requests()
    category('Flags', 9)
    assert [row['id'] for row in results() if row['id'].startswith('entry:emoji-ai:')] == ai_before
    assert [row['id'] for row in results() if row['id'].startswith('entry:emoji:')] != local_before
    assert count_requests() == before, 'category change requested AI again'
    category('All Categories', 0)
    assert [row['id'] for row in results() if row['id'].startswith('entry:emoji-ai:')] == ai_before
    assert count_requests() == before, 'category reset requested AI again'
    # The loading tile follows local results and completion selects the first AI
    # result even if the user navigates back to a local item while waiting.
    query('')
    wait(browse_reset, 'browse reset before loading navigation')
    query('rocket')
    find('🚀')
    provider_mode['rocket_delay'] = True
    release_rocket.clear()
    before = count_requests()
    key(48)
    wait(lambda: count_requests() > before and loading_selected(), 'selected loading tile after local results')
    local_ids = [row['id'] for row in results() if row['id'].startswith('entry:emoji:')]
    assert local_ids
    assert_loading_actions_noop()
    key(123)
    wait(lambda: selected() == local_ids[-1], 'left from loading selects last local')
    key(124)
    wait(loading_selected, 'right returns to loading tile')
    key(126)
    wait(lambda: selected() == local_ids[((len(local_ids) - 1) // 8) * 8], 'up from loading selects first item of last local row')
    release_rocket.set()
    find('❤️', ai=True)
    provider_mode['rocket_delay'] = False
    # Completing a request while an action menu is open must retain local selection.
    query('')
    wait(browse_reset, 'browse reset before delayed request')
    query('rocket')
    find('🚀')
    provider_mode['rocket_delay'] = True
    release_rocket.clear()
    before = count_requests()
    key(48)
    wait(lambda: count_requests() > before and loading_selected(), 'delayed rocket request')
    key(126)
    for _ in range((len(local_ids) - 1) // 8):
        key(126)
    find('🚀')
    key(40, 'using command down')
    wait(lambda: has('Copy to Clipboard') and has('Paste into Previous Application'), 'action menu open')
    release_rocket.set()
    wait(lambda: any(row.get('id') == 'status' and row.get('label') == 'AI suggestions' for row in tree()), 'delayed result completed')
    assert has('Copy to Clipboard') and has('Paste into Previous Application'), 'action menu closed during provider completion'
    screenshot('action-menu-completed.png')
    key(53)
    wait(lambda: any(row['id'] == 'entry:emoji-ai:❤️' for row in results()), 'delayed results visible after menu closes')
    assert selected() == 'entry:emoji:🚀', 'provider completion changed action source'
    provider_mode['rocket_delay'] = False
    # Changed queries suppress a late response from an earlier request.
    query('xcastaislow')
    before = count_requests()
    wait(lambda: count_requests() > before, 'slow request started')
    query('xcastaifresh')
    find('👍', ai=True)
    time.sleep(3.5)
    assert selected() == 'entry:emoji-ai:👍' and all(row['id'] != 'entry:emoji-ai:❄️' for row in results()), 'late response replaced the current query'
    query('xcastaifail')
    wait(lambda: has('AI suggestions unavailable'), 'provider failure shown')
    query('xcastaiinvalid')
    wait(lambda: has('AI suggestions unavailable'), 'invalid provider output rejected')
    assert not results(), 'non-catalog output must not become selectable'
    query('rocket')
    find('🚀')
    # Save an accepted AI query, append existing keywords, and retain AI selection.
    set_flag('emoji-ai-save-toggle', 'save_ai_keywords', True)
    query('xcastaisaved')
    find('🚀', ai=True)
    copy('🚀', ai=True)
    wait(lambda: 'xcastaisaved' in prefs()['custom_keywords']['🚀'], 'saved AI query')
    assert 'existing words' in prefs()['custom_keywords']['🚀']
    assert selected() == 'entry:emoji-ai:🚀', 'saving keywords disturbed AI selection'
    copy('🚀', ai=True)
    assert prefs()['custom_keywords']['🚀'].count('xcastaisaved') == 1, 'repeated copy duplicated keyword'
    wait(lambda: any(row['id'] == 'entry:emoji:🚀' for row in results()), 'saved keyword immediately available locally')
    stop()
    start()
    query('xcastaisaved')
    find('🚀')
    assert prefs().get('ai_results') and prefs().get('save_ai_keywords'), 'settings survive restart'
    key(53)
    wait(lambda: not field(0) and any(row.get('id') == 'input' for row in tree()), 'return to launcher')
    query('XCast acceptance multiline')
    wait(lambda: any(row.get('id') == 'entry:' + saved_snippet[0] and row.get('selected') for row in tree()), 'saved snippet searchable after restart')
    key(14, 'using command down')
    wait(lambda: field(1).get('focused'), 'edit snippet focuses body')
    assert field(0).get('value') == 'XCast acceptance multiline' and field(1).get('value') == 'First line\nSecond line ❤️' and field(2).get('value') == ';xcastacceptance'
    screenshot('snippet-edit.png')
    key(53)
    # Use a disposable focused editor to verify paste-and-keep-open remains stable.
    stop()
    result_path = out / 'paste.json'
    fixture = subprocess.Popen([str(fixture_bin), 'editor', str(result_path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(result_path.exists, 'editor started')
    editor_front()
    start()
    # A real captured target remains unchanged when Enter or Cmd-Enter acts on
    # the loading tile, including the no-local-results case.
    release_loading.clear()
    query('xcastailoadtarget')
    wait(loading_selected, 'loading tile with captured target')
    before_target = result_path.read_text()
    assert_loading_actions_noop()
    assert result_path.read_text() == before_target, 'loading tile wrote to captured editor'
    release_loading.set()
    find('🚀', ai=True)
    query('')
    wait(browse_reset, 'browse reset before paste query')
    query('xcastaipaste')
    find('🚀', ai=True)
    check_owned()
    wrote = True
    key(36, 'using option down')
    wait(lambda: result_path.read_text() == '🚀', 'keep-open inserted AI result')
    adopt('🚀')
    wait(lambda: selected() == 'entry:emoji-ai:🚀' and f.front_pid() == gui.pid and any(row.get('id') == 'input' and row.get('focused') for row in tree()), 'keep-open retains selection and picker focus')
    wait(lambda: 'xcastaipaste' in prefs()['custom_keywords']['🚀'], 'paste saves query')
    check_owned()
    key(36, 'using option down')
    wait(lambda: result_path.read_text() == '🚀🚀', 'second keep-open paste')
    adopt('🚀')
    wait(lambda: selected() == 'entry:emoji-ai:🚀' and f.front_pid() == gui.pid and any(row.get('id') == 'input' and row.get('focused') for row in tree()), 'second keep-open retains selection and picker focus')
    assert prefs()['custom_keywords']['🚀'].count('xcastaipaste') == 1
    # Paste a specific AI tone into the same captured editor, then verify the
    # exact dispatched value, dismissal, usage and learning without changing the default.
    query('xcastaitonepaste')
    find('👍', ai=True)
    previous_tone = prefs().get('default_skin_tone')
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        before_tone = dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))
    check_owned()
    key(9, 'using {command down, option down}')
    wait(lambda: has('👍🏽'), 'paste tone submenu')
    for _ in range(3): key(125)
    key(36)
    wait(lambda: result_path.read_text() == '🚀🚀👍🏽', 'paste selected tone into target')
    wait_write('👍🏽')
    wait(picker_hidden, 'tone paste hides picker')
    wait(lambda: 'xcastaitonepaste' in prefs()['custom_keywords'].get('👍🏽', ''), 'tone paste learns selected variant')
    assert prefs().get('default_skin_tone') == previous_tone, 'tone paste changed default'
    expected_tone = dict(before_tone)
    expected_tone['emoji:👍🏽'] = expected_tone.get('emoji:👍🏽', 0) + 1
    def tone_usage():
        with sqlite3.connect(data / 'xcast.sqlite') as db:
            return dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))
    wait(lambda: tone_usage() == expected_tone, 'tone paste records dispatched variant once')
    # A target that disappears before paste must not teach its failed query.
    stop()
    editor_front()
    start()
    query('xcastaimissingtarget')
    find('🚀', ai=True)
    fixture.terminate()
    fixture.wait(timeout=8)
    check_owned()
    key(36)
    wait(lambda: has('Paste failed'), 'missing target error')
    wait_write('🚀')
    assert 'xcastaimissingtarget' not in prefs()['custom_keywords']['🚀']
    # Validate request boundary: no tools, attachments, or arbitrary extra history.
    with request_lock:
        captured = list(requests)
    assert captured
    for body in captured:
        assert 'tools' not in body and body.get('stream') is True
        messages = body.get('messages', [])
        assert len(messages) == 2 and [m.get('role') for m in messages] == ['system', 'user']
        assert all('User explicitly shared these attachment excerpts' not in m.get('content', '') for m in messages)
    result = {'passed': True, 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'provider': 'isolated loopback OpenAI SSE fixture', 'requests': len(captured), 'disabled_no_requests': True, 'loading': True, 'no_match_combined_results_and_tab_refresh': True, 'local_and_ai_duplicate_learning': True, 'local_and_ai_section_copy_exact_order_and_hidden': True, 'section_copy_and_snippet_do_not_learn': True, 'snippet_cancel_restores_picker': True, 'same_name_snippets_unique': True, 'category_preserves_ai_without_request': True, 'menu_completion_preserves_selection': True, 'refresh_failure_and_retry': True, 'stale_response': True, 'provider_error_local_recovery': True, 'noncatalog_output_rejected': True, 'unicode_and_save_disabled_do_not_learn': True, 'save_appends_deduplicates_and_persists': True, 'saved_keyword_immediately_searchable_locally': True, 'ordinary_copy_hides_and_reopens': True, 'tone_copy_variant_learning_and_default': True, 'tone_paste_target_dismissal_learning_and_default': True, 'horizontal_row_section_and_endpoint_navigation': True, 'loading_tile_noop_navigation_and_completion': True, 'loading_tile_keeps_target_unchanged': True, 'paste_keep_open_twice_and_restores_focus': True, 'failed_paste_does_not_learn': True, 'no_tools_or_attachments': True}
    (out / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result), flush=True)
finally:
    release_rocket.set()
    release_loading.set()
    stop()
    if fixture and fixture.poll() is None:
        fixture.terminate()
        try:
            fixture.wait(timeout=8)
        except subprocess.TimeoutExpired:
            fixture.kill()
            fixture.wait()
    provider.shutdown()
    provider.server_close()
    if wrote:
        try:
            check_owned()
            restored = f.board({'op': 'write', 'expected': owned, 'items': backup['items']})
            check = f.board({'op': 'read'})
            if check['count'] != restored['count'] or check['items'] != backup['items']:
                raise RuntimeError('Restored clipboard does not match original')
            print('Original clipboard restored and verified', flush=True)
        except Exception:
            print('Current clipboard retained where possible; private backup:', backup_dir, flush=True)
            raise
    shutil.rmtree(backup_dir)
