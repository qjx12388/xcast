#!/usr/bin/env python3
"""Real-window acceptance for Clipboard.paste(closeMainWindow=false)."""
import hashlib, json, os, plistlib, subprocess, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-clipboard-paste-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"; (EXTENSION / "dist").mkdir(parents=True)
APP = ARTIFACTS / "Clipboard Paste Test.app/Contents"
APP.joinpath("MacOS").mkdir(parents=True)
FIXTURE = APP / "MacOS/input-fixture"; RESULT = ARTIFACTS / "editor.txt"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
with APP.joinpath("Info.plist").open("wb") as stream:
    plistlib.dump({"CFBundleIdentifier": "app.xcast.clipboard-paste-test", "CFBundleExecutable": FIXTURE.name, "CFBundleName": "Clipboard Paste Test", "CFBundlePackageType": "APPL"}, stream)
EXTENSION.joinpath("package.json").write_text(json.dumps({"name":"clipboard-paste-acceptance","type":"module","commands":[{"name":"paste","title":"Clipboard Paste Acceptance","mode":"view"},{"name":"paste-default","title":"Clipboard Paste Default Acceptance","mode":"view"}]}))
EXTENSION.joinpath("dist/paste.js").write_text('''import React from "react";\nimport { Clipboard, List, LocalStorage } from "@raycast/api";\nexport default function Command() { React.useEffect(() => { void Clipboard.paste("XCAST_PASTE_ACCEPTED", { closeMainWindow: false }).then(() => LocalStorage.setItem("paste", "ok")).catch(error => LocalStorage.setItem("paste", "error:" + error.message)); }, []); return React.createElement(List, null, React.createElement(List.Item, { title: "CLIPBOARD PASTE RUNNING" })); }\n''')
EXTENSION.joinpath("dist/paste-default.js").write_text('''import React from "react";\nimport { Clipboard, List, LocalStorage } from "@raycast/api";\nexport default function Command() { React.useEffect(() => { void Clipboard.paste("XCAST_PASTE_DEFAULT_ACCEPTED").then(() => LocalStorage.setItem("paste-default", "ok")).catch(error => LocalStorage.setItem("paste-default", "error:" + error.message)); }, []); return React.createElement(List, null, React.createElement(List.Item, { title: "CLIPBOARD DEFAULT PASTE RUNNING" })); }\n''')
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
editor = gui = None; log = ARTIFACTS.joinpath("launcher.log").open("w")
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()

def clipboard_request(request):
    script = r'''ObjC.import("AppKit"); ObjC.import("Foundation");
function run() { const input=$.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
const request=JSON.parse(ObjC.unwrap($.NSString.alloc.initWithDataEncoding(input,$.NSUTF8StringEncoding)));
const board=$.NSPasteboard.generalPasteboard; const s=v=>$.NSString.stringWithString(String(v));
if(request.method==="read") { const out={text:ObjC.unwrap(board.stringForType($.NSPasteboardTypeString))||""};
const html=board.stringForType(s("public.html")); if(html) out.html=ObjC.unwrap(html); return JSON.stringify(out); }
const item=$.NSPasteboardItem.alloc.init; if(request.html!==undefined) { item.setStringForType(s(request.html),s("public.html")); item.setStringForType(s(request.text||""),$.NSPasteboardTypeString); }
else item.setStringForType(s(request.text||""),$.NSPasteboardTypeString); board.clearContents; board.writeObjects($.NSArray.arrayWithObject(item)); return "{}"; }'''
    result = subprocess.run(["osascript", "-l", "JavaScript", "-e", script], input=json.dumps(request), text=True, capture_output=True, check=True)
    return json.loads(result.stdout or "{}")

