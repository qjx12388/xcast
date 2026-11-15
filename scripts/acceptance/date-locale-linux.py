#!/usr/bin/env python3
"""Exercise localized snippet dates in an isolated X11 launcher and clipboard."""
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

LOCALE = os.environ.get('ACCEPTANCE_LOCALE', 'en-US')
assert LOCALE in ('en-US', 'fr-FR', 'zh-CN')
FR_MONTH = ('janv.', 'févr.', 'mars', 'avr.', 'mai', 'juin', 'juil.', 'août', 'sept.', 'oct.', 'nov.', 'déc.')
FR_DAY = ('lundi', 'mardi', 'mercredi', 'jeudi', 'vendredi', 'samedi', 'dimanche')
EN_MONTH = ('Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec')
EN_DAY = ('Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday')
ZH_DAY = ('星期一', '星期二', '星期三', '星期四', '星期五', '星期六', '星期日')


def fr_date(t):
    return f'{t.day} {FR_MONTH[t.month - 1]} {t.year}'


def default_date(t):
    if LOCALE == 'fr-FR':
        return fr_date(t)
    if LOCALE == 'zh-CN':
        return f'{t.year}年{t.month}月{t.day}日'
    return f'{EN_MONTH[t.month - 1]} {t.day}, {t.year}'


def default_day(t):
    return {'en-US': EN_DAY, 'fr-FR': FR_DAY, 'zh-CN': ZH_DAY}[LOCALE][t.weekday()]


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


def candidates(before, after):
    now = before.replace(microsecond=0)
    while now <= after.replace(microsecond=0):
        yield now
        now += timedelta(seconds=1)


with tempfile.TemporaryDirectory(prefix='xcast-date-locale-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'),
               TZ='UTC', LC_ALL='C.UTF-8', LANG='C.UTF-8',
               LANGUAGE=LOCALE if LOCALE != 'en-US' else 'C')
    binary = str(Path(sys.argv[1]).resolve(strict=True))
    print(f'TZ=UTC LC_ALL=C.UTF-8 LANGUAGE={env["LANGUAGE"]}', flush=True)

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
        child = '{day locale="fr-FR" offset=+1d} {date offset=+1d locale="fr-FR"}'
        template = 'arg={argument name="value" default="{day locale=invalid}"}; child={snippet name="Locale Child" | uppercase}'
        fixtures = [
            ('child', 'Locale Child', 'snippet', child),
            ('root', 'Fixture Root', 'snippet', template),
            ('explicit', 'Fixture Explicit', 'snippet', '{date locale="fr-FR"} / {day locale="fr-FR"} / {time locale="en-US-u-hc-h23"} / {datetime locale="fr-FR"}'),
            ('offset', 'Fixture Offset', 'snippet', '{day offset=+1d locale="fr-FR"} / {date locale="fr-FR" offset=+1d} / {time offset=+1h locale="en-US-u-hc-h23"}'),
            ('custom', 'Fixture Custom', 'snippet', '{datetime format="yyyy-MM-dd HH:mm"}'),
            ('default', 'Fixture Default', 'snippet', '{date} / {day}'),
            ('cancel', 'Fixture Cancel', 'snippet', '{argument name="value"} {date locale="fr-FR"}'),
            ('unknown', 'Fixture Unknown', 'snippet', '{date locale="zz-ZZ"}'),
            ('underscore', 'Fixture Underscore', 'snippet', '{day locale="en_US"}'),
            ('conflict', 'Fixture Conflict', 'snippet', '{datetime format="yyyy" locale="fr-FR"}'),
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

            def screenshot(name):
                if os.environ.get('EVIDENCE'):
                    run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))

            sentinel = 'private synthetic clipboard'
            def check(title, expected, form=False):
                set_clipboard(sentinel)
                search(title)
                if form:
                    key('Return')
                    screenshot('argument-form.png')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, title)
                after = datetime.now(timezone.utc)
                values = {expected(t) for t in candidates(before, after)}
                assert clipboard() in values, (title, clipboard(), values)

            check('Fixture Root', lambda t: 'arg={day locale=invalid}; child=' +
                  (FR_DAY[(t + timedelta(days=1)).weekday()] + ' ' + fr_date(t + timedelta(days=1))).upper(), True)
            assert usage() == [('root', 1)], usage()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('root',)).fetchone()[0] == template
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('child',)).fetchone()[0] == child
            set_clipboard(sentinel)
            search('Fixture Root')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', '{date}')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'literal argument')
            after = datetime.now(timezone.utc)
            expected = {'arg={date}; child=' + (FR_DAY[(t + timedelta(days=1)).weekday()] + ' ' +
                        fr_date(t + timedelta(days=1))).upper() for t in candidates(before, after)}
            assert clipboard() in expected, (clipboard(), expected)
            assert usage() == [('root', 2)], usage()
            print('PASS: child modifier, inert argument default/input, saved templates', flush=True)

            check('Fixture Explicit', lambda t: fr_date(t) + ' / ' + FR_DAY[t.weekday()] + ' / ' +
                  t.strftime('%H:%M') + ' / ' + fr_date(t) + ', ' + t.strftime('%H:%M'))
            print('PASS: explicit French date/day/datetime and en-US h23 time', flush=True)
            check('Fixture Offset', lambda t: FR_DAY[(t + timedelta(days=1)).weekday()] + ' / ' +
                  fr_date(t + timedelta(days=1)) + ' / ' + (t + timedelta(hours=1)).strftime('%H:%M'))
            print('PASS: locale and relative offsets in both attribute orders', flush=True)
            check('Fixture Custom', lambda t: t.strftime('%Y-%m-%d %H:%M'))
            check('Fixture Default', lambda t: default_date(t) + ' / ' + default_day(t))
            print('PASS: custom datetime and captured-locale default date/day', flush=True)

            baseline = usage()
            set_clipboard(sentinel)
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            assert clipboard() == sentinel and usage() == baseline, 'cancel'
            for title in ('Fixture Unknown', 'Fixture Underscore', 'Fixture Conflict'):
                search(title)
                key('Return')
                assert clipboard() == sentinel and usage() == baseline, title
            screenshot('invalid-locale.png')
            print('PASS: cancellation and invalid/conflicting locales preserve clipboard and usage', flush=True)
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
