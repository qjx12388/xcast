#!/usr/bin/env python3
"""Native acceptance fixture for small Grid card label layout.

This fixture needs a logged-in macOS GUI session with Accessibility and Screen
Recording permission. It mounts eight small cards with deliberately long
titles/subtitles and captures the real launcher window. OCR checks that the
Grid has mounted; inspect the retained screenshot for eight distinct cards,
single-line ellipsis and labels/accessories staying inside card boundaries.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-grid-small-labels-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "grid-small-labels-acceptance",
    "type": "module",
    "commands": [{"name": "small-grid", "title": "Small Grid Labels Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/small-grid.js").write_text(r'''
import React from 'react';
import {Grid, Icon} from '@raycast/api';

const cards = Array.from({length: 8}, (_, index) => {
  const number = String(index + 1).padStart(2, '0');
  return React.createElement(Grid.Item, {
    key: `card-${number}`,
    id: `card-${number}`,
    content: Icon.Circle,
    title: `SMALL-${number} LONG TITLE FOR ELLIPSIS`,
    subtitle: `SUB-${number} LONG SUBTITLE FOR ELLIPSIS`,
    accessory: {icon: Icon.Star},
  });
});

export default function Command() {
  return React.createElement(Grid, {itemSize: Grid.ItemSize.Small}, cards);
}
''')
subprocess.run(["node", "--check", str(EXTENSION / "dist/small-grid.js")], check=True)

ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Small Grid Labels Acceptance"}
GUI = None
WINDOW_ID = None
LOG = (ARTIFACTS / "launcher.log").open("w")


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def capture():
    image = ARTIFACTS / "grid-small-labels.png"

    def visible():
        subprocess.run(["screencapture", "-x", "-l", WINDOW_ID, str(image)], check=True)
        try:
            text = subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=8)
        except subprocess.TimeoutExpired:
            return False
        compact = "".join(text.split()).lower()
        # Eight small cards leave only ~35 px for labels: full prefixes must
        # truncate, so OCR cannot require the original title to remain visible.
        expected = ["Small Grid Labels Acceptance", "Search extension", "Return: No action"]
        return (all("".join(value.split()).lower() in compact for value in expected)
                and "longtitleforellipsis" not in compact
                and "longsubtitleforellipsis" not in compact)

    wait_for(visible, "small Grid mount OCR", seconds=25)
    print(f"PASS: small Grid mount OCR; inspect eight-card layout in artifacts {ARTIFACTS}", flush=True)


parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true",
                    help="validate fixture generation without opening a window")
if parser.parse_args().static:
    print(f"PASS static small Grid labels fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    GUI = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(GUI.pid)], capture_output=True).returncode == 0,
             "launcher window")
    WINDOW_ID = subprocess.check_output([str(HELPER), "window", str(GUI.pid)], text=True).strip()
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
        set targetProcess to first application process whose unix id is {GUI.pid}
        set frontmost of targetProcess to true
        perform action "AXRaise" of window 1 of targetProcess
    end tell'''], check=True)
    subprocess.run([str(HELPER), "click-window", str(GUI.pid), "300", "40"], check=True)
    capture()
finally:
    if GUI is not None:
        GUI.terminate()
        GUI.wait(timeout=10)
    LOG.close()
    if 'original_source' in locals() and original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
