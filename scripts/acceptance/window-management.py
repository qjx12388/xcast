#!/usr/bin/env python3
"""Serial macOS acceptance for WindowManagement bounds, fullscreen and Spaces.

This deliberately uses an XCast-owned AppKit fixture and the built native helper;
it never targets an unrelated user's window. Run manually only with Accessibility
permission granted to the test binary/host.
"""
import json, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-window-management-", dir="/tmp"))
FIXTURE = ARTIFACTS / "owned-fixture"
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/window-management-fixture.swift"), "-o", str(FIXTURE)], check=True)
OCR = ARTIFACTS / "ocr-helper"
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/oauth-callback.swift"), "-o", str(OCR)], check=True)
WINDOW_HELPER = ARTIFACTS / "window-helper"
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/text-expansion-fixture.swift"), "-o", str(WINDOW_HELPER)], check=True)
helpers = list((ROOT / "target/debug/build").glob("xcast-desktop-*/out/xcast-window-management"))
if not helpers:
    raise SystemExit("build xcast-desktop first")
helper = max(helpers, key=lambda path: path.stat().st_mtime)
fixture = subprocess.Popen([str(FIXTURE)])

def capture_owned(label):
    window = subprocess.check_output([str(WINDOW_HELPER), "window", str(fixture.pid)], text=True).strip()
    image = ARTIFACTS / f"{label}.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    text = subprocess.check_output([str(OCR), "--read", str(image)], text=True)
    assert "Window Management" in text or "XCast" in text, f"owned fixture identity missing in {label}: {text!r}"
    return text

def wait_for_owned_window(require_bounds=True, timeout=20):
    """Wait until the host helper can see the fixture before starting SDK work.

    The SDK path starts a second XCast process.  Without this barrier that
    process can invoke the command before AppKit has published the fixture in
    the window server, producing a misleading "not found"/fullscreen result.
    """
    deadline = time.time() + timeout
    last_windows = []
    while time.time() < deadline:
        try:
            windows = call("windows")
            last_windows = windows
        except (OSError, subprocess.CalledProcessError, json.JSONDecodeError):
            windows = []
        owned = next((item for item in windows
                      if item.get("title") == "XCast Window Management Owned Fixture"), None)
        if owned and owned.get("desktopId", "").startswith(("space:", "screen:")):
            bounds = owned.get("bounds")
            if not require_bounds or isinstance(bounds, dict):
                return owned
        time.sleep(.2)
    suffix = " with regular bounds" if require_bounds else ""
    observed = [
        {
            "title": item.get("title"),
            "id": item.get("id"),
            "desktopId": item.get("desktopId"),
            "bounds": item.get("bounds"),
        }
        for item in last_windows
    ]
    raise AssertionError(
        f"owned fixture window not visible{suffix}; helper observed {json.dumps(observed, sort_keys=True)}"
    )

def run_sdk_fixture():
    """Exercise the same operation through the untrusted extension bridge."""
    # Establish visibility before launching the SDK host.  The command itself
    # must still discover the window through the extension API, so this does
    # not pass any window data into the fixture.
    wait_for_owned_window()
    capture_owned("sdk-before")
    extension = ARTIFACTS / "sdk-extension"
    (extension / "dist").mkdir(parents=True)
    shutil.copy(ROOT / "scripts/acceptance/window-management-sdk-fixture.mjs", extension / "dist/window-management.js")
    (extension / "package.json").write_text(json.dumps({"name": "window-management-sdk-fixture", "type": "module", "commands": [{"name": "window-management", "title": "Window Management SDK Fixture", "mode": "view"}]}))
    binary = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
    if not binary.exists(): raise SystemExit("build the XCast bundle before --sdk")
    env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "sdk-data"), "XCAST_DEV_LAUNCH": "Window Management SDK Fixture"}
    subprocess.run([str(binary), "extension-add", str(extension)], env=env, check=True)
    gui = subprocess.Popen([str(binary)], env=env)
    try:
        deadline = time.time() + 20
        while time.time() < deadline:
            for storage in (ARTIFACTS / "sdk-data").rglob("storage.json"):
                try:
                    stored = json.loads(storage.read_text())
                    if stored.get("window-management-sdk-error"):
                        raise AssertionError(stored["window-management-sdk-error"])
                    value = stored.get("window-management-sdk")
                    if value:
                        result = json.loads(value)
                        assert result["after"]["desktopId"] == result["beforeDesktop"], result
                        assert abs(result["after"]["bounds"]["position"]["x"] - result["before"]["position"]["x"]) >= 38
                        assert abs(result["after"]["bounds"]["position"]["y"] - result["before"]["position"]["y"]) >= 38
                        assert abs(result["after"]["bounds"]["position"]["x"] - (result["before"]["position"]["x"] + 40)) <= 2
                        assert abs(result["after"]["bounds"]["position"]["y"] - (result["before"]["position"]["y"] + 40)) <= 2
                        capture_owned("sdk-after")
                        subprocess.run(["screencapture", "-x", str(ARTIFACTS / "window-management-sdk.png")], check=False)
                        print("PASS SDK bridge owned fixture move/readback", ARTIFACTS)
                        return
                except (OSError, json.JSONDecodeError, KeyError, TypeError): pass
            time.sleep(.2)
        raise AssertionError("SDK bridge fixture did not report readback")
    finally:
        gui.terminate(); gui.wait(timeout=10)

