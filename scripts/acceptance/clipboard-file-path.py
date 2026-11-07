#!/usr/bin/env python3
"""Manual SDK file clipboard roundtrip; preserve captured pasteboard bytes."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
BOARD = r'''
ObjC.import('AppKit'); ObjC.import('Foundation');
function run() {
  const input = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  const request = JSON.parse(ObjC.unwrap($.NSString.alloc.initWithDataEncoding(input, $.NSUTF8StringEncoding)));
  const board = $.NSPasteboard.generalPasteboard;
  if (request.items !== undefined) {
    const changeCount = board.changeCount;
    const fileURL = ObjC.unwrap(board.stringForType($('public.file-url'))) ||
      ObjC.unwrap(board.stringForType($('dev.xcast.file-url')));
    if (!fileURL || fileURL !== request.expectedFileUrl ||
        !board.types.containsObject($('org.nspasteboard.TransientType')))
      return '{"restored":false}';
    const items = $.NSMutableArray.alloc.init;
    for (const saved of request.items) {
      const item = $.NSPasteboardItem.alloc.init;
      for (const [type, encoded] of saved) {
        const data = $.NSData.alloc.initWithBase64EncodedStringOptions($(encoded), 0);
        if (!data || !item.setDataForType(data, $(type))) throw Error('restore item failed');
      }
      items.addObject(item);
    }
    if (board.changeCount !== changeCount) return '{"restored":false}';
    board.clearContents;
    if (items.count && !board.writeObjects(items)) throw Error('restore board failed');
    return '{"restored":true}';
  }
  const saved = [], items = board.pasteboardItems;
  for (let i = 0; items && i < items.count; i++) {
    const item = items.objectAtIndex(i), types = item.types, values = [];
    for (let j = 0; j < types.count; j++) {
      const type = types.objectAtIndex(j), data = item.dataForType(type);
      if (!data) throw Error('cannot preserve pasteboard type');
      values.push([ObjC.unwrap(type), ObjC.unwrap(data.base64EncodedStringWithOptions(0))]);
    }
    saved.push(values);
  }
  return JSON.stringify(saved);
}'''


def pasteboard(request):
    result = subprocess.run(["osascript", "-l", "JavaScript", "-e", BOARD],
                            input=json.dumps(request), text=True, capture_output=True, check=True)
    return json.loads(result.stdout)


def main():
    with tempfile.TemporaryDirectory(prefix="xcast-clipboard-file-", dir="/tmp") as directory:
        base = Path(directory).resolve()
        selected = base / "selected 空格 % #.txt"
        selected.write_text("XCAST_CLIPBOARD_FILE")
        extension = base / "extension"
        (extension / "dist").mkdir(parents=True)
        (extension / "package.json").write_text(json.dumps({
            "name": "clipboard-file-acceptance", "type": "module",
            "commands": [{"name": "check", "title": "Clipboard File Acceptance", "mode": "no-view"}],
        }))
        (extension / "dist/check.js").write_text('''import {Clipboard, LocalStorage} from '@raycast/api';
    export default async function() {
      const expected = %s;
      for (const file of [expected, Buffer.from(expected), new URL(%s)]) {
        await Clipboard.copy({file}, {transient: true});
        const actual = await Clipboard.read();
        if (actual.file !== expected) throw Error('file clipboard path did not roundtrip');
      }
      await LocalStorage.setItem('result', 'PASS');
    }''' % (json.dumps(str(selected)), json.dumps(selected.as_uri())))
        env = {**os.environ, "XCAST_DATA_DIR": str(base / "data")}
        backup = pasteboard({})  # Keep private clipboard data in memory only.
        try:
            subprocess.run([str(BINARY), "extension-run", str(extension), "check"],
                           env=env, check=True, timeout=60)
            identity = hashlib.sha256(str(extension).encode()).hexdigest()
            storage = base / "data/extensions" / identity / "storage.json"
            assert json.loads(storage.read_text())["result"] == "PASS"
        finally:
            restored = pasteboard({"items": backup, "expectedFileUrl": selected.as_uri()})["restored"]
            if restored:
                assert pasteboard({}) == backup, "pasteboard restore differs"
                print("PASS captured bytes of all original pasteboard types restored")
            else:
                print("Pasteboard no longer owned by this test; current data retained")
        print("PASS native SDK file clipboard: string, Buffer and file URL; Unicode/space/%/# preserved")


if __name__ == "__main__":
    main()
