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
SEPARATE_SPACES = json.loads(subprocess.check_output([str(WINDOW_HELPER), "separate-spaces"], text=True))
assert isinstance(SEPARATE_SPACES, bool)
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
                        print("PASS SDK bridge owned fixture move/readback", ARTIFACTS)
                        return
                except (OSError, json.JSONDecodeError, KeyError, TypeError): pass
            time.sleep(.2)
        raise AssertionError("SDK bridge fixture did not report readback")
    finally:
        gui.terminate(); gui.wait(timeout=10)

def run_cross_space_sdk_fixture():
    """Check SDK membership, owned destination visibility and restoration."""
    source = wait_for_owned_window()
    capture_owned("cross-space-before")
    extension = ARTIFACTS / "cross-space-sdk-extension"
    (extension / "dist").mkdir(parents=True)
    inactive = "--inactive-space" in sys.argv
    template = (ROOT / "scripts/acceptance/window-management-cross-space-sdk-fixture.mjs").read_text()
    (extension / "dist/window-management-cross-space.js").write_text(
        template.replace("const preferInactive = false;", f"const preferInactive = {str(inactive).lower()};"))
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
    switched = False
    def switch_space(key):
        subprocess.run(["osascript", "-e", f'tell application "System Events" to key code {key} using control down'], check=True)
        time.sleep(1)
    try:
        report["desktops"] = call("desktops")
        if inactive:
            source_desktop = next(item for item in report["desktops"] if item["id"] == source["desktopId"])
            same_screen = [item for item in report["desktops"] if item["screenId"] == source_desktop["screenId"] and item["type"] == "user"]
            assert len(same_screen) == 2 and same_screen[0]["id"] == source["desktopId"], "requires source then one inactive Space on the same screen"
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
        if inactive:
            # Keep the pointer on the source display; Control-Right acts there.
            subprocess.run([str(WINDOW_HELPER), "move-window", str(gui.pid), "300", "30"], check=True)
            switched = True
            switch_space(124)
            assert any(item["id"] == pending["targetDesktop"] and item["active"] for item in call("desktops"))
        if pending.get("targetActive") or inactive:
            destination = next(item for item in call("windows") if item["id"] == pending["id"])
            assert destination["desktopId"] == pending["targetDesktop"], destination
            report["destination"] = destination
            report["destinationVisual"] = capture_owned("cross-space-destination")
            report["destinationAX"] = subprocess.check_output(["osascript", "-e",
                f'tell application "System Events" to tell (first process whose unix id is {fixture.pid}) to get {{position, size}} of window 1'], text=True).strip()
        if switched:
            switch_space(123)
            switched = False
        # The SDK fixture restores by the known window ID; then require active-API
        # visibility and a visual capture of the same owned fixture.
        restored = None
        deadline = time.time() + 20
        while time.time() < deadline:
            for storage in (ARTIFACTS / "cross-space-data").rglob("storage.json"):
                try:
                    stored = json.loads(storage.read_text())
                    if stored.get("window-management-cross-space-error"):
                        raise AssertionError(stored["window-management-cross-space-error"])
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
        report.update(status="passed-visible-and-restored" if pending.get("targetActive") or inactive else "passed-membership-and-restore", restored=restored)
    except Exception as error:
        report.update(status="failed", error=str(error))
        print("FAIL SDK cross-Space acceptance; artifacts", ARTIFACTS, flush=True)
        raise
    finally:
        # A timed-out native move may still take effect, even without a pending SDK result.
        try:
            if switched:
                switch_space(123)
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
        if report["status"] == "passed-visible-and-restored":
            print("PASS SDK cross-Space destination visibility, membership and restore", ARTIFACTS)
        elif report["status"] == "passed-membership-and-restore":
            print("PASS SDK bridge owned fixture cross-Space membership/restore (destination visibility unverified)", ARTIFACTS)