def run_cross_space_sdk_fixture():
    """Check owned-window Space membership through the SDK and restore it.

    Membership uses the production native readback; it does not independently
    prove that the window is visible on the destination Space.
    """
    source = wait_for_owned_window()
    capture_owned("cross-space-before")
    extension = ARTIFACTS / "cross-space-sdk-extension"
    (extension / "dist").mkdir(parents=True)
    shutil.copy(ROOT / "scripts/acceptance/window-management-cross-space-sdk-fixture.mjs",
                extension / "dist/window-management-cross-space.js")
    (extension / "package.json").write_text(json.dumps({
        "name": "window-management-cross-space-sdk-fixture",
        "type": "module",
        "commands": [{"name": "window-management-cross-space", "title": "Window Management Cross-Space SDK Fixture", "mode": "view"}],
    }))
    binary = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
    if not binary.exists(): raise SystemExit("build the XCast bundle before --cross-space")
    env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "cross-space-data"),
           "XCAST_DEV_LAUNCH": "Window Management Cross-Space SDK Fixture"}
    subprocess.run([str(binary), "extension-add", str(extension)], env=env, check=True)
    gui = subprocess.Popen([str(binary)], env=env)
    pending = None
    report = {"source": source, "status": "running"}
    try:
        report["desktops"] = call("desktops")
        deadline = time.time() + 20
        while time.time() < deadline:
            for storage in (ARTIFACTS / "cross-space-data").rglob("storage.json"):
                try:
                    stored = json.loads(storage.read_text())
                    if stored.get("window-management-cross-space-error"):
                        raise AssertionError(stored["window-management-cross-space-error"])
                    if stored.get("window-management-cross-space"):
                        result = json.loads(stored["window-management-cross-space"])
                        if result.get("skipped"):
                            report.update(status="skipped", reason=result["skipped"])
                            print(f"SKIP SDK cross-Space acceptance: {result['skipped']}", ARTIFACTS)
                            return
                    value = stored.get("window-management-cross-space-pending")
                    if value:
                        pending = json.loads(value)
                        break
                except (OSError, json.JSONDecodeError, KeyError, TypeError):
                    pass
            if pending:
                break
            time.sleep(.2)
        if not pending:
            raise AssertionError("cross-Space SDK fixture did not report a pending move")
        membership = call("membership", {"id": pending["id"]})
        report.update(pending=pending, destinationMembership=membership)
        assert pending["targetDesktop"] in membership["desktopIds"], (pending, membership)
        # The SDK fixture restores by the known window ID; then require active-API
        # visibility and a visual capture of the same owned fixture.
        restored = None
        deadline = time.time() + 20
        while time.time() < deadline:
            for storage in (ARTIFACTS / "cross-space-data").rglob("storage.json"):
                try:
                    stored = json.loads(storage.read_text())
                    if stored.get("window-management-cross-space"):
                        restored = json.loads(stored["window-management-cross-space"])
                        break
                except (OSError, json.JSONDecodeError, KeyError, TypeError):
                    pass
            if restored:
                break
            time.sleep(.2)
        if not restored or not restored.get("restored"):
            raise AssertionError(f"cross-Space fixture was not restored: {restored}")
        assert restored["restored"]["id"] == pending["id"]
        assert restored["restored"]["desktopId"] == pending["sourceDesktop"]
        capture_owned("cross-space-after")
        report.update(status="passed-membership-and-restore", restored=restored)
    except Exception as error:
        report.update(status="failed", error=str(error))
        print("FAIL SDK cross-Space acceptance; artifacts", ARTIFACTS, flush=True)
        raise
    finally:
        # A timed-out native move may still take effect, even without a pending SDK result.
        try:
            gui.terminate()
            try:
                gui.wait(timeout=10)
            except subprocess.TimeoutExpired:
                gui.kill(); gui.wait(timeout=10)
            call("set", {"id": source["id"], "desktopId": source["desktopId"], "bounds": source["bounds"]})
            report["cleanupMembership"] = call("membership", {"id": source["id"]})
            assert source["desktopId"] in report["cleanupMembership"]["desktopIds"], report["cleanupMembership"]
        except (OSError, subprocess.SubprocessError, json.JSONDecodeError, AssertionError) as error:
            report.update(status="failed-cleanup", cleanupError=str(error))
            raise
        finally:
            (ARTIFACTS / "cross-space-result.json").write_text(json.dumps(report, indent=2) + "\n")
        if report["status"] == "passed-membership-and-restore":
            print("PASS SDK bridge owned fixture cross-Space membership/restore (destination visibility unverified)", ARTIFACTS)

