#!/usr/bin/env python3
"""Probe actual invalid UTF-8 names through an owned OrbStack volume.

Reports filesystem limitations separately from wire encoding. Uses an existing
redis:7-alpine image, creates no service, and always removes its own volume.
"""
import base64
import json
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import uuid
from urllib.parse import quote_from_bytes

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-binary-path-", dir="/tmp"))
volume = "xcast-byte-acceptance-" + uuid.uuid4().hex
report = {"operations": {}, "volume": volume}


def linux(script):
    return subprocess.check_output(["docker", "run", "--rm", "-v", volume + ":/probe",
                                    "redis:7-alpine", "sh", "-c", script], text=True).strip()


def probe(name, operation):
    try:
        value = operation()
        report["operations"][name] = {"status": "passed", "value": value}
    except OSError as error:
        report["operations"][name] = {"status": "filesystem-rejected", "errno": error.errno,
                                      "message": error.strerror}


subprocess.run(["docker", "image", "inspect", "redis:7-alpine"], check=True, stdout=subprocess.DEVNULL)
subprocess.run(["docker", "volume", "create", volume], check=True, stdout=subprocess.DEVNULL)
try:
    linux("printf XCAST_BINARY_FILE > /probe/$(printf 'invalid-\\377.txt')")
    directory = os.fsencode(Path.home() / "OrbStack/docker/volumes" / volume)
    names = os.listdir(directory)
    assert b"invalid-\xff.txt" in names, [name.hex() for name in names]
    path = directory + b"/invalid-\xff.txt"
    report["filenameHex"] = b"invalid-\xff.txt".hex()
    report["macListingHex"] = [name.hex() for name in names]
    report["linuxReadBefore"] = linux("cat /probe/$(printf 'invalid-\\377.txt')")
    assert report["linuxReadBefore"] == "XCAST_BINARY_FILE"
    probe("stat", lambda: os.stat(path).st_size)

    def read():
        with open(path, "rb") as stream:
            value = stream.read()
        assert value == b"XCAST_BINARY_FILE", value.hex()
        return value.hex()

    def create():
        candidate = directory + b"/native-\xfd.txt"
        with open(candidate, "xb") as stream:
            stream.write(b"owned")
        os.unlink(candidate)
        return True

    def rename():
        renamed = directory + b"/renamed-\xfe.txt"
        os.rename(path, renamed)
        os.rename(renamed, path)
        return True

    probe("read", read)
    probe("create", create)
    probe("rename-roundtrip", rename)
    extension = ARTIFACTS / "extension"
    (extension / "dist").mkdir(parents=True)
    (extension / "package.json").write_text(json.dumps({
        "name": "binary-file-acceptance", "type": "module",
        "commands": [{"name": name, "title": "Binary File " + name, "mode": "no-view"}
                     for name in ["clipboard", "files"]],
    }))
    encoded_path = json.dumps(base64.b64encode(path).decode())
    (extension / "dist/clipboard.js").write_text('''import {Clipboard, LocalStorage} from '@raycast/api';
export default async function() {
  const path = Buffer.from(%s, 'base64');
  let result;
  try {
    await Clipboard.copy({file: path}, {transient: true});
    const actual = (await Clipboard.read()).file;
    result = {status: Buffer.isBuffer(actual) && actual.equals(path) ? 'passed' : 'failed',
      type: Buffer.isBuffer(actual) ? 'Buffer' : typeof actual,
      actualHex: actual === undefined ? null : Buffer.from(actual).toString('hex')};
  } catch (error) { result = {status: 'rejected', error: String(error)}; }
  await LocalStorage.setItem('clipboard-result', JSON.stringify(result));
}''' % encoded_path)
    (extension / "dist/files.js").write_text('''import {LocalStorage, getApplications, getDefaultApplication, trash} from '@raycast/api';
export default async function() {
  const path = Buffer.from(%s, 'base64');
  const results = {};
  for (const [name, run] of Object.entries({
    applications: async () => ({count: (await getApplications(path)).length}),
    defaultApplication: async () => ({bundleId: (await getDefaultApplication(path)).bundleId}),
    trash: () => trash(path),
  })) {
    try { results[name] = {status: 'returned', value: await run()}; }
    catch (error) { results[name] = {status: 'rejected', error: String(error)}; }
  }
  await LocalStorage.setItem('files-result', JSON.stringify(results));
}''' % encoded_path)
    spec = importlib.util.spec_from_file_location("file_clipboard", ROOT / "scripts/acceptance/clipboard-file-path.py")
    board = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(board)
    backup = board.pasteboard({})
    env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
    try:
        subprocess.run([str(BINARY), "extension-run", str(extension), "clipboard"],
                       env=env, check=True, timeout=60)
    finally:
        restored = board.pasteboard({"items": backup, "expectedFileUrl": "file://" + quote_from_bytes(path, safe="/")})["restored"]
        if restored:
            assert board.pasteboard({}) == backup, "pasteboard restoration differs"
        report["clipboardRestored"] = restored
    subprocess.run([str(BINARY), "extension-run", str(extension), "files"],
                   env=env, check=True, timeout=60)
    stored = next((ARTIFACTS / "data").rglob("storage.json"))
    values = json.loads(stored.read_text())
    report["sdk"] = {"clipboard": json.loads(values["clipboard-result"]),
                     **json.loads(values["files-result"])}
    report["linuxAfterSDKTrash"] = linux("if test -e /probe/$(printf 'invalid-\\377.txt'); then printf present; else printf absent; fi")
    if report["sdk"]["trash"]["status"] == "returned":
        report["sdk"]["trash"]["status"] = ("effect-confirmed" if report["linuxAfterSDKTrash"] == "absent" else "effect-not-confirmed")
    linux("printf XCAST_BINARY_FILE > /probe/$(printf 'invalid-\\377.txt')")
    probe("unlink", lambda: os.unlink(path))
    report["linuxAfterNativeUnlink"] = linux("if test -e /probe/$(printf 'invalid-\\377.txt'); then printf present; else printf absent; fi")
    if report["operations"]["unlink"]["status"] == "passed" and report["linuxAfterNativeUnlink"] != "absent":
        report["operations"]["unlink"]["status"] = "effect-not-confirmed"
    linux("printf XCAST_BINARY_FILE > /probe/$(printf 'invalid-\\377.txt')")
    # Independent Linux oracle: real read, rename and unlink of byte names.
    report["linuxOracle"] = linux("set -e; f=$(printf 'invalid-\\377.txt'); r=$(printf 'renamed-\\376.txt'); "
                                  "test \"$(cat /probe/\"$f\")\" = XCAST_BINARY_FILE; "
                                  "mv /probe/\"$f\" /probe/\"$r\"; "
                                  "test \"$(cat /probe/\"$r\")\" = XCAST_BINARY_FILE; "
                                  "rm /probe/\"$r\"; test -z \"$(ls -A /probe)\"; printf PASS")
    report["nativeStatus"] = ("passed" if all(value["status"] == "passed"
        for value in report["operations"].values()) else "filesystem-blocked")
    report["sdkStatus"] = ("passed" if report["sdk"]["clipboard"]["status"] == "passed"
        and all(report["sdk"][name]["status"] == "returned"
                for name in ["applications", "defaultApplication"])
        and report["sdk"]["trash"]["status"] == "effect-confirmed" else "incomplete")
    report["status"] = ("passed" if report["nativeStatus"] == report["sdkStatus"] == "passed"
        and report["linuxOracle"] == "PASS" and report["clipboardRestored"] else "incomplete")

finally:
    cleanup = subprocess.run(["docker", "volume", "rm", volume], text=True, capture_output=True)
    report["cleanup"] = {"volumeRemoved": cleanup.returncode == 0}
    (ARTIFACTS / "result.json").write_text(json.dumps(report, indent=2) + "\n")
    if cleanup.returncode:
        raise RuntimeError("owned volume cleanup failed: " + cleanup.stderr)
print(report["status"], ARTIFACTS)
