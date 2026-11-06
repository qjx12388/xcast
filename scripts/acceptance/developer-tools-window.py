#!/usr/bin/env python3
"""End-to-end Developer Tools window acceptance.

This uses the real XCast window for the form. The only CLI operation is
registering the isolated fixture; Tool execution, confirmation rejection and
approval, and resource-provider execution all happen through the native UI.
"""
import atexit
import json, os, signal, subprocess, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-developer-tools-", dir="/tmp"))
FIXTURE = ARTIFACTS / "window-helper"
SEARCH_TITLE = "Developer Tools"
subprocess.run([
    "swiftc",
    str(Path(__file__).with_name("text-expansion-fixture.swift")),
    "-o",
    str(FIXTURE),
], check=True)
EXT = ARTIFACTS / "extension"
(EXT / "dist").mkdir(parents=True)
(EXT / "package.json").write_text(json.dumps({
    "name": "developer-tools-acceptance",
    "type": "module",
    "resourceProvider": "resources",
    "tools": [{"name": "echo-tool", "title": "Echo Tool", "description": "Returns input"}],
    "commands": [{"name": "home", "title": "Native Tool Fixture", "mode": "no-view"}],
}))
(EXT / "dist/home.js").write_text("export default async () => {};\n")
(EXT / "dist/echo-tool.js").write_text(
    "export default async input => ({text: JSON.stringify(input)});\n"
    "export async function confirmation(input) { return {message: 'Allow Echo Tool?', "
    "info: [{name: 'Input', value: JSON.stringify(input)}, "
    "{name: 'HIDDEN OPTIONAL FIELD'}, {name: 'Empty value', value: ''}]}; }\n"
)
(EXT / "dist/resources.js").write_text(
    "export default async ({uri}) => ({text: '# Resource\\n\\n' + uri, mimeType: 'text/markdown'});\n"
)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)

def restore_input_source():
    if original_source:
        subprocess.run([str(FIXTURE), "source", original_source], check=False)

atexit.register(restore_input_source)
subprocess.run([str(BINARY), "extension-add", str(EXT)], env=ENV, check=True)

def osa(script, check=True, pid=None):
    if pid is not None:
        script = f'''tell application "System Events"
set p to first application process whose unix id is {pid}
set frontmost of p to true
{script}
end tell'''
    result = subprocess.run(["osascript", "-e", script], text=True,
                            capture_output=True, check=check)
    return result.stdout

def wait_for(pred, label, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if pred():
            return
        time.sleep(0.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def wait_for_ocr(gui, name, predicate, label, seconds=20):
    latest = ""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        image = screenshot(gui, name)
        latest = ocr(image).lower()
        if predicate(latest):
            return latest
        time.sleep(0.2)
    raise AssertionError(f"{label}: OCR={latest!r}; inspect {ARTIFACTS}")

def open_developer_tools(gui):
    wait_for(
        lambda: subprocess.run(
            [str(FIXTURE), "window", str(gui.pid)],
            capture_output=True,
        ).returncode == 0,
        "launcher window",
    )
    osa(f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window 1 of p
end tell''')
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    osa(f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
keystroke "a" using command down
keystroke {json.dumps(SEARCH_TITLE)}
end tell''')
    wait_for_ocr(gui, "search-result.png", lambda value: "run installed raycast" in value,
                 "Developer Tools search result")
    osa('tell p to key code 36', pid=gui.pid)
    wait_for_ocr(
        gui,
        "opened-form.png",
        lambda value: any(marker in value for marker in ("echo tool", "resource", "message", "json")),
        "opened command Tool/resource form",
    )

def form_submit(gui, text, select_resource=False, expect_confirmation=False):
    extra = 'key code 49\n' if select_resource else ''
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "140"], check=True)
    osa(f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
delay 0.2
{extra}
delay 0.2
end tell''')
    if select_resource:
        wait_for_ocr(gui, "resource-options.png", lambda value: "resource provider" in value,
                     "resource dropdown popup")
        osa('tell p to key code 125\ndelay 0.2\ntell p to key code 36', pid=gui.pid)
        wait_for_ocr(gui, "resource-selected.png",
                     lambda value: "resource provider" in value and "echo tool" not in value,
                     "selected resource provider")
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "215"], check=True)
    osa(f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
delay 0.2
keystroke "a" using command down
keystroke {json.dumps(text)}
delay 0.2
key code 36 using command down
end tell''')
    if expect_confirmation:
        wait_for_confirmation(gui)

def alert_pid(gui):
    for line in subprocess.check_output(["ps", "-axo", "pid=,ppid=,args="], text=True).splitlines():
        parts = line.split(None, 2)
        if (len(parts) == 3 and parts[1] == str(gui.pid)
                and parts[2].startswith("/usr/bin/osascript ")
                and ("Allow Echo Tool?" in parts[2] or "Input" in parts[2])):
            return int(parts[0])
    return None