def run_straddling_sdk_fixture():
    """Observe real spanning or explicit rejection/restoration, without changing Spaces."""
    source = wait_for_owned_window()
    screens = json.loads(subprocess.check_output([str(WINDOW_HELPER), "screens"], text=True))
    main = next((screen for screen in screens if screen["x"] == 0 and screen["y"] == 0), None)
    left = next((screen for screen in screens if main and screen["x"] < 0
                 and screen["x"] + screen["width"] == 0), None)
    if not left:
        raise SystemExit("straddling acceptance requires adjacent main and left displays")
    target = {"position": {"x": -400, "y": 100}, "size": {"width": 600, "height": 300}}
    extension = ARTIFACTS / "straddling-extension"
    (extension / "dist").mkdir(parents=True)
    (extension / "package.json").write_text(json.dumps({
        "name": "straddling-acceptance", "type": "module",
        "commands": [{"name": "check", "title": "Straddling Acceptance", "mode": "no-view"}],
    }))
    (extension / "dist/check.js").write_text('''
import {WindowManagement, LocalStorage} from '@raycast/api';
export default async function() {
  const id = %s;
  const before = (await WindowManagement.getWindowsOnActiveDesktop()).find(w => w.id === id);
  if (!before) throw Error('owned fixture missing');
  let error = null;
  try { await WindowManagement.setWindowBounds({id, bounds: %s}); }
  catch (e) { error = String(e); }
  const after = (await WindowManagement.getWindowsOnActiveDesktop()).find(w => w.id === id);
  await LocalStorage.setItem('straddling-result', JSON.stringify({before, after, error}));
}''' % (json.dumps(source["id"]), json.dumps(target)))
    binary = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
    report = {"screensHaveSeparateSpaces": SEPARATE_SPACES, "screens": screens, "target": target, "source": source}
    try:
        capture_owned("straddling-before")
        subprocess.run([str(binary), "extension-run", str(extension), "check"],
                       env={**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "straddling-data")},
                       check=True, timeout=45)
        stored = next((ARTIFACTS / "straddling-data").rglob("storage.json"))
        result = json.loads(json.loads(stored.read_text())["straddling-result"])
        report["sdk"] = result
        ax = subprocess.check_output(["osascript", "-e",
            f'tell application "System Events" to tell (first process whose unix id is {fixture.pid}) to get {{position, size}} of window 1'], text=True)
        values = [float(value.strip()) for value in ax.split(",")]
        expected = source["bounds"] if result["error"] else target
        wanted = [expected["position"]["x"], expected["position"]["y"], expected["size"]["width"], expected["size"]["height"]]
        assert len(values) == 4 and all(abs(a - b) <= 2 for a, b in zip(values, wanted)), (values, wanted)
        assert result["after"] and result["after"]["id"] == source["id"], result
        assert result["after"]["bounds"] == expected, (result, expected)
        report["independentAX"] = values
        if result["error"]:
            assert "did not apply requested bounds" in result["error"] and "original geometry restored" in result["error"], result
            report["status"] = "unsupported-rectangle-restored"
        else:
            report["status"] = "spanning-applied"
        capture_owned("straddling-result")
        print(report["status"], ARTIFACTS, flush=True)
    finally:
        try:
            call("set", {"id": source["id"], "bounds": source["bounds"]})
            restored = next(item for item in call("windows") if item["id"] == source["id"])
            assert restored["bounds"] == source["bounds"], (restored, source)
            report["restored"] = restored["bounds"]
        except Exception as error:
            report.update(status="failed-cleanup", cleanupError=str(error))
            raise
        finally:
            (ARTIFACTS / "straddling-result.json").write_text(json.dumps(report, indent=2) + "\n")


def run_multi_display_sdk_fixture():
    """Check SDK moves against AX geometry and screenshots on two displays."""
    source = wait_for_owned_window()
    screens = json.loads(subprocess.check_output([str(WINDOW_HELPER), "screens"], text=True))
    main = next((screen for screen in screens if screen["x"] == 0 and screen["y"] == 0), None)
    external = next((screen for screen in screens if main and screen["x"] < 0
                     and screen["x"] + screen["width"] == main["x"]
                     and screen["y"] + screen["height"] > main["y"] + main["height"] + 220), None)
    if not external:
        print("SKIP multi-display: requires a left display extending at least 220 points below the main display", ARTIFACTS)
        return
    targets = [
        {"position": {"x": external["x"] + 100, "y": main["y"] + main["height"] + 10},
         "size": {"width": 600, "height": 200}},
        {"position": {"x": main["x"] - 650, "y": main["y"] + 100},
         "size": {"width": 600, "height": 300}},
        {"position": {"x": main["x"] + 100, "y": main["y"] + 100},
         "size": {"width": 600, "height": 300}},
    ]
    report = {"status": "running", "screensHaveSeparateSpaces": SEPARATE_SPACES, "screens": screens, "source": source, "stages": []}
    extension = ARTIFACTS / "multi-display-sdk-extension"
    (extension / "dist").mkdir(parents=True)
    template = (ROOT / "scripts/acceptance/window-management-multi-display-sdk-fixture.mjs").read_text()
    assert template.count("__MULTI_DISPLAY_TARGETS__") == 1
    (extension / "dist/window-management-multi-display.js").write_text(
        template.replace("__MULTI_DISPLAY_TARGETS__", json.dumps(targets)))
    (extension / "package.json").write_text(json.dumps({
        "name": "window-management-multi-display-sdk-fixture", "type": "module",
        "commands": [{"name": "window-management-multi-display", "title": "Window Management Multi Display SDK Fixture", "mode": "view"}],
    }))
    binary = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
    if not binary.exists(): raise SystemExit("build the XCast bundle before --multi-display")
    data = ARTIFACTS / "multi-display-data"
    data.mkdir()
    env = {**os.environ, "XCAST_DATA_DIR": str(data),
           "XCAST_DEV_LAUNCH": "Window Management Multi Display SDK Fixture"}
    subprocess.run([str(binary), "extension-add", str(extension)], env=env, check=True)
    capture_owned("multi-display-before")
    gui = subprocess.Popen([str(binary)], env=env)
    try:
        def ax_bounds():
            script = f'''tell application "System Events" to tell (first application process whose unix id is {fixture.pid}) to get {{position, size}} of first window'''
            values = [float(value.strip()) for value in subprocess.check_output(["osascript", "-e", script], text=True).split(",")]
            assert len(values) == 4, values
            return {"position": {"x": values[0], "y": values[1]}, "size": {"width": values[2], "height": values[3]}}

        def close_bounds(actual, expected):
            for group, fields in (("position", ("x", "y")), ("size", ("width", "height"))):
                for field in fields:
                    assert abs(actual[group][field] - expected[group][field]) <= 2, (actual, expected)

        for index in range(len(targets) + 1):
            deadline = time.monotonic() + 45
            stage = None
            while time.monotonic() < deadline:
                for storage in (ARTIFACTS / "multi-display-data").rglob("storage.json"):
                    try:
                        stored = json.loads(storage.read_text())
                        if stored.get("window-management-multi-display-error"):
                            raise AssertionError(stored["window-management-multi-display-error"])
                        value = json.loads(stored.get("window-management-multi-display", "{}"))
                        if value.get("index") == index: stage = value
                    except (OSError, json.JSONDecodeError):
                        pass
                if stage: break
                time.sleep(.2)
            assert stage, f"multi-display stage {index} not reported"
            expected = targets[index] if index < len(targets) else source["bounds"]
            assert stage["after"] and stage["after"]["id"] == source["id"], stage
            close_bounds(stage["target"], expected)
            close_bounds(stage["after"]["bounds"], expected)
            ax = ax_bounds()
            close_bounds(ax, expected)
            expected_screen = external if index < 2 else main
            desktop = next((desktop for desktop in stage["desktops"] if desktop["id"] == stage["after"]["desktopId"]), None)
            assert desktop and desktop["active"] and desktop["type"] == "user", desktop
            if SEPARATE_SPACES:
                assert desktop["screenId"].lower() in (expected_screen["uuid"].lower(), str(expected_screen["id"]).lower()), (desktop, expected_screen)
            else:
                # One Space spans both displays; moving screens must preserve its identity.
                assert desktop["id"] == source["desktopId"], (desktop, source)
            capture_owned(f"multi-display-{index}")
            report["stages"].append({"sdk": stage, "ax": ax, "screen": expected_screen})
            script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
