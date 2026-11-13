#!/usr/bin/env python3
"""Real Sparkle acceptance, using only owned copies and an isolated loopback feed."""
import argparse
import contextlib
import functools
import http.server
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import threading
import time
from urllib.parse import urlsplit
import uuid

HERE = Path(__file__).parent
ROOT = HERE.parent.parent
spec = importlib.util.spec_from_file_location('ui', HERE / 'saas-ui-window.py')
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle', required=True, type=Path)
    parser.add_argument('--key-file', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    bundle = args.bundle.resolve()
    config = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
    url = urlsplit(config['SUFeedURL'])
    assert url.scheme == 'http' and url.hostname == '127.0.0.1' and url.path == '/appcast.xml'
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    ui.ARTIFACTS = out
    results = {}
    with tempfile.TemporaryDirectory(prefix='xcast-update-', dir='/tmp') as temp, contextlib.ExitStack() as cleanup:
        work = Path(temp)
        ui.OCR, ui.INPUT = work / 'ocr', work / 'input'
        ax = work / 'ax'
        for source, target in [('oauth-callback.swift', ui.OCR), ('text-expansion-fixture.swift', ui.INPUT), ('native-ax.swift', ax)]:
            ui.run(['swiftc', str(HERE / source), '-o', str(target)])
        ui.run([str(ui.OCR), '--check'])
        original_source = subprocess.check_output([str(ui.INPUT), 'source'], text=True).strip()
        identifier = 'dev.xcast.acceptance.updates.' + uuid.uuid4().hex
        app = work / 'installed/XCast.app'
        newer = work / 'new/XCast.app'
        feed = work / 'feed'
        feed.mkdir()
        for target, version in [(app, '1'), (newer, '2')]:
            target.parent.mkdir()
            ui.run(['ditto', str(bundle), str(target)])
            path = target / 'Contents/Info.plist'
            data = plistlib.loads(path.read_bytes())
            data.update(CFBundleIdentifier=identifier, CFBundleVersion=version, CFBundleShortVersionString='0.1.' + version)
            path.write_bytes(plistlib.dumps(data))
            ui.run(['codesign', '--force', '--sign', '-', '--timestamp=none', str(target)])
        archive = feed / 'XCast-2.zip'
        ui.run(['ditto', '-c', '-k', '--keepParent', str(newer), str(archive)])
        sparkle_dir = Path(subprocess.check_output([str(ROOT / 'scripts/sparkle.sh')], text=True).strip())
        cleanup.callback(shutil.rmtree, sparkle_dir)
        sparkle = sparkle_dir / 'bin'
        ui.run([str(sparkle / 'generate_appcast'), '--ed-key-file', str(args.key_file.resolve()),
                '--download-url-prefix', f'http://127.0.0.1:{url.port}/', str(feed)])
        appcast = feed / 'appcast.xml'
        signed_feed = appcast.read_bytes()
        env = os.environ.copy()
        env['XCAST_DATA_DIR'] = str(work / 'data')
        env['XCAST_SAAS_KEYCHAIN_SERVICE'] = identifier
        ui.BINARY = app / 'Contents/MacOS/xcast-desktop'
        ui.run([str(ui.BINARY), 'add-note', 'Update preservation fixture', 'Keep this local note'], env=env)
        class Handler(http.server.SimpleHTTPRequestHandler):
            unavailable = False

            def do_GET(self):
                if self.unavailable:
                    self.send_error(503, 'Acceptance fixture unavailable')
                else:
                    super().do_GET()

        server = http.server.ThreadingHTTPServer(('127.0.0.1', url.port), functools.partial(Handler, directory=str(feed)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        gui = log = None

        def snapshot(label):
            rows = json.loads(subprocess.check_output([str(ax), str(gui.pid)], text=True))
            (out / (label + '-ax.json')).write_text(json.dumps(rows, indent=2))
            ui.read_screen(gui, label)
            return ' '.join(str(row.get(key, '')) for row in rows for key in ('title', 'value', 'label'))

        def press(label):
            ui.run([str(ax), str(gui.pid), 'press', label])
            time.sleep(.4)

        def stop():
            nonlocal gui, log
            if gui and gui.poll() is None:
                gui.terminate()
                gui.wait(timeout=10)
            if log:
                log.close()
            gui = log = None

        def check():
            nonlocal gui, log
            gui, log = ui.launch(env, 'Automatic Updates')
            press('Check for Updates')
            time.sleep(1.5)

        try:
            ui.run([str(ui.INPUT), 'source', 'com.apple.keylayout.ABC'])
            Handler.unavailable = True
            check()
            assert 'error' in snapshot('feed-unavailable').lower()
            results['unavailableFeedDoesNotInstall'] = True
            stop()
            Handler.unavailable = False
            appcast.write_bytes(signed_feed.replace(b'<title>XCast</title>', b'<title>Altered</title>'))
            check()
            text = snapshot('altered-feed')
            assert 'error' in text.lower() and 'Install Update' not in text
            assert plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleVersion'] == '1'
            results['alteredFeedRejected'] = True
            stop()
            appcast.write_bytes(signed_feed)
            with archive.open('r+b') as file:
                file.seek(100)
                old = file.read(1)
                file.seek(100)
                file.write(bytes([old[0] ^ 1]))
            check()
            press('Install Update')
            time.sleep(3)
            text = snapshot('altered-archive')
            assert 'error' in text.lower() and 'Install and Relaunch' not in text
            assert plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleVersion'] == '1'
            results['alteredArchiveRejected'] = True
            stop()
            with archive.open('r+b') as file:
                file.seek(100)
                file.write(old)
            # The same app/feed recovers after both failures.
            check()
            press('Install Update')
            ui.wait_for(lambda: 'Install and Relaunch' in subprocess.check_output([str(ax), str(gui.pid)], text=True), 'ready to install')
            snapshot('ready-to-install')
            # AX can lose its reply when the target process exits during this action.
            subprocess.run([str(ax), str(gui.pid), 'press', 'Install and Relaunch'])
            ui.wait_for(lambda: plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleVersion'] == '2', 'installed build 2')
            ui.wait_for(lambda: gui.poll() is not None, 'old process exit')
            time.sleep(2)
            def owned_pids():
                processes = subprocess.check_output(['ps', '-axo', 'pid=,comm='], text=True)
                executable = str(app.resolve() / 'Contents/MacOS/xcast-desktop')
                return [int(line.strip().split(None, 1)[0]) for line in processes.splitlines()
                        if len(line.strip().split(None, 1)) == 2
                        and line.strip().split(None, 1)[1] in (executable, executable.replace('/private/tmp/', '/tmp/', 1))]
            pids = owned_pids()
            assert pids and gui.pid not in pids, 'replacement process did not relaunch'
            (out / 'relaunched-ax.json').write_bytes(subprocess.check_output([str(ax), str(pids[0])]))
            results['signedInstallAndRelaunch'] = True
            for pid in pids:
                os.kill(int(pid), 15)
            ui.wait_for(lambda: 'Update preservation fixture' in subprocess.check_output([str(ui.BINARY), 'list'], env=env, text=True), 'preserved local note')
            results['localDataPreserved'] = True
            stop()
            # Confirm native opt-in survives a restart, then disable it again.
            gui, log = ui.launch(env, 'Automatic Updates')
            press('Enable Automatic Updates')
            stop()
            gui, log = ui.launch(env, 'Automatic Updates')
            assert 'Disable Automatic Updates' in snapshot('automatic-preference-restored')
            press('Disable Automatic Updates')
            stop()
            results['automaticPreferencePersists'] = True
            (out / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
        finally:
            stop()
            processes = subprocess.check_output(['ps', '-axo', 'pid=,comm='], text=True)
            for line in processes.splitlines():
                parts = line.strip().split(None, 1)
                if len(parts) == 2 and parts[1].endswith('/Contents/MacOS/xcast-desktop') and str(work.name) in parts[1]:
                    try:
                        os.kill(int(parts[0]), 15)
                    except ProcessLookupError:
                        pass
            server.shutdown()
            server.server_close()
            ui.run([str(ui.INPUT), 'source', original_source])
            subprocess.run(['defaults', 'delete', identifier], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print(json.dumps(results))


if __name__ == '__main__':
    main()
