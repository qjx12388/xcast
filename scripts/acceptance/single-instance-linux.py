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
  owns cc.corrin.xcast.profile<fnv> via NameHasOwner and unlinks instance.sock
  before every secondary activation so the Unix fallback cannot make it pass.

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
    parser.add_argument("--self-test", action="store_true",
                        help="run pure-Python helper checks and exit")
    parser.add_argument("binary", nargs="?",
                        help="path to the built xcast-launcher")
    args = parser.parse_args()
    if not args.self_test and not args.binary:
        parser.error("binary is required unless --self-test is given")
    return args


ARGS = parse_args()
BINARY = Path(ARGS.binary).resolve() if ARGS.binary else None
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


def probe(*args):
    return subprocess.run(args, capture_output=True, text=True)


xdotool_errors = []


def classify_search(result):
    """Classify one xdotool search result. xdotool's cmd_search exits 1 with
    empty stderr when nothing matches: that is a true zero-window observation
    ([]), not a tool error. Only other failures are tool errors (None), and
    their stderr is recorded for diagnostics."""
    if result.returncode == 0:
        return result.stdout.split()
    if result.returncode == 1 and not result.stderr.strip():
        return []
    xdotool_errors.append(
        f"xdotool search rc={result.returncode}: {result.stderr.strip()}")
    return None


def wait_for(check, label, timeout=15):
    deadline = time.monotonic() + timeout
    while True:
        value = check()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise AssertionError(label)
        time.sleep(0.1)


def windows_for_command(pid):
    # No --name filter: combined with --pid, xdotool matched every XCast-named
    # window including the other profile's (CI 43539002275). Per-pid alone
    # reports exactly the process's own windows.
    return ["xdotool", "search", "--onlyvisible", "--pid", str(pid)]


def windows_for(pid):
    """Visible windows owned by pid: [] means the window is truly gone; None
    means xdotool itself failed and the count is unknown."""
    return classify_search(probe(*windows_for_command(pid)))


def self_test():
    """Pure-Python checks for xdotool search classification and command
    construction."""
    def fake(rc, out="", err=""):
        return subprocess.CompletedProcess(args=["xdotool"], returncode=rc,
                                           stdout=out, stderr=err)
    assert classify_search(fake(0, "123\n456\n")) == ["123", "456"]
    assert classify_search(fake(1)) == [], \
        "exit 1 with empty stderr is a true zero-window observation"
    recorded = len(xdotool_errors)
    assert classify_search(fake(1, err="X error")) is None
    assert classify_search(fake(2)) is None
    assert len(xdotool_errors) == recorded + 2, \
        "tool errors must be recorded for diagnostics"
    command = windows_for_command(4242)
    assert command == ["xdotool", "search", "--onlyvisible", "--pid", "4242"]
    assert "--name" not in command and "XCast" not in command, \
        "per-pid window queries must not filter by name"
    with tempfile.TemporaryDirectory() as profile:
        socket = Path(profile) / "instance.sock"
        socket.touch()
        disable_unix_fallback(profile)
        disable_unix_fallback(profile)
        assert not socket.exists()
    print("PASS: xdotool and D-Bus fallback-disable helper self-test")


def expect_single_window(process, label, window=None):
    """The process must settle to exactly one visible window of its own (and
    that window id, when given). Process exit fails fast; a persistent
    mismatch or xdotool errors time out with full diagnostics."""
    def check():
        assert process.poll() is None, \
            f"{label}: launcher exited early (rc={process.returncode})"
        windows = windows_for(process.pid)
        if windows is None or len(windows) != 1:
            return False
        return window is None or windows == [window]
    wait_for(check, label)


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


