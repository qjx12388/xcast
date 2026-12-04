#!/usr/bin/env python3
"""Serial native Store UI acceptance; requires an unlocked Mac and GUI permissions."""
import argparse
import errno
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import plistlib
import shlex
import signal
import shutil
import subprocess
import tempfile
import tarfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--output", type=Path)
parser.add_argument("--online", action="store_true", help="run isolated signed online catalog scenario")
args = parser.parse_args()
ARTIFACTS = (args.output or Path(tempfile.mkdtemp(prefix="xcast-store-window-"))).resolve()
ARTIFACTS.mkdir(parents=True, exist_ok=True)
(ARTIFACTS / "result.json").unlink(missing_ok=True)
# Never register fixtures in the user's database, including on a repeated run.
# Browser-bridge Unix sockets require a short absolute data path on macOS.
DATA = Path(tempfile.mkdtemp(prefix="xcast-store-data-"))
ENV = {**os.environ, "XCAST_DATA_DIR": str(DATA)}
HELPER, OCR = ARTIFACTS / "window-helper", ARTIFACTS / "ocr-helper"
gui = None
log = None
original_source = None


def run(*command, **kwargs):
    return subprocess.run([str(c) for c in command], check=True, **kwargs)


def wait_for(predicate, label, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def osa(body):
    script = (f'tell application "System Events"\n'
              f'set p to first application process whose unix id is {gui.pid}\n'
              'set frontmost of p to true\n' + body + '\nend tell')
    run("osascript", "-e", script, stdout=subprocess.DEVNULL)


def key(code, modifiers=""):
    osa(f'tell p to key code {code}' + (f" using {modifiers}" if modifiers else ""))


def type_text(text):
    osa(f'tell p to keystroke {json.dumps(text)}')


def capture(name, expected):
    path = ARTIFACTS / f"{name}.png"

    def matches():
        wid = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        run("screencapture", "-x", "-l", wid, path)
        text = subprocess.check_output([str(OCR), "--read", str(path)], text=True, timeout=8)
        path.with_suffix(".txt").write_text(text)
        normalized = text.lower().replace("o local extension", "0 local extension")
        return (all(marker.lower() in normalized for marker in expected)
                and not (name.startswith("action-") and "no matching actions" in normalized))

    wait_for(matches, f"{name}: {expected}")


def stop():
    global gui, log
    if gui is not None and gui.poll() is None:
        gui.send_signal(signal.SIGTERM)
        try:
            gui.wait(timeout=5)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait(timeout=5)
    if log is not None:
        log.close()
    gui, log = None, None


def start(name):
    global gui, log
    log = (ARTIFACTS / f"{name}.log").open("w")
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)],
                                   capture_output=True).returncode == 0, "launcher window")
    osa('perform action "AXRaise" of window 1 of p')
    run(HELPER, "click-window", gui.pid, "300", "40")
    capture(f"{name}-root", ["Search apps and commands"])


def open_store(name):
    key(0, "command down")
    key(51)
    type_text("Browse Extension Store")
    capture(f"{name}-command", ["Browse Extension Store"])
    key(36)
    capture(f"{name}-welcome", ["Discover", "Extension Store"])


def store_action(title):
    key(40, "command down")
    type_text(title)
    capture("action-" + title.lower().replace(" ", "-"), [title])
    key(36)


def pick_directory(directory):
    # Exercise the real NSOpenPanel, including its Go to Folder sheet.
    time.sleep(.6)
    modal_key(5, "{command down, shift down}")
    time.sleep(.4)
    modal_key(0, "command down")
    run("osascript", "-e", 'tell application "System Events" to keystroke ' + json.dumps(str(directory)))
    modal_key(36)
    time.sleep(.6)
    modal_key(36)


def modal_key(code, modifiers=""):
    # Keep focus on the native panel rather than activating the launcher behind it.
    run("osascript", "-e", 'tell application "System Events" to key code ' + str(code)
        + (f" using {modifiers}" if modifiers else ""))


