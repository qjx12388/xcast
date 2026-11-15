#!/usr/bin/env python3
"""Isolated X11 acceptance. Needs xdotool, xclip, ImageMagick, GIO and a built launcher."""
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

REPO = Path(__file__).resolve().parents[2]
BINARY = Path(sys.argv[1]).resolve()


def run(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def wait_for(check):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.1)
    raise AssertionError("Acceptance condition timed out")


with tempfile.TemporaryDirectory(prefix="xcast-linux-acceptance-") as temporary:
    root = Path(temporary)
    profile = root / "data"
    applications = root / "xdg/applications"
    applications.mkdir(parents=True)
    app_marker = root / "application-opened"
    app_script = root / "fixture.py"
    app_script.write_text(f"from pathlib import Path\nPath({str(app_marker)!r}).touch()\n")
    app_icon = root / "fixture-icon.png"
    run("convert", "-size", "64x64", "xc:#FF00FF", str(app_icon))
    (applications / "xcast-acceptance.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=XCastAcceptanceApp\n"
        f"Icon={app_icon}\n"
        f"Exec=/usr/bin/python3 {app_script}\n")
    env = dict(os.environ, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE="en",
               XCAST_HOTKEY="ctrl+alt+F12", XDG_DATA_HOME=str(root / "xdg"))
    process = None

    def query(sql):
        with sqlite3.connect(profile / "xcast.sqlite") as db:
            return db.execute(sql).fetchall()

    def key(value):
        run("xdotool", "key", "--clearmodifiers", "--delay", "100", value)
        time.sleep(0.3)

    def text(value):
        run("xdotool", "type", "--clearmodifiers", "--delay", "10", value)

    def search(value):
        key("ctrl+a")
        text(value)

    def paste(value):
        subprocess.run(["xclip", "-selection", "clipboard", "-i"], input=value, text=True, check=True)
        key("ctrl+v")

    def start(log):
        global process
        process = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)
        window = []

        def found():
            result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid),
                                     "--name", "XCast"], capture_output=True, text=True)
            window[:] = result.stdout.splitlines()
            assert process.poll() is None, "Launcher exited during startup"
            return bool(window)

        wait_for(found)
        run("xdotool", "windowfocus", "--sync", window[0])
        time.sleep(1.5)
        # Exclude window borders: resizing a black frame can expose white strips.
        run("import", "-window", window[0], str(root / "frame.png"))
        deviation = float(run("convert", str(root / "frame.png"), "-gravity", "center",
                              "-crop", "80%x70%+0+0", "+repage", "-format",
                              "%[fx:standard_deviation]", "info:"))
        assert deviation > 0.01, f"Blank rendered content (pixel deviation {deviation})"

    with (root / "launcher.log").open("w") as log:
        try:
            start(log)
            key("ctrl+n")
            text("AcceptanceNote")
            key("Tab")
            text("Persistent body")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title,target FROM entries") ==
                     [("AcceptanceNote", "Persistent body")])
            search("AcceptanceNote")
            key("ctrl+shift+a")
            text("acceptalias")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT alias FROM launcher_preferences") == [("acceptalias",)])
            key("ctrl+shift+h")
            text("ctrl+alt+F12")
            key("ctrl+Return")
            assert query("SELECT hotkey FROM launcher_preferences") == [("",)]
            key("ctrl+a")
            text("ctrl+alt+k")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT hotkey FROM launcher_preferences") == [("ctrl+alt+k",)])
            key("Escape")
            key("Escape")
            key("ctrl+alt+k")
            key("ctrl+a")
            text("ShortcutOpenedNote")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("ShortcutOpenedNote",)])
            search("acceptalias")
            key("ctrl+shift+h")
            key("ctrl+a")
            text("ctrl+alt+j")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT hotkey FROM launcher_preferences") == [("ctrl+alt+j",)])
            process.terminate()
            process.wait(timeout=10)
            start(log)
            key("ctrl+alt+j")
            key("ctrl+a")
            text("RestoredShortcutNote")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("RestoredShortcutNote",)])
            search("acceptalias")
            key("ctrl+shift+h")
            key("ctrl+a")
            key("BackSpace")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT hotkey,alias FROM launcher_preferences") == [("", "acceptalias")])
            print("PASS: X11 command shortcut conflict/create/use/edit/restart/clear and alias preservation")
            # Search by alias and edit the resulting note: the database change
            # proves the alias matched the intended selectable result.
            search("acceptalias")
            key("ctrl+e")
            key("ctrl+a")
            text("AliasMatchedNote")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("AliasMatchedNote",)])
            search("acceptalias")
            key("ctrl+shift+a")
            key("ctrl+a")
            text("canceledalias")
            key("Escape")
            assert query("SELECT alias FROM launcher_preferences") == [("acceptalias",)]
            key("ctrl+shift+a")
            key("ctrl+a")
            text("editedalias")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT alias FROM launcher_preferences") == [("editedalias",)])
            search("editedalias")
            key("ctrl+shift+a")
            key("ctrl+a")
            key("BackSpace")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT alias FROM launcher_preferences") == [("",)])
            print("PASS: X11 alias create/search/edit/cancel/clear")
            search("AliasMatchedNote")
            key("ctrl+f")
            wait_for(lambda: query("SELECT favorite FROM launcher_usage") == [(1,)])
            process.terminate()
            process.wait(timeout=10)
            start(log)
            search("AliasMatchedNote")
            key("ctrl+e")
            key("ctrl+a")
            text("UpdatedNote")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("UpdatedNote",)])
            search("UpdatedNote")
            key("ctrl+shift+a")
            text("deletealias")
            key("ctrl+Return")
            key("ctrl+shift+h")
            text("ctrl+alt+k")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT hotkey,alias FROM launcher_preferences") == [("ctrl+alt+k", "deletealias")])
            key("ctrl+d")
            assert query("SELECT count(*) FROM entries") == [(1,)]
            key("Escape")
            assert query("SELECT count(*) FROM entries") == [(1,)]
            key("ctrl+d")
            key("Return")
            wait_for(lambda: query("SELECT count(*) FROM entries") == [(0,)])
            assert query("SELECT count(*) FROM launcher_preferences") == [(0,)]
            key("Escape")
            search("2+2")
            key("Return")
            key("ctrl+n")
            text("CalculatorCopy")
            key("Tab")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("4",)])
            search("Search Emoji & Symbols")
            key("Return")
            key("ctrl+minus")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["grid_columns"] == 7)
            for _ in range(3):
                key("ctrl+minus")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["grid_columns"] == 6)
            for _ in range(6):
                key("ctrl+shift+equal")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["grid_columns"] == 10)
            key("ctrl+0")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["grid_columns"] == 8)
            if os.environ.get("XCAST_ACCEPTANCE_SCREENSHOT"):
                window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                run("import", "-window", window, os.environ["XCAST_ACCEPTANCE_SCREENSHOT"])
                if os.environ.get("XCAST_ACCEPTANCE_MIN_SCREENSHOT"):
                    run("xdotool", "windowsize", window, "620", "760")
                    time.sleep(0.5)
                    run("import", "-window", window, os.environ["XCAST_ACCEPTANCE_MIN_SCREENSHOT"])
                    run("xdotool", "windowsize", window, "750", "760")
            key("ctrl+alt+Right")
            text("woman technologist")
            key("Return")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("4",)])
            print("PASS: X11 category filter excludes non-matching emoji")
            search("Search Emoji & Symbols")
            key("Return")
            for _ in range(6):
                key("Down")
            key("Return")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            expected_grid_value = (REPO / "crates/xcast-core/data/emoji-symbols-17.0.tsv").read_text().splitlines()[48].split("\t")[0]
            wait_for(lambda: query("SELECT target FROM entries") == [(expected_grid_value,)])
            print("PASS: X11 eight-column grid row navigation and scrolling")
            search("Search Emoji & Symbols")
            key("Return")
            text("woman technologist")
            key("Return")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("👩‍💻",)])
            print("PASS: X11 emoji search copies the complete Unicode sequence")
            search("Search Emoji & Symbols")
            key("Return")
            text("woman technologist")
            if os.environ.get("XCAST_UNICODE_SCREENSHOT"):
                window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                time.sleep(2)
                run("import", "-window", window, os.environ["XCAST_UNICODE_SCREENSHOT"])
            uses = query("SELECT launches FROM launcher_usage WHERE id='emoji:👩‍💻'")[0][0]
            key("ctrl+alt+shift+c")
            wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:👩‍💻'") == [(uses + 1,)])
            key("ctrl+e")
            key("ctrl+alt+shift+c")
            assert query("SELECT launches FROM launcher_usage WHERE id='emoji:👩‍💻'") == [(uses + 1,)]
            key("Escape")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("U+1F469 U+200D U+1F4BB",)])
            assert query("SELECT count(*) FROM launcher_usage WHERE id LIKE 'emoji:U+%'") == [(0,)]
            print("PASS: X11 Copy Unicode shortcut copies the complete scalar sequence, records original usage, and is guarded in the keyword editor")
            search("Search Emoji & Symbols")
            key("Return")
            text("dollar sign")
            window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
            run("xdotool", "windowsize", window, "620", "760")
            time.sleep(2)
            if os.environ.get("XCAST_UNICODE_BUTTON_SCREENSHOT"):
                run("import", "-window", window, os.environ["XCAST_UNICODE_BUTTON_SCREENSHOT"])
            run("xdotool", "mousemove", "--window", window, "100", "394", "click", "1")
            wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:$'") == [(1,)])
            run("xdotool", "windowsize", window, "750", "760")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("U+24",)])
            print("PASS: X11 Copy Unicode button copies the unpadded low scalar U+24")
            search("Search Emoji & Symbols")
            key("Return")
            text("woman technologist")
            key("ctrl+period")
            wait_for(lambda: "👩‍💻" in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["favorites"])
            key("ctrl+shift+t")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["default_skin_tone"] == "Light")
            key("ctrl+shift+equal")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["grid_columns"] == 9)
            key("ctrl+alt+c")
            key("Right")
            key("Right")
            key("Right")
            key("Return")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("👩🏽‍💻",)])
            saved_emoji_preferences = json.loads(query("SELECT value FROM emoji_preferences")[0][0])
            assert saved_emoji_preferences["default_skin_tone"] == "Light"
            assert "👩‍💻" in saved_emoji_preferences["favorites"]
            print("PASS: X11 emoji pin/default persistence and per-use tone copy")
            search("CalculatorCopy")
            key("ctrl+shift+h")
            text("ctrl+alt+k")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT hotkey FROM launcher_preferences") == [("ctrl+alt+k",)])
            process.terminate()
            process.wait(timeout=10)
            start(log)
            assert json.loads(query("SELECT value FROM emoji_preferences")[0][0]) == saved_emoji_preferences
            search("Search Emoji & Symbols")
            key("Return")
            text("woman technologist")
            key("ctrl+period")
            wait_for(lambda: "👩‍💻" not in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["favorites"])
            key("ctrl+period")
            wait_for(lambda: "👩🏻‍💻" in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["favorites"])
            key("Escape")
            print("PASS: X11 emoji preferences restored and pin toggles after restart")
            search("Search Emoji & Symbols")
            key("Return")
            if os.environ.get("XCAST_KEYWORDS_LONG_SCREENSHOT"):
                text("box drawings light diagonal upper centre to middle left and middle right to lower centre")
                time.sleep(2)
                window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                run("xdotool", "windowsize", window, "620", "760")
                time.sleep(2)
                run("import", "-window", window, os.environ["XCAST_KEYWORDS_LONG_SCREENSHOT"])
                run("xdotool", "windowsize", window, "750", "760")
                key("ctrl+a")
                key("BackSpace")
            text("rocket")
            key("ctrl+e")
            text("launchzeba")
            key("Left")
            text("r")
            if os.environ.get("XCAST_KEYWORDS_SCREENSHOT"):
                window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                run("import", "-window", window, os.environ["XCAST_KEYWORDS_SCREENSHOT"])
            key("ctrl+Return")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["custom_keywords"].get("🚀") == "launchzebra")
            key("Escape")
            process.terminate()
            process.wait(timeout=10)
            start(log)
            search("Search Emoji & Symbols")
            key("Return")
            text("launchzebra")
            key("Return")
            key("Escape")
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            key("ctrl+v")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [("🚀",)])
            # Completion consumes Enter in root search instead of launching a result.
            search(":launchzebra")
            if os.environ.get("XCAST_INLINE_SCREENSHOT"):
                window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                run("xdotool", "windowsize", window, "620", "760")
                time.sleep(2)
                run("import", "-window", window, os.environ["XCAST_INLINE_SCREENSHOT"])
                run("xdotool", "windowsize", window, "750", "760")
            before = query("SELECT launches FROM launcher_usage WHERE id='emoji:🚀'")[0][0]
            key("Return")
            wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:🚀'")[0][0] == before + 1)
            search("CalculatorCopy")
            key("ctrl+e")
            key("ctrl+a")
            text("Inline :launchzebra")
            key("Return")
            key("Tab")
            key("ctrl+a")
            text("Body :launchzebra")
            key("Return")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title,target FROM entries") == [("Inline 🚀", "Body 🚀")])
            search("Inline")
            key("ctrl+e")
            key("ctrl+a")
            text("CalculatorCopy")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("CalculatorCopy",)])
            search("CalculatorCopy")
            key("ctrl+e")
            key("Tab")
            key("ctrl+a")
            text(":launchzebra")
            key("Escape")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT target FROM entries") == [(":launchzebra",)])
            print("PASS: X11 inline completion in root search and entry fields preserves Unicode and records use")
            search("Search Emoji & Symbols")
            key("Return")
            text("launchzebra")
            key("ctrl+e")
            key("ctrl+a")
            text("cancelzebra")
            key("Escape")
            assert json.loads(query("SELECT value FROM emoji_preferences")[0][0])["custom_keywords"]["🚀"] == "launchzebra"
            key("ctrl+e")
            key("ctrl+a")
            text("editedzebra")
            key("ctrl+Return")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["custom_keywords"].get("🚀") == "editedzebra")
            # Change languages while the picker is open, then prove the selected
            # localized result by copying its scalars into the persisted note.
            def localized_copy(search_term, value, scalars):
                key("ctrl+a")
                paste(search_term)
                if search_term == "ロケット" and os.environ.get("XCAST_LOCALIZED_SCREENSHOT"):
                    window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                    time.sleep(1)
                    run("import", "-window", window, os.environ["XCAST_LOCALIZED_SCREENSHOT"])
                rows = query("SELECT launches FROM launcher_usage WHERE id='emoji:" + value + "'")
                before = rows[0][0] if rows else 0
                key("ctrl+alt+shift+c")
                wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:" + value + "'") == [(before + 1,)])
                key("Escape")
                search("CalculatorCopy")
                key("ctrl+e")
                key("Tab")
                key("ctrl+a")
                key("ctrl+v")
                key("ctrl+Return")
                wait_for(lambda: query("SELECT target FROM entries") == [(scalars,)])
                search("Search Emoji & Symbols")
                key("Return")

            key("ctrl+shift+l")  # English -> Simplified Chinese
            localized_copy("独角兽", "🦄", "U+1F984")
            key("ctrl+shift+l")  # Traditional Chinese
            localized_copy("獨角獸", "🦄", "U+1F984")
            key("Escape")
            key("ctrl+a")
            paste(":ロケット")
            rocket_uses = query("SELECT launches FROM launcher_usage WHERE id='emoji:🚀'")[0][0]
            key("ctrl+shift+l")  # Japanese; refresh the existing inline query
            key("Return")
            wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:🚀'") == [(rocket_uses + 1,)])
            search("Search Emoji & Symbols")
            key("Return")
            localized_copy("ロケット", "🚀", "U+1F680")
            localized_copy("broken bar", "¦", "U+A6")
            localized_copy("editedzebra", "🚀", "U+1F680")
            print("PASS: X11 live language changes refresh picker and inline search; localized queries, English fallback and custom keywords preserve symbol identity")
            key("ctrl+shift+l")  # system
            key("ctrl+shift+l")  # English
            for term, value, scalars in [
                ("greek small letter alpha", "α", "U+3B1"),
                ("greek capital letter alpha", "Α", "U+391"),
                ("greek capital letter omega", "Ω", "U+3A9"),
                ("greek small letter pi", "π", "U+3C0"),
                ("greek small letter beta", "β", "U+3B2"),
                ("greek small letter final sigma", "ς", "U+3C2"),
                ("greek theta symbol", "ϑ", "U+3D1"),
                ("greek small letter alpha with tonos", "ά", "U+3AC"),
                ("exclamation mark", "!", "U+21"),
                ("question mark", "?", "U+3F"),
                ("semicolon", ";", "U+3B"),
                ("full stop", ".", "U+2E"),
                ("period", ".", "U+2E"),
                ("comma", ",", "U+2C"),
                ("solidus", "/", "U+2F"),
                ("commercial at", "@", "U+40"),
                ("reverse solidus", "\\", "U+5C"),
                ("em dash", "—", "U+2014"),
                ("ideographic comma", "、", "U+3001"),
                ("arabic semicolon", "؛", "U+61B"),
            ]:
                localized_copy(term, value, scalars)
                key("ctrl+a")
                text(term)
                if term == "period" and os.environ.get("XCAST_SYMBOL_SCREENSHOT"):
                    window = run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[0]
                    time.sleep(1)
                    run("import", "-window", window, os.environ["XCAST_SYMBOL_SCREENSHOT"])
                before = query("SELECT launches FROM launcher_usage WHERE id='emoji:" + value + "'")[0][0]
                key("Return")
                wait_for(lambda: query("SELECT launches FROM launcher_usage WHERE id='emoji:" + value + "'") == [(before + 1,)])
                key("Escape")
                search("CalculatorCopy")
                key("ctrl+e")
                key("Tab")
                key("ctrl+a")
                key("ctrl+v")
                key("ctrl+Return")
                wait_for(lambda: query("SELECT target FROM entries") == [(value,)])
                search("Search Emoji & Symbols")
                key("Return")
            key("ctrl+a")
            text("greek small letter alpha")
            key("ctrl+period")
            wait_for(lambda: "α" in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["favorites"])
            key("ctrl+e")
            text("alphacustomtest")
            key("ctrl+Return")
            wait_for(lambda: json.loads(query("SELECT value FROM emoji_preferences")[0][0])["custom_keywords"].get("α") == "alphacustomtest")
            localized_copy("alphacustomtest", "α", "U+3B1")
            key("ctrl+a")
            text("alphacustomtest")
            key("ctrl+period")
            wait_for(lambda: "α" not in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["favorites"])
            print("PASS: X11 named symbol search, Period alias, exact copy, Unicode copy, pin and custom keyword preserve symbol identity")
            key("ctrl+a")
            text("editedzebra")
            key("ctrl+e")
            key("ctrl+a")
            key("BackSpace")
            key("ctrl+Return")
            wait_for(lambda: "🚀" not in json.loads(query("SELECT value FROM emoji_preferences")[0][0])["custom_keywords"])
            key("Escape")
            print("PASS: X11 emoji custom keywords add/restart/search/copy/edit/cancel/clear")
            key("ctrl+alt+k")
            key("ctrl+a")
            text("ReassignedShortcut")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("ReassignedShortcut",)])
            print("PASS: X11 delete releases shortcut, reassign and restart")
            key("Escape")
            search("XCastAcceptanceApp")

            def icon_pixels():
                window = run("xdotool", "search", "--onlyvisible", "--pid",
                             str(process.pid)).splitlines()[0]
                run("import", "-window", window, str(root / "icon-frame.png"))
                histogram = run("convert", str(root / "icon-frame.png"),
                                "-format", "%c", "histogram:info:-")
                return sum(int(line.split(":", 1)[0]) for line in histogram.splitlines()
                           if "#FF00FF" in line.upper())

            wait_for(lambda: icon_pixels() >= 400)
            print("PASS: native application icon rendered in the real X11 window")
            key("Return")
            wait_for(app_marker.exists)
            key("ctrl+alt+F12")
            search("ReassignedShortcut")
            key("ctrl+e")
            key("ctrl+a")
            text("AfterAppLaunch")
            key("ctrl+Return")
            wait_for(lambda: query("SELECT title FROM entries") == [("AfterAppLaunch",)])
            print("PASS: nonblank rendered content/X11 create/save/search/favorite/restart/edit/delete confirmation/calculator clipboard/native application launch/hotkey input")
        except Exception:
            print("Database at failure:", query("SELECT kind,title,target FROM entries"))
            print((root / "launcher.log").read_text())
            raise
        finally:
            if process is not None and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)

    package = root / "package"
    package.mkdir()
    for name in ["install.sh", "cc.corrin.xcast.desktop"]:
        shutil.copy(REPO / "packaging/linux" / name, package)
    shutil.copy(REPO / "packaging/macos/AppIcon.png", package)
    shutil.copy(REPO / "crates/xcast-core/data/CLDR-QUARTER-LICENSE.txt", package)
    marker = root / "launched.json"
    (package / "xcast-launcher").write_text(
        "#!/usr/bin/python3\nimport json,sys\n"
        f"open({str(marker)!r}, 'w').write(json.dumps(sys.argv))\n")
    home = root / 'profile $money %u \\literal "quote"'
    data = home / "custom data"
    install_env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(data))
    run("sh", str(package / "install.sh"), env=install_env)
    desktop = data / "applications/cc.corrin.xcast.desktop"
    run("gio", "launch", str(desktop), env=install_env)
    wait_for(marker.exists)
    assert json.loads(marker.read_text()) == [str(home / ".local/bin/xcast-launcher")]
    print("PASS: per-user Linux installer and GIO launch with spaces, $, %, backslash and quotes in HOME")
