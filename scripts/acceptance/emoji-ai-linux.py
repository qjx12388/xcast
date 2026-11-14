#!/usr/bin/env python3
"""Exercise emoji AI in an isolated X11 session: python3 emoji-ai-linux.py BINARY.

Requires an existing DISPLAY, xdotool, xclip and ImageMagick. No external AI
provider is contacted. Set XCAST_EMOJI_AI_SCREENSHOT to retain a picker image.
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
slow_started = threading.Event()
release_slow = threading.Event()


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
        prompt = " ".join(str(m.get("content", "")) for m in body.get("messages", []))
        if "xcastslow" in prompt:
            slow_started.set()
            release_slow.wait(10)
            value = "❄️"
        elif "xcastfail" in prompt:
            with lock:
                failures = sum("xcastfail" in json.dumps(item) for item in requests)
            if failures == 1:
                self.send_error(503)
                return
            value = "🚀"
        elif "dollar sign" in prompt:
            value = "$"
        elif "xcastfresh" in prompt or "xcasttone" in prompt or "rocket" in prompt:
            value = "👍"
        else:
            value = "🚀"
        values = [value, "🚀"] if '"rocket"' in prompt else [value]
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
        env = dict(os.environ, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE="en", XCAST_HOTKEY="ctrl+alt+F12", XDG_DATA_HOME=str(root / "xdg"))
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

        def request_count(term):
            with lock:
                return sum(term in json.dumps(body, ensure_ascii=False) for body in requests)

        def count(value):
            rows = query("SELECT launches FROM launcher_usage WHERE id=?", ("emoji:" + value,))
            return rows[0][0] if rows else 0

        def copy(value):
            before = count(value)
            key("Return")
            wait_for(lambda: count(value) == before + 1, "copy " + value)
            assert run("xclip", "-selection", "clipboard", "-o") == value

        with (root / "launcher.log").open("w") as log:
            try:
                start(log)
                search("xcastdisabled")
                time.sleep(1)
                with lock:
                    assert not requests, "AI contacted while disabled"
                stop()
                seed(ai_results=True, save_ai_keywords=False, custom_keywords={"🚀": "existingkeyword"})
                start(log)
                search("xcastautomatic")
                wait_for(lambda: request_seen("xcastautomatic"), "automatic no-match request")
                time.sleep(1)
                if os.environ.get("XCAST_EMOJI_AI_SCREENSHOT"):
                    run("import", "-window", window, os.environ["XCAST_EMOJI_AI_SCREENSHOT"])
                if os.environ.get("XCAST_EMOJI_AI_MIN_SCREENSHOT"):
                    run("xdotool", "windowsize", window, "620", "760")
                    time.sleep(0.5)
                    run("import", "-window", window, os.environ["XCAST_EMOJI_AI_MIN_SCREENSHOT"])
                    run("xdotool", "windowsize", window, "750", "760")
                copy("🚀")
                assert preferences()["custom_keywords"]["🚀"] == "existingkeyword"
                automatic_requests = request_count("xcastautomatic")
                key("ctrl+alt+Right")
                copy("🚀")
                assert request_count("xcastautomatic") == automatic_requests, "Category change refreshed AI"
                key("ctrl+alt+Left")
                search("rocket")
                key("Tab")
                wait_for(lambda: request_seen("rocket"), "AI suggestions for local match")
                time.sleep(1)
                copy("👍")
                if os.environ.get("XCAST_EMOJI_AI_CATEGORY_BEFORE"):
                    run("import", "-window", window, os.environ["XCAST_EMOJI_AI_CATEGORY_BEFORE"])
                before_category = request_count("rocket")
                key("ctrl+alt+Right")
                if os.environ.get("XCAST_EMOJI_AI_CATEGORY_AFTER"):
                    run("import", "-window", window, os.environ["XCAST_EMOJI_AI_CATEGORY_AFTER"])
                copy("👍")
                key("Right")
                copy("🚀")
                assert request_count("rocket") == before_category, "Category change refreshed AI"
                key("ctrl+alt+Left")
                before_refresh = request_count("rocket")
                key("Tab")
                wait_for(lambda: request_count("rocket") > before_refresh, "refresh AI suggestions")
                time.sleep(1)
                copy("👍")
                search("xcastslow")
                wait_for(slow_started.is_set, "slow request")
                search("xcastfresh")
                release_slow.set()
                wait_for(lambda: request_seen("xcastfresh"), "fresh request after cancellation")
                time.sleep(1)
                copy("👍")
                assert count("❄️") == 0
                search("xcastfail")
                wait_for(lambda: request_seen("xcastfail"), "failed provider request")
                time.sleep(1)
                key("Tab")
                wait_for(lambda: request_count("xcastfail") >= 2, "retry failed provider request")
                time.sleep(1)
                copy("🚀")
                stop()
                seed(save_ai_keywords=True)
                start(log)
                search("dollar sign")
                key("Tab")
                wait_for(lambda: request_seen("dollar sign"), "duplicate local and AI result")
                time.sleep(1)
                key("Up")
                copy("$")
                assert "dollar sign" not in preferences()["custom_keywords"].get("$", "")
                key("Down")
                copy("$")
                wait_for(lambda: "dollar sign" in preferences()["custom_keywords"].get("$", ""), "AI duplicate saves query")
                search("xcastunicode")
                wait_for(lambda: request_seen("xcastunicode"), "Unicode-copy request")
                time.sleep(1)
                key("ctrl+alt+shift+c")
                assert preferences()["custom_keywords"]["🚀"] == "existingkeyword"
                search("xcastsave")
                wait_for(lambda: request_seen("xcastsave"), "saved-keyword request")
                time.sleep(1)
                copy("🚀")
                wait_for(lambda: "xcastsave" in preferences()["custom_keywords"]["🚀"], "saved keyword")
                saved = preferences()["custom_keywords"]["🚀"]
                assert "existingkeyword" in saved
                search("xcasttone")
                wait_for(lambda: request_seen("xcasttone"), "tone-variant request")
                time.sleep(1)
                key("ctrl+alt+c")
                search("thumbs up: light skin tone")
                copy("👍🏻")
                wait_for(lambda: preferences()["custom_keywords"].get("👍🏻") == "xcasttone", "keyword for copied tone variant")
                stop()
                start(log)
                assert preferences()["custom_keywords"]["🚀"] == saved
                search("xcastsave")
                key("Tab")
                time.sleep(1)
                copy("🚀")
                assert preferences()["custom_keywords"]["🚀"] == saved
                with lock:
                    for body in requests:
                        assert "tools" not in body
                        messages = body["messages"]
                        assert len([m for m in messages if m.get("role") == "user"]) == 1
                        assert all(m.get("role") in ("system", "user") and isinstance(m.get("content"), str) for m in messages)
                print("PASS: isolated X11 emoji AI opt-in, local and AI results, refresh and retry, cancellation, duplicate provenance, exact copy and keyword persistence")
            except Exception:
                log.flush()
                print((root / "launcher.log").read_text(), file=sys.stderr)
                raise
            finally:
                release_slow.set()
                stop()
finally:
    server.shutdown()
    server.server_close()
