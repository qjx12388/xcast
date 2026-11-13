#!/usr/bin/env python3
"""Check local library operations while all IP networking is denied on macOS."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
PROFILE = '(version 1)(allow default)(deny network* (remote ip "*:*"))'


def check_gui(directory, env):
    helper = Path(directory) / "ax"
    subprocess.run(["swiftc", str(Path(__file__).with_name("native-ax.swift")),
                    "-o", str(helper)], check=True)
    subprocess.run([str(helper), "--check"], check=True)
    with (Path(directory) / "gui.log").open("w") as log:
        gui = subprocess.Popen(["/usr/bin/sandbox-exec", "-p", PROFILE, str(BINARY)],
                               env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def tree():
                assert gui.poll() is None, "offline GUI exited"
                result = subprocess.run([str(helper), str(gui.pid)], capture_output=True, text=True)
                # The process exists briefly before AppKit exposes its window.
                return json.loads(result.stdout) if result.returncode == 0 else []

            def wait(predicate, message):
                deadline = time.monotonic() + 25
                rows = []
                while time.monotonic() < deadline:
                    rows = tree()
                    if predicate(rows):
                        return
                    time.sleep(.15)
                raise AssertionError(f"{message}; last AX labels: {sorted(labels(rows))}")

            def action(operation, label, *args):
                subprocess.run([str(helper), str(gui.pid), operation, label, *args],
                               check=True, stdout=subprocess.DEVNULL)

            def labels(rows):
                return {str(row.get(key, "")) for row in rows for key in ("title", "label", "value")}

            wait(lambda rows: any(row.get("id") == "input" for row in rows), "offline search input")
            subprocess.run(["osascript", "-e", 'tell application "System Events"\n'
                            f'set frontmost of first application process whose unix id is {gui.pid} to true\n'
                            'end tell'], check=True)
            action("set", "input", "Offline acceptance")
            expected = {f"Offline acceptance {kind}" for kind in ("note", "snippet", "link")}
            wait(lambda rows: expected <= labels(rows), "offline local search results")
            action("set", "input", "Refresh Docker Extensions")
            wait(lambda rows: "Refresh Docker Extensions" in labels(rows), "offline Docker refresh action")
            action("press", "Refresh Docker Extensions")
            wait(lambda rows: any("connection failed" in label.lower() for label in labels(rows)),
                 "offline Docker error feedback")
            action("set", "input", "Offline acceptance")
            wait(lambda rows: expected <= labels(rows), "local search after offline Docker failure")
            print("PASS: native local search and error recovery with IP networking denied and no account")
        finally:
            gui.terminate()
            try:
                gui.wait(timeout=10)
            except subprocess.TimeoutExpired:
                gui.kill()
                gui.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gui", action="store_true", help="also check native search and Docker error recovery")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="xcast-offline-") as directory:
        env = {**os.environ, "XCAST_DATA_DIR": directory,
               "XCAST_EXTENSIONS_URL": "http://127.0.0.1:1",
               "XCAST_EXTENSIONS_TOKEN": "unavailable-test-runtime"}
        for name in ("XCAST_ACCESS_TOKEN", "XCAST_REFRESH_TOKEN"):
            env.pop(name, None)

        def run(*args, success=True):
            result = subprocess.run(["/usr/bin/sandbox-exec", "-p", PROFILE,
                                     str(BINARY), *args], env=env,
                                    capture_output=True, text=True, timeout=20)
            assert (result.returncode == 0) == success, (args, result.stderr)
            return result.stdout

        assert json.loads(run("list")) == []
        run("add-note", "Offline acceptance note", "Local body")
        run("add-snippet", "Offline acceptance snippet", "Local snippet")
        run("add-link", "Offline acceptance link", "https://example.com")
        entries = json.loads(run("search", "Offline acceptance"))
        assert len(entries) == 3
        snippet = next(entry for entry in entries if entry["kind"] == "snippet")
        run("snippet-keyword", snippet["id"], ";offline")
        run("snippet-expansion", snippet["id"], "disable")
        run("launcher-shortcut", "Command+Shift+K")
        run("docker-extensions", "refresh", success=False)
        assert len(json.loads(run("search", "Offline acceptance"))) == 3
        if args.gui:
            check_gui(directory, env)
        for entry in entries:
            run("delete", entry["id"])
        remaining = json.loads(run("list"))
        assert not {entry["id"] for entry in entries} & {entry["id"] for entry in remaining}
        assert all(entry["kind"] == "application" for entry in remaining)
        print("PASS: local create/search/edit/delete and settings without account or IP networking; unavailable Docker preserves local library")


if __name__ == "__main__":
    main()
