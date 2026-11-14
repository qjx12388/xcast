#!/usr/bin/env python3
"""Single-instance acceptance on X11: a second launch activates the primary
instead of opening a second window. Asserts search text survives activation,
an unsaved form keeps its body focus, profiles stay isolated, locks/listeners
are released on exit, and (with --require-dbus) that activation genuinely
routes over D-Bus.

Modes:
- default: DBUS_SESSION_BUS_ADDRESS points at a missing socket, forcing the
  flock + Unix-socket fallback route;
- --require-dbus: run under dbus-run-session; the script verifies the primary
  owns cc.corrin.xcast.profile<fnv> via NameHasOwner before relying on it.

Needs xdotool, GIO and a built launcher; --require-dbus also needs gdbus."""
import argparse
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-dbus", action="store_true",
                        help="require the D-Bus activation route "
                             "(run under dbus-run-session)")
    parser.add_argument("binary", help="path to the built xcast-launcher")
    return parser.parse_args()


ARGS = parse_args()
BINARY = Path(ARGS.binary).resolve()
ENV = dict(os.environ, XCAST_LANGUAGE="en", XCAST_HOTKEY="ctrl+alt+F12",
           XCAST_AI_AVAILABLE="0")


def profile_id(data_dir):
    """FNV-1a (64-bit) over the canonical data dir, matching
    instance::profile_id in crates/xcast-launcher/src/instance/mod.rs."""
    hash_value = 0xcbf29ce484222325
    for byte in os.fsencode(os.path.realpath(data_dir)):
        hash_value ^= byte
        hash_value = (hash_value * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return f"{hash_value:016x}"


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


def key(value):
    run("xdotool", "key", "--clearmodifiers", value)
    time.sleep(0.3)


def text(value):
    run("xdotool", "type", "--clearmodifiers", "--delay", "10", value)


def query(profile, sql):
    with sqlite3.connect(profile / "xcast.sqlite") as db:
        return db.execute(sql).fetchall()


def assert_bus_owner(data_dir):
    """Prove the primary serves its profile-specific name on the real
    session bus (cc.corrin.xcast.profile<fnv1a64>)."""
    name = f"cc.corrin.xcast.profile{profile_id(data_dir)}"
    output = run("gdbus", "call", "--session",
                 "--dest", "org.freedesktop.DBus",
                 "--object-path", "/org/freedesktop/DBus",
                 "--method", "org.freedesktop.DBus.NameHasOwner", name)
    assert output.startswith("(true"), \
        f"NameHasOwner({name}) returned {output}; D-Bus route is not active"


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    if ARGS.require_dbus:
        assert os.environ.get("DBUS_SESSION_BUS_ADDRESS"), \
            "--require-dbus needs a session bus; run under dbus-run-session"
    with tempfile.TemporaryDirectory(prefix="xcast-single-instance-") as temporary:
        root = Path(temporary)
        if not ARGS.require_dbus:
            # No listener can exist at this path, so the launcher must fall
            # back to the flock + Unix-socket route.
            ENV["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={root}/missing-bus"

        applications = root / "xdg/applications"
        applications.mkdir(parents=True)
        probe_marker = root / "state-probe-launched"
        probe_script = root / "state_probe.py"
        probe_script.write_text(
            f"from pathlib import Path\nPath({str(probe_marker)!r}).touch()\n")
        (applications / "xcast-stateprobe.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=XCast Fixture StateProbe\n"
            f"Exec=/usr/bin/python3 {probe_script}\n")
        # Scores above the fixture for a bare "probe" query but never matches
        # "stateprobe"; its marker proves the search text was lost.
        decoy_marker = root / "probe-decoy-launched"
        decoy_script = root / "probe_decoy.py"
        decoy_script.write_text(
            f"from pathlib import Path\nPath({str(decoy_marker)!r}).touch()\n")
        (applications / "xcast-probedecoy.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=ProbeAppDecoy\n"
            f"Exec=/usr/bin/python3 {decoy_script}\n")

        env_base = dict(ENV, XDG_DATA_HOME=str(root / "xdg"))
        profile_a = root / "data-a"
        profile_b = root / "data-b"
        profile_a.mkdir()
        profile_b.mkdir()
        env_a = dict(env_base, XCAST_DATA_DIR=str(profile_a))
        env_b = dict(env_base, XCAST_DATA_DIR=str(profile_b))
        logs = []

        def start(profile, env):
            """Launch the real binary under an isolated XCAST_DATA_DIR and
            return the process plus its single visible window ID."""
            log = open(root / f"{profile.name}.log", "a")
            logs.append(log)
            process = subprocess.Popen([str(BINARY)], env=env, stdout=log,
                                       stderr=subprocess.STDOUT)

            def visible():
                assert process.poll() is None, \
                    f"Launcher exited during startup ({profile.name})"
                windows = windows_for(process.pid)
                return windows[0] if len(windows) == 1 else None

            window = wait_for(visible,
                              f"Launcher window did not appear ({profile.name})")
            run("xdotool", "windowfocus", "--sync", window)
            time.sleep(0.5)
            return process, window

        def activate(env):
            second = subprocess.run([str(BINARY)], env=env, capture_output=True,
                                    text=True, timeout=15)
            assert second.returncode == 0, second.stderr

        primary_a = primary_b = None
        try:
            primary_a, window_a = start(profile_a, env_a)
            if ARGS.require_dbus:
                assert_bus_owner(profile_a)
                print("PASS: primary owns its D-Bus activation name")

            text("State")
            primary_b, window_b = start(profile_b, env_b)
            assert len(windows_for(primary_a.pid)) == 1
            assert len(windows_for(primary_b.pid)) == 1
            print("PASS: isolated profiles own exactly one window each")

            activate(env_a)
            assert_focused(window_a)
            assert windows_for(primary_a.pid) == [window_a], \
                "Second launch opened another window"
            text("Probe")
            time.sleep(0.5)
            key("Return")
            try:
                wait_for(probe_marker.exists,
                         "StateProbe fixture was not launched")
            except AssertionError:
                if decoy_marker.exists():
                    raise AssertionError(
                        "Search text was lost during activation: the ProbeApp "
                        "decoy launched instead of the StateProbe fixture")
                raise
            assert not decoy_marker.exists(), \
                "Search text was lost during activation (decoy launched)"
            print("PASS: search text survived activation "
                  "(State + Probe launched the fixture)")

            # The fixture launch minimized window_a; reactivate it, then draft
            # an unsaved note and move focus to the other profile's window.
            activate(env_a)
            assert_focused(window_a)
            key("ctrl+n")
            text("Draft")
            key("Tab")
            text("Body")
            run("xdotool", "windowactivate", "--sync", window_b)
            time.sleep(0.3)
            activate(env_a)
            assert_focused(window_a)
            text("Suffix")
            key("ctrl+Return")
            wait_for(
                lambda: query(profile_a, "SELECT title,target FROM entries")
                == [("Draft", "BodySuffix")],
                "Unsaved form did not keep body focus and content "
                "(activation must not open a new form, clear the body, or "
                "move focus to the title)")
            assert query(profile_a, "SELECT count(*) FROM entries") == [(1,)]
            print("PASS: unsaved form kept body focus and content across "
                  "activation")

            assert len(windows_for(primary_a.pid)) == 1
            assert len(windows_for(primary_b.pid)) == 1
            stop(primary_a)
            stop(primary_b)
            primary_a, primary_b = None, None
            primary_a, _window_a2 = start(profile_a, env_a)
            if ARGS.require_dbus:
                assert_bus_owner(profile_a)
            print("PASS: restart after shutdown reclaims the profile "
                  "(lock/listener released)")
        finally:
            for process in (primary_a, primary_b):
                if process is not None:
                    stop(process)
            for log in logs:
                log.close()


if __name__ == "__main__":
    main()
