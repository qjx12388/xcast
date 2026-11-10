#!/usr/bin/env python3
"""Serial native E2EE enable/import and session controls; disposable identities only."""
import argparse
import base64
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location('saas_ui', HERE / 'saas-ui-window.py')
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--enable-only', action='store_true')
    args = parser.parse_args()
    assert os.environ['XCAST_SAAS_KEYCHAIN_SERVICE'].startswith('dev.xcast.acceptance.')
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    recovery = None if args.enable_only else sys.stdin.readline().strip()
    gui = log = original_source = None
    results = {'controls': 'native-window'}
    with tempfile.TemporaryDirectory(prefix='xcast-security-tools-') as temp:
        ui.ARTIFACTS = output
        ui.OCR, ui.INPUT = Path(temp) / 'ocr', Path(temp) / 'input'
        ui.run(['swiftc', str(HERE / 'oauth-callback.swift'), '-o', str(ui.OCR)])
        ui.run(['swiftc', str(HERE / 'text-expansion-fixture.swift'), '-o', str(ui.INPUT)])
        ui.run([str(ui.OCR), '--check'])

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

        def action(title):
            ui.osa('tell p to key code 40 using command down', gui)
            ui.type_ascii(title, gui)
            ui.visible(gui, title, 'action-' + title.lower().replace(' ', '-').replace('…', ''))
            ui.key(36, gui)

        def visible(text, label):
            ui.visible(gui, text, label)

        def sessions():
            return json.loads(subprocess.check_output([str(ui.BINARY), 'sessions', 'list'], text=True))

        def revoked_state(predicate, label):
            ui.wait_for(lambda: predicate(sessions()), label)
            expected = sum(s['revoked_at'] is not None for s in sessions())
            def settled():
                text = ui.normalize_ocr(ui.read_screen(gui, label))
                return ('revoke session' not in text and 'revoke all other sessions' not in text
                        and text.count('revoked') == expected)
            ui.wait_for(settled, label + ' native rows')

        try:
            original_source = subprocess.check_output([str(ui.INPUT), 'source'], text=True).strip()
            ui.run([str(ui.INPUT), 'source', 'com.apple.keylayout.ABC'])
            gui, log = ui.launch(os.environ.copy(), 'Private Sync')
            visible('Private Sync', 'private-sync')
            action('Encryption Settings')
            visible('Private Sync Encryption', 'encryption-settings')
            if args.enable_only:
                action('Enable E2EE')
                visible('Enable E2EE permanently', 'enable-confirmation')
                action('Enable E2EE')
                visible('Last sync succeeded', 'enabled-success')
                action('Encryption Settings')
                visible('Locally verified key ID', 'enabled-key-id')
                results['nativeEnableAndVerifiedKey'] = True
            else:
                assert recovery and len(base64.b64decode(recovery, validate=True)) == 32
                action('Import Recovery Key')
                visible('Recovery Key', 'import-form')
                ui.run([str(ui.INPUT), 'click-window', str(gui.pid), '320', '70'], stdout=subprocess.DEVNULL)
                time.sleep(.35)
                # Feed the secret through stdin; never expose it in argv, logs or the clipboard.
                script = f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
tell p to keystroke "{recovery}"
end tell'''
                result = subprocess.run(['osascript', '-'], input=script, text=True, capture_output=True)
                assert result.returncode == 0, 'secret input failed'
                script = recovery = None
                time.sleep(.35)
                visible('Recovery Key', 'masked-recovery-key')
                action('Import and Sync')
                visible('Last sync succeeded', 'import-sync-success')
                action('Encryption Settings')
                visible('Locally verified key ID', 'imported-key-id')
                results['nativeMaskedImportAndSync'] = True
                stop()
                gui, log = ui.launch(os.environ.copy(), 'Device Sessions')
                visible('This device', 'sessions-current')
                action('Rename This Device')
                visible('Device Name', 'rename-form')
                ui.form(gui, ['Native acceptance Mac'])
                visible('Native acceptance Mac', 'renamed-session')
                action('Refresh Sessions')
                visible('Native acceptance Mac', 'refreshed-session')
                results['nativeRenameAndRefresh'] = True
                # The parent creates a fresh, separately named login last, so it sorts first.
                victim_id = sessions()[0]['id']
                ui.key(126, gui)
                action('Revoke Session')
                revoked_state(lambda rows: any(s['id'] == victim_id and s['revoked_at'] for s in rows),
                              'revoked-session')
                results['nativeRevokeSession'] = True
                action('Revoke All Other Sessions')
                revoked_state(lambda rows: all(s['current'] or s['revoked_at'] for s in rows),
                              'revoked-others')
                results['nativeRevokeOthers'] = True
                # Select the current login using the same ordered API model as the native list.
                index = next(i for i, s in enumerate(sessions()) if s['current'])
                for _ in range(index):
                    ui.key(125, gui)
                action('Log out This Device')
                visible('Email', 'logged-out')
                results['nativeLogout'] = True
        finally:
            stop()
            if original_source:
                subprocess.run([str(ui.INPUT), 'source', original_source], capture_output=True)
            recovery = None
    (output / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
