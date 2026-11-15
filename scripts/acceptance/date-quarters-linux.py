#!/usr/bin/env python3
"""Check textual quarter expansion in an isolated X11 launcher and clipboard."""

import os
from datetime import datetime, timedelta, timezone
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time


# CLDR 49 Gregorian format and stand-alone names for these three languages.
NAMES = {
    'en-US': [('Q1', '1st quarter'), ('Q2', '2nd quarter'),
              ('Q3', '3rd quarter'), ('Q4', '4th quarter')],
    'fr-FR': [('T1', '1er trimestre'), ('T2', '2e trimestre'),
              ('T3', '3e trimestre'), ('T4', '4e trimestre')],
    'zh-CN': [('1季度', '第一季度'), ('2季度', '第二季度'),
              ('3季度', '第三季度'), ('4季度', '第四季度')],
}
locale = os.environ.get('ACCEPTANCE_LOCALE', 'en-US')
assert locale in NAMES, locale


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def key(value):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '80', value)
    time.sleep(.3)


def wait_for(predicate, label):
    for _ in range(120):
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)


def screenshot(name):
    if os.environ.get('EVIDENCE'):
        run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))


def candidates(before, after):
    current = before.replace(microsecond=0)
    end = after.replace(microsecond=0)
    while current <= end:
        yield current
        current += timedelta(seconds=1)


def names(moment, offset=0):
    quarter = (moment.month - 1) // 3
    return NAMES[locale][(quarter + offset) % 4]


with tempfile.TemporaryDirectory(prefix='xcast-date-quarters-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    # sys-locale on Unix considers LANGUAGE before LC_ALL; OS locale stays C.UTF-8.
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'),
               TZ='UTC', LC_ALL='C.UTF-8', LANG='C.UTF-8',
               LANGUAGE=locale if locale != 'en-US' else 'C')
    binary = str(Path(sys.argv[1]).resolve(strict=True))
    print(f'environment: TZ=UTC, LC_ALL=C.UTF-8, LANGUAGE={env["LANGUAGE"]}', flush=True)

    def start(log):
        process = subprocess.Popen([binary], env=env, stdout=log, stderr=log)
        def found():
            global window
            result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(process.pid),
                                     '--name', 'XCast'], capture_output=True, text=True)
            assert process.poll() is None, 'launcher exited'
            if result.stdout.strip():
                window = result.stdout.splitlines()[0]
                return True
            return False
        wait_for(found, 'launcher window')
        run('xdotool', 'windowfocus', '--sync', window)
        time.sleep(1)
        return process

    with (root / 'launcher.log').open('w+') as log:
        process = start(log)
        process.terminate()
        process.wait(timeout=10)
        db = data / 'xcast.sqlite'
        child = '{date format="QQQ QQQQ qqq qqqq"}'
        template = 'arg={argument name="value" default="{date format=QQQQ}"}; child={snippet name="Quarter Child" | uppercase}'
        fixtures = [
            ('child', 'Quarter Child', 'snippet', child),
            ('root', 'Fixture Root', 'snippet', template),
            ('offset', 'Fixture Offset', 'snippet', '{date offset="+3M" format="QQQ QQQQ"} / {time format="qqq qqqq" offset="+3M" | uppercase}'),
            ('literal', 'Fixture Literal', 'snippet', "{date format=\"'QQQQ' QQQQ\"}"),
            ('cancel', 'Fixture Cancel', 'snippet', '{argument name="value"} {date format="QQQQ"}'),
            ('invalid', 'Fixture Invalid', 'snippet', '{date format="QQQQQ"}'),
        ]
        with sqlite3.connect(db) as connection:
            connection.executemany('INSERT INTO entries(id,title,kind,target) VALUES(?,?,?,?)', fixtures)
        process = start(log)
        try:
            def search(value):
                key('ctrl+a')
                run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
                time.sleep(.5)

            def usage():
                with sqlite3.connect(db) as connection:
                    return connection.execute('SELECT id,launches FROM launcher_usage ORDER BY id').fetchall()

            def clipboard():
                return run('xclip', '-selection', 'clipboard', '-o')

            def set_clipboard(value):
                subprocess.run(['xclip', '-selection', 'clipboard'], input=value, text=True, check=True)

            sentinel = 'private synthetic clipboard'
            set_clipboard(sentinel)
            search('Fixture Root')
            key('Return')
            screenshot('argument-form.png')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'referenced quarter copy')
            after = datetime.now(timezone.utc)
            expected = set()
            for t in candidates(before, after):
                short, wide = names(t)
                expected.add('arg={date format=QQQQ}; child=' + f'{short} {wide} {short} {wide}'.upper())
            assert clipboard() in expected, (clipboard(), expected)
            assert usage() == [('root', 1)], usage()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('root',)).fetchone()[0] == template
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('child',)).fetchone()[0] == child
            print('PASS: all four textual widths, referenced modifier, inert argument default and saved templates', flush=True)

            set_clipboard(sentinel)
            search('Fixture Offset')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'offset quarter copy')
            after = datetime.now(timezone.utc)
            expected = set()
            for t in candidates(before, after):
                short, wide = names(t, 1)
                expected.add(f'{short} {wide} / ' + f'{short} {wide}'.upper())
            assert clipboard() in expected, (clipboard(), expected)
            print('PASS: +3M crosses quarter in both attribute orders on date and time', flush=True)

            set_clipboard(sentinel)
            search('Fixture Literal')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'literal quarter copy')
            after = datetime.now(timezone.utc)
            expected = {'QQQQ ' + names(t)[1] for t in candidates(before, after)}
            assert clipboard() in expected, (clipboard(), expected)
            print('PASS: quoted quarter letters remain literal', flush=True)

            baseline = usage()
            set_clipboard(sentinel)
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            assert clipboard() == sentinel and usage() == baseline, 'cancel'
            print('PASS: cancel preserves clipboard and usage', flush=True)
            search('Fixture Invalid')
            key('Return')
            assert clipboard() == sentinel and usage() == baseline, 'invalid quarter'
            screenshot('invalid-quarter.png')
            print('PASS: unsupported width preserves clipboard and usage', flush=True)
        except Exception:
            log.flush()
            print((root / 'launcher.log').read_text(), file=sys.stderr)
            raise
        finally:
            process.terminate()
            process.wait(timeout=10)
            log.flush()
            if os.environ.get('EVIDENCE'):
                Path(os.environ['EVIDENCE'], 'launcher.log').write_text((root / 'launcher.log').read_text())
