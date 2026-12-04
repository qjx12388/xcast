#!/usr/bin/env python3
"""Requires a logged-in macOS desktop and the existing XCast/terminal TCC grants.
Build with scripts/bundle-macos.sh first. Uses only isolated test data/windows;
restores the keyboard input source and stops owned processes even on failure.
"""
import ctypes
import os
import json
from pathlib import Path
import plistlib
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-a7-", dir="/tmp"))
AX_CHECK = ARTIFACTS / "native-ax"
subprocess.run(["swiftc", str(Path(__file__).with_name("native-ax.swift")), "-o", str(AX_CHECK)], check=True)
subprocess.run([str(AX_CHECK), "--check-input"], check=True)
APP = ARTIFACTS / "Expansion Test.app/Contents"
APP.joinpath("MacOS").mkdir(parents=True)
FIXTURE = APP / "MacOS/expansion-editor"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
with APP.joinpath("Info.plist").open("wb") as stream:
    plistlib.dump({"CFBundleIdentifier": "app.xcast.expansion-test", "CFBundleExecutable": FIXTURE.name, "CFBundleName": "Expansion Test", "CFBundlePackageType": "APPL"}, stream)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
RESULT = ARTIFACTS / "editor.txt"
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
gui = editor = None
editor_secure = False
source_changed = False
log = ARTIFACTS.joinpath("launcher.log").open("w")
diagnostic = os.environ.get("XCAST_EXPANSION_DIAGNOSTIC") == "1"
editor_log = None


def format_macos_date_time(timestamp, date_style, time_style):
    """Mirror crates/xcast-core/src/date_defaults_macos.rs via CoreFoundation."""
    cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    cf.CFLocaleCopyCurrent.restype = ctypes.c_void_p
    cf.CFDateFormatterCreate.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_long, ctypes.c_long]
    cf.CFDateFormatterCreate.restype = ctypes.c_void_p
    cf.CFDateFormatterSetProperty.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    cf.CFDateFormatterCreateStringWithAbsoluteTime.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_double]
    cf.CFDateFormatterCreateStringWithAbsoluteTime.restype = ctypes.c_void_p
    cf.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
    cf.CFStringCreateWithCString.restype = ctypes.c_void_p
    cf.CFTimeZoneCreateWithName.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint8]
    cf.CFTimeZoneCreateWithName.restype = ctypes.c_void_p
    cf.CFStringGetLength.argtypes = [ctypes.c_void_p]
    cf.CFStringGetLength.restype = ctypes.c_long
    cf.CFStringGetMaximumSizeForEncoding.argtypes = [ctypes.c_long, ctypes.c_uint32]
    cf.CFStringGetMaximumSizeForEncoding.restype = ctypes.c_long
    cf.CFStringGetCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]
    cf.CFStringGetCString.restype = ctypes.c_bool
    cf.CFRelease.argtypes = [ctypes.c_void_p]

    utf8 = 0x0800_0100
    unix_to_cf_epoch = 978_307_200.0
    locale = cf.CFLocaleCopyCurrent()
    assert locale, "CFLocaleCopyCurrent failed"
    formatter = cf.CFDateFormatterCreate(None, locale, date_style, time_style)
    assert formatter, "CFDateFormatterCreate failed"
    tz_ref = tz_name_ref = out_ref = None
    try:
        tz_env = os.environ.get("TZ", "").lstrip(":")
        if tz_env:
            tz_name_ref = cf.CFStringCreateWithCString(None, tz_env.encode("utf-8"), utf8)
            if tz_name_ref:
                tz_ref = cf.CFTimeZoneCreateWithName(None, tz_name_ref, 0)
                if tz_ref:
                    tz_key = ctypes.c_void_p.in_dll(cf, "kCFDateFormatterTimeZone")
                    cf.CFDateFormatterSetProperty(formatter, tz_key, tz_ref)
        out_ref = cf.CFDateFormatterCreateStringWithAbsoluteTime(None, formatter, float(timestamp) - unix_to_cf_epoch)
        assert out_ref, "CFDateFormatterCreateStringWithAbsoluteTime failed"
        size = cf.CFStringGetMaximumSizeForEncoding(cf.CFStringGetLength(out_ref), utf8) + 1
        buf = ctypes.create_string_buffer(size)
        assert cf.CFStringGetCString(out_ref, buf, size, utf8), "CFStringGetCString failed"
        return buf.value.decode("utf-8")
    finally:
        for ref in (out_ref, tz_ref, tz_name_ref, formatter, locale):
            if ref:
                cf.CFRelease(ref)


def expected_datetime_outputs(start_ts, end_ts):
    """Valid macOS localized `{date}` (medium) + `{time}` (short) strings in [start_ts, end_ts]."""
    return {
        f"Date={format_macos_date_time(sec, 2, 0)}; Time={format_macos_date_time(sec, 0, 1)} "
        for sec in range(int(start_ts), int(end_ts) + 2)
    }


