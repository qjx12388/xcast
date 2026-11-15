#!/usr/bin/env python3
"""Exercise a copied standalone bundle and check which runtime it starts."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import time


def check_app_icon(app):
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    name = info.get("CFBundleIconFile")
    assert name, "XCast bundle has no application icon declaration"
    icon = app / "Contents/Resources" / name
    assert icon.is_file(), "XCast icon is missing from bundle"
    assert icon.read_bytes()[:4] == b"icns", "invalid application icon format"
    with tempfile.TemporaryDirectory(prefix="xcast-icon-check-") as temp:
        iconset = Path(temp) / "AppIcon.iconset"
        subprocess.run(["iconutil", "-c", "iconset", "-o", str(iconset), str(icon)], check=True)
        for points in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                name = f"icon_{points}x{points}{'@2x' if scale == 2 else ''}.png"
                image = iconset / name
                assert image.is_file(), name
                size = subprocess.check_output(["sips", "-g", "pixelWidth", "-g", "pixelHeight", str(image)], text=True)
                assert f"pixelWidth: {points * scale}" in size and f"pixelHeight: {points * scale}" in size, size


def main():
    repo = Path(__file__).resolve().parents[2]
    source = Path(os.environ.get("XCAST_ACCEPTANCE_APP", str(repo / "target/debug/bundle/XCast.app")))
    assert (source / "Contents/Resources/CLDR-QUARTER-LICENSE.txt").read_bytes() == (repo / "crates/xcast-core/data/CLDR-QUARTER-LICENSE.txt").read_bytes()
    check_app_icon(source)
    with tempfile.TemporaryDirectory(prefix="xcast-standalone-") as temp:
        root = Path(temp).resolve()
        app = root / "XCast.app"
        shutil.copytree(source, app, symlinks=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app)], check=True)
        macos = app / "Contents/MacOS"
        for name in ("node", "xcast-text-expander", "xcast-clipboard-watcher",
                     "xcast-window-management", "xcast-app-registry"):
            assert (macos / name).is_file(), name
        assert (app / "Contents/Resources/bridge/worker.mjs").is_file()
        extension = root / "extension"
        (extension / "dist").mkdir(parents=True)
        (extension / "package.json").write_text(json.dumps({
            "name": "standalone-test", "type": "module", "commands": [
                {"name": "check", "title": "Check", "mode": "no-view"}]}))
        (extension / "dist/check.js").write_text(
            "import {LocalStorage} from '@raycast/api';\n"
            "export default async function () { await LocalStorage.setItem('ok', 'yes'); "
            "await new Promise(resolve => setTimeout(resolve, 2000)); }\n")
        data = root / "data"
        env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_AI_AVAILABLE="0", PATH="/usr/bin:/bin")
        binary = macos / "xcast-desktop"
        command = [str(binary)]
        worker = subprocess.Popen(command + ["extension-run", str(extension), "check"],
                                  env=env, cwd=root, stderr=subprocess.PIPE)
        try:
            deadline = time.monotonic() + 15
            seen = False
            saw_node = False
            saw_bridge = False
            while time.monotonic() < deadline and worker.poll() is None:
                processes = subprocess.check_output(["/bin/ps", "-axww", "-o", "command="], text=True)
                saw_node |= any(str(macos / "node") in line for line in processes.splitlines())
                saw_bridge |= any(str(app / "Contents/Resources/bridge/worker.mjs") in line
                                  for line in processes.splitlines())
                if any(str(macos / "node") in line and
                       str(app / "Contents/Resources/bridge/worker.mjs") in line
                       for line in processes.splitlines()):
                    seen = True
                    break
                time.sleep(0.05)
            if not seen:
                if worker.poll() is None:
                    worker.terminate()
                _, errors = worker.communicate(timeout=10)
                raise AssertionError(f"bundled process not observed (node={saw_node}, bridge={saw_bridge}, "
                                     f"exit={worker.returncode}): {errors.decode(errors='replace')}")
            _, errors = worker.communicate(timeout=30)
            assert worker.returncode == 0, errors.decode(errors="replace")
        finally:
            if worker.poll() is None:
                worker.kill()
                worker.wait()
        storage_id = hashlib.sha256(str(extension.resolve()).encode()).hexdigest()
        storage = data / "extensions" / storage_id / "storage.json"
        assert json.loads(storage.read_text())["ok"] == "yes"
        app_process = subprocess.Popen(command, env=env, cwd=root, stdout=subprocess.DEVNULL,
                                       stderr=subprocess.PIPE)
        try:
            time.sleep(3)
            if app_process.poll() is not None:
                raise RuntimeError(f"app exited early: {app_process.stderr.read().decode(errors='replace')}")
        finally:
            app_process.terminate()
            try:
                app_process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                app_process.kill()
                app_process.wait()
        print("standalone copied bundle: signature, isolated extension and GUI process PASS")


if __name__ == "__main__":
    main()
