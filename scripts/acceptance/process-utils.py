#!/usr/bin/env python3
"""Static acceptance checks for process SDK wiring.

The interactive host flow is intentionally run by the desktop acceptance harness;
this script verifies the bridge and Rust module are present and syntactically valid.
"""
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
subprocess.run(["node", "--check", str(ROOT / "extensions/bridge/process.mjs")], check=True)
assert (ROOT / "crates/xcast-desktop/src/extension_process.rs").exists()
assert (ROOT / "extensions/bridge/process.test.mjs").exists()
print("PASS process bridge syntax and host module presence")
