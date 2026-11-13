#!/usr/bin/env python3
"""Verify isolated launcher shortcuts using only the test processes' windows."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
APP = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'


def osa(body):
    return subprocess.check_output(['osascript', '-e', 'tell application "System Events"\n' + body + '\nend tell'], text=True).strip()


def wait(predicate, label, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.2)
    raise AssertionError(label)


def front_pid():
    return int(osa('unix id of first application process whose frontmost is true'))


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    if True:
        root = Path(tempfile.mkdtemp(prefix='xcast-hotkey-acceptance-'))
        print(f'Private evidence directory: {root}', flush=True)
        ax = root / 'ax'
        subprocess.run(['swiftc', str(ROOT / 'scripts/acceptance/native-ax.swift'), '-o', str(ax)], check=True)
        subprocess.run([str(ax), '--check'], check=True)
        fixture_source = root / 'occupy.swift'
        fixture_bundle = root / 'Fixture.app' / 'Contents'
        (fixture_bundle / 'MacOS').mkdir(parents=True)
        (fixture_bundle / 'Info.plist').write_text('''<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleExecutable</key><string>fixture</string><key>CFBundleIdentifier</key><string>local.xcast.shortcut-fixture</string><key>CFBundleName</key><string>XCast Shortcut Fixture</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>''')
        fixture = fixture_bundle / 'MacOS' / 'fixture'
        fixture_source.write_text("""import AppKit
import Carbon
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 300, y: 300, width: 320, height: 160), styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.title = "XCast Shortcut Test Fixture"
window.makeKeyAndOrderFront(nil)
var ref: EventHotKeyRef?
if CommandLine.arguments.contains("--occupy") {
    let id = EventHotKeyID(signature: 0x58434153, id: 1)
    let status = RegisterEventHotKey(40, UInt32(cmdKey | shiftKey), id, GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &ref)
    print(status); fflush(stdout)
    if status != noErr { exit(1) }
}
app.activate(ignoringOtherApps: true)
app.run()
""")
        subprocess.run(['swiftc', str(fixture_source), '-o', str(fixture)], check=True)
        processes = []

        def start(data):
            env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_AI_AVAILABLE='0')
            subprocess.run([str(APP), 'launcher-shortcut', 'Command+Shift+K'], env=env, check=True)
            log = open(root / f'{data.name}.log', 'w', opener=lambda path, flags: os.open(path, flags, 0o600))
            p = subprocess.Popen([str(APP)], env=env, stdout=log, stderr=subprocess.STDOUT)
            log.close()
            processes.append(p)
            wait(lambda: p.poll() is not None or any(row.get('role') == 'AXWindow' for row in tree(p)), 'test AX window missing')
            if p.poll() is not None:
                raise AssertionError('test process exited')
            osa(f'set frontmost of first application process whose unix id is {p.pid} to true')
            wait(lambda: front_pid() == p.pid, 'test window did not activate')
            return p

        def tree(p):
            try:
                return json.loads(subprocess.check_output([str(ax), str(p.pid)], text=True, stderr=subprocess.DEVNULL))
            except (subprocess.CalledProcessError, ValueError):
                return []

        def hide(p):
            osa(f'set visible of first application process whose unix id is {p.pid} to false')
            wait(lambda: front_pid() != p.pid, 'test window did not hide')

        def trigger(p, expression, label):
            hide(p)
            osa(f'set frontmost of first application process whose unix id is {background.pid} to true')
            wait(lambda: front_pid() == background.pid, 'test fixture did not activate')
            osa(expression)
            wait(lambda: front_pid() == p.pid, label)
            wait(lambda: any(row.get('role') == 'FocusedWindow' for row in tree(p)), label + ' focused window')

        try:
            background = subprocess.Popen([str(fixture)])
            processes.append(background)
            wait(lambda: bool(osa(f'exists first application process whose unix id is {background.pid}') == 'true'), 'test fixture missing')
            osa(f'set frontmost of first application process whose unix id is {background.pid} to true')
            wait(lambda: front_pid() == background.pid, 'test fixture did not activate')
            if '--collision-only' not in sys.argv:
                first = start(root / 'first')
                trigger(first, 'key code 40 using {command down, shift down}', 'configured shortcut')
                print('PASS configured shortcut', flush=True)
                stop(first)
                first = start(root / 'first')
                trigger(first, 'key code 40 using {command down, shift down}', 'shortcut after restart')
                print('PASS shortcut after restart', flush=True)
                stop(first)
            occupier = subprocess.Popen([str(fixture), '--occupy'], stdout=subprocess.PIPE, text=True)
            processes.append(occupier)
            if occupier.stdout.readline().strip() != '0':
                raise AssertionError('could not exclusively occupy shortcut')
            second = start(root / 'second')
            if occupier.poll() is not None:
                raise AssertionError('shortcut occupier exited early')
            warning = 'Configured shortcut could not be registered; using Alt+Space'
            warning_seen = warning in json.dumps(tree(second), ensure_ascii=False)
            print(f'conflict warning visible: {warning_seen}', flush=True)
            trigger(second, 'key code 49 using option down', 'fallback Alt+Space')
            if not warning_seen:
                raise AssertionError('fallback worked but conflict warning not visible')
            print('PASS conflict warning and fallback', flush=True)
        finally:
            for process in reversed(processes):
                stop(process)


if __name__ == '__main__':
    main()
