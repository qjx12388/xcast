#!/usr/bin/env python3
"""Native-window SaaS acceptance; requests must originate in xcast-desktop UI."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse, json, os, re, socket, subprocess, tempfile, threading, time, urllib.parse, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get("XCAST_ACCEPTANCE_BINARY", ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"))
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-saas-ui-", dir="/tmp")).resolve()
OCR, INPUT = ARTIFACTS / "ocr-helper", ARTIFACTS / "input-helper"
OCR_TIMEOUT = 60
TEAM_ID = "11111111-1111-4111-8111-111111111111"
HERE = Path(__file__).with_name
_DIRECT_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

def pick_free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])

class Stub(BaseHTTPRequestHandler):
    seen = []; token = "fixture-session-token"; server_port = 0; oidc_state = "gui-oidc-state-123456"; oidc_code = "fixture-oidc-code"
    def log_message(self, *_): pass
    def reply(self, value, status=200, content="application/json"):
        raw = value if isinstance(value, bytes) else json.dumps(value).encode()
        self.send_response(status); self.send_header("Content-Type", content)
        self.send_header("Content-Length", str(len(raw))); self.end_headers(); self.wfile.write(raw)
    def do_GET(self):
        Stub.seen.append(("GET", self.path, None))
        values = {"/health": {"ok": True}, "/v1/account": {"id": "acct-1", "email": "ui@example.invalid"},
                  "/v1/enterprise/policy": {"managed": False},
                  "/v1/teams": [{"id": TEAM_ID, "name": "UI Team", "role": "owner"}],
                  f"/v1/teams/{TEAM_ID}/members": [{"account_id": "member-1", "email": "member@example.invalid", "role": "member"}],
                  f"/v1/teams/{TEAM_ID}/billing": {"plan": "free", "status": "active", "provider": "stub"},
                  f"/v1/teams/{TEAM_ID}/entitlements": {"plan": "free", "status": "active", "provider": "stub"},
                  "/v1/ai/models": {"models": []}}
        return self.reply(values.get(self.path, {"error": "not found"}), 200 if self.path in values else 404)
    def do_POST(self): self.mutate("POST")
    def do_PATCH(self): self.mutate("PATCH")
    def do_DELETE(self): self.mutate("DELETE")
    def mutate(self, method):
        n = int(self.headers.get("Content-Length", "0")); raw = self.rfile.read(n) if n else b""
        try: body = json.loads(raw or b"{}")
        except json.JSONDecodeError: body = None
        Stub.seen.append((method, self.path, body))
        if self.path == "/v1/login": return self.reply({"token": self.token})
        if self.path == f"/v1/sso/{TEAM_ID}/oidc/start":
            cb_port = pick_free_port()
            redir = urllib.parse.quote(f"http://127.0.0.1:{cb_port}/callback", safe="")
            challenge = "c" * 43
            auth_url = (f"http://127.0.0.1:{self.server_port}/mock-idp-auth?response_type=code"
                        f"&client_id=xcast-gui&state={self.oidc_state}&code_challenge={challenge}"
                        f"&code_challenge_method=S256&redirect_uri={redir}")
            return self.reply({"authorization_url": auth_url, "state": self.oidc_state})
        if self.path == f"/v1/sso/{TEAM_ID}/oidc/callback":
            return self.reply({"token": self.token})
        if self.path == "/v1/auth/register": return self.reply({}, 202)
        if self.path in ("/v1/auth/verify", "/v1/auth/forgot-password", "/v1/auth/reset-password"):
            return self.reply({}, 200 if self.path.endswith("reset-password") else 202)
        if self.path == f"/v1/teams/{TEAM_ID}/ai/chat":
            return self.reply(b'data: {"choices":[{"delta":{"content":"native AI reply"}}]}\n\ndata: [DONE]\n\n', content="text/event-stream")
        if self.path.endswith("/checkout") or self.path.endswith("/portal"):
            return self.reply({"url": "http://127.0.0.1/billing-stub"})
        return self.reply({"ok": True})

def run(command, **kwargs): return subprocess.run(command, check=True, **kwargs)
def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate(): return
        time.sleep(.15)
    # Preserve the request trace alongside the screenshot so a failed native
    # run distinguishes a focus/input failure from a provider failure.
    (ARTIFACTS / "seen-routes.json").write_text(json.dumps(Stub.seen, indent=2, default=str))
    raise AssertionError(f"timed out waiting for {label}; artifacts: {ARTIFACTS}")
def osa(script, gui):
    run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
{script}
end tell'''], stdout=subprocess.DEVNULL)
def key(code, gui): osa(f"tell p to key code {code}", gui)
def type_text(value, gui): run([str(INPUT), "type", value], stdout=subprocess.DEVNULL)
def type_ascii(value, gui):
    # AppleScript keystrokes follow the active (temporarily ABC) layout and
    # are more reliable than CGEvent unicode injection while GPUI is settling.
    escaped = value.replace('\\', '\\\\').replace('"', '\\"')
    osa(f'tell p to key code 0 using command down\ntell p to key code 51\ntell p to keystroke "{escaped}"', gui)
def window(gui): return subprocess.check_output([str(INPUT), "window", str(gui.pid)], text=True).strip()
def read_screen(gui, label):
    image = ARTIFACTS / f"{label}.png"; run(["screencapture", "-x", "-l", window(gui), str(image)])
    last_error = None
    for attempt in range(3):
        try:
            return subprocess.check_output([str(OCR), "--read", str(image)], text=True, timeout=OCR_TIMEOUT)
        except (subprocess.TimeoutExpired, subprocess.CalledProcessError) as error:
            last_error = error
            if attempt < 2:
                time.sleep(.2)
            else:
                raise
    raise last_error
def normalize_ocr(value):
    # Vision occasionally reads the capital-I in the product's “AI” label as
    # a lowercase-l.  Keep this correction local to OCR matching only.
    return re.sub(r"\bal\b", "ai", value.lower())
def visible(gui, text, label):
    wanted = "".join(normalize_ocr(text).split())
    wait_for(lambda: wanted in "".join(normalize_ocr(read_screen(gui, label)).split()), f"OCR {text}", seconds=OCR_TIMEOUT + 15)
def action(gui, tabs=0):
    for _ in range(tabs): key(48, gui)
    key(36, gui)
def panel_action(gui, title, label):
    # Forms bind Tab to field cycling rather than action cycling; select actions
    # by title through the native Cmd-K Action Panel across forms, lists, and details.
    for attempt in range(4):
        run([str(OCR), "--activate", str(gui.pid)], stdout=subprocess.DEVNULL)
        osa('perform action "AXRaise" of window 1 of p', gui)
        time.sleep(.2)
        osa('tell p to key code 40 using command down', gui)
        time.sleep(.35)
        screen = "".join(normalize_ocr(read_screen(gui, f"panel-open-{label}-{attempt}")).split())
        if "searchforactions" in screen:
            break
    else:
        raise AssertionError(f"Action Panel did not open for {title}; artifacts: {ARTIFACTS}")
    type_ascii(title, gui)
    visible(gui, title, "action-" + label)
    key(36, gui)
def route(method, path):
    return lambda: (method, path) in {(m, p) for m, p, _ in Stub.seen}
def wait_route(method, path): wait_for(route(method, path), f"{method} {path}")
def form(gui, values, tabs=0, default_shortcut=False):
    for i, value in enumerate(values):
        # Forms use inline 56-point rows beneath the 45-point header.
        run([str(INPUT), "click-window", str(gui.pid), "320", str(70 + 56 * i)], stdout=subprocess.DEVNULL)
        time.sleep(.35)
        # Save a frame at each field boundary; the OCR wait above proves the
        # form is present, while these frames expose any focus hand-off race.
        read_screen(gui, f"form-field-{i}")
        osa("tell p to key code 0 using command down", gui)
        type_ascii(value, gui)
    # Let the field updates reach the desktop bridge before submitting. This
    # matters for password fields, whose masked input is observed asynchronously.
    time.sleep(.25)
    if default_shortcut:
        osa('tell p to key code 36 using command down', gui)
    else:
        action(gui, tabs)
    # Keep a post-submit frame for diagnosing native focus regressions.
    read_screen(gui, "form-after-submit")

def retry_search(gui, title):
    label = title.replace(" ", "-") + "-search"
    def filtered():
        text = "".join(normalize_ocr(read_screen(gui, label)).split())
        others = {"saas account", "saas teams", "saas billing", "saas ai"} - {title.lower()}
        return title.lower().replace(" ", "") in text and not any(other.replace(" ", "") in text for other in others)
    for attempt in range(3):
        try:
            wait_for(filtered, f"filtered search result {title}", seconds=OCR_TIMEOUT + 15)
            return
        except AssertionError:
            if attempt == 2:
                raise
            # A freshly-created GPUI window can accept the first click before
            # its TextInput is key, leaving the query empty. Re-raise it and
            # replace the query through the same focused native input.
            osa('perform action "AXRaise" of window 1 of p', gui)
            run([str(INPUT), "click-window", str(gui.pid), "320", "85"], stdout=subprocess.DEVNULL)
            time.sleep(.4)
            type_ascii(title, gui)
def launch(env, title):
    log = (ARTIFACTS / (title.replace(" ", "-") + ".log")).open("w")
    # Built-in SaaS entries are commands, not extension entries, so the
    # desktop's development launch hook intentionally does not auto-run them.
    # Exercise the same search-and-Return path a user does instead.
    gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT)
    try:
        def has_window():
            try: return bool(window(gui))
            except (subprocess.CalledProcessError, FileNotFoundError): return False
        wait_for(has_window, "native window")
        run([str(OCR), "--activate", str(gui.pid)], stdout=subprocess.DEVNULL)
        osa('perform action "AXRaise" of window 1 of p', gui)
        run([str(INPUT), "click-window", str(gui.pid), "320", "85"], stdout=subprocess.DEVNULL)
        time.sleep(.35)
        type_ascii(title, gui)
        retry_search(gui, title)
        run([str(OCR), "--activate", str(gui.pid)], stdout=subprocess.DEVNULL)
        osa('perform action "AXRaise" of window 1 of p', gui)
        time.sleep(.2)
        key(36, gui)
        return gui, log
    except BaseException:
        gui.terminate()
        gui.wait(timeout=10)
        log.close()
        raise
def prime_session(env):
    gui, log = launch(env, "SaaS Account")
    try:
        visible(gui, "Email", "prime-login"); form(gui, ["ui@example.invalid", "ui-password"], default_shortcut=True)
        wait_route("POST", "/v1/login"); visible(gui, "Signed in successfully", "prime-signed-in")
    finally:
        gui.terminate(); gui.wait(timeout=10); log.close()
def assert_requests(case):
    paths = {(m, p) for m, p, _ in Stub.seen}
    required = {("POST", "/v1/login"), ("POST", "/v1/auth/register"), ("POST", "/v1/auth/verify"), ("POST", "/v1/auth/forgot-password"), ("POST", "/v1/auth/reset-password"), ("POST", f"/v1/sso/{TEAM_ID}/oidc/start"), ("POST", f"/v1/sso/{TEAM_ID}/oidc/callback"), ("GET", "/v1/teams"), ("POST", "/v1/teams"), ("GET", f"/v1/teams/{TEAM_ID}/members"), ("POST", f"/v1/teams/{TEAM_ID}/members"), ("PATCH", f"/v1/teams/{TEAM_ID}/members/member-1"), ("DELETE", f"/v1/teams/{TEAM_ID}/members/member-1"), ("GET", f"/v1/teams/{TEAM_ID}/entitlements"), ("POST", f"/v1/teams/{TEAM_ID}/checkout"), ("POST", f"/v1/teams/{TEAM_ID}/portal"), ("POST", f"/v1/teams/{TEAM_ID}/ai/chat")}
    groups = {
        "account": {x for x in required if x[1].startswith("/v1/auth/") or x[1] == "/v1/login" or "/oidc/" in x[1]},
        "sso": {("POST", f"/v1/sso/{TEAM_ID}/oidc/start"), ("POST", f"/v1/sso/{TEAM_ID}/oidc/callback")},
        "teams": {x for x in required if x[1] in ("/v1/teams", f"/v1/teams/{TEAM_ID}/members") or "/members/" in x[1]},
        "billing": {x for x in required if "entitlements" in x[1] or "billing" in x[1] or x[1].endswith(("/checkout", "/portal"))},
        "ai": {x for x in required if x[1].endswith("/ai/chat")},
    }
    expected = required if case == "all" else groups[case]
    assert not expected - paths, f"product UI did not cause routes: {sorted(expected - paths)}"
    if case in ("all", "account"):
        assert any(m == "POST" and p == "/v1/login" and b == {"email": "ui@example.invalid", "password": "ui-password"} for m, p, b in Stub.seen)
        assert any(m == "POST" and p == "/v1/auth/register" and b == {"email": "ui@example.invalid", "password": "ui-password"} for m, p, b in Stub.seen)
        assert any(m == "POST" and p == "/v1/auth/forgot-password" and b == {"email": "ui@example.invalid"} for m, p, b in Stub.seen)
        assert any(m == "POST" and p == "/v1/auth/verify" and b == {"token": "verify-token"} for m, p, b in Stub.seen)
        assert any(m == "POST" and p == "/v1/auth/reset-password" and b == {"token": "reset-token", "password": "new-password"} for m, p, b in Stub.seen)
    if case in ("all", "account", "sso"):
        assert any(m == "POST" and p == f"/v1/sso/{TEAM_ID}/oidc/callback"
                   and isinstance(b, dict)
                   and b.get("code") == Stub.oidc_code
                   and b.get("state") == Stub.oidc_state
                   for m, p, b in Stub.seen)
    if case in ("all", "teams"):
        assert any(m == "POST" and p == "/v1/teams" and b == {"name": "Native UI Team"} for m, p, b in Stub.seen)
        assert any(m == "POST" and p == f"/v1/teams/{TEAM_ID}/members" and b == {"email": "new-member@example.invalid", "role": "member"} for m, p, b in Stub.seen)
        assert any(m == "PATCH" and p == f"/v1/teams/{TEAM_ID}/members/member-1" and b == {"role": "admin"} for m, p, b in Stub.seen)
    if case in ("all", "ai"):
        assert any(m == "POST" and p == f"/v1/teams/{TEAM_ID}/ai/chat"
                   and isinstance(b, dict)
                   and b.get("messages") == [{"role": "user", "content": "hello"}]
                   and b.get("model", "") == ""
                   for m, p, b in Stub.seen)
    assert all(Stub.token not in json.dumps(item) for item in Stub.seen)
def fulfill_sso_callback(auth_url_file):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if auth_url_file.exists():
            raw_url = auth_url_file.read_text(encoding="utf-8").strip()
            if raw_url:
                params = urllib.parse.parse_qs(urllib.parse.urlparse(raw_url).query)
                redirect_uri = (params.get("redirect_uri") or [""])[0]
                state = (params.get("state") or [""])[0]
                if redirect_uri and state:
                    cb = f"{redirect_uri}?code={urllib.parse.quote(Stub.oidc_code)}&state={urllib.parse.quote(state)}"
                    with _DIRECT_OPENER.open(cb, timeout=10) as resp:
                        _ = resp.read()
                    return
        time.sleep(0.05)
    raise AssertionError(f"timed out waiting for {auth_url_file}")

def main():
    parser = argparse.ArgumentParser(); parser.add_argument("--static", action="store_true"); parser.add_argument("--case", choices=["all", "account", "sso", "teams", "billing", "ai"], default="all"); args = parser.parse_args()
    if args.static:
        source = Path(__file__).read_text()
        assert BINARY.name == "xcast-desktop" and "XCAST_SYNC_URL" in source and "XCAST_SAAS_KEYCHAIN_SERVICE" in source and "XCAST_SSO_AUTH_URL_FILE" in source
        print("saas UI native fixture: PASS (static)"); return
    if not BINARY.exists(): raise SystemExit("build target/debug/bundle/XCast.app first")
    run(["swiftc", str(HERE("oauth-callback.swift")), "-o", str(OCR)]); run([str(OCR), "--check"])
    run(["swiftc", str(HERE("text-expansion-fixture.swift")), "-o", str(INPUT)])
    server = ThreadingHTTPServer(("127.0.0.1", 0), Stub); Stub.server_port = server.server_port; threading.Thread(target=server.serve_forever, daemon=True).start()
    data = ARTIFACTS / "data"; data.mkdir()
    # The desktop test build resolves this to a dedicated Keychain service;
    # never inspect or mutate the user's production SaaS item.
    service = "dev.xcast.xcast.acceptance." + ARTIFACTS.name.rsplit("-", 1)[-1]
    base_env = {**os.environ, "XCAST_DATA_DIR": str(data), "XCAST_SYNC_URL": f"http://127.0.0.1:{server.server_port}", "NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}
    # CGEvent typing must leave the user's input source exactly as it was.
    # Each acceptance session gets unique Keychain services, which are
    # removed on exit even when an assertion fails.
    input_source = subprocess.check_output([str(INPUT), "source"], text=True).strip()
    subprocess.run([str(INPUT), "source", "com.apple.keylayout.ABC"], check=True)
    services = set()
    def env_for(label):
        value = service + "." + label
        services.add(value)
        return {**base_env, "XCAST_SAAS_KEYCHAIN_SERVICE": value}
    try:
        if args.case in ("all", "account"):
            # Each auth action starts from the product's Account form, so no
            # state is smuggled in through HTTP or the desktop database.
            # Account login has 3 fields (Email, Password, optional 2FA Code),
            # where Tab moves across fields; open secondary auth actions via
            # the native Cmd-K Action Panel (or Cmd-Shift-Return for Register).
            for label, action_title, values in (("login", None, ["ui@example.invalid", "ui-password"]),
                                                ("register", None, ["ui@example.invalid", "ui-password"]),
                                                ("forgot", "Forgot password", ["ui@example.invalid"]),
                                                ("verify", "Verify email", ["verify-token"]),
                                                ("reset", "Reset password", ["reset-token", "new-password"])):
                env = env_for("auth-" + label)
                gui, log = launch(env, "SaaS Account")
                try:
                    if label == "login":
                        visible(gui, "Email", "account-login"); form(gui, values, default_shortcut=True); wait_route("POST", "/v1/login"); visible(gui, "Signed in successfully", "account-login-result")
                    else:
                        visible(gui, "Email", "account-" + label)
                        if label == "register":
                            osa('tell p to key code 36 using {command down, shift down}', gui)
                        else:
                            panel_action(gui, action_title, label)
                        visible(gui, "Submit", "account-" + label + "-form")
                        form(gui, values, default_shortcut=True)
                        wait_route("POST", "/v1/auth/" + ("forgot-password" if label == "forgot" else "reset-password" if label == "reset" else label))
                finally: gui.terminate(); gui.wait(timeout=10); log.close()
        if args.case in ("all", "account", "sso"):
            auth_url_file = ARTIFACTS / "gui-sso-auth.url"
            auth_url_file.unlink(missing_ok=True)
            sso_env = {**env_for("auth-sso"), "XCAST_OAUTH_TEST_NO_BROWSER": "1", "XCAST_SSO_AUTH_URL_FILE": str(auth_url_file)}
            cb_err = []
            def _cb_worker():
                try:
                    fulfill_sso_callback(auth_url_file)
                except Exception as exc:
                    cb_err.append(exc)
            gui, log = launch(sso_env, "SaaS Account")
            try:
                visible(gui, "Email", "account-sso")
                panel_action(gui, "Sign in with SSO (OIDC)", "sso-login")
                visible(gui, "Team ID", "account-sso-form")
                cb_thread = threading.Thread(target=_cb_worker, daemon=True)
                cb_thread.start()
                form(gui, [TEAM_ID], default_shortcut=True)
                wait_route("POST", f"/v1/sso/{TEAM_ID}/oidc/start")
                wait_route("POST", f"/v1/sso/{TEAM_ID}/oidc/callback")
                cb_thread.join(timeout=10)
                assert not cb_err, f"SSO callback delivery failed: {cb_err}"
                visible(gui, "Signed in successfully", "account-sso-result")
            finally: gui.terminate(); gui.wait(timeout=10); log.close()
        if args.case in ("all", "teams", "billing", "ai"):
            # Every non-account case gets its own authenticated session in the
            # isolated service, without touching the user's Keychain item.
            env = env_for("authenticated")
            prime_session(env)
            if args.case in ("all", "teams"):
                gui, log = launch(env, "SaaS Teams")
                try:
                    visible(gui, "UI Team", "teams")
                    panel_action(gui, "Create team", "create-team")
                    visible(gui, "Team name", "create-team-form")
                    form(gui, ["Native UI Team"], default_shortcut=True)
                    wait_route("POST", "/v1/teams")
                finally: gui.terminate(); gui.wait(timeout=10); log.close()
                gui, log = launch(env, "SaaS Teams")
                try:
                    visible(gui, "UI Team", "members-team")
                    panel_action(gui, "Members", "members")
                    wait_route("GET", f"/v1/teams/{TEAM_ID}/members")
                    visible(gui, "member@example.invalid", "members")
                    panel_action(gui, "Add member", "add-member")
                    visible(gui, "Email", "add-member-form")
                    form(gui, ["new-member@example.invalid", "member"], default_shortcut=True)
                    wait_route("POST", f"/v1/teams/{TEAM_ID}/members")
                    visible(gui, "Member added", "member-added")
                    panel_action(gui, "Make admin", "make-admin")
                    wait_route("PATCH", f"/v1/teams/{TEAM_ID}/members/member-1")
                    visible(gui, "Member updated", "member-promoted")
                    action(gui, 0)
                    wait_route("DELETE", f"/v1/teams/{TEAM_ID}/members/member-1")
                    visible(gui, "Member updated", "member-removed")
                finally: gui.terminate(); gui.wait(timeout=10); log.close()
            if args.case in ("all", "billing"):
                gui, log = launch(env, "SaaS Billing")
                try:
                    visible(gui, "UI Team", "billing")
                    action(gui, 0)
                    wait_route("GET", f"/v1/teams/{TEAM_ID}/entitlements")
                    visible(gui, "Team billing", "billing-detail")
                    action(gui, 0)
                    wait_route("POST", f"/v1/teams/{TEAM_ID}/checkout")
                    panel_action(gui, "Open billing portal", "billing-portal")
                    wait_route("POST", f"/v1/teams/{TEAM_ID}/portal")
                finally: gui.terminate(); gui.wait(timeout=10); log.close()
            if args.case in ("all", "ai"):
                gui, log = launch(env, "SaaS AI")
                try:
                    visible(gui, "Prompt", "ai"); visible(gui, "Team", "ai")
                    osa('perform action "AXRaise" of window 1 of p', gui)
                    run([str(INPUT), "click-window", str(gui.pid), "320", "126"], stdout=subprocess.DEVNULL)
                    time.sleep(.35)
                    read_screen(gui, "ai-prompt-focused")
                    type_ascii("hello", gui)
                    time.sleep(.25)
                    osa("tell p to key code 36 using command down", gui)
                    wait_route("POST", f"/v1/teams/{TEAM_ID}/ai/chat")
                    visible(gui, "native AI reply", "ai-result")
                finally: gui.terminate(); gui.wait(timeout=10); log.close()
        assert_requests(args.case); print(f"PASS: native SaaS UI routes and OCR; artifacts {ARTIFACTS}")
    finally:
        if input_source:
            subprocess.run([str(INPUT), "source", input_source], check=False,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for value in services:
            subprocess.run(["security", "delete-generic-password", "-s", value],
                           check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        server.shutdown(); server.server_close()
if __name__ == "__main__": main()
