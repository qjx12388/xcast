#!/usr/bin/env python3
"""Regression: an occluded upgrade must publish completion without a paint frame."""
from pathlib import Path
import json
import plistlib
import select
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
SOURCE = ROOT / 'scripts/acceptance/docker-volume-management.py'
SWIFT = r'''
import AppKit
import ApplicationServices

guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]) else {
    fputs("Expected XCast PID\n", stderr); exit(2)
}
let target = AXUIElementCreateApplication(pid)
var rawWindows: CFTypeRef?
let result = AXUIElementCopyAttributeValue(target, kAXWindowsAttribute as CFString, &rawWindows)
guard result == .success, let windows = rawWindows as? [AXUIElement], let targetWindow = windows.first else {
    fputs("Cannot read XCast AX windows: \(result.rawValue)\n", stderr); exit(1)
}
var rawPosition: CFTypeRef?
var rawSize: CFTypeRef?
let positionResult = AXUIElementCopyAttributeValue(targetWindow, kAXPositionAttribute as CFString, &rawPosition)
let sizeResult = AXUIElementCopyAttributeValue(targetWindow, kAXSizeAttribute as CFString, &rawSize)
guard positionResult == .success, sizeResult == .success,
      let position = rawPosition, CFGetTypeID(position) == AXValueGetTypeID(),
      let size = rawSize, CFGetTypeID(size) == AXValueGetTypeID(),
      let primary = NSScreen.screens.first else {
    fputs("Cannot read XCast AX frame: position=\(positionResult.rawValue) size=\(sizeResult.rawValue)\n", stderr); exit(1)
}
var point = CGPoint.zero
var dimensions = CGSize.zero
guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
      AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
      dimensions.width > 0, dimensions.height > 0 else {
    fputs("Invalid XCast AX frame\n", stderr); exit(1)
}
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let frame = NSRect(x: point.x, y: primary.frame.maxY - point.y - dimensions.height,
                   width: dimensions.width, height: dimensions.height)
let cover = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
cover.backgroundColor = .windowBackgroundColor
cover.setFrame(frame, display: true)
cover.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
DispatchQueue.main.async {
    print("READY")
    fflush(stdout)
}
app.run()
'''
work = Path(tempfile.mkdtemp(prefix='xcast-background-probe-'))
editor = None


def replace_once(source, old, new):
    count = source.count(old)
    assert count == 1, f'expected exactly one source marker, found {count}: {old!r}'
    return source.replace(old, new, 1)


def run_osa(script):
    result = subprocess.run(['osascript', '-e', script], capture_output=True, text=True, timeout=10)
    if result.returncode:
        raise RuntimeError(f'osascript failed ({result.returncode}): {result.stderr.strip()}')
    return result.stdout.strip()


def background_xcast(gui):
    """Cover the specified XCast window with our own AppKit window."""
    global editor
    app = work / 'XCast Diagnostic Editor.app'
    macos = app / 'Contents/MacOS'
    macos.mkdir(parents=True)
    binary = macos / 'editor'
    with (app / 'Contents/Info.plist').open('wb') as stream:
        plistlib.dump({'CFBundleExecutable': 'editor', 'CFBundleIdentifier': 'local.xcast.diagnostic-editor',
                       'CFBundleName': 'XCast Diagnostic Editor', 'CFBundlePackageType': 'APPL'}, stream)
    swift_file = work / 'cover.swift'
    swift_file.write_text(SWIFT)
    subprocess.run(['swiftc', str(swift_file), '-o', str(binary)], check=True, timeout=120)
    editor = subprocess.Popen([str(binary), str(gui.pid)], stdout=subprocess.PIPE, text=True)
    assert editor.stdout is not None
    if not select.select([editor.stdout], [], [], 15)[0]:
        raise TimeoutError('diagnostic cover did not report READY')
    ready = editor.stdout.readline().strip()
    if ready != 'READY':
        raise RuntimeError(f'diagnostic cover failed before READY: {ready!r}, exit={editor.poll()}')
    print(f'DIAGNOSTIC editor active over XCast; work={work}', flush=True)


def restore_xcast(gui):
    script = ('tell application "System Events"\n'
              f'set p to first application process whose unix id is {gui.pid}\n'
              'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell')
    run_osa(script)
    ax = namespace['artifacts'] / 'ax'
    # Two ticks catch a semantics refresh accidentally erasing painted geometry.
    for _ in range(2):
        time.sleep(.5)
        rows = json.loads(subprocess.check_output([str(ax), str(gui.pid)], text=True))
        field = next(row for row in rows if row.get('id') == 'input')
        assert field['frame'][2] > 0 and field['frame'][3] > 0, field
        subprocess.run([str(ax), str(gui.pid), 'hit', 'input'], check=True, timeout=5)
    namespace['checks'].append('occluded completion published; restored input retains geometry and hit target')
    print('DIAGNOSTIC XCast restored with input geometry and hit target intact', flush=True)


try:
    source = SOURCE.read_text()
    source = replace_once(source,
        "        started = time.monotonic()\n        key(36)\n        def slow_upgrade_finished():",
        "        started = time.monotonic()\n        key(36)\n        background_xcast(gui)\n        def slow_upgrade_finished():")
    source = replace_once(source,
        "            return connected\n        slow_upgrade_finished.last = 0",
        "            if fixture_catalog_ready():\n                if not hasattr(slow_upgrade_finished, 'ready_at'):\n                    slow_upgrade_finished.ready_at = time.monotonic()\n                if time.monotonic() - slow_upgrade_finished.ready_at > 10 and not connected:\n                    raise RuntimeError('occluded upgrade AX status stale for 10s after authenticated readiness')\n            if connected:\n                restore_xcast(gui)\n            return connected\n        slow_upgrade_finished.last = 0")
    namespace = {'__name__': '__main__', '__file__': str(SOURCE),
                 'background_xcast': background_xcast, 'restore_xcast': restore_xcast}
    exec(compile(source, str(SOURCE), 'exec'), namespace)
finally:
    if editor is not None and editor.poll() is None:
        editor.terminate()
        try:
            editor.wait(timeout=5)
        except subprocess.TimeoutExpired:
            editor.kill()
            editor.wait(timeout=5)
    shutil.rmtree(work, ignore_errors=True)