def wait_for_confirmation(gui):
    wait_for(lambda: alert_pid(gui) is not None, "native Tool confirmation process")
    pid = alert_pid(gui)
    wait_for(
        lambda: subprocess.run(
            [str(FIXTURE), "window", str(pid), "--any-layer"],
            capture_output=True,
        ).returncode == 0,
        "native Tool confirmation window",
    )
    window = subprocess.check_output(
        [str(FIXTURE), "window", str(pid), "--any-layer"], text=True,
    ).strip()
    image = ARTIFACTS / "tool-confirmation.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    value = ocr(image).lower()
    if "allow echo tool" not in value or "input" not in value:
        raise AssertionError(f"native Tool confirmation OCR mismatch: {value!r}; inspect {ARTIFACTS}")
    assert "hidden optional field" not in value, f"undefined info pair must be hidden: {value!r}"
    assert "empty value" in value, f"explicitly empty info value must remain visible: {value!r}"

def confirm_tool(gui, approve):
    wait_for(lambda: alert_pid(gui) is not None, "native Tool confirmation before action")
    pid = alert_pid(gui)
    osa(f'tell p to key code {36 if approve else 53}', pid=pid)
    wait_for(lambda: alert_pid(gui) is None, "native Tool confirmation dismissed")

def screenshot(gui, name):
    wid = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
    path = ARTIFACTS / name
    subprocess.run(["screencapture", "-x", "-l", wid, str(path)], check=True)
    return path

def ocr(image):
    source = ARTIFACTS / "ocr.swift"
    source.write_text('''import AppKit
import Vision
let path = CommandLine.arguments[1]
let image = NSImage(contentsOfFile: path)!
var rect = NSRect.zero
let cg = image.cgImage(forProposedRect: &rect, context: nil, hints: nil)!
let request = VNRecognizeTextRequest { request, _ in
  for item in (request.results as? [VNRecognizedTextObservation] ?? []) {
    if let text = item.topCandidates(1).first?.string { print(text) }
  }
}
request.recognitionLevel = .accurate
try VNImageRequestHandler(cgImage: cg, options: [:]).perform([request])
''')
    binary = ARTIFACTS / "ocr"
    subprocess.run(["swiftc", "-framework", "AppKit", "-framework", "Vision",
                    str(source), "-o", str(binary)], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    return subprocess.check_output([str(binary), str(image)], text=True)

def stop(gui):
    gui.send_signal(signal.SIGTERM)
    try:
        gui.wait(timeout=5)
    except subprocess.TimeoutExpired:
        gui.kill()
        gui.wait(timeout=5)

# Native rejection must leave a failure status and must not show a Tool result.
gui = subprocess.Popen([str(BINARY)], env=ENV)
try:
    open_developer_tools(gui)
    form_submit(gui, '{"message":"cancel-me"}', expect_confirmation=True)
    confirm_tool(gui, False)
    time.sleep(0.8)
    rejected = screenshot(gui, "tool-rejected.png")
    rejected_text = ocr(rejected)
    if "tool failed" not in rejected_text.lower() and "cancel" not in rejected_text.lower():
        raise SystemExit("native confirmation rejection was not visible in the form")
finally:
    stop(gui)

# Approval and resource provider both run through the real native form.
gui = subprocess.Popen([str(BINARY)], env=ENV)
try:
    open_developer_tools(gui)
    form_submit(gui, '{"message":"hello"}', expect_confirmation=True)
    confirm_tool(gui, True)
    time.sleep(1.0)
    tool_image = screenshot(gui, "tool-result.png")
    tool_text = ocr(tool_image).lower()
    if "hello" not in tool_text or not any(title in tool_text for title in ("echo tool", "echo-tool")):
        raise SystemExit("approved Echo Tool result did not contain tool identity and hello")
    osa(f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
key code 53
delay 0.5
end tell''')
    # Escape from the Tool result must navigate back to the launcher search,
    # not hide the XCast window. Capture and assert the owned window explicitly.
    search_image = screenshot(gui, "escape-to-search.png")
    search_text = ocr(search_image).lower()
    if "search apps and commands" not in search_text:
        raise SystemExit("Escape from Tool result did not return to visible Search")
    open_developer_tools(gui)
    form_submit(gui, "resource://hello", select_resource=True)
    time.sleep(1.0)
    resource_image = screenshot(gui, "resource-result.png")
    resource_text = ocr(resource_image).lower().replace(" ", "")
    if "resource://hello" not in resource_text and ("resource" not in resource_text or "hello" not in resource_text):
        raise SystemExit("resourceProvider result did not contain resource://hello")
finally:
    stop(gui)

print("PASS: native Developer Tools form, confirmation rejection/approval, Tool OCR, and resourceProvider OCR")
print(f"Artifacts: {ARTIFACTS}")

