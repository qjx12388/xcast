#!/usr/bin/env python3
"""Acceptance checks for secure password preferences.

The default mode runs a temporary Rust extension fixture against the real
macOS Keychain, removes only its random service item in a cleanup guard, and
never prints the secret. ``--static`` avoids Keychain access. A GUI pass is
still opt-in because it can open consent dialogs.
"""
import argparse
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def check_static():
    extension = (ROOT / "crates/xcast-desktop/src/extension.rs").read_text()
    worker = (ROOT / "extensions/bridge/worker.mjs").read_text()
    sdk = (ROOT / "extensions/bridge/sdk.mjs").read_text()
    checks = {
        "host writes preferences to Keychain": "preference_keychain_set(directory" in extension,
        "host reads preferences from Keychain": "preference_keychain_get(directory" in extension,
        "legacy JSON removal follows successful write": bool(re.search(
            r"preference_keychain_set\(directory, scope, command, name, &value\)\?;\s*"
            r"object\.remove\(name\)", extension, re.S)),
        "worker receives invoke preferences": "preferences: request.preferences" in worker,
        "SDK reads runtime preferences": "current().preferences" in sdk,
    }
    failed = [name for name, passed in checks.items() if not passed]
    for name, passed in checks.items():
        print(f"{'PASS' if passed else 'FAIL'} {name}")
    if failed:
        raise SystemExit("secure preference static acceptance failed")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--static", action="store_true",
                        help="only run source-level checks")
    parser.add_argument("--gui", action="store_true",
                        help="print the manual Keychain/UI procedure; never runs it automatically")
    args = parser.parse_args()
    check_static()
    if not args.static and not args.gui:
        print("Running real temporary-extension Keychain migration test (no secret output)...")
        completed = subprocess.run([
            "cargo", "test", "-p", "xcast-desktop",
            "password_preferences_migrate_to_keychain_without_plaintext_storage",
            "--", "--nocapture",
        ], cwd=ROOT)
        if completed.returncode:
            raise SystemExit(completed.returncode)
        print("PASS real Keychain migration/round-trip test")
    if args.gui:
        print("MANUAL ONLY: launch an extension with text and password preferences, "
              "enter a password, confirm preferences.json contains no password, "
              "then reopen the command and verify getPreferenceValues() restores it.")
        print("This step requires an unlocked macOS session and may show Keychain consent.")
    elif args.static:
        print("PASS static secure-preference checks (Keychain/UI not run)")
    else:
        print("PASS secure-preference checks (real Keychain; preference editor UI not run)")


if __name__ == "__main__":
    main()
