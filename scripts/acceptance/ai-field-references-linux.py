#!/usr/bin/env python3
"""Exercise AI command previews with an isolated loopback provider and X11."""
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

binary = Path(sys.argv[1]).resolve(strict=True)
spec = importlib.util.spec_from_file_location('fixture', Path(__file__).with_name('local-ai-launcher.py'))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)
out = Path(os.environ['EVIDENCE'])
out.mkdir(parents=True, exist_ok=True)

def run(*args, **kwargs):
    return subprocess.check_output([str(a) for a in args], text=True, **kwargs).strip()

def wait(check, label):
    for _ in range(200):
        if check():
            return
        time.sleep(.1)
    raise AssertionError(label)

with tempfile.TemporaryDirectory(prefix='xcast-ai-command-') as temporary:
    root = Path(temporary)
    violations = fixture.install_network_guard(root)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, **fixture.NETWORK_ENV, XCAST_DATA_DIR=str(data),
               XCAST_LANGUAGE='en', XCAST_HOTKEY='ctrl+alt+k',
               XDG_DATA_HOME=str(root / 'xdg'), TZ='UTC', LC_ALL='C.UTF-8')
    config = Path(run(binary, 'ai-provider', 'init', env=env))
    config.write_text(json.dumps(fixture.settings('openai')))
    config.chmod(0o600)
    logpath = root / 'launcher.log'
    with logpath.open('w') as log:
        process = subprocess.Popen([binary], env=env, stdout=log, stderr=log)
        try:
            wait(lambda: fixture.window_for(process), 'launcher window')
            window = fixture.window_for(process)
            with sqlite3.connect(data / 'xcast.sqlite') as db:
                db.execute('INSERT INTO entries(id,title,kind,target) VALUES(?,?,?,?)', ('ai-child','AI Child','snippet','child {argument name="topic"} {selection}'))
            run('xdotool', 'windowfocus', '--sync', window)
            def key(value):
                run('xdotool', 'key', '--clearmodifiers', value)
                time.sleep(.4)
            def text(value):
                run('xdotool', 'type', '--clearmodifiers', '--delay', '5', value)
            def click(x,y):
                run('xdotool', 'mousemove', '--window', window, x, y, 'click', '1')
                time.sleep(.5)
            def frame(name):
                run('import', '-window', window, out / (name + '.png'))
            text('AI Commands')
            time.sleep(1)
            key('Return')
            time.sleep(1)
            frame('chat')
            print('Captured initial chat', flush=True)
            click(350,640)
            frame('command')
            click(100,365)
            text('{argument name="topic"} / {selection} / {snippet name="AI Child"} / {snippet name="AI Child" | raw}')
            click(100,540)
            frame('prepared')
            with sqlite3.connect(data / 'xcast.sqlite') as db:
                db.execute('UPDATE entries SET target=? WHERE id=?', ('changed', 'ai-child'))
            run('xdotool', 'mousemove', '--window', window, '700', '650', 'click', '--repeat', '8', '5')
            time.sleep(.5)
            frame('prepared-scrolled')
            click(70,374)
            text('alpha')
            click(70,458)
            text('selected')
            click(100,630)
            assert not fixture.requests and not (data / 'ai-conversations.json').exists()
            click(70,374)
            key('ctrl+a')
            text('beta')
            frame('invalidated')
            assert not fixture.requests and not (data / 'ai-conversations.json').exists()
            click(100,630)
            run('xdotool', 'mousemove', '--window', window, '700', '650', 'click', '--repeat', '8', '5')
            time.sleep(.5)
            frame('preview')
            print('PASS: preparation and preview made no request or history', flush=True)
            click(100,630)
            wait(lambda: len(fixture.requests) == 1, 'command send')
            prompt = '"""beta""" / """selected""" / """child beta selected""" / child beta selected'
            messages = fixture.requests[0]['body']['messages']
            assert messages[-1]['content'] == prompt, messages
            time.sleep(1)
            frame('sent')
            click(200,642)
            wait(lambda: len(fixture.requests) == 2, 'retry')
            assert fixture.requests[1]['body']['messages'][-1]['content'] == prompt
            time.sleep(1)
            click(50,365)
            text('literal {selection} and {snippet name="AI Child"}')
            key('ctrl+Return')
            wait(lambda: len(fixture.requests) == 3, 'literal chat')
            assert fixture.requests[2]['body']['messages'][-1]['content'] == 'literal {selection} and {snippet name="AI Child"}'
            print('PASS: displayed prompt sent exactly; retry retained it and ordinary chat kept braces literal', flush=True)
            time.sleep(1)
            click(350,640)
            click(100,365)
            text('{clipboard}')
            click(100,540)
            run('xdotool', 'mousemove', '--window', window, '700', '650', 'click', '--repeat', '8', '5')
            time.sleep(.5)
            frame('clipboard-prepared')
            history = (data / 'ai-conversations.json').read_bytes()
            click(100,630)
            frame('clipboard-error')
            assert len(fixture.requests) == 3 and (data / 'ai-conversations.json').read_bytes() == history
            print('PASS: unsupported clipboard preview sends no request and leaves history unchanged', flush=True)
            assert not fixture.errors and not fixture.external_connections, (fixture.errors, fixture.external_connections)
            assert not violations.exists(), 'external network attempt'
        finally:
            process.terminate()
            process.wait(timeout=10)
            log.flush()
            (out / 'launcher.log').write_text(logpath.read_text())
            (out / 'requests.json').write_text(json.dumps(fixture.requests, indent=2))
            fixture.server.shutdown()
