#!/usr/bin/env python3
"""GUI acceptance for PNG, multiple files, and application exclusions on macOS.

Runs only with a logged-in desktop and Accessibility permission. The complete
pasteboard is held in memory, restored in finally, and compared byte-for-byte.
Private durable backups remain after failures. A matching unique payload and
single change reduce ambiguity but cannot rule out another process writing
identical content; NSPasteboard also has no atomic compare-and-write operation.
"""
import base64
import binascii
import json
import os
from pathlib import Path
import plistlib
import secrets
import shutil
import sqlite3
import struct
import subprocess
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get(
    "XCAST_ACCEPTANCE_BINARY",
    ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop",
)).resolve()
BUNDLE_ID = "dev.xcast.clipboard-acceptance"
BOARD = r'''
ObjC.import('AppKit'); ObjC.import('Foundation');
function run() {
 const data=$.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
 const req=JSON.parse(ObjC.unwrap($.NSString.alloc.initWithDataEncoding(data,$.NSUTF8StringEncoding)));
 const b=$.NSPasteboard.generalPasteboard;
 const count=()=>Number(ObjC.unwrap(b.changeCount));
 if(req.op==='count') return JSON.stringify({count:count()});
 const capture=()=>{const out=[], items=b.pasteboardItems;
  for(let i=0;items && i<items.count;i++){const item=items.objectAtIndex(i), types=item.types, row=[];
   for(let j=0;j<types.count;j++){const t=types.objectAtIndex(j),d=item.dataForType(t);
    if(!d) throw Error('cannot preserve pasteboard type');
    row.push([ObjC.unwrap(t),ObjC.unwrap(d.base64EncodedStringWithOptions(0))]);} out.push(row);} return out;};
 if(req.op==='read') {const before=count(), items=capture(); if(before!==count()) throw Error('pasteboard changed during read'); return JSON.stringify({count:before,items});}
 if(count()!==req.expected) throw Error('pasteboard changed outside acceptance test');
 const items=$.NSMutableArray.alloc.init;
 for(const row of req.items){const item=$.NSPasteboardItem.alloc.init; for(const [type,value] of row){
  const d=$.NSData.alloc.initWithBase64EncodedStringOptions($(value),0);
  if(!d || !item.setDataForType(d,$(type))) throw Error('cannot prepare pasteboard item');} items.addObject(item);}
 if(count()!==req.expected) throw Error('pasteboard changed before write');
 b.clearContents;
 // A clear is one ownership change. A second change means another writer
 // intervened; do not publish our test data over its newer clipboard.
 if(count()!==req.expected+1) throw Error('pasteboard changed after clear; refusing to write');
 if(items.count && !b.writeObjects(items)) throw Error('cannot write pasteboard');
 if(count()!==req.expected+1) throw Error('pasteboard changed during write');
 return JSON.stringify({count:count()});
}'''


def board(request):
    result = subprocess.run(["osascript", "-l", "JavaScript", "-e", BOARD], input=json.dumps(request),
                            text=True, capture_output=True, check=True)
    return json.loads(result.stdout)


def wait_for(predicate, message, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(message)


def keys(script):
    subprocess.run(["osascript", "-e", 'tell application "System Events"\n' + script + '\nend tell'],
                   check=True, stdout=subprocess.DEVNULL)


def activate(pid):
    keys(f'set frontmost of (first application process whose unix id is {pid}) to true\ndelay 0.4')


def front_pid():
    output = subprocess.check_output(
        [
            'osascript', '-l', 'JavaScript', '-e',
            'ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.frontmostApplication; app ? String(app.processIdentifier) : ""',
        ],
        text=True,
    ).strip()
    return int(output) if output.isdigit() else -1


def write_test(items, owned_count):
    return board({"op": "write", "expected": owned_count, "items": items})["count"]


def encoded(value):
    return base64.b64encode(value.encode()).decode()


def unique_png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", binascii.crc32(kind + data) & 0xffffffff)
    header = struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)
    pixels = b'\x00' + secrets.token_bytes(4)
    marker = b'XCastAcceptance\x00' + secrets.token_hex(16).encode()
    value = (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'tEXt', marker)
             + chunk(b'IDAT', zlib.compress(pixels)) + chunk(b'IEND', b''))
    return base64.b64encode(value).decode()