def disable_unix_fallback(data_dir):
    """Unlink the socket pathname so only D-Bus can deliver a secondary's
    activation; the primary's bound listener and flock remain alive."""
    try:
        (Path(data_dir) / "instance.sock").unlink()
    except FileNotFoundError:
        pass


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    if ARGS.self_test:
        self_test()
        return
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
                if windows and len(windows) == 1:
                    return windows[0]
                return None

            window = wait_for(visible,
                              f"Launcher window did not appear ({profile.name})")
            run("xdotool", "windowfocus", "--sync", window)
            # Match the settle time cross-platform-linux.py proves on this CI
            # before typing into the fresh window.
            time.sleep(1.5)
            return process, window

        def activate(env):
            if ARGS.require_dbus:
                disable_unix_fallback(env["XCAST_DATA_DIR"])
            second = subprocess.run([str(BINARY)], env=env, capture_output=True,
                                    text=True, timeout=15)
            assert second.returncode == 0, second.stderr

        primary_a = primary_b = None

        def dump_diagnostics():
            """Print enough X11/process/log state to distinguish a vanished
            window, an exited process and a name-match problem on CI."""
            print("=== single-instance diagnostics ===", flush=True)
            for name, process in (("data-a", primary_a), ("data-b", primary_b)):
                if process is None:
                    continue
                print(f"[{name}] pid={process.pid} poll={process.poll()}")
                windows = windows_for(process.pid)
                print(f"[{name}] visible windows for pid: {windows}")
                all_pid = probe("xdotool", "search", "--pid", str(process.pid))
                ids = all_pid.stdout.split()
                print(f"[{name}] all windows for pid "
                      f"(rc={all_pid.returncode}): {ids}")
                for wid in ids:
                    title = probe("xdotool", "getwindowname", wid)
                    print(f"[{name}]   window {wid} name={title.stdout.strip()!r}")
            named = probe("xdotool", "search", "--name", "XCast")
            named_ids = named.stdout.split()
            print(f"all XCast-named windows (rc={named.returncode}): {named_ids}")
            for wid in named_ids:
                owner = probe("xdotool", "getwindowpid", wid)
                title = probe("xdotool", "getwindowname", wid)
                print(f"  window {wid} pid={owner.stdout.strip()} "
                      f"name={title.stdout.strip()!r}")
            focus = probe("xdotool", "getwindowfocus")
            print(f"focused window: {focus.stdout.strip()} (rc={focus.returncode})")
            if xdotool_errors:
                print(f"recent xdotool errors: {xdotool_errors[-5:]}")
            for log_path in sorted(root.glob("*.log")):
                print(f"--- {log_path.name} (tail) ---")
                lines = log_path.read_text(errors="replace").splitlines()
                print("\n".join(lines[-100:]))
            print("=== end diagnostics ===", flush=True)

        try:
            primary_a, window_a = start(profile_a, env_a)
            if ARGS.require_dbus:
                assert_bus_owner(profile_a)
                print("PASS: primary owns its D-Bus activation name")

            text("State")
            primary_b, window_b = start(profile_b, env_b)
            expect_single_window(primary_a,
                                 "Profile A window changed when profile B "
                                 "started")
            expect_single_window(primary_b,
                                 "Profile B does not own exactly one window")
            print("PASS: isolated profiles own exactly one window each")

            activate(env_a)
            assert_focused(window_a)
            expect_single_window(primary_a,
                                 "Second launch opened another window",
                                 window=window_a)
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
            # windowactivate needs a WM (_NET_ACTIVE_WINDOW); bare Xvfb has
            # none. windowfocus (XSetInputFocus) works WM-less, as in start().
            run("xdotool", "windowfocus", "--sync", window_b)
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

            expect_single_window(primary_a,
                                 "Profile A lost its single window before "
                                 "shutdown")
            expect_single_window(primary_b,
                                 "Profile B lost its single window before "
                                 "shutdown")
            stop(primary_a)
            stop(primary_b)
            primary_a, primary_b = None, None
            primary_a, _window_a2 = start(profile_a, env_a)
            if ARGS.require_dbus:
                assert_bus_owner(profile_a)
            print("PASS: restart after shutdown reclaims the profile "
                  "(lock/listener released)")
        except BaseException:
            try:
                dump_diagnostics()
            except Exception as error:
                print(f"diagnostics failed: {error}")
            raise
        finally:
            for process in (primary_a, primary_b):
                if process is not None:
                    stop(process)
            for log in logs:
                log.close()


if __name__ == "__main__":
    main()
