#!/usr/bin/env python3
"""Exercise emoji tone variants and AI provenance in an isolated X11 session.

Requires a window manager, xdotool, xclip and ImageMagick. The AI provider is
local. Set XCAST_EMOJI_TONE_EVIDENCE to retain screenshots.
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
started = threading.Event()
release = threading.Event()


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
        started.set()
        release.wait(20)
        values = ["👍", "👍🏻", "🚀"]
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

        def screenshot(name):
            directory = os.environ.get("XCAST_EMOJI_TONE_EVIDENCE")
            if directory:
                run("import", "-window", window, str(Path(directory) / name))

        def request_count():
            with lock:
                return len(requests)

        with (root / "launcher.log").open("w") as log:
            try:
                start(log)
                stop()
                seed(ai_results=True, save_ai_keywords=True, custom_keywords={})
                start(log)
                search("thumbs up")
                key("Tab")
                wait_for(started.is_set, "AI request started")
                key("Up")  # Leave the selected loading tile for the first local result.
                key("ctrl+alt+c")
                screenshot("variant-loading.png")
                release.set()
                time.sleep(2)
                before = request_count()
                key("Escape")
                screenshot("after-variant-loading.png")
                assert request_count() == before, "leaving variants sent another request"
                copy("👍")
                assert "thumbs up" not in preferences().get("custom_keywords", {}).get("👍", ""), "local source changed to AI"
                # Refresh selects AI duplicate; cancel must restore this exact source.
                key("Tab")
                wait_for(lambda: request_count() > before, "AI refresh")
                time.sleep(1)
                before = request_count()
                screenshot("ai-before-variants.png")
                key("ctrl+alt+c")
                key("Escape")
                screenshot("ai-after-variants.png")
                assert request_count() == before
                copy("👍")
                wait_for(lambda: "thumbs up" in preferences().get("custom_keywords", {}).get("👍", ""), "AI source restored")
                # Select the explicit AI toned result and preserve it through cancel.
                key("Right")
                key("ctrl+alt+c")
                key("Escape")
                copy("👍🏻")
                wait_for(lambda: "thumbs up" in preferences().get("custom_keywords", {}).get("👍🏻", ""), "explicit toned result learned")
                key("Right")
                copy("🚀")
                # The per-use selection copies the exact variant without changing default.
                key("Left")
                key("Left")
                default = preferences().get("default_skin_tone")
                key("ctrl+alt+c")
                search("thumbs up: medium skin tone")
                screenshot("variant-choice.png")
                copy("👍🏽")
                wait_for(lambda: "thumbs up" in preferences().get("custom_keywords", {}).get("👍🏽", ""), "chosen variant learned")
                assert preferences().get("default_skin_tone") == default
                assert request_count() == before, "variant choice sent another request"
                # Rocket matches multiple local results; the last is the dark
                # woman astronaut. AI begins with the fixture's thumbs-up.
                search("rocket")
                before_nav = request_count()
                key("Tab")
                wait_for(lambda: request_count() > before_nav, "rocket AI request")
                time.sleep(1)
                key("Left")
                screenshot("horizontal-first-left.png")
                copy("👩🏿‍🚀")
                key("Right")
                copy("👍")
                key("Left")
                copy("👩🏿‍🚀")
                run("xdotool", "key", "--clearmodifiers", "--repeat", "40", "--delay", "30", "Left")
                time.sleep(0.5)
                key("Return")
                first_local = run("xclip", "-selection", "clipboard", "-o")
                key("Left")
                key("Return")
                assert run("xclip", "-selection", "clipboard", "-o") == first_local, "Left did not clamp at first result"
                key("Tab")
                wait_for(lambda: request_count() > before_nav + 1, "rocket AI refresh")
                time.sleep(1)
                key("Right")
                key("Right")
                key("Right")
                copy("🚀")
                key("Left")
                copy("👍🏻")
                screenshot("horizontal-sections.png")
                # Compare the selections on either side of an eight-column row
                # boundary, then confirm Left returns to the previous selection.
                search("face")
                for _ in range(7):
                    key("Right")
                key("Return")
                row_end = run("xclip", "-selection", "clipboard", "-o")
                key("Right")
                key("Return")
                next_row = run("xclip", "-selection", "clipboard", "-o")
                assert row_end != next_row, "Right did not cross the row boundary"
                key("Left")
                key("Return")
                assert run("xclip", "-selection", "clipboard", "-o") == row_end, "Left did not return across the row boundary"
                screenshot("horizontal-rows.png")
                saved = preferences().get("custom_keywords", {}).copy()
                stop()
                start(log)
                assert preferences().get("custom_keywords", {}) == saved
                assert preferences().get("default_skin_tone") == default
                # Delay a fresh request so the virtual loading selection can be
                # exercised before completion, including a trip out and back.
                release.clear()
                started.clear()
                search("rocket")
                before_nav = request_count()
                key("Tab")
                wait_for(lambda: request_count() > before_nav, "delayed rocket request")
                sentinel = "xcast-loading-sentinel"
                subprocess.run(["xclip", "-selection", "clipboard"], input=sentinel, text=True, check=True)
                keywords_before = preferences().get("custom_keywords", {}).copy()
                usage_before = query("SELECT id, launches FROM launcher_usage ORDER BY id")
                screenshot("loading-selected.png")
                key("Tab")
                key("Return")
                key("ctrl+Return")
                assert run("xclip", "-selection", "clipboard", "-o") == sentinel, "loading copied a value"
                assert query("SELECT id, launches FROM launcher_usage ORDER BY id") == usage_before
                assert preferences().get("custom_keywords", {}) == keywords_before, "loading learned a keyword"
                key("Left")
                screenshot("loading-left.png")
                copy("👩🏿‍🚀")
                key("Right")
                screenshot("loading-return.png")
                key("Up")
                screenshot("loading-up.png")
                copy("👨🏿‍🚀")
                release.set()
                time.sleep(1)
                copy("👍")
                wait_for(lambda: "rocket" in preferences().get("custom_keywords", {}).get("👍", ""), "completed AI result selected")
                # No local matches: the loading tile is still selected and inert.
                release.clear()
                started.clear()
                search("zzxcastnomatchqv")
                before_nav = request_count()
                key("Tab")
                wait_for(lambda: request_count() > before_nav, "no-local AI request")
                subprocess.run(["xclip", "-selection", "clipboard"], input=sentinel, text=True, check=True)
                keywords_before = preferences().get("custom_keywords", {}).copy()
                screenshot("loading-no-local.png")
                key("Return")
                key("ctrl+Return")
                assert run("xclip", "-selection", "clipboard", "-o") == sentinel, "empty loading copied a value"
                assert preferences().get("custom_keywords", {}) == keywords_before
                release.set()
                time.sleep(1)
                copy("👍")
                wait_for(lambda: "zzxcastnomatchqv" in preferences().get("custom_keywords", {}).get("👍", ""), "no-local AI result selected")
                # Save a multiline snippet and keyword from the selected AI emoji.
                def paste(value):
                    subprocess.run(["xclip", "-selection", "clipboard"], input=value, text=True, check=True)
                    key("ctrl+v")

                def snippets():
                    return query("SELECT e.id,e.title,e.target,k.keyword FROM entries e LEFT JOIN snippet_keywords k ON e.id=k.id WHERE e.kind='snippet' ORDER BY e.id")

                key("ctrl+s")
                run("xdotool", "type", "--clearmodifiers", "Snippet acceptance")
                key("Tab")
                key("ctrl+a")
                paste("first line\nsecond line")
                key("Tab")
                run("xdotool", "type", "--clearmodifiers", ";acceptance")
                screenshot("snippet-create.png")
                key("ctrl+Return")
                wait_for(lambda: len(snippets()) == 1, "snippet saved")
                first_snippet = snippets()[0]
                assert first_snippet[1:] == ("Snippet acceptance", "first line\nsecond line", ";acceptance"), first_snippet
                # An invalid keyword and then an already-used keyword must leave
                # the same draft open and leave the database untouched.
                key("ctrl+s")
                run("xdotool", "type", "--clearmodifiers", "Rejected draft")
                key("Tab")
                key("Tab")
                run("xdotool", "type", "--clearmodifiers", "bad keyword")
                key("ctrl+Return")
                time.sleep(0.5)
                assert snippets() == [first_snippet], "invalid keyword partially saved"
                screenshot("snippet-invalid.png")
                key("ctrl+a")
                run("xdotool", "type", "--clearmodifiers", ";acceptance")
                key("ctrl+Return")
                time.sleep(0.5)
                assert snippets() == [first_snippet], "duplicate keyword partially saved"
                screenshot("snippet-duplicate.png")
                key("Escape")
                # Search the saved entry, reopen it and edit its initially focused body.
                key("Escape")
                search("Snippet acceptance")
                key("ctrl+e")
                screenshot("snippet-edit.png")
                key("ctrl+a")
                paste("edited first line\nedited second line")
                key("ctrl+Return")
                wait_for(lambda: snippets()[0][2] == "edited first line\nedited second line", "edited snippet saved")
                edited = snippets()
                assert edited[0][0] == first_snippet[0] and edited[0][3] == ";acceptance"
                stop()
                start(log)
                assert snippets() == edited, "snippet and keyword did not persist after restart"
                print("PASS: Linux X11 emoji tone, AI provenance, horizontal navigation, loading tile, snippet editor and persistence")
            except Exception:
                log.flush()
                print((root / "launcher.log").read_text(), file=sys.stderr)
                raise
            finally:
                release.set()
                stop()
finally:
    server.shutdown()
    server.server_close()