def adopt_paste_count(previous, fixture, current, expected_items, optional_type=None):
    """Adopt only one change with matching snapshots and known test data."""
    expected = previous + 1
    actual = fixture.get('items')
    def known_items():
        if not isinstance(actual, list) or len(actual) != len(expected_items):
            return False
        for row, expected_row in zip(actual, expected_items):
            if not isinstance(row, list) or any(pair not in expected_row for pair in row):
                return False
            if len(row) != len({pair[0] for pair in row}):
                return False
            if any(pair not in row for pair in expected_row if pair[0] != optional_type):
                return False
        return True
    if (fixture.get('count') != expected or fixture.get('countAfter') != expected
            or not known_items() or current.get('count') != expected
            or current.get('items') != actual):
        raise RuntimeError('clipboard changed unexpectedly during paste; current clipboard retained')
    return expected


def durable_backup(snapshot):
    directory = Path(tempfile.mkdtemp(prefix="xcast-pasteboard-backup-", dir="/tmp"))
    os.chmod(directory, 0o700)
    temporary = directory / ".backup.tmp"
    destination = directory / "pasteboard.json"
    descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(descriptor, "w") as output:
            json.dump(snapshot, output, separators=(",", ":"))
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, destination)
        directory_fd = os.open(directory, os.O_RDONLY)
        try:
            os.fsync(directory_fd)
        finally:
            os.close(directory_fd)
    except BaseException:
        # Never proceed to a clipboard write after an incomplete backup.
        raise RuntimeError(f"clipboard backup could not be made durable; inspect {directory}") from None
    return directory


