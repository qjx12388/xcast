#!/usr/bin/env python3
"""Manual-run macOS acceptance for native FilePicker read authorization.

The script creates an isolated directory, drives the real NSOpenPanel through
System Events, and leaves screenshots/OCR/logs under /tmp. It intentionally
does not run during CI: invoking it requires an unlocked GUI session and
Accessibility permission.
"""
import hashlib, json, os, subprocess, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-file-picker-read-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
FIXTURE = ARTIFACTS / "window-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)

VISIBLE = ARTIFACTS / "selected % #.txt"; VISIBLE.write_text("XCAST_FILE_PICKER_SELECTED")
NEIGHBOR = ARTIFACTS / "not-selected.txt"; NEIGHBOR.write_text("XCAST_NEIGHBOR_MUST_REJECT")
HIDDEN = ARTIFACTS / ".hidden-selected.txt"; HIDDEN.write_text("XCAST_HIDDEN_SELECTED")

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "file-picker-read-acceptance", "type": "module", "commands": [
        {"name": "visible", "title": "FilePicker Read Visible", "mode": "view"},
        {"name": "hidden", "title": "FilePicker Read Hidden", "mode": "view"},
        {"name": "forged", "title": "FilePicker Read Forged", "mode": "view"},
    ]
}))
EXTENSION.joinpath("dist/visible.js").write_text(f'''import React from "react";
import {{Form, List, LocalStorage}} from "@raycast/api";
import {{promises as fsPromises, readFile as fsReadFile}} from "node:fs";
export default function Command() {{ const [value,setValue]=React.useState([]); const [result,setResult]=React.useState("WAITING");
  async function onChange(paths) {{ setValue(paths); try {{ const a=await fsPromises.readFile(paths[0],"utf8"); const b=await new Promise((r,j)=>fsReadFile(paths[0],"utf8",(e,v)=>e?j(e):r(v))); const n=await fsPromises.readFile({json.dumps(str(NEIGHBOR))},"utf8").then(()=>"UNEXPECTED").catch(()=>"REJECTED"); const out=`PROMISE ${{a}} CALLBACK ${{b}} NEIGHBOR ${{n}}`; setResult(out); await LocalStorage.setItem("result",out); }} catch(e) {{ setResult("ERROR "+e.message); await LocalStorage.setItem("result","ERROR "+e.message); }} }}
  return React.createElement(Form,null,React.createElement(Form.FilePicker,{{id:"file",title:"Pick visible",allowMultipleSelection:false,canChooseDirectories:false,value,onChange}}),React.createElement(Form.Description,{{text:result}})); }}''')
EXTENSION.joinpath("dist/hidden.js").write_text('''import React from "react"; import {Form,LocalStorage} from "@raycast/api";
export default function Command(){ const [result,setResult]=React.useState("WAITING"); return React.createElement(Form,null,React.createElement(Form.FilePicker,{id:"file",title:"Pick hidden",allowMultipleSelection:false,canChooseDirectories:false,showHiddenFiles:true,onChange:async paths=>{const fs=await import("node:fs/promises");try{const v=await fs.readFile(paths[0],"utf8");setResult("HIDDEN "+v);await LocalStorage.setItem("hidden",v)}catch(e){setResult("ERROR "+e.message)} }}),React.createElement(Form.Description,{text:result}));}''')
EXTENSION.joinpath("dist/forged.js").write_text(f'''import React from "react"; import {{List,LocalStorage}} from "@raycast/api";
export default function Command(){{ React.useEffect(()=>{{ import("node:fs/promises").then(fs=>fs.readFile({json.dumps(str(NEIGHBOR))},"utf8")).then(()=>LocalStorage.setItem("forged","UNEXPECTED")).catch(e=>LocalStorage.setItem("forged","REJECTED "+e.message)); }},[]); return React.createElement(List,null,React.createElement(List.Item,{{title:"FORGED GRANT TEST"}})); }}''')

if os.environ.get("XCAST_FILE_PICKER_VALIDATE") == "1":
    for generated in sorted((EXTENSION / "dist").glob("*.js")):
        subprocess.run(["node", "--check", str(generated)], check=True)
    print(f"PASS generated FilePicker fixtures parse; artifacts: {ARTIFACTS}")
    raise SystemExit(0)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
LOG = (ARTIFACTS / "launcher.log").open("w")
gui = None

def wait_for(pred, label, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if pred(): return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def storage():
    try: return json.loads(STORAGE.read_text())
    except (FileNotFoundError, json.JSONDecodeError): return {}

def osa(body):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)

def search(title, reset=True):
    if reset:
        osa('key code 53\ndelay 0.3')
    osa('set frontmost of p to true\nperform action "AXRaise" of window 1 of p\ndelay 0.3')
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    osa('keystroke "a" using {command down}\nkeystroke ' + json.dumps(title) + '\ndelay 0.5\nkey code 36\ndelay 1')

def pick(path):
    # Native NSOpenPanel: Command-Shift-G opens the path sheet, then Return
    # selects the exact file. This does not bypass the native picker.
    osa('keystroke space\ndelay 1\nkeystroke "g" using {command down, shift down}\ndelay 0.5\nkeystroke "a" using {command down}\nkeystroke ' + json.dumps(str(path)) + '\ndelay 0.3\nkeystroke return\ndelay 0.5\nkeystroke return')

def screenshot(name):
    wid = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
    subprocess.run(["screencapture", "-x", "-l", wid, str(ARTIFACTS / name)], check=True)

try:
    original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0, "launcher window")
    search("FilePicker Read Visible", reset=False); screenshot("visible-form.png"); pick(VISIBLE)
    wait_for(lambda: storage().get("result", "").startswith("PROMISE XCAST_FILE_PICKER_SELECTED CALLBACK XCAST_FILE_PICKER_SELECTED NEIGHBOR REJECTED"), "visible read result")
    screenshot("visible-read.png")
    search("FilePicker Read Forged")
    wait_for(lambda: storage().get("forged", "").startswith("REJECTED"), "forged grant rejection")
    screenshot("forged-rejected.png")
    search("FilePicker Read Hidden"); pick(HIDDEN)
    wait_for(lambda: storage().get("hidden") == "XCAST_HIDDEN_SELECTED", "hidden file read")
    screenshot("hidden-read.png")
    print(f"PASS native FilePicker read/callback/forged/hidden acceptance; artifacts: {ARTIFACTS}")
except Exception:
    if gui:
        screenshot("failure.png")
    raise
finally:
    if gui:
        gui.terminate(); gui.wait(timeout=10)
    LOG.close()
    if "original_source" in globals():
        subprocess.run([str(FIXTURE), "source", original_source], check=True)
