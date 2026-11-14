#!/usr/bin/env python3
"""Loopback-only OpenAI/Anthropic CLI and Linux X11 launcher acceptance."""
import json
import os
from pathlib import Path
import subprocess
import shutil
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BINARY = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else None
if BINARY is None:
    raise SystemExit("usage: local-ai-launcher.py target/release/xcast-launcher")
SECRET = "fixture-secret"
requests = []
errors = []
external_connections = []
release_slow = threading.Event()
slow_started = threading.Event()
lock = threading.Lock()
NETWORK_ENV = {}


def event(value):
    return ("data: " + json.dumps(value) + "\n\n").encode()


def has_tool_result(body):
    for message in body.get("messages", []):
        if message.get("role") == "tool":
            return True
        content = message.get("content")
        if isinstance(content, list) and any(
            isinstance(item, dict) and item.get("type") == "tool_result"
            for item in content
        ):
            return True
    return False


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def record(self, protocol, body=None):
        if self.client_address[0] != "127.0.0.1":
            external_connections.append(self.client_address[0])
        with lock:
            requests.append({"protocol": protocol, "path": self.path, "body": body})
            return len(requests)

    def do_GET(self):
        try:
            protocol = "anthropic" if self.headers.get("x-api-key") else "openai"
            assert self.path == "/v1/models"
            if protocol == "anthropic":
                assert self.headers.get("x-api-key") == SECRET
                assert self.headers.get("anthropic-version") == "2023-06-01"
                assert self.headers.get("Authorization") is None
            else:
                assert self.headers.get("Authorization") == "Bearer " + SECRET
            self.record(protocol)
            data = json.dumps({"data": [{"id": "fixture-model"}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except Exception as error:
            errors.append(repr(error))
            self.send_response(400)
            self.end_headers()

    def do_POST(self):
        try:
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            protocol = "anthropic" if self.path == "/v1/messages" else "openai"
            assert self.path in ("/v1/messages", "/v1/chat/completions")
            if protocol == "anthropic":
                assert self.headers.get("x-api-key") == SECRET
                assert self.headers.get("anthropic-version") == "2023-06-01"
                assert self.headers.get("Authorization") is None
            else:
                assert self.headers.get("Authorization") == "Bearer " + SECRET
            assert SECRET not in json.dumps(body)
            number = self.record(protocol, body)
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()

            def send(value):
                self.wfile.write(event(value))
                self.wfile.flush()

            def text(value):
                if protocol == "anthropic":
                    send({"type": "content_block_delta", "index": 0,
                          "delta": {"type": "text_delta", "text": value}})
                else:
                    send({"choices": [{"delta": {"content": value}}]})

            serialized = json.dumps(body)
            if "slow fixture" in serialized:
                text("partial ")
                slow_started.set()
                release_slow.wait(timeout=40)
                text("LATE-RESPONSE")
            elif body.get("tools") and not has_tool_result(body):
                arguments = "{\"expression\":\"2+2\"}"
                if protocol == "openai":
                    send({"choices": [{"delta": {"tool_calls": [{
                        "index": 0, "id": "call-fixture", "type": "function",
                        "function": {"name": "calculate", "arguments": arguments},
                    }]}}]})
                else:
                    send({"type": "content_block_start", "index": 0,
                          "content_block": {"type": "tool_use", "id": "call-fixture",
                                            "name": "calculate", "input": {}}})
                    send({"type": "content_block_delta", "index": 0,
                          "delta": {"type": "input_json_delta", "partial_json": arguments}})
            else:
                text("The answer is 4." if has_tool_result(body) else f"Local reply {number}")
            if protocol == "anthropic":
                send({"type": "message_stop"})
            else:
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as error:
            errors.append(repr(error))


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()


def run(*args, env, input=None, timeout=30):
    return subprocess.run(list(map(str, args)), env=env, input=input, text=True,
                          capture_output=True, check=True, timeout=timeout).stdout.strip()


def settings(protocol):
    return {"protocol": protocol,
            "base_url": f"http://127.0.0.1:{server.server_port}/v1",
            "model": "fixture-model", "api_key": SECRET}


def request_count(protocol):
    with lock:
        return sum(item["protocol"] == protocol and item["body"] is not None
                   for item in requests)


def wait_for(check, label, process=None, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process is not None:
            assert process.poll() is None, f"launcher exited during {label}"
        value = check()
        if value:
            return value
        time.sleep(0.1)
    raise AssertionError(label)


def cli_acceptance(root, protocol):
    profile = root / (protocol + "-cli")
    profile.mkdir()
    env = dict(os.environ, **NETWORK_ENV, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE="en")
    config = Path(run(BINARY, "ai-provider", "init", env=env))
    assert config == profile / "ai-provider.json"
    if sys.platform != "win32":
        assert config.stat().st_mode & 0o777 == 0o600
    original = config.read_bytes()
    assert Path(run(BINARY, "ai-provider", "init", env=env)) == config
    assert config.read_bytes() == original
    config.write_text(json.dumps(settings(protocol)))
    if sys.platform != "win32":
        config.chmod(0o600)
    assert json.loads(run(BINARY, "ai-provider", "models", env=env)) == ["fixture-model"]
    attachment = root / (protocol + " reference.txt")
    attachment.write_text("Reference: local fixture only.\n")
    answer = run(BINARY, "ai-provider", "ask", "--tools", attachment,
                 env=env, input="Describe reference")
    assert "The answer is 4." in answer
    assert "Shared Sources" in answer and "reference.txt" in answer
    protocol_requests = [item for item in requests if item["protocol"] == protocol and item["body"]]
    assert len(protocol_requests) == 2
    assert "Reference: local fixture only." in json.dumps(protocol_requests[0]["body"])
    assert has_tool_result(protocol_requests[1]["body"])

    before = request_count(protocol)
    process = subprocess.Popen([str(BINARY), "ai-provider", "ask"], env=env,
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True)
    assert process.stdin is not None and process.stdout is not None
    process.stdin.write("slow fixture")
    process.stdin.close()
    slow_started.clear()
    release_slow.clear()
    assert process.stdout.read(8) == "partial "
    wait_for(lambda: request_count(protocol) == before + 1, "slow CLI request")
    started = time.monotonic()
    process.terminate()
    process.wait(timeout=10)
    assert time.monotonic() - started < 10
    release_slow.set()
    print(f"PASS: {protocol} init/models/ask, attachment, calculate and slow CLI termination")


def x11_acceptance(root, protocol):
    initial_requests = request_count(protocol)
    initial_model_requests = sum(item["protocol"] == protocol and item["body"] is None
                                 for item in requests)
    profile = root / (protocol + "-ui")
    profile.mkdir()
    env = dict(os.environ, **NETWORK_ENV, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE="en",
               XCAST_HOTKEY="ctrl+alt+F12")
    config = Path(run(BINARY, "ai-provider", "init", env=env))
    log_path = root / (protocol + "-launcher.log")
    process = None
    with log_path.open("w") as log:
        try:
            process = subprocess.Popen([str(BINARY)], env=env, stdout=log,
                                       stderr=subprocess.STDOUT)
            window = wait_for(lambda: window_for(process), "launcher window", process)

            def key(value):
                run("xdotool", "key", "--clearmodifiers", value, env=env)
                time.sleep(0.35)

            def text(value):
                run("xdotool", "type", "--clearmodifiers", "--delay", "10", value, env=env)

            def click(x, y):
                run("xdotool", "mousemove", "--window", window, str(x), str(y),
                    "click", "1", env=env)
                time.sleep(0.5)

            def frame(name):
                path = root / f"{protocol}-{name}.png"
                run("import", "-window", window, path, env=env)
                deviation = float(run("convert", path, "-gravity", "center",
                                      "-crop", "80%x70%+0+0", "+repage", "-format",
                                      "%[fx:standard_deviation]", "info:", env=env))
                assert deviation > 0.005, f"blank AI window: {name}"
                return path

            run("xdotool", "windowfocus", "--sync", window, env=env)
            time.sleep(1.5)
            text("AI Commands")
            time.sleep(0.8)
            key("Return")
            frame("setup")
            time.sleep(0.5)
            assert request_count(protocol) == initial_requests, "opening setup made a provider request"
            config.write_text(json.dumps(settings(protocol)))
            config.chmod(0o600)
            click(100, 270)
            wait_for(lambda: sum(item["protocol"] == protocol and item["body"] is None
                                 for item in requests) > initial_model_requests,
                     "manual model check", process)
            time.sleep(0.8)
            frame("chat")

            attachment = root / (protocol + "-ui.txt")
            attachment.write_text("Native picker fixture needle.\n")
            before_windows = visible_windows()
            click(105, 421)
            picker = wait_for(lambda: new_window(before_windows), "native file picker", process)
            run("xdotool", "windowfocus", "--sync", picker, env=env)
            key("ctrl+l")
            text(str(attachment))
            run("import", "-window", run("xdotool", "getwindowfocus", env=env),
                root / f"{protocol}-picker-path.png", env=env)
            key("Return")
            time.sleep(0.8)
            picker = run("xdotool", "getwindowfocus", env=env)
            run("xdotool", "mousemove", "--window", picker, "970", "820",
                "click", "1", env=env)
            time.sleep(1)
            if window_exists(picker):
                key("ctrl+Return")
            wait_for(lambda: not window_exists(picker), "picker completion", process)
            run("xdotool", "windowfocus", "--sync", window, env=env)
            frame("attachment")
            click(560, 421)
            ready = frame("ready")
            before = request_count(protocol)
            text("ui fixture needle")
            key("ctrl+Return")
            wait_for(lambda: request_count(protocol) == before + 2, "UI tool response", process)
            time.sleep(0.8)
            answer = frame("answer")
            assert "Native picker fixture needle." in json.dumps(requests[-2]["body"]), \
                "UI request omitted the picker-granted attachment"
            assert image_signature(ready, env, transcript=True) != \
                image_signature(answer, env, transcript=True), "streamed answer did not render"

            click(180, 481)
            wait_for(lambda: request_count(protocol) == before + 4, "UI retry", process)
            time.sleep(0.8)
            text("follow up")
            key("ctrl+Return")
            wait_for(lambda: request_count(protocol) == before + 6, "UI follow-up", process)
            assert "ui fixture" in json.dumps(requests[-1]["body"])
            time.sleep(0.8)

            release_slow.clear()
            text("slow fixture")
            key("ctrl+Return")
            wait_for(lambda: request_count(protocol) == before + 7, "UI slow request", process)
            time.sleep(0.8)
            frame("slow")
            click(70, 481)
            frame("stopped")
            release_slow.set()
            time.sleep(1)
            frame("stopped-after-late")
            click(560, 421)
            text("after stop")
            key("ctrl+Return")
            wait_for(lambda: request_count(protocol) == before + 8, "post-stop follow-up", process)
            assert "LATE-RESPONSE" not in json.dumps(requests[-1]["body"])
            assert "LATE-RESPONSE" not in json.dumps(requests[-2]["body"])
            time.sleep(0.8)
            saved = frame("saved")
            history_bytes = (profile / "ai-conversations.json").read_bytes()
            assert SECRET.encode() not in history_bytes
            assert b"slow fixture" not in history_bytes and b"Native picker" not in history_bytes

            click(330, 481)
            frame("history")
            process.terminate()
            process.wait(timeout=10)
            process = subprocess.Popen([str(BINARY)], env=env, stdout=log,
                                       stderr=subprocess.STDOUT)
            window = wait_for(lambda: window_for(process), "restarted launcher", process)
            run("xdotool", "windowfocus", "--sync", window, env=env)
            time.sleep(1.5)
            text("AI Commands")
            key("Return")
            click(330, 481)
            click(420, 155)
            time.sleep(0.5)
            restored = frame("restored")
            assert image_signature(saved, env, transcript=True) == \
                image_signature(restored, env, transcript=True), "saved conversation did not reopen"
            click(330, 481)
            saved_history = (profile / "ai-conversations.json").read_bytes()
            click(260, 265)
            assert (profile / "ai-conversations.disabled").exists()
            click(100, 100)
            text("private fixture")
            key("ctrl+Return")
            wait_for(lambda: request_count(protocol) == before + 9, "private response", process)
            time.sleep(0.8)
            assert (profile / "ai-conversations.json").read_bytes() == saved_history
            frame("private")
            print(f"PASS: {protocol} real X11 setup/picker/tools/stream/retry/follow-up/stop/history/private")
        except Exception:
            print(f"Launcher log ({protocol}):\n{log_path.read_text(errors='replace')}")
            print("Handler errors:", errors)
            print("Recorded requests:", json.dumps(requests, ensure_ascii=False))
            if "frame" in locals():
                frame("failure")
            raise
        finally:
            release_slow.set()
            if process is not None and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


def window_for(process):
    result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
                            capture_output=True, text=True)
    windows = result.stdout.splitlines()
    return windows[0] if len(windows) == 1 else None


def visible_windows():
    result = subprocess.run(["xdotool", "search", "--onlyvisible", ".*"],
                            capture_output=True, text=True)
    return set(result.stdout.splitlines())


def new_window(before):
    largest = None
    for window in visible_windows() - before:
        result = subprocess.run(["xdotool", "getwindowgeometry", window],
                                capture_output=True, text=True)
        try:
            width, height = result.stdout.split("Geometry:")[1].split()[0].split("x")
            area = int(width) * int(height)
        except (IndexError, ValueError):
            continue
        if largest is None or area > largest[0]:
            largest = (area, window)
    return largest[1] if largest else None


def window_exists(window):
    return subprocess.run(["xdotool", "getwindowname", window],
                          capture_output=True).returncode == 0


def image_signature(path, env, transcript=False):
    args = ["convert", str(path)]
    if transcript:
        args += ["-crop", "700x180+25+55", "+repage"]
    args += ["-colorspace", "Gray", "-threshold", "20%", "-format", "%#", "info:"]
    return run(*args, env=env)


def install_network_guard(root):
    if sys.platform != "linux":
        return None
    source = root / "loopback-only.c"
    library = root / "loopback-only.so"
    violations = root / "non-loopback-attempts"
    source.write_text(r'''
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>

int connect(int socket_fd, const struct sockaddr *address, socklen_t length) {
    static int (*real_connect)(int, const struct sockaddr *, socklen_t);
    if (!real_connect) real_connect = dlsym(RTLD_NEXT, "connect");
    int external = 0;
    if (address && address->sa_family == AF_INET) {
        const struct sockaddr_in *ip = (const struct sockaddr_in *)address;
        external = (ntohl(ip->sin_addr.s_addr) >> 24) != 127;
    } else if (address && address->sa_family == AF_INET6) {
        const struct sockaddr_in6 *ip = (const struct sockaddr_in6 *)address;
        external = !IN6_IS_ADDR_LOOPBACK(&ip->sin6_addr);
    }
    if (external) {
        const char *path = getenv("XCAST_NETWORK_VIOLATIONS");
        if (path) {
            int marker = open(path, O_WRONLY | O_CREAT | O_APPEND, 0600);
            if (marker >= 0) { write(marker, "blocked\n", 8); close(marker); }
        }
        errno = EPERM;
        return -1;
    }
    return real_connect(socket_fd, address, length);
}
''')
    subprocess.run(["cc", "-shared", "-fPIC", str(source), "-o", str(library), "-ldl"],
                   check=True, capture_output=True, text=True)
    NETWORK_ENV.update(LD_PRELOAD=str(library), XCAST_NETWORK_VIOLATIONS=str(violations))
    return violations


def main():
    with tempfile.TemporaryDirectory(prefix="xcast-launcher-ai-") as temporary:
        root = Path(temporary)
        violations = install_network_guard(root)
        try:
            for protocol in ("openai", "anthropic"):
                cli_acceptance(root, protocol)
                if sys.platform == "linux" and os.environ.get("DISPLAY"):
                    release_slow.set()
                    x11_acceptance(root, protocol)
            assert not errors, errors
            assert not external_connections, external_connections
            assert violations is None or not violations.exists(), \
                "a non-loopback IP connection was attempted"
            print("PASS: owned loopback dual-protocol acceptance; no real provider used")
        except BaseException:
            if os.environ.get("XCAST_ACCEPTANCE_OUT"):
                out = Path(os.environ["XCAST_ACCEPTANCE_OUT"])
                out.mkdir(parents=True, exist_ok=True)
                for path in root.iterdir():
                    if path.suffix in (".png", ".log"):
                        shutil.copy2(path, out / path.name)
                (out / "requests.json").write_text(json.dumps(requests, ensure_ascii=False, indent=2))
            raise
        finally:
            release_slow.set()
            server.shutdown()
            server.server_close()


if __name__ == "__main__":
    main()