def dialog_button(title):
    # Native panels may be separate windows; click their labeled AX button.
    def click():
        script = ('tell application "System Events"\n'
                  f'set p to first application process whose unix id is {gui.pid}\n'
                  'set windowItems to every window of p\n'
                  'repeat with w in windowItems\n'
                  'set allItems to entire contents of w\n'
                  'repeat with itemRef in allItems\ntry\n'
                  f'if role of itemRef is "AXButton" and name of itemRef is {json.dumps(title)} then\n'
                  'click itemRef\nreturn "clicked"\nend if\nend try\nend repeat\nend repeat\n'
                  'return "waiting"\nend tell')
        return subprocess.check_output(["osascript", "-e", script], text=True).strip() == "clicked"
    wait_for(click, f"native {title} button")


def registrations():
    return json.loads(subprocess.check_output([str(BINARY), "list"], env=ENV, text=True))


def online_acceptance():
    """Exercise the native UI against a signed, loopback-only fixture registry."""
    key_file = ARTIFACTS / "fixture-private.pem"
    public_file = ARTIFACTS / "fixture-public.der"
    run("openssl", "genpkey", "-algorithm", "ED25519", "-out", key_file)
    run("openssl", "pkey", "-in", key_file, "-pubout", "-outform", "DER", "-out", public_file)
    public_key = public_file.read_bytes()[-32:].hex()
    marker = ARTIFACTS / "online-command-executed"
    state = {"offline": False}

    def publish(version):
        payload = io.BytesIO()
        manifest = {"name": "acceptance-online", "title": "Online Acceptance",
                    "version": version, "commands": [{"name": "probe", "title": "Online Acceptance Command", "mode": "view"}]}
        with tarfile.open(fileobj=payload, mode="w:gz") as archive:
            for name, data in (("package.json", json.dumps(manifest).encode()),
                               ("dist/probe.js", ('require("fs").writeFileSync(' + json.dumps(str(marker)) + ', "executed");').encode())):
                info = tarfile.TarInfo(name)
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
        archive_bytes = payload.getvalue()
        package = {"name": "acceptance-online", "publisher_account_id": "d26da655-e370-4a6b-bae1-f31b90a7b6cc",
                   "version": version, "sha256": hashlib.sha256(archive_bytes).hexdigest(),
                   "size_bytes": len(archive_bytes), "min_xcast_version": "0.1.0",
                   "tarball_path": "/packages/acceptance-online.tar.gz"}
        body = json.dumps({"generated_at": int(time.time()), "packages": [package]}, separators=(",", ":")).encode()
        index_path, signature_path = ARTIFACTS / "fixture-index.json", ARTIFACTS / "fixture-signature"
        index_path.write_bytes(body)
        run("openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key_file, "-in", index_path, "-out", signature_path)
        state.update(index=body, signature=signature_path.read_bytes().hex(), archive=archive_bytes)

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if state["offline"]:
                self.send_error(503)
                return
            if self.path == "/v1/store/index":
                body = state["index"]
                self.send_response(200)
                self.send_header("X-XCast-Signature", state["signature"])
            elif self.path == "/packages/acceptance-online.tar.gz":
                body = state["archive"]
                self.send_response(200)
            else:
                self.send_error(404)
                return
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    publish("1.0.0")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    ENV.update(XCAST_STORE_URL=f"http://127.0.0.1:{server.server_port}", XCAST_STORE_PUBLIC_KEY=public_key)
    try:
        start("online")
        open_store("online")
        type_text("acceptance-online")
        capture("online-search", ["acceptance-online", "Available"])
        store_action("Install")
        capture("install-confirmation", ["Install Extension", "Cancel"])
        dialog_button("Cancel")
        assert not any(e["title"] == "Online Acceptance Command" for e in registrations())
        store_action("Install")
        dialog_button("Continue")
        wait_for(lambda: any(e["title"] == "Online Acceptance Command" for e in registrations()), "online install")
        capture("online-installed", ["acceptance-online", "Installed"])
        managed = DATA / "store/extensions/acceptance-online"
        assert managed.is_dir()
        storage = DATA / "extensions" / hashlib.sha256(str(managed.resolve()).encode()).hexdigest()
        storage.mkdir(parents=True, exist_ok=True)
        saved = storage / "saved-data-marker"
        saved.write_text("preserved")
        publish("2.0.0")
        store_action("Refresh Store")
        capture("online-update-available", ["acceptance-online", "Update available"])
        store_action("Update")
        capture("update-confirmation", ["Update Extension", "Cancel"])
        dialog_button("Continue")
        def updated():
            try:
                return json.loads((managed / "package.json").read_text())["version"] == "2.0.0"
            except (OSError, ValueError, KeyError):
                return False
        wait_for(updated, "online update")
        capture("online-updated", ["acceptance-online", "Installed"])
        key(0, "command down")
        type_text("Online Acceptance Command")
        capture("installed-command-search", ["acceptance-online", "Installed"])
        state["offline"] = True
        store_action("Refresh Store")
        capture("offline-installed", ["acceptance-online", "Installed"])
        store_action("Remove")
        capture("remove-confirmation", ["Remove Extension", "Cancel"])
        dialog_button("Cancel")
        assert managed.is_dir()
        store_action("Remove")
        dialog_button("Remove")
        wait_for(lambda: not managed.exists(), "online removal")
        assert not any(e["title"] == "Online Acceptance Command" for e in registrations())
        assert saved.read_text() == "preserved"
        assert not marker.exists(), "Store browsing executed extension code"
        capture("online-removed", ["No matching extensions"])
        (ARTIFACTS / "result.json").write_text(json.dumps({"result": "passed", "catalog": "signed fixture",
            "checks": ["online search", "install cancellation", "install", "update", "installed command search", "offline management", "remove cancellation", "remove", "saved data preserved"]}, indent=2) + "\n")
        print(f"PASS signed online Store UI; artifacts {ARTIFACTS}")
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


try:
    assert BINARY.is_file(), "Build scripts/bundle-macos.sh first"
    for source, output in (("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", OCR)):
        run("swiftc", Path(__file__).with_name(source), "-o", output)
    run(OCR, "--check")
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    run(HELPER, "source", "com.apple.keylayout.ABC")
    if args.online:
        online_acceptance()
        raise SystemExit(0)
    start("empty")
    open_store("empty")
    capture("empty-local-catalog", ["0 local extension"])
    stop()

    marker = ARTIFACTS / "extension-executed"
    for name, title, commands in (
        ("alpha-tools.app", "Alpha Tools", ["Find Notes", "Open Notes"]),
        ("beta-tools", "Beta Tools", ["Beta Command"]),
    ):
        directory = ARTIFACTS / name
        (directory / "dist").mkdir(parents=True, exist_ok=True)
        manifest = {"name": name, "title": title, "version": "1.2.3", "author": "Local Author",
                    "description": f"{title} local acceptance package", "commands": []}
        for index, title in enumerate(commands):
            command = f"command-{index}"
            manifest["commands"].append({"name": command, "title": title, "mode": "view"})
            (directory / "dist" / f"{command}.js").write_text(
                'require("fs").writeFileSync(' + json.dumps(str(marker)) + ', "executed");\n')
        (directory / "package.json").write_text(json.dumps(manifest))
        if name.endswith(".app"):
            # Revealing an extension that is also an app bundle must never launch it.
            executable = directory / "Contents/MacOS/acceptance-marker"
            executable.parent.mkdir(parents=True, exist_ok=True)
            executable.write_text("#!/bin/sh\nprintf executed > " + shlex.quote(str(marker)) + "\n")
            executable.chmod(0o755)
            (directory / "Contents/Info.plist").write_bytes(plistlib.dumps({
                "CFBundleExecutable": executable.name,
                "CFBundleIdentifier": "org.xcast.acceptance.store-reveal",
                "CFBundlePackageType": "APPL",
            }))
        run(BINARY, "extension-add", directory, env=ENV)
    # Existing registrations survive a missing/corrupt manifest.
    (ARTIFACTS / "beta-tools/package.json").write_text("{invalid")
    start("installed")
    open_store("installed")
    capture("local-catalog", ["2 local extension", "Alpha Tools", "beta-tools"])
    key(125)
    capture("package-details", ["Local Author", "1.2.3", "Find Notes, Open Notes"])
    key(125)
    capture("unavailable-metadata", ["missing or invalid"])
    key(126)
    capture("keyboard-up", ["Local Author"])
    type_text("find notes")
    capture("search-command", ["Alpha Tools", "Local Author"])
    key(40, "command down")
    capture("package-actions", ["Show Extension Folder", "Add Local Extension", "Refresh Store"])
    key(53)
    finder_ids = subprocess.check_output([
        "osascript", "-e", 'tell application "Finder" to get id of every Finder window'
    ], text=True).strip()
    key(36)

    def selected_folder_is_revealed():
        result = subprocess.run([
            "osascript", "-e", 'tell application "Finder" to get POSIX path of '
            '(item 1 of (get selection) as alias)'
        ], text=True, capture_output=True)
        return result.returncode == 0 and result.stdout.strip().rstrip("/") == str((ARTIFACTS / "alpha-tools.app").resolve())

    wait_for(selected_folder_is_revealed, "Finder reveals the selected package folder")
    assert not marker.exists(), "Show Extension Folder launched the selected app bundle"
    # Close only windows created by this acceptance check.
    run("osascript", "-e", 'tell application "Finder"\n'
        f'set originalIDs to {{{finder_ids}}}\n'
        'repeat with w in (get every Finder window)\n'
        'if id of w is not in originalIDs then close w\n'
        'end repeat\nend tell')
    osa('perform action "AXRaise" of window 1 of p')
    capture("show-selected-folder", ["Alpha Tools", "Local Author"])
    key(0, "command down")
    type_text("does-not-exist")
    capture("no-matches", ["No matching extensions"])
    key(0, "command down")
    key(51)
    capture("search-cleared", ["Discover", "2 local extension"])
    # Click the second package, independent of the previous keyboard selection.
    run(HELPER, "click-window", gui.pid, "120", "267")
    capture("mouse-selection", ["missing or invalid"])
    key(53)
    capture("back-to-root", ["Run Command", "Browse Extension Store"])
    open_store("reopened")

    # No-match results retain the global actions. Cancellation must not register.
    directory = ARTIFACTS / "gamma-tools"
    (directory / "dist").mkdir(parents=True, exist_ok=True)
    (directory / "package.json").write_text(json.dumps({
        "name": "gamma-tools", "title": "Gamma Tools", "version": "1.0.0",
        "commands": [{"name": "gamma", "title": "Gamma Acceptance Command", "mode": "view"}],
    }))
    (directory / "dist/gamma.js").write_text(
        'require("fs").writeFileSync(' + json.dumps(str(marker)) + ', "executed");\n')
    type_text("gamma")
    capture("add-from-no-matches", ["No matching extensions"])
    store_action("Add Local Extension")
    dialog_button("Cancel")
    capture("cancelled-picker", ["No matching extensions"])
    assert not any(entry["title"] == "Gamma Acceptance Command" for entry in registrations())
    store_action("Add Local Extension")
    pick_directory(directory)
    capture("local-trust-confirmation", ["Add Local Extension", "Cancel"])
    dialog_button("Cancel")
    capture("cancelled-add", ["No matching extensions"])
    assert not any(entry["title"] == "Gamma Acceptance Command" for entry in registrations())

    # Hold the approved registration in its background manifest read so Refresh
    # and a repeated Add can be exercised before completion, without timing races.
    gamma_manifest = directory / "package.json"
    manifest_text = gamma_manifest.read_text()
    gamma_manifest.unlink()
    os.mkfifo(gamma_manifest)
    store_action("Add Local Extension")
    pick_directory(directory)
    capture("local-trust-confirmation-again", ["Add Local Extension", "Cancel"])
    dialog_button("Add Local Extension")
    capture("registration-pending", ["Adding local extension", "No matching extensions"])
    store_action("Add Local Extension")
    capture("duplicate-add-pending", ["operation is in progress", "No matching extensions"])
    assert not any(entry["title"] == "Gamma Acceptance Command" for entry in registrations())
    store_action("Refresh Store")
    capture("refresh-during-registration", ["No matching extensions"])

    def release_manifest():
        try:
            fd = os.open(gamma_manifest, os.O_WRONLY | os.O_NONBLOCK)
        except OSError as error:
            if error.errno == errno.ENXIO:
                return False
            raise
        try:
            os.write(fd, manifest_text.encode())
        finally:
            os.close(fd)
        gamma_manifest.unlink()
        gamma_manifest.write_text(manifest_text)
        return True

    wait_for(release_manifest, "background registration reads manifest")
    # Completion refreshes even after Refresh changed the load generation.
    capture("local-add-success", ["Gamma Tools"])
    assert any(entry["title"] == "Gamma Acceptance Command" for entry in registrations())
    # A long location stays within its row; hover preserves access to the full path.
    run(HELPER, "move-window", gui.pid, "650", "336")
    capture("local-location-tooltip", [str(directory)])
    run(HELPER, "move-window", gui.pid, "300", "40")

    key(0, "command down")
    type_text("alpha")
    capture("before-refresh", ["Alpha Tools", "1.2.3"])
    alpha_manifest = ARTIFACTS / "alpha-tools.app/package.json"
    manifest = json.loads(alpha_manifest.read_text())
    manifest["version"] = "1.2.4"
    alpha_manifest.write_text(json.dumps(manifest))
    store_action("Refresh Store")
    capture("refresh-keeps-query", ["Alpha Tools", "1.2.4"])

    # An invalid package fails visibly without damaging existing registrations.
    store_action("Add Local Extension")
    pick_directory(ARTIFACTS / "beta-tools")
    capture("invalid-package-confirmation", ["Add Local Extension", "Cancel"])
    dialog_button("Add Local Extension")
    capture("invalid-package-error", ["failed"])
    assert any(entry["title"] == "Gamma Acceptance Command" for entry in registrations())
    store_action("Remove")
    capture("local-remove-confirmation", ["Remove Extension", "Cancel"])
    dialog_button("Cancel")
    assert any(entry["title"] == "Find Notes" for entry in registrations())
    store_action("Remove")
    dialog_button("Remove")
    wait_for(lambda: not any(entry["title"] == "Find Notes" for entry in registrations()), "local unregistration")
    assert alpha_manifest.is_file(), "local removal deleted source files"
    capture("local-removed", ["No matching extensions"])
    key(53)
    capture("back-to-root-final", ["Run Command", "Browse Extension Store"])
    key(0, "command down")
    key(51)
    type_text("Gamma Acceptance Command")
    capture("added-root-command", ["Gamma Acceptance Command"])
    assert not marker.exists(), "Store browsing executed extension code"
    assert gui.poll() is None, "launcher exited"
    (ARTIFACTS / "result.json").write_text(json.dumps({
        "result": "passed", "catalog": "local only", "executedExtensions": False,
        "checks": ["root command", "empty catalog", "grouped local packages", "details",
                   "up/down", "command search", "no matches", "clear", "mouse selection",
                   "missing metadata", "actions", "show selected folder", "escape/back", "reopen",
                   "add from no matches", "cancel picker", "cancel confirmation", "local addition",
                   "duplicate add while pending", "refresh during registration", "long location tooltip",
                   "refresh keeps query", "invalid package", "local remove cancellation",
                   "local unregistration preserves source", "added root command"],
    }, indent=2) + "\n")
    print(f"PASS native Store UI; artifacts {ARTIFACTS}")
finally:
    stop()
    if original_source:
        run(HELPER, "source", original_source)
    shutil.rmtree(DATA)
