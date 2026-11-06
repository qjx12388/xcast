#!/usr/bin/env python3
"""Deterministic StreamJSON bridge acceptance.

The node tests exercise the same worker/host transport used by the macOS window;
the optional XCAST_REAL_WINDOW=1 mode is reserved for the bundle-level launcher.
"""
from pathlib import Path
import os
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
if os.environ.get("XCAST_REAL_WINDOW"):
    raise SystemExit("XCAST_REAL_WINDOW requires the bundle acceptance harness")
result = subprocess.run(["node", "--test", "extensions/bridge/stream-json.test.mjs"], cwd=ROOT)
if result.returncode:
    raise SystemExit(result.returncode)
print("PASS stream-json worker/host transport, file URL, pagination, and chunked response")