perform action "AXRaise" of window 1 of targetProcess
delay 0.2
end tell'''
            subprocess.run(["osascript", "-e", script], check=True)
            subprocess.run([str(WINDOW_HELPER), "click-window", str(gui.pid), "300", "30"], check=True)
            subprocess.run([str(WINDOW_HELPER), "key-code", "36"], check=True)
        report["status"] = "passed"
        print("PASS SDK multi-display bounds, AX, Space membership and restoration", ARTIFACTS)
    except Exception as error:
        report.update(status="failed", error=str(error))
        raise
    finally:
        gui.terminate()
        try: gui.wait(timeout=10)
        except subprocess.TimeoutExpired: gui.kill(); gui.wait(timeout=10)
        try:
            call("set", {"id": source["id"], "bounds": source["bounds"]})
            restored = ax_bounds()
            close_bounds(restored, source["bounds"])
            report["cleanupAX"] = restored
        except Exception as error:
            report.update(status="failed-cleanup", cleanupError=str(error))
            raise
        finally:
            (ARTIFACTS / "multi-display-result.json").write_text(json.dumps(report, indent=2) + "\n")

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
    if "--straddling" in sys.argv:
        run_straddling_sdk_fixture()
        raise SystemExit(0)
    if "--multi-display" in sys.argv:
        run_multi_display_sdk_fixture()
        raise SystemExit(0)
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
    partial = []
    for update in [{"position": {"x": position["x"] + 60}}, {"size": {"width": size["width"] + 80}}]:
        call("set", {"id": owned["id"], "bounds": update})
        current = next(item for item in call("windows") if item["id"] == owned["id"])["bounds"]
        script = f'tell application "System Events" to tell (first application process whose unix id is {fixture.pid}) to get {{position, size}} of first window'
        ax = [float(value.strip()) for value in subprocess.check_output(["osascript", "-e", script], text=True).split(",")]
        wanted = [current["position"]["x"], current["position"]["y"], current["size"]["width"], current["size"]["height"]]
        assert len(ax) == 4 and all(abs(a - b) <= 2 for a, b in zip(ax, wanted)), (ax, wanted)
        for group, fields in (("position", ("x", "y")), ("size", ("width", "height"))):
            for field in fields:
                expected = update.get(group, {}).get(field, after["bounds"][group][field])
                assert abs(current[group][field] - expected) <= 2, (update, current, after)
        partial.append({"request": update, "after": current, "independentAX": ax})
        after["bounds"] = current
    call("set", {"id": owned["id"], "bounds": bounds})
    restored = next(item for item in call("windows") if item["id"] == owned["id"])["bounds"]
    assert restored == bounds, (restored, bounds)
    (ARTIFACTS / "partial-bounds-result.json").write_text(json.dumps({"status": "passed", "stages": partial, "restored": restored}, indent=2) + "\n")
    print("PASS x-only and width-only updates, independent AX and restore", ARTIFACTS)
finally:
    fixture.terminate()
    fixture.wait(timeout=5)