def wait_for(predicate, label, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate(): return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def focus(pid):
    script = 'tell application "System Events"\nset p to first application process whose unix id is %d\nset frontmost of p to true\ndelay 0.3\nperform action "AXRaise" of window 1 of p\nend tell' % pid
    subprocess.run(["osascript", "-e", script], check=True, stdout=subprocess.DEVNULL)

def click_and_verify_editor(pid):
    """AXRaise alone does not prove the NSTextView owns keyboard focus."""
    wait_for(lambda: window_id(pid) is not None, f"editor window unavailable (pid={pid})", seconds=10)
    script = '''tell application "System Events"
set p to first application process whose unix id is %d
set editorElement to value of attribute "AXFocusedUIElement" of p
return (role of editorElement) & "\t" & (description of editorElement)
end tell''' % pid
    deadline = time.monotonic() + 5
    last_error = ""
    focused = ""
    while time.monotonic() < deadline:
        focus(pid)
        subprocess.run([str(FIXTURE), "click-window", str(pid), "330", "130"], check=True)
        result = subprocess.run(["osascript", "-e", script], capture_output=True, text=True)
        focused = result.stdout.strip()
        last_error = result.stderr.strip()
        if result.returncode == 0 and focused and focused.split("\t", 1)[0].endswith("TextArea") and frontmost_pid() == pid:
            (ARTIFACTS / "editor-focus.txt").write_text(f"pid={pid}\n{focused}\n")
            return
        time.sleep(.2)
    if not focused or not focused.split("\t", 1)[0].endswith("TextArea"):
        raise AssertionError(f"editor has no focused UI element (pid={pid}): {last_error}")
    (ARTIFACTS / "editor-focus.txt").write_text(f"pid={pid}\n{focused}\n")

def storage():
    try: return json.loads(STORAGE.read_text())
    except (FileNotFoundError, json.JSONDecodeError): return {}

def window_id(pid):
    result = subprocess.run([str(FIXTURE), "window", str(pid)], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None

def screenshot(pid, name):
    wid = window_id(pid)
    if wid:
        subprocess.run(["screencapture", "-x", "-l", wid, str(ARTIFACTS / name)], check=False)

def frontmost_pid():
    script = 'tell application "System Events" to unix id of first application process whose frontmost is true'
    result = subprocess.run(["osascript", "-e", script], capture_output=True, text=True)
    try: return int(result.stdout.strip())
    except ValueError: return None

def ocr(path, name):
    # Vision OCR is best-effort: screenshots remain useful evidence if the
    # local SDK/toolchain cannot compile the tiny helper on a given macOS.
    source = ARTIFACTS / "ocr.swift"
    source.write_text(r'''import Foundation
import Vision
let request = VNRecognizeTextRequest { request, _ in
  let text = (request.results as? [VNRecognizedTextObservation] ?? []).compactMap { $0.topCandidates(1).first?.string }
  print(text.joined(separator: "\n"))
}
request.recognitionLevel = .accurate
let handler = VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1]), options: [:])
try handler.perform([request])
''')
    try:
        ocr_bin = ARTIFACTS / "ocr"
        if not ocr_bin.exists():
            subprocess.run(["swiftc", str(source), "-o", str(ocr_bin)], check=True, capture_output=True)
        result = subprocess.run([str(ocr_bin), str(path)], text=True, capture_output=True, check=True)
        (ARTIFACTS / name).write_text(result.stdout)
    except (subprocess.CalledProcessError, FileNotFoundError):
        pass

def run_search(gui_pid, title, reset=False):
    for attempt in range(2):
        focus(gui_pid)
        subprocess.run([str(FIXTURE), "click-window", str(gui_pid), "320", "85"], check=True, stdout=subprocess.DEVNULL)
        time.sleep(.25)
        if frontmost_pid() == gui_pid:
            break
        if attempt == 1:
            raise AssertionError(f"launcher did not become frontmost for search (pid={frontmost_pid()}); inspect {ARTIFACTS}")
    # `keystroke "escape"` types letters; key code 53 is the physical Escape key.
    reset_script = 'key code 53\ndelay 0.3\n' if reset else ""
    script = 'tell application "System Events"\nset p to first application process whose unix id is %d\nset frontmost of p to true\n%skeystroke "a" using {command down}\nkeystroke %s\ndelay 0.5\nkeystroke return\nend tell' % (gui_pid, reset_script, json.dumps(title))
    subprocess.run(["osascript", "-e", script], check=True, stdout=subprocess.DEVNULL)

try:
    backup = clipboard_request({"method": "read"})
    (ARTIFACTS / "clipboard-backup.json").write_text(json.dumps(backup, ensure_ascii=False))
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    editor = subprocess.Popen([str(FIXTURE), "editor", str(RESULT)])
    wait_for(lambda: RESULT.exists(), "editor did not start")
    click_and_verify_editor(editor.pid)
    expected_target = {"editor_pid": editor.pid, "frontmost_before_launcher": frontmost_pid()}
    (ARTIFACTS / "paste-target.json").write_text(json.dumps(expected_target, indent=2))
    if expected_target["frontmost_before_launcher"] != editor.pid:
        raise AssertionError(f"editor was not frontmost before launcher: {expected_target}")
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0, "launcher window"); focus(gui.pid)
    run_search(gui.pid, "Clipboard Paste Acceptance")
    wait_for(lambda: RESULT.read_text() == "XCAST_PASTE_ACCEPTED", "target received paste")
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0, "launcher remains visible")
    wait_for(lambda: storage().get("paste") == "ok", "paste callback")
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline and frontmost_pid() != gui.pid:
        time.sleep(.1)
    if frontmost_pid() != gui.pid:
        raise AssertionError(f"launcher was not restored as frontmost (pid={frontmost_pid()}); inspect {ARTIFACTS}")
    screenshot(editor.pid, "editor-close-false.png"); screenshot(gui.pid, "launcher-restored.png")
    ocr(ARTIFACTS / "editor-close-false.png", "editor-close-false.ocr.txt")

    # Run the default close=true variant against the same owned fixture.
    click_and_verify_editor(editor.pid)
    run_search(gui.pid, "Clipboard Paste Default Acceptance", reset=True)
    wait_for(lambda: RESULT.read_text() == "XCAST_PASTE_ACCEPTEDXCAST_PASTE_DEFAULT_ACCEPTED", "default target received inserted paste")
    wait_for(lambda: storage().get("paste-default") == "ok", "default paste callback")
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode != 0, "default paste closed launcher")
    screenshot(editor.pid, "editor-close-true.png")
    ocr(ARTIFACTS / "editor-close-true.png", "editor-close-true.ocr.txt")
    print(f"PASS: both closeMainWindow=false/true pasted into owned target; screenshots and OCR artifacts: {ARTIFACTS}")
except Exception:
    if editor:
        screenshot(editor.pid, "editor-failure.png")
        try:
            (ARTIFACTS / "failure-frontmost.txt").write_text(str(frontmost_pid()))
        except Exception:
            pass
    if gui:
        screenshot(gui.pid, "launcher-failure.png")
    raise
finally:
    for process in (gui, editor):
        if process: process.terminate(); process.wait(timeout=10)
    try:
        saved = json.loads((ARTIFACTS / "clipboard-backup.json").read_text())
        clipboard_request({"method": "write", "text": saved.get("text", ""), "html": saved["html"]} if saved.get("html") is not None else {"method": "write", "text": saved.get("text", "")})
        subprocess.run([str(FIXTURE), "source", original_source], check=True)
    except Exception as error:
        print(f"WARNING: failed to restore clipboard/input source: {error}")
    log.close()
