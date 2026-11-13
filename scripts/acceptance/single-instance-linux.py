#!/usr/bin/env python3
"""Single-instance acceptance on X11: a second launch activates the primary
instead of opening a second window. Needs xdotool and a built launcher."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

BINARY = Path(sys.argv[1]).resolve()
ENV = dict(os.environ, XCAST_LANGUAGE="en", XCAST_HOTKEY="ctrl+alt+F12",
           XCAST_AI_AVAILABLE="0")


def run(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def wait_for(check, label, timeout=15):
    deadline = time.monotonic() + timeout
    while True:
        value = check()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise AssertionError(label)
        time.sleep(0.1)


def windows_for(pid):
    result = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--pid", str(pid), "--name", "XCast"],
        capture_output=True, text=True)
    return result.stdout.split()


def assert_focused(window):
    wait_for(lambda: run("xdotool", "getwindowfocus") == window
             and window,
             f"Primary window {window} did not regain focus")


def start(profile):
    """Launch the real binary under an isolated XCAST_DATA_DIR and return the
    process plus its single visible window ID."""
    env = dict(ENV, XCAST_DATA_DIR=str(profile))
    log = open(profile.parent / f"{profile.name}.log", "w")
    process = subprocess.Popen([str(BINARY)], env=env, stdout=log,
                               stderr=subprocess.STDOUT)

    def visible():
        assert process.poll() is None, "Launcher exited during startup"
        windows = windows_for(process.pid)
        return windows[0] if len(windows) == 1 else None

    window = wait_for(visible, "Launcher window did not appear")
    return process, window


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    with tempfile.TemporaryDirectory(prefix="xcast-single-instance-") as temporary:
        root = Path(temporary)
        profile = root / "data"
        env = dict(ENV, XCAST_DATA_DIR=str(profile))
        primary = None
        try:
            primary, primary_window = start(profile)
            second = subprocess.run([str(BINARY)], env=env, capture_output=True,
                                    text=True, timeout=10)
            assert second.returncode == 0, second.stderr
            assert windows_for(primary.pid) == [primary_window], \
                "Second launch opened another window"
            assert_focused(primary_window)
            print("PASS: second launch exits after activating the single "
                  "primary window")
        finally:
            if primary is not None:
                stop(primary)


if __name__ == "__main__":
    main()