def log_event(directory, message):
    descriptor = os.open(directory / "events.log", os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    with os.fdopen(descriptor, "a") as output:
        output.write(message + "\n")
        output.flush()
        os.fsync(output.fileno())


def check_unlocked_session():
    # Reuse the acceptance suite's CGSession check, without requiring that
    # native-ax itself have the same Accessibility identity as osascript.
    with tempfile.TemporaryDirectory(prefix="xcast-session-check-", dir="/tmp") as directory:
        helper = Path(directory) / "native-ax"
        subprocess.run(["swiftc", str(Path(__file__).with_name("native-ax.swift")), "-o", str(helper)],
                       check=True, capture_output=True, text=True)
        result = subprocess.run([str(helper), "--check"], capture_output=True, text=True)
        if "screenLocked=true" in result.stdout:
            raise RuntimeError("macOS session is locked; unlock the screen before clipboard acceptance")
        if "screenLocked=false" not in result.stdout:
            raise RuntimeError("could not determine macOS screen lock status before clipboard acceptance")


def check_accessibility():
    # Query an AX attribute through the same automation route used below.
    # `UI elements enabled` alone does not establish that this caller is trusted.
    # Resolve the frontmost PID via AppKit NSWorkspace so LSUIElement accessory apps work.
    pid = front_pid()
    if pid <= 0:
        raise RuntimeError(
            "Accessibility/Automation preflight failed before reading or changing the clipboard; "
            "NSWorkspace reported no frontmost application"
        )
    result = subprocess.run(
        ["osascript", "-e", f'tell application "System Events" to get value of attribute "AXRole" of (first application process whose unix id is {pid})'],
        text=True, capture_output=True,
    )
    if result.returncode:
        detail = result.stderr.strip() or "unknown System Events error"
        raise RuntimeError(
            "Accessibility/Automation preflight failed before reading or changing the clipboard; "
            f"System Events could not inspect the frontmost application (pid {pid}): {detail}"
        )


def main():
    check_unlocked_session()
    check_accessibility()
    with tempfile.TemporaryDirectory(prefix="xcast-clipboard-formats-", dir="/tmp") as directory:
        root = Path(directory).resolve()
        app = root / "Fixture.app/Contents"
        (app / "MacOS").mkdir(parents=True)
        with (app / "Info.plist").open("wb") as out:
            plistlib.dump({"CFBundleIdentifier": BUNDLE_ID, "CFBundleExecutable": "fixture",
                           "CFBundleName": "Clipboard Acceptance", "CFBundlePackageType": "APPL"}, out)
        subprocess.run(["swiftc", str(Path(__file__).with_name("clipboard-formats-fixture.swift")),
                        "-o", str(app / "MacOS/fixture")], check=True)
        ax = root / 'native-ax'
        subprocess.run(['swiftc', str(Path(__file__).with_name('native-ax.swift')), '-o', str(ax)], check=True)
        env = {**os.environ, "XCAST_DATA_DIR": str(root / "data")}
        subprocess.run([str(BINARY), "list"], env=env, check=True, stdout=subprocess.DEVNULL)
        db = sqlite3.connect(root / "data/xcast.sqlite", timeout=10)
        settings = {"enabled": True, "max_age_days": 30, "max_count": 500, "excluded_apps": []}
        def configure():
            db.execute("INSERT OR REPLACE INTO clipboard_settings VALUES(1, ?)", (json.dumps(settings),))
            db.commit()
        configure()
        backup = board({"op": "read"})
        backup_dir = durable_backup(backup)
        log_event(backup_dir, f"backup count={backup['count']}")
        print(f"Private pasteboard backup: {backup_dir}", flush=True)
        owned_count = backup["count"]
        attempted_write = False
        completed = False
        gui = fixture = None
        try:
            result = backup_dir / "result.json"
            fixture = subprocess.Popen([str(app / "MacOS/fixture"), str(result)])
            time.sleep(1)
            log_fd = os.open(backup_dir / 'xcast.log', os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(log_fd, 'w') as log:
                gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT)
            def has_ax_id(identifier):
                result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
                if result.returncode:
                    return False
                return any(row.get('id') == identifier for row in json.loads(result.stdout))
            time.sleep(2)
            keys('key code 53')
            activate(fixture.pid)
            # Prove that the watcher is active and attributes the source to
            # this fixture before asserting that its exclusion suppresses data.
            baseline = "XCAST_CLIPBOARD_BASELINE_" + secrets.token_hex(16)
            attempted_write = True
            owned_count = write_test([[['public.utf8-plain-text', encoded(baseline)]]], owned_count)
            log_event(backup_dir, f"baseline fixture write count={owned_count}")
            wait_for(lambda: db.execute("SELECT 1 FROM clipboard_history WHERE text=? AND source_app=?", (baseline, BUNDLE_ID)).fetchone(),
                     "watcher did not capture or attribute baseline fixture")
            settings["excluded_apps"] = [BUNDLE_ID]
            configure()
            marker = "XCAST_EXCLUDED_CLIPBOARD_TEST"
            owned_count = write_test([[['public.utf8-plain-text', encoded(marker)]]], owned_count)
            log_event(backup_dir, f"excluded fixture write count={owned_count}")
            time.sleep(2)
            assert not db.execute("SELECT 1 FROM clipboard_history WHERE text=?", (marker,)).fetchone(), "excluded app was captured"
            settings["excluded_apps"] = []
            configure()
            paths = [root / "first file.txt", root / "second 中文.txt"]
            for path in paths:
                path.write_text("fixture")
            png = unique_png()
            cases = [([[['public.png', png]]], lambda payload: payload[1] == png,
                      lambda value: value.get('png') == png,
                      [[['public.png', png], ['public.utf8-plain-text', '']]]),
                     ([[['public.file-url', encoded(p.as_uri())], ['dev.xcast.file-url', encoded(p.as_uri())]] for p in paths],
                      lambda payload: payload[0] == [str(p) for p in paths],
                      lambda value: value.get('urls') == [p.as_uri() for p in paths],
                      [[['public.file-url', encoded(p.as_uri())], ['dev.xcast.file-url', encoded(p.as_uri())]] for p in paths])]
            for index, (items, captured, pasted, expected_items) in enumerate(cases):
                db.execute("DELETE FROM clipboard_history"); db.commit()
                activate(fixture.pid)
                owned_count = write_test(items, owned_count)
                log_event(backup_dir, f"fixture write case={index} count={owned_count}")
                written = board({"op": "read"})
                if written['count'] != owned_count:
                    raise RuntimeError('clipboard changed after fixture write; current clipboard retained')
                descriptor = os.open(backup_dir / f"write-{index}.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
                with os.fdopen(descriptor, 'w') as output:
                    json.dump(written, output, separators=(',', ':'))
                def has_capture():
                    return any(captured(json.loads(row[0] or '[[],null]')) for row in db.execute('SELECT payload FROM clipboard_history'))
                wait_for(has_capture, "watcher did not capture test format")
                before_paste = board({"op": "read"})
                if before_paste['count'] != owned_count:
                    raise RuntimeError('clipboard changed before launcher paste; current clipboard retained')
                descriptor = os.open(backup_dir / f"before-paste-{index}.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
                with os.fdopen(descriptor, 'w') as output:
                    json.dump(before_paste, output, separators=(',', ':'))
                activate(fixture.pid)
                log_event(backup_dir, f"before launcher paste case={index} count={owned_count}")
                keys('key code 49 using {option down}')
                wait_for(lambda: gui.poll() is not None or front_pid() == gui.pid, 'launcher shortcut did not activate XCast')
                if gui.poll() is not None:
                    raise RuntimeError('XCast exited; inspect private process log')
                if index:
                    keys('key code 53')
                subprocess.run([str(ax), str(gui.pid), 'set', 'input', 'Clipboard History'], check=True, stdout=subprocess.DEVNULL)
                try:
                    wait_for(lambda: has_ax_id('entry:xcast:clipboard-history'), 'Clipboard History search result missing')
                except AssertionError:
                    snapshot = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
                    (backup_dir / 'test-ax.json').write_text(snapshot.stdout)
                    os.chmod(backup_dir / 'test-ax.json', 0o600)
                    raise
                keys('keystroke return')
                wait_for(lambda: has_ax_id('clipboard:0'), 'clipboard history item missing')
                keys('keystroke return')
                wait_for(result.exists, "target did not receive paste")
                fixture_snapshot = json.loads(result.read_text())
                result.rename(backup_dir / f"paste-{index}.json")
                assert pasted(fixture_snapshot), "target paste contents differ"
                # Require both the target's snapshot and a fresh full snapshot
                # to match the entire expected representation and one change.
                current = board({"op": "read"})
                log_event(backup_dir, f"after launcher paste case={index} count={current['count']}")
                owned_count = adopt_paste_count(owned_count, fixture_snapshot, current, expected_items,
                                                'public.file-url' if index else None)
                assert fixture_snapshot['items'] == expected_items, "pasteboard lost a required standard format"
            print('PASS: excluded source, PNG paste, and multiple-file paste')
            completed = True
        finally:
            for process in (gui, fixture):
                if process:
                    try:
                        process.terminate()
                        process.wait(timeout=10)
                    except (OSError, subprocess.TimeoutExpired) as error:
                        print(f'WARNING: could not stop acceptance process: {error}')
            # Refuse to overwrite clipboard data changed by another application.
            try:
                if attempted_write:
                    current = board({"op": "count"})
                    log_event(backup_dir, f"before restore expected={owned_count} observed={current['count']}")
                    restored = board({"op": "write", "expected": owned_count, "items": backup['items']})
                    check = board({"op": "read"})
                    if check['count'] != restored['count'] or check['items'] != backup['items']:
                        raise RuntimeError('restored pasteboard does not match original bytes')
                    print('PASS: original pasteboard restored and verified')
                    log_event(backup_dir, f"restored count={check['count']}")
                if completed:
                    shutil.rmtree(backup_dir)
                else:
                    print(f"Acceptance failed; private backup retained at {backup_dir}")
            finally:
                db.close()


if __name__ == '__main__':
    main()
