#!/usr/bin/env python3
"""Opt-in macOS picker acceptance against an isolated loopback AI provider.

Requires an unlocked desktop and Accessibility permission. Clipboard ownership is
checked before restoration; a concurrent external clipboard change is retained.
"""
import hashlib
import importlib.util
import json
import os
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
        if 'xcastaislow' in prompt:
            time.sleep(3)
            values = ['❄️']
        elif 'xcastaifail' in prompt:
            self.send_error(503)
            return
        elif 'xcastaiinvalid' in prompt:
            values = ['🚀', 'not-a-catalog-value']
        elif 'xcastaifresh' in prompt:
            values = ['👍']
        elif 'rocket' in prompt:
            values = ['❤️', '🚀']
        else:
            values = ['🚀', '👍']
        # Delay the first normal response enough to observe the loading state.
        if 'xcastaiload' in prompt:
            time.sleep(1)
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
(data / 'launcher-settings.json').write_text('{"hotkey":"alt+space"}')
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
    return [row for row in tree() if str(row.get('id', '')).startswith('entry:emoji:')]


def selected():
    return next((row['id'] for row in results() if row.get('selected')), None)


def prefs():
    with sqlite3.connect(data / 'xcast.sqlite') as db:
        return json.loads(db.execute('SELECT value FROM emoji_preferences WHERE id=1').fetchone()[0])


def count_requests():
    with request_lock:
        return len(requests)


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


def start():
    global gui
    with (out / 'gui.log').open('a') as log:
        gui = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=subprocess.STDOUT)
    wait(lambda: any(row.get('id') == 'input' for row in tree()), 'launcher input')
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


def find(value):
    wait(lambda: selected() == 'entry:emoji:' + value, 'selected ' + value)


def copy(value):
    global wrote
    find(value)
    check_owned()
    wrote = True
    key(36, 'using command down')
    wait_write(value)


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
    start()
    assert prefs().get('ai_results', False) is False
    query('xcastaiautomatic')
    wait(lambda: not results(), 'disabled no-match')
    time.sleep(1)
    assert count_requests() == 0, 'disabled AI must never contact provider'
    assert has('sends searches to your configured AI provider'), 'opt-in must disclose provider query use'
    set_flag('emoji-ai-toggle', 'ai_results', True)
    query('xcastaiload')
    wait(lambda: has('Loading AI suggestions'), 'distinct loading state')
    screenshot('loading.png')
    find('🚀')
    screenshot('ai-results.png')
    assert selected() == 'entry:emoji:🚀'
    # Unicode copy and ordinary copy with keyword saving disabled do not learn.
    check_owned()
    wrote = True
    key(8, 'using {command down, option down, shift down}')
    wait_write('U+1F680')
    assert prefs()['custom_keywords']['🚀'] == 'existing words'
    copy('🚀')
    assert prefs()['custom_keywords']['🚀'] == 'existing words'
    # Direct matches stay local until Tab and Tab restores them.
    query('rocket')
    find('🚀')
    before = count_requests()
    time.sleep(.6)
    assert count_requests() == before, 'direct matches must not automatically send AI requests'
    key(48)
    wait(lambda: any(row['id'] == 'entry:emoji:❤️' for row in results()), 'AI alternatives')
    assert count_requests() > before
    key(48)
    find('🚀')
    # Changed queries suppress a late response from an earlier request.
    query('xcastaislow')
    before = count_requests()
    wait(lambda: count_requests() > before, 'slow request started')
    query('xcastaifresh')
    find('👍')
    time.sleep(3.5)
    assert selected() == 'entry:emoji:👍' and all(row['id'] != 'entry:emoji:❄️' for row in results()), 'late response replaced the current query'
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
    find('🚀')
    copy('🚀')
    wait(lambda: 'xcastaisaved' in prefs()['custom_keywords']['🚀'], 'saved AI query')
    assert 'existing words' in prefs()['custom_keywords']['🚀']
    assert selected() == 'entry:emoji:🚀', 'saving keywords disturbed AI selection'
    copy('🚀')
    assert prefs()['custom_keywords']['🚀'].count('xcastaisaved') == 1, 'repeated copy duplicated keyword'
    key(48)
    wait(lambda: has('Offline catalog · Tab for AI alternatives'), 'local results after saving')
    find('🚀')
    stop()
    start()
    query('xcastaisaved')
    find('🚀')
    assert prefs().get('ai_results') and prefs().get('save_ai_keywords'), 'settings survive restart'
    # Use a disposable focused editor to verify paste-and-keep-open remains stable.
    stop()
    result_path = out / 'paste.json'
    fixture = subprocess.Popen([str(fixture_bin), 'editor', str(result_path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(result_path.exists, 'editor started')
    editor_front()
    start()
    query('xcastaipaste')
    find('🚀')
    check_owned()
    wrote = True
    key(36, 'using {command down, shift down}')
    wait(lambda: result_path.read_text() == '🚀', 'keep-open inserted AI result')
    adopt('🚀')
    wait(lambda: selected() == 'entry:emoji:🚀', 'keep-open retains selected AI result')
    wait(lambda: 'xcastaipaste' in prefs()['custom_keywords']['🚀'], 'paste saves query')
    check_owned()
    key(36, 'using {command down, shift down}')
    wait(lambda: result_path.read_text() == '🚀🚀', 'second keep-open paste')
    adopt('🚀')
    assert prefs()['custom_keywords']['🚀'].count('xcastaipaste') == 1
    # A target that disappears before paste must not teach its failed query.
    stop()
    editor_front()
    start()
    query('xcastaimissingtarget')
    find('🚀')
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
    result = {'passed': True, 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'provider': 'isolated loopback OpenAI SSE fixture', 'requests': len(captured), 'disabled_no_requests': True, 'loading': True, 'no_match_and_tab': True, 'stale_response': True, 'provider_error_local_recovery': True, 'noncatalog_output_rejected': True, 'unicode_and_save_disabled_do_not_learn': True, 'save_appends_deduplicates_and_persists': True, 'saved_keyword_immediately_searchable_locally': True, 'paste_keep_open_twice': True, 'failed_paste_does_not_learn': True, 'no_tools_or_attachments': True}
    (out / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result), flush=True)
finally:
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
