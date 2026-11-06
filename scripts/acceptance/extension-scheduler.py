#!/usr/bin/env python3
"""Non-GUI acceptance for persistent background schedule controls.

The real 60-second worker launch is exercised by the desktop host acceptance;
this check verifies the CLI's cross-process enable/disable state contract.
"""
import json
import hashlib
import os
import pathlib
import subprocess
import tempfile
import time


def main() -> None:
    binary = os.environ.get("XCAST_DESKTOP", "target/debug/xcast-desktop")
    with tempfile.TemporaryDirectory(prefix="xcast-scheduler-") as tmp:
        data = pathlib.Path(tmp)
        env = dict(os.environ, XCAST_DATA_DIR=str(data))
        extension = data / "extension"
        extension.mkdir()
        command = "background-test"
        (extension / "dist").mkdir()
        (extension / "package.json").write_text(json.dumps({
            "name": "scheduler-acceptance",
            "commands": [{"name": command, "title": "Background test", "mode": "no-view", "interval": "60s"}],
        }))
        (extension / "dist" / f"{command}.js").write_text(
            "import {LocalStorage} from '@raycast/api';\n"
            "const count = Number(await LocalStorage.getItem('scheduler-count') || 0);\n"
            "await LocalStorage.setItem('scheduler-count', count + 1);\n"
        )
        subprocess.run([binary, "extension-add", str(extension)], env=env, check=True,
                       capture_output=True, text=True)
        subprocess.run([binary, "extension-schedule", "disable", str(extension), command],
                       env=env, check=True, capture_output=True, text=True)
        app = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(3)
            subprocess.run([binary, "extension-schedule", "enable", str(extension), command],
                           env=env, check=True, capture_output=True, text=True)
            time.sleep(25)
            storage_id = hashlib.sha256(str(extension.resolve()).encode()).hexdigest()
            storage = data / "extensions" / storage_id / "storage.json"
            first = int(json.loads(storage.read_text())["scheduler-count"])
            assert first == 1, first
            time.sleep(65)
            assert int(json.loads(storage.read_text())["scheduler-count"]) == 2
            subprocess.run([binary, "extension-schedule", "disable", str(extension), command],
                           env=env, check=True, capture_output=True, text=True)
            time.sleep(65)
            assert int(json.loads(storage.read_text())["scheduler-count"]) == 2
            subprocess.run([binary, "extension-schedule", "enable", str(extension), command],
                           env=env, check=True, capture_output=True, text=True)
            time.sleep(20)
            assert int(json.loads(storage.read_text())["scheduler-count"]) == 3
            package = json.loads((extension / "package.json").read_text())
            del package["commands"][0]["interval"]
            (extension / "package.json").write_text(json.dumps(package))
            time.sleep(20)
            assert int(json.loads(storage.read_text())["scheduler-count"]) == 3
        finally:
            app.terminate()
            try:
                app.wait(timeout=10)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()
        key = f"{extension.resolve()}\u0000{command}"
        state = json.loads((data / "extension-schedules.json").read_text())
        assert key not in state["records"]
    print("extension scheduler 60s enable/disable + interval removal: PASS")


if __name__ == "__main__":
    main()
