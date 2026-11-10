#!/usr/bin/env python3
"""Serial native private-sync controls, real 60-second retry, and opt-in persistence."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location('saas_ui_fixture', HERE / 'saas-ui-window.py')
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--scheduler-only', action='store_true',
                        help='use CLI settings and request/database observations; no native control or visual acceptance')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    assert os.environ['XCAST_SAAS_KEYCHAIN_SERVICE'].startswith('dev.xcast.acceptance.')
    assert 'XCAST_SYNC_TOKEN' not in os.environ
    upstream = os.environ['XCAST_SYNC_URL']
    db = Path(os.environ['XCAST_DATA_DIR']) / 'xcast.sqlite'
    events = []
    started = time.monotonic()

    class Proxy(BaseHTTPRequestHandler):
        offline = True

        def log_message(self, *_):
            pass

        def do_GET(self):
            self.forward()

        def do_PUT(self):
            self.forward()

        def forward(self):
            events.append({'method': self.command, 'path': self.path, 'offline': Proxy.offline,
                           'elapsedSeconds': round(time.monotonic() - started, 3)})
            if Proxy.offline:
                raw, status = b'{"error":"acceptance offline fixture"}', 503
            else:
                data = self.rfile.read(int(self.headers.get('Content-Length', '0'))) if self.command == 'PUT' else None
                request = urllib.request.Request(upstream + self.path, data=data, method=self.command,
                    headers={'Authorization': self.headers.get('Authorization', ''), 'Content-Type': 'application/json'})
                try:
                    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=10) as response:
                        raw, status = response.read(), response.status
                except urllib.error.HTTPError as error:
                    raw, status = error.read(), error.code
            self.send_response(status)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    server = ThreadingHTTPServer(('127.0.0.1', 0), Proxy)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    env = {**os.environ, 'XCAST_SYNC_URL': f'http://127.0.0.1:{server.server_port}'}
    gui = log = original_source = None
    results = {'controls': 'cli-settings' if args.scheduler_only else 'native-window'}
    with tempfile.TemporaryDirectory(prefix='xcast-private-sync-tools-') as tools:
        ui.ARTIFACTS = output
        ui.OCR, ui.INPUT = Path(tools) / 'ocr', Path(tools) / 'input'
        if not args.scheduler_only:
            ui.run(['swiftc', str(HERE / 'oauth-callback.swift'), '-o', str(ui.OCR)])
            ui.run(['swiftc', str(HERE / 'text-expansion-fixture.swift'), '-o', str(ui.INPUT)])
            ui.run([str(ui.OCR), '--check'])
        def cli(*args):
            return subprocess.check_output([str(ui.BINARY), *args], env=env, text=True)
        def launch():
            if not args.scheduler_only:
                return ui.launch(env, 'Private Sync')
            log = (output / 'scheduler.log').open('a')
            return subprocess.Popen([str(ui.BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT), log
        def visible(text, label):
            if args.scheduler_only:
                assert gui.poll() is None, 'native app exited'
            else:
                ui.visible(gui, text, label)
        def pending():
            with sqlite3.connect(db) as connection:
                return connection.execute('SELECT count(*) FROM sync_items WHERE pending=1').fetchone()[0]
        def enabled():
            with sqlite3.connect(db) as connection:
                row = connection.execute('SELECT enabled FROM sync_settings WHERE id=1').fetchone()
                return bool(row and row[0])
        def action(title):
            if args.scheduler_only:
                command = {'Sync Now': [], 'Enable Background Sync': ['enable'],
                           'Disable Background Sync': ['disable']}[title]
                result = subprocess.run([str(ui.BINARY), 'sync', *command], env=env,
                                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                assert result.returncode == (1 if title == 'Sync Now' else 0)
                return
            ui.osa('tell p to key code 40 using command down', gui)
            ui.type_ascii(title, gui)
            ui.visible(gui, title, 'action-' + title.lower().replace(' ', '-'))
            ui.key(36, gui)
        def stop():
            nonlocal gui, log
            if gui is not None:
                gui.terminate()
                try:
                    gui.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    gui.kill()
                    gui.wait()
                gui = None
            if log is not None:
                log.close()
                log = None
        try:
            if not args.scheduler_only:
                original_source = subprocess.check_output([str(ui.INPUT), 'source'], text=True).strip()
                ui.run([str(ui.INPUT), 'source', 'com.apple.keylayout.ABC'])
            cli('add-snippet', 'Native background fixture', 'Retained while offline')
            gui, log = launch()
            time.sleep(2)
            visible('Disabled', 'default-disabled')
            assert events == [], 'default-off launch contacted private sync'
            results['defaultOffWithoutNetwork'] = True
            action('Sync Now')
            visible('Sync failed', 'manual-offline-retained')
            assert pending() == 1
            count = len(events)
            action('Enable Background Sync')
            ui.wait_for(lambda: enabled() and len(events) > count, 'enabled run')
            visible('Sync failed', 'background-offline-retained')
            count = len(events)
            Proxy.offline = False
            # Wait for the actual production interval; no timer override is used.
            ui.wait_for(lambda: len(events) > count and pending() == 0, 'automatic 60-second recovery', seconds=80)
            interval = events[count]['elapsedSeconds'] - events[count - 1]['elapsedSeconds']
            assert 59 <= interval <= 80, f'unexpected retry interval: {interval}'
            results['retryIntervalSeconds'] = round(interval, 3)
            visible('Last sync succeeded', 'automatic-recovery')
            assert enabled()
            results['realIntervalOfflineRetryWithKeychain'] = True
            action('Disable Background Sync')
            visible('Disabled', 'disabled-after-recovery')
            ui.wait_for(lambda: not enabled(), 'persisted disable')
            cli('add-snippet', 'Disabled background fixture', 'Must stay local')
            count = len(events)
            deadline = time.monotonic() + 65
            while time.monotonic() < deadline:
                assert gui.poll() is None
                assert len(events) == count, 'disabled background sync made a request'
                time.sleep(.2)
            assert pending() == 1
            results['disabledAcrossFullInterval'] = True
            action('Enable Background Sync')
            ui.wait_for(lambda: pending() == 0, 're-enabled upload')
            visible('Last sync succeeded', 're-enabled-success')
            stop()
            cli('add-snippet', 'Restart background fixture', 'Sync on opted-in startup')
            count = len(events)
            gui, log = launch()
            ui.wait_for(lambda: len(events) > count and pending() == 0, 'opted-in startup sync')
            visible('Last sync succeeded', 'restart-success')
            assert enabled()
            results['enabledRestartSync'] = True
        finally:
            stop()
            if original_source:
                subprocess.run([str(ui.INPUT), 'source', original_source], capture_output=True)
            server.shutdown()
            server.server_close()
            # Only paths/methods/status flags are retained, never credential headers.
            (output / 'requests.json').write_text(json.dumps(events, indent=2) + '\n')
    (output / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
