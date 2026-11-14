#!/usr/bin/env python3
"""Exercise emoji section copy and snippets in an isolated X11 session.

Requires a window manager, xdotool, xclip and ImageMagick. The AI provider is
local. Set XCAST_EMOJI_SECTION_EVIDENCE to retain screenshots.
"""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

binary = Path(sys.argv[1]).resolve()
requests = []
lock = threading.Lock()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/v1/chat/completions" or not 0 < length <= 32768:
            self.send_error(400)
            return
        body = json.loads(self.rfile.read(length))
        with lock:
            requests.append(body)
        values = ["$", "🚀"]
        event = json.dumps({"choices": [{"delta": {"content": json.dumps(values, ensure_ascii=False)}}]}, ensure_ascii=False)
        payload = ("data: " + event + "\n\ndata: [DONE]\n\n").encode()
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
        except (BrokenPipeError, ConnectionResetError):
            pass


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def wait_for(check, description, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.1)
    raise AssertionError("Timed out: " + description)


server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
try:
    with tempfile.TemporaryDirectory(prefix="xcast-emoji-ai-linux-") as directory:
        root = Path(directory)
        profile = root / "data"
        profile.mkdir()
        config = profile / "ai-provider.json"
        config.write_text(json.dumps({"protocol": "openai", "base_url": f"http://127.0.0.1:{server.server_port}/v1", "model": "fixture", "api_key": ""}))
        config.chmod(0o600)
        env = dict(os.environ, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE="en", XCAST_HOTKEY="ctrl+alt+k", XDG_DATA_HOME=str(root / "xdg"))
        process = None
        window = None

        def query(sql, args=()):
            with sqlite3.connect(profile / "xcast.sqlite") as db:
                return db.execute(sql, args).fetchall()

        def preferences():
            rows = query("SELECT value FROM emoji_preferences WHERE id=1")
            return json.loads(rows[0][0]) if rows else {}

        def seed(**values):
            assert process is None or process.poll() is not None
            prefs = preferences()
            prefs.update(values)
            with sqlite3.connect(profile / "xcast.sqlite") as db:
                db.execute("INSERT OR REPLACE INTO emoji_preferences(id,value) VALUES(1,?)", (json.dumps(prefs, ensure_ascii=False),))

        def key(value):
            run("xdotool", "key", "--clearmodifiers", "--delay", "100", value)
            time.sleep(0.3)

        def search(value):
            key("ctrl+a")
            run("xdotool", "type", "--clearmodifiers", "--delay", "10", value)

        def start(log):
            global process, window
            process = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
            def found():
                global window
                result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid), "--name", "XCast"], capture_output=True, text=True)
                assert process.poll() is None, "Launcher exited during startup"
                if result.stdout.strip():
                    window = result.stdout.splitlines()[0]
                    return True
                return False
            wait_for(found, "launcher window")
            run("xdotool", "windowfocus", "--sync", window)
            time.sleep(1.5)
            search("Search Emoji & Symbols")
            key("Return")

        def stop():
            if process is not None and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)

        def request_seen(term):
            with lock:
                return any(term in json.dumps(body, ensure_ascii=False) for body in requests)

        def count(value):
            rows = query("SELECT launches FROM launcher_usage WHERE id=?", ("emoji:" + value,))
            return rows[0][0] if rows else 0

        def copy(value):
            before = count(value)
            key("Return")
            wait_for(lambda: count(value) == before + 1, "copy " + value)
            assert run("xclip", "-selection", "clipboard", "-o") == value

        def snippets():
            return query("SELECT id,title,target FROM entries WHERE kind='snippet' ORDER BY id")

        def clipboard():
            return run("xclip", "-selection", "clipboard", "-o")

        def visible():
            result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid), "--name", "XCast"], capture_output=True, text=True)
            return window in result.stdout.splitlines()

        def reopen():
            wait_for(lambda: not visible(), "picker window dismissed")
            key("ctrl+alt+k")
            wait_for(visible, "launcher reopened by hotkey")
            run("xdotool", "windowfocus", "--sync", window)

        def screenshot(name):
            directory = os.environ.get("XCAST_EMOJI_SECTION_EVIDENCE")
            if directory:
                run("import", "-window", window, str(Path(directory) / name))

        with (root / "launcher.log").open("w") as log:
            try:
                start(log)
                stop()
                seed(ai_results=True, save_ai_keywords=True)
                start(log)
                search("dollar sign")
                key("Tab")
                wait_for(lambda: request_seen("dollar sign"), "AI duplicate")
                time.sleep(1)
                screenshot("ai-duplicate.png")
                key("Up")
                key("ctrl+s")
                screenshot("local-snippet-draft.png")
                assert not snippets()
                key("Escape")
                assert not snippets()
                copy("$")
                assert "dollar sign" not in preferences().get("custom_keywords", {}).get("$", "")
                before_usage = query("SELECT * FROM launcher_usage ORDER BY id")
                before_preferences = preferences()
                key("ctrl+shift+c")
                wait_for(lambda: clipboard() == "$ 💲 ﹩ ＄ 🄏", "copy local section in order")
                assert query("SELECT * FROM launcher_usage ORDER BY id") == before_usage
                assert preferences() == before_preferences
                reopen()
                search("Search Emoji & Symbols")
                key("Return")
                search("dollar sign")
                key("Tab")
                time.sleep(1)
                before_usage = query("SELECT * FROM launcher_usage ORDER BY id")
                before_preferences = preferences()
                key("ctrl+shift+c")
                wait_for(lambda: clipboard() == "$ 🚀", "copy AI section in order")
                assert query("SELECT * FROM launcher_usage ORDER BY id") == before_usage
                assert preferences() == before_preferences
                # Copying the section returns to launcher search; reopen the picker.
                reopen()
                search("Search Emoji & Symbols")
                key("Return")
                search("dollar sign")
                key("Tab")
                time.sleep(1)
                # Cancel must restore AI provenance: copying the selection learns
                # the query, despite an identical local result.
                key("ctrl+s")
                screenshot("ai-snippet-draft.png")
                before_snippets = snippets()
                key("Escape")
                assert snippets() == before_snippets
                copy("$")
                wait_for(lambda: "dollar sign" in preferences().get("custom_keywords", {}).get("$", ""), "AI source restored after cancel")
                key("ctrl+s")
                key("ctrl+Return")
                wait_for(lambda: len(snippets()) == len(before_snippets) + 1, "first snippet saved")
                first = snippets()
                assert any(title == "$" and target == "$" for _, title, target in first), first
                key("ctrl+s")
                key("ctrl+Return")
                wait_for(lambda: len(snippets()) == len(first) + 1, "second same-name snippet saved")
                second = snippets()
                assert set(first).issubset(second), (first, second)
                assert sum(title == "$" and target == "$" for _, title, target in second) == 2, second
                stop()
                start(log)
                assert snippets() == second, "snippets did not persist after restart"
                print("PASS: Linux X11 section copy, duplicate provenance, cancellation, fresh same-name snippets and persistence")
            except Exception:
                log.flush()
                print((root / "launcher.log").read_text(), file=sys.stderr)
                raise
            finally:
                stop()
finally:
    server.shutdown()
    server.server_close()
