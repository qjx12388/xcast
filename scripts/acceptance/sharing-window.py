#!/usr/bin/env python3
"""Native sharing acceptance, invoked by store-registry.py with an isolated account/data directory."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"


def run(*args, **kwargs):
    return subprocess.check_output([str(arg) for arg in args], text=True, **kwargs).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--team", required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / "result.json").unlink(missing_ok=True)
    assert os.environ["XCAST_SAAS_KEYCHAIN_SERVICE"].startswith("dev.xcast.acceptance.")
    assert BINARY.is_file(), "Run scripts/bundle-macos.sh first"
    gui = None
    original_source = None
    with tempfile.TemporaryDirectory(prefix="xcast-sharing-tools-") as temp:
        helper, ocr = Path(temp) / "helper", Path(temp) / "ocr"
        for source, destination in (("text-expansion-fixture.swift", helper), ("oauth-callback.swift", ocr)):
            run("swiftc", Path(__file__).with_name(source), "-o", destination)
        run(ocr, "--check")

        def wait_for(predicate, label, seconds=25):
            deadline = time.monotonic() + seconds
            while time.monotonic() < deadline:
                if predicate():
                    return
                time.sleep(.15)
            raise AssertionError(f"{label}; inspect {output}")

        def osa(body):
            return run("osascript", "-e", 'tell application "System Events"\n'
                       f'set p to first application process whose unix id is {gui.pid}\n'
                       'set frontmost of p to true\n' + body + '\nend tell')

        def key(code, modifiers=""):
            osa(f'tell p to key code {code}' + (f" using {modifiers}" if modifiers else ""))

        def text(value):
            osa('tell p to keystroke ' + json.dumps(value))

        def capture(name, markers):
            path = output / f"{name}.png"

            def matches():
                wid = run(helper, "window", gui.pid)
                run("screencapture", "-x", "-l", wid, path)
                content = run(ocr, "--read", path)
                path.with_suffix(".txt").write_text(content)
                normalized = " ".join(content.lower().split())
                return all(" ".join(marker.lower().split()) in normalized for marker in markers) and "no matching actions" not in normalized

            wait_for(matches, name)

        def action(title):
            key(40, "command down")
            text(title)
            capture("action-" + title.lower().replace(" ", "-"), [title])
            key(36)

        def shares():
            req = urllib.request.Request(os.environ["XCAST_SYNC_URL"] + f"/v1/teams/{args.team}/shared",
                headers={"Authorization": "Bearer " + os.environ["XCAST_SYNC_TOKEN"]})
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=5) as response:
                return json.load(response)

        def local_entries():
            return json.loads(run(BINARY, "list"))

        try:
            original_source = run(helper, "source")
            run(helper, "source", "com.apple.keylayout.ABC")
            with (output / "native.log").open("w") as log:
                gui = subprocess.Popen([str(BINARY)], stdout=log, stderr=subprocess.STDOUT)
                wait_for(lambda: subprocess.run([str(helper), "window", str(gui.pid)], capture_output=True).returncode == 0, "launcher", seconds=60)
                osa('perform action "AXRaise" of window 1 of p')
                run(helper, "click-window", gui.pid, 300, 40)
                text("Shared Items")
                capture("root-command", ["Shared Items", "Share Quicklinks and Snippets"])
                key(36)
                capture("teams", ["Sharing acceptance", "Shared Items"])
                before_team_sync = local_entries()
                action("Sync tracked imports")
                capture("team-revocation-sync", ["Revocation sync:", "edited copies kept"])
                assert local_entries() == before_team_sync, "sync removed an active share"
                key(53)
                action("Shared Items")
                capture("catalog", ["Shared Docs", "Shared Greeting", "Import tracked copy"])
                original_shares = shares()
                action("Share local item")
                capture("publish-form", ["Item to share with every team member", "Share copy with team"])
                key(36, "command down")
                wait_for(lambda: len(shares()) == len(original_shares) + 1, "publish snapshot")
                capture("published", ["Copy shared with team"])
                key(36, "{command down, shift down}")
                capture("refreshed", ["Shared Docs", "Import tracked copy"])
                text("example.invalid")
                capture("filtered", ["Shared Docs", "https://example.invalid/{query}", "Import tracked copy"])
                assert "local.invalid" not in (output / "filtered.txt").read_text()
                before = local_entries()
                key(36)
                wait_for(lambda: len(local_entries()) == len(before) + 1, "import local copy")
                after = local_entries()
                assert all(entry in after for entry in before), "native import overwrote an existing item"
                imported = [entry for entry in after if entry not in before]
                assert len(imported) == 1 and imported[0]["title"] == "Shared Docs (shared copy)"
                assert imported[0]["target"] == "https://example.invalid/{query}"
                capture("imported", ["Imported Shared Docs"])
                # Explicit removal of a member-owned snapshot; imported local copies survive.
                key(0, "command down")
                text("Original local text")
                capture("member-share", ["Shared Greeting", "Original local text"])
                key(36)
                wait_for(lambda: len(local_entries()) == len(after) + 1, "import member-owned tracked copy")
                count = len(shares())
                action("Remove shared copy")
                wait_for(lambda: len(shares()) == count - 1, "remove snapshot")
                capture("removed", ["Shared copy removed"])
                assert all(entry in local_entries() for entry in after)
                key(53)
                action("Sync tracked imports")
                capture("revocation-sync", ["Revocation sync: 1 removed", "0 edited copies kept"])
                assert local_entries() == after
            (output / "result.json").write_text(json.dumps({"status": "passed", "checks": [
                "team selection", "catalog search", "explicit publish", "refresh", "explicit import",
                "local originals preserved", "remove shared snapshot", "tracked copy revoked on explicit sync"],
                "binary_sha256": hashlib.sha256(BINARY.read_bytes()).hexdigest()}, indent=2) + "\n")
            print("PASS native sharing: team, search, publish, tracked import, remove, revocation sync, local preservation")
        finally:
            if gui and gui.poll() is None:
                gui.terminate()
                try:
                    gui.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    gui.kill()
                    gui.wait(timeout=5)
            if original_source:
                run(helper, "source", original_source)


if __name__ == "__main__":
    main()