def run_fullscreen_sdk_fixture():
    """Check SDK fullscreen transitions against System Events and owned captures."""
    wait_for_owned_window()
    capture_owned("fullscreen-before")
    extension = ARTIFACTS / "fullscreen-sdk-extension"
    (extension / "dist").mkdir(parents=True)
    shutil.copy(ROOT / "scripts/acceptance/window-management-fullscreen-sdk-fixture.mjs",
                extension / "dist/window-management-fullscreen.js")
    (extension / "package.json").write_text(json.dumps({
        "name": "window-management-fullscreen-sdk-fixture", "type": "module",
        "commands": [{"name": "window-management-fullscreen", "title": "Window Management Fullscreen SDK Fixture", "mode": "view"}],
    }))
    binary = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
    if not binary.exists(): raise SystemExit("build the XCast bundle before --fullscreen")
    env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "fullscreen-data"),
           "XCAST_DEV_LAUNCH": "Window Management Fullscreen SDK Fixture"}
    subprocess.run([str(binary), "extension-add", str(extension)], env=env, check=True)
    gui = subprocess.Popen([str(binary)], env=env)
    pending = None
    try:
        def read_storage(key, timeout):
            deadline = time.time() + timeout
            while time.time() < deadline:
                for storage in (ARTIFACTS / "fullscreen-data").rglob("storage.json"):
                    try:
                        stored = json.loads(storage.read_text())
                        if stored.get("window-management-fullscreen-error"):
                            raise AssertionError(stored["window-management-fullscreen-error"])
                        if stored.get(key): return json.loads(stored[key])
                    except (OSError, json.JSONDecodeError):
                        pass
                time.sleep(.2)
            raise AssertionError(f"SDK fixture did not report {key}")

        def ax_fullscreen():
            script = f'''tell application "System Events" to tell (first application process whose unix id is {fixture.pid}) to get value of attribute "AXFullScreen" of first window'''
            return subprocess.check_output(["osascript", "-e", script], text=True).strip()

        pending = read_storage("window-management-fullscreen-pending", 30)
        assert pending["fullscreen"]["bounds"] == "fullscreen", pending
        assert pending["invalidDesktopRejected"] is True, pending
        assert ax_fullscreen() == "true", "System Events did not observe fullscreen"
        capture_owned("fullscreen-entered")
        result = read_storage("window-management-fullscreen", 40)
        assert ax_fullscreen() == "false", "System Events did not observe fullscreen exit"
        assert result["restored"]["id"] == pending["id"]
        for group, fields in (("position", ("x", "y")), ("size", ("width", "height"))):
            for field in fields:
                assert abs(result["restored"]["bounds"][group][field] - result["before"][group][field]) <= 2, result
        capture_owned("fullscreen-restored")
        print("PASS SDK bridge owned fixture fullscreen enter/restore", ARTIFACTS)
    finally:
        if pending:
            try:
                call("set", {"id": pending["id"], "bounds": pending["before"]})
            except (OSError, subprocess.CalledProcessError, json.JSONDecodeError):
                pass
        gui.terminate(); gui.wait(timeout=10)

def call(operation, payload={}):
    return json.loads(subprocess.check_output([str(helper), operation, "0", json.dumps(payload)], text=True))

try:
    if "--fullscreen" in sys.argv:
        run_fullscreen_sdk_fixture()
        raise SystemExit(0)
    if "--cross-space" in sys.argv:
        run_cross_space_sdk_fixture()
        raise SystemExit(0)
    if "--sdk" in sys.argv:
        run_sdk_fixture()
        raise SystemExit(0)
    owned = wait_for_owned_window(timeout=10)
    assert owned["desktopId"].startswith(("space:", "screen:"))
    bounds = owned["bounds"]
    assert isinstance(bounds, dict), "fixture unexpectedly fullscreen"
    position = bounds["position"]
    size = bounds["size"]
    desktop = owned["desktopId"]
    capture_owned("before")
    delta = 40
    target = {"id": owned["id"], "desktopId": owned["desktopId"], "bounds": {
        "position": {"x": position["x"] + delta, "y": position["y"] + delta},
        "size": {"width": size["width"], "height": size["height"]},
    }}
    call("set", target)
    after = next(item for item in call("windows") if item["id"] == owned["id"])
    assert after["desktopId"] == desktop
    assert abs(after["bounds"]["position"]["x"] - position["x"]) >= delta - 2
    assert abs(after["bounds"]["position"]["y"] - position["y"]) >= delta - 2
    assert abs(after["bounds"]["position"]["x"] - (position["x"] + delta)) <= 2
    assert abs(after["bounds"]["position"]["y"] - (position["y"] + delta)) <= 2
    capture_owned("after")
    print("PASS owned fixture same-Space bounds move/readback", ARTIFACTS)
finally:
    fixture.terminate()
    fixture.wait(timeout=5)