def cli(*args):
    return subprocess.check_output([str(BINARY), *args], env=ENV, text=True)


def wait_for(predicate, message, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(message)


def rows(pid):
    result = subprocess.run([str(AX_CHECK), str(pid)], capture_output=True, text=True, timeout=5)
    return json.loads(result.stdout) if result.returncode == 0 else []


def editor_is_frontmost():
    result = subprocess.run(["osascript", "-e", 'tell application "System Events" to get unix id of first application process whose frontmost is true'],
                            capture_output=True, text=True, timeout=5)
    return result.returncode == 0 and result.stdout.strip() == str(editor.pid)


def start_editor(secure=False, stall=False):
    global editor, editor_log, editor_secure
    editor_secure = secure
    if editor:
        editor.terminate()
        editor.wait()
    if editor_log:
        editor_log.close()
    RESULT.unlink(missing_ok=True)
    editor_log = ARTIFACTS.joinpath("editor-diagnostic.log").open("w") if diagnostic else None
    editor = subprocess.Popen([str(FIXTURE), "editor", str(RESULT), *(["--secure"] if secure else []), *(["--stall-first-body"] if stall else []), *(["--diagnostic"] if diagnostic else [])], stderr=editor_log)
    wait_for(RESULT.exists, "editor did not start")
    script = f'''tell application "System Events"
        set p to first application process whose unix id is {editor.pid}
        set frontmost of p to true
        delay 0.3
        perform action "AXRaise" of window 1 of p
    end tell'''
    for attempt in range(3):
        subprocess.run([str(FIXTURE), "activate", str(editor.pid)], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        result = subprocess.run(["osascript", "-e", script], text=True, capture_output=True)
        if result.returncode:
            detail = result.stderr.strip()
            if "-25211" in detail or "not allowed assistive access" in detail.lower():
                raise RuntimeError(f"System Events Accessibility access denied: {detail}")
            if attempt == 2:
                raise RuntimeError(f"Could not raise the isolated editor window: {detail}")
            time.sleep(.2)
            continue
        subprocess.run([str(FIXTURE), "activate", str(editor.pid)], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run([str(FIXTURE), "click-window", str(editor.pid), "330", "130"], check=False, stdout=subprocess.DEVNULL)
        time.sleep(.25)
        focused = any(row.get("focused") and row.get("role") in ("AXTextArea", "AXTextField") for row in rows(editor.pid))
        if editor_is_frontmost() and focused:
            break
    wait_for(lambda: any(row.get("focused") and row.get("role") in ("AXTextArea", "AXTextField")
                         for row in rows(editor.pid)), "editor text field did not receive focus")
    time.sleep(.5)  # Let the helper verify the new field through AX.
    wait_for(editor_is_frontmost, "isolated editor did not become the foreground application")


def check(typed, expected, label, burst=False):
    def snapshot(stage):
        helper = subprocess.run(["pgrep", "-P", str(gui.pid), "-f", "text-expander"], capture_output=True, text=True).stdout.split() if gui and gui.poll() is None else []
        observations = ARTIFACTS.joinpath("editor-diagnostic.log").read_text()
        states = [line for line in observations.splitlines() if line.startswith("owned-editor active=")]
        return f"stage={stage} editor_alive={editor.poll() is None} launcher_alive={gui is not None and gui.poll() is None} helper_pids={','.join(helper) or 'none'} bytes={RESULT.stat().st_size if RESULT.exists() else -1} key_events={observations.count('owned-editor key event:')} secure_input_samples={observations.count('secureInput=true')} state={states[-1] if states else 'unobserved'}"

    assert editor_is_frontmost(), "isolated editor lost foreground before input"
    if not editor_secure:
        subprocess.run([str(AX_CHECK), "--check-input"], check=True, capture_output=True)
    if diagnostic:
        print(f"DIAG label={label} {snapshot('begin')}", flush=True)
    subprocess.run([str(FIXTURE), "type", typed, "--session-tap", *(["--burst"] if burst else [])], check=True)
    try:
        deadline = time.monotonic() + 15
        next_sample = 0
        while not (RESULT.exists() and RESULT.read_text() == expected):
            now = time.monotonic()
            if diagnostic and now >= next_sample:
                print(f"DIAG label={label} {snapshot('waiting')}", flush=True)
                next_sample = now + .5
            if now >= deadline:
                raise AssertionError(f"{label}: expected {len(expected)} characters; inspect {RESULT}")
            time.sleep(.1)
    finally:
        if diagnostic:
            print(f"DIAG label={label} {snapshot('end')}", flush=True)
    print(f"PASS: {label}", flush=True)


try:
    # Probe System Events against our own window before switching input sources
    # or posting any keyboard events. A TCC failure is distinct from no window.
    start_editor()
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    source_changed = True
    body = "😀" * 8192
    cli("add-snippet", "Acceptance", body)
    cli("snippet-keyword", "snippet:Acceptance", ";max")
    cli("text-expansion", "disable")
    start_editor()
    check(";max xyz", ";max xyz", "unobserved fast-input control", burst=True)
    cli("text-expansion", "enable")
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: any(row.get("id") == "input" for row in rows(gui.pid)), "launcher input unavailable")
    subprocess.run([str(AX_CHECK), str(gui.pid), "set", "input", "Text Expansion"], check=True, capture_output=True)
    wait_for(lambda: any(row.get("id") == "entry:xcast:text-expansion" for row in rows(gui.pid)), "Text Expansion command unavailable")
    subprocess.run([str(AX_CHECK), str(gui.pid), "press", "entry:xcast:text-expansion"], check=True, capture_output=True)
    # PID existence precedes tap setup and configuration processing.
    wait_for(lambda: any(row.get("label") == "Text Expansion active · local only" for row in rows(gui.pid)),
             "native helper did not acknowledge the initial configuration")
    start_editor()
    check(";max ", body + " ", "maximum UTF-16 body and Space delimiter")
    if os.environ.get("XCAST_EXPANSION_MAX_ONLY") == "1":
        raise SystemExit(0)
    start_editor()
    check(";max xyz", body + " xyz", "input buffered during expansion stays ordered", burst=True)
    start_editor(stall=True)
    check(";max ;max ", body + " " + body + " ", "busy editor preserves consecutive queued expansions", burst=True)
    # Force a surrogate pair across the chunk boundary, and expand a second
    # keyword while the first replacement is still replaying queued events.
    body = "a" + "😀" * 4096 + "\n尾部"
    cli("add-snippet", "Acceptance", body)
    time.sleep(.8)
    start_editor()
    check(";max ;max ", body + " " + body + " ", "surrogate boundary and consecutive queued expansions", burst=True)
    cli("add-snippet", "Acceptance", "你好 👋")
    time.sleep(.8)
    start_editor()
    check("x;max ", "x;max ", "keyword suffix does not expand")
    start_editor()
    check(";max\t", "你好 👋\t", "Tab delimiter")
    start_editor()
    check(";max\n", "你好 👋\n", "Return delimiter")
    start_editor(secure=True)
    check(";max ", ";max ", "secure field is excluded")
    keyword = ";" + "x" * 63
    cli("snippet-keyword", "snippet:Acceptance", keyword)
    time.sleep(.8)
    start_editor()
    check(keyword + " ", "你好 👋 ", "64-character keyword removal")
    cli("snippet-keyword", "snippet:Acceptance", ";é猫")
    time.sleep(.8)
    start_editor()
    check(";é猫 ", "你好 👋 ", "Unicode keyword from keyboard events")

    cli("snippet-expansion", "snippet:Acceptance", "disable")
    time.sleep(.8)
    start_editor()
    check(";é猫 ", ";é猫 ", "individual snippet paused")
    cli("snippet-keyword", "snippet:Acceptance", ";新é")
    time.sleep(.8)
    start_editor()
    check(";新é ", ";新é ", "keyword edit preserves paused state")
    cli("snippet-expansion", "snippet:Acceptance", "enable")
    time.sleep(.8)
    start_editor()
    check(";新é ", "你好 👋 ", "individual snippet re-enabled")

    cli("add-snippet", "Acceptance", "Date={date}; Time={time}")
    time.sleep(.8)
    start_editor()
    before_ts = time.time()
    assert editor_is_frontmost(), "isolated editor lost foreground before input"
    subprocess.run([str(AX_CHECK), "--check-input"], check=True, capture_output=True)
    subprocess.run([str(FIXTURE), "type", ";新é ", "--session-tap"], check=True)
    wait_for(
        lambda: RESULT.exists()
        and RESULT.read_text() in expected_datetime_outputs(before_ts, time.time()),
        "date/time template did not expand to localized macOS date/time",
    )
    after_ts = time.time()
    actual = RESULT.read_text()
    assert "{date}" not in actual and "{time}" not in actual, f"literal placeholder left unexpanded: {actual!r}"
    expected = expected_datetime_outputs(before_ts, after_ts)
    assert actual in expected, f"unexpected date/time output: {actual!r}; expected one of {sorted(expected)!r}"
    print("PASS: date/time templates use local trigger time", flush=True)
finally:
    try:
        for process in [gui, editor]:
            if process:
                try:
                    process.terminate()
                    try:
                        process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()
                except ProcessLookupError:
                    pass
    finally:
        try:
            if source_changed:
                subprocess.run([str(FIXTURE), "source", original_source], check=True)
        finally:
            if editor_log:
                editor_log.close()
            log.close()
            print(f"Acceptance artifacts: {ARTIFACTS}", flush=True)
