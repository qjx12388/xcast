#!/usr/bin/env python3
"""Real-window OAuthService acceptance; local fake provider, isolated Keychain.

Build scripts/bundle-macos.sh first. Requires an unlocked desktop and existing
Accessibility/screen grants. Does not exercise real browser/provider consent.
"""
import base64
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from urllib.parse import parse_qs, urlencode, urlsplit

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-oauth-service-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
FIXTURE = ARTIFACTS / "input-fixture"
CALLBACK = ARTIFACTS / "oauth-callback"
for source, output in [("text-expansion-fixture.swift", FIXTURE), ("oauth-callback.swift", CALLBACK)]:
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
subprocess.run([str(CALLBACK), "--check"], check=True)
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
grants, exchanges, refreshes, failures = {}, [], [], []
fail_next = False
gui = None
log = (ARTIFACTS / "launcher.log").open("w")


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        request = {key: value[0] for key, value in parse_qs(urlsplit(self.path).query).items()}
        assert request["response_type"] == "code" and request["code_challenge_method"] == "S256"
        code = "fixture-" + request["state"]
        grants[code] = request
        self.send_response(302)
        self.send_header("Location", request["redirect_uri"] + "&" + urlencode({"code": code, "state": request["state"]}))
        self.end_headers()

    def do_POST(self):
        global fail_next
        try:
            raw = self.rfile.read(int(self.headers["Content-Length"])).decode()
            is_json = self.headers["Content-Type"].startswith("application/json")
            form = json.loads(raw) if is_json else {key: values[0] for key, values in parse_qs(raw).items()}
            mode = self.path.split("/")[1]
            assert is_json == (mode == "json")
            assert form["client_id"] == "xcast-service-fixture"
            status = 200
            if form["grant_type"] == "refresh_token":
                assert self.path == f"/{mode}/refresh"
                assert form["refresh_token"] == "fixture-refresh"
                assert "redirect_uri" not in form and "code_verifier" not in form
                refreshes.append(mode)
                if fail_next:
                    fail_next = False
                    status, response = 503, {"error": "temporarily_unavailable", "error_description": "PRIVATE_PROVIDER_DESCRIPTION"}
                else:
                    # Intentionally omit refresh token, id token and scope.
                    response = {"access_token": "fixture-refreshed", "expires_in": 3600}
            else:
                assert self.path == f"/{mode}/token"
                request = grants.pop(form["code"])
                assert form["redirect_uri"] == request["redirect_uri"]
                challenge = base64.urlsafe_b64encode(hashlib.sha256(form["code_verifier"].encode()).digest()).decode().rstrip("=")
                assert challenge == request["code_challenge"]
                exchanges.append(mode)
                response = {"access_token": "fixture-access", "refresh_token": "fixture-refresh", "id_token": "fixture-id", "expires_in": 3600, "scope": "read"}
            if mode == "json" and status == 200:
                response = {"credentials": response}
        except Exception as error:
            failures.append(str(error))
            status, response = 500, {"error": "fixture_assertion"}
        body = json.dumps(response).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
endpoint = f"http://127.0.0.1:{server.server_port}"
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"), "XCAST_OAUTH_TEST_NO_BROWSER": "1"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
modes = ["form", "json"]
EXTENSION.joinpath("package.json").write_text(json.dumps({"name": "oauth-service-acceptance", "type": "module", "commands": [
    {"name": mode, "title": f"OAuth Service {mode}", "mode": "view"} for mode in modes]}))
for mode in modes:
    EXTENSION.joinpath(f"dist/{mode}.js").write_text('''
import React from "react";
import {Action, ActionPanel, List, LocalStorage, OAuth} from "@raycast/api";
import {OAuthService, withAccessToken, getAccessToken} from "@raycast/utils";
const mode = MODE;
const endpoint = ENDPOINT;
const client = new OAuth.PKCEClient({providerName:"OAuth Service Fixture", providerId:mode, redirectMethod:OAuth.RedirectMethod.App});
const request = client.authorizationRequest.bind(client);
client.authorizationRequest = async options => {
  const value = await request(options);
  await LocalStorage.setItem("request", value.toURL());
  return value;
};
const service = new OAuthService({client, clientId:"xcast-service-fixture", scope:["read"],
  authorizeUrl:endpoint+"/authorize", tokenUrl:endpoint+"/"+mode+"/token", refreshTokenUrl:endpoint+"/"+mode+"/refresh",
  bodyEncoding:mode === "json" ? "json" : "url-encoded",
  ...(mode === "json" ? {tokenResponseParser:r=>r.credentials, tokenRefreshResponseParser:r=>r.credentials} : {}),
  onAuthorize:async params => {
    if (params.type !== "oauth" || params.idToken !== "fixture-id" || getAccessToken().token !== params.token) throw new Error("callback contract failed");
    await LocalStorage.setItem("authorized", true);
  }});
function Command() {
  const [phase, setPhase] = React.useState("READY");
  React.useEffect(()=>{void LocalStorage.setItem("phase", "READY");}, []);
  const actions = React.createElement(ActionPanel, null, React.createElement(Action, {title:"Expire Token", onAction:async()=>{
    const tokens = await client.getTokens();
    if (tokens.refreshToken !== "fixture-refresh" || tokens.idToken !== "fixture-id" || tokens.scope !== "read") throw new Error("refresh fields lost");
    await client.setTokens({...tokens, expiresIn:0});
    await LocalStorage.setItem("phase", "EXPIRED"); setPhase("EXPIRED");
  }}));
  return React.createElement(List, null, React.createElement(List.Item, {title:mode+" SERVICE "+phase+" "+getAccessToken().type, actions}));
}
export default withAccessToken(service)(Command);
'''.replace("MODE", json.dumps(mode)).replace("ENDPOINT", json.dumps(endpoint)))


def snapshot(key="phase"):
    try:
        return json.loads(STORAGE.read_text()).get(key)
    except (FileNotFoundError, json.JSONDecodeError):
        return None


def wait_for(predicate, label, seconds=20):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}; phase={snapshot()}; provider errors={failures}")


def capture(label, expected):
    path = ARTIFACTS / f"{label}.png"
    subprocess.run([str(CALLBACK), "--activate", str(gui.pid)], check=True)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
perform action "AXRaise" of window 1 of targetProcess
end tell'''], check=True, stdout=subprocess.DEVNULL)

    def visible():
        window = subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True, text=True)
        if window.returncode:
            return False
        subprocess.run(["screencapture", "-x", "-l", window.stdout.strip(), str(path)], check=True)
        result = subprocess.check_output([str(CALLBACK), "--read", str(path)], text=True)
        assert "PRIVATE_PROVIDER_DESCRIPTION" not in result
        return expected in result

    wait_for(visible, f"{label} visible text {expected}")
    print(f"PASS: {label}", flush=True)


def key():
    subprocess.run([str(CALLBACK), "--activate", str(gui.pid)], check=True)
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    time.sleep(.3)
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to key code 36
end tell'''], check=True, stdout=subprocess.DEVNULL)


def launch(mode):
    global gui
    if STORAGE.exists():
        STORAGE.write_text("{}")
    gui = subprocess.Popen([str(BINARY)], env={**ENV, "XCAST_DEV_LAUNCH": f"OAuth Service {mode}"}, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: (ARTIFACTS / "data/oauth.sock").exists(), "callback socket")
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")


def stop():
    global gui
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
        gui = None


def ready(mode, label):
    wait_for(lambda: snapshot() == "READY" and snapshot("authorized"), label)
    capture(f"{mode}-{label}", f"{mode} SERVICE READY oauth")


try:
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    for mode in modes:
        launch(mode)
        wait_for(lambda: snapshot("request"), "PKCE request")
        connection = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=5)
        parts = urlsplit(snapshot("request"))
        connection.request("GET", parts.path + "?" + parts.query)
        response = connection.getresponse()
        assert response.status == 302
        callback = response.getheader("Location")
        connection.close()
        time.sleep(.5)
        subprocess.run([str(CALLBACK), str(gui.pid), callback], check=True)
        ready(mode, "authorized")
        stop()
        launch(mode)
        ready(mode, "restored")
        assert exchanges.count(mode) == 1 and refreshes.count(mode) == 0
        key()
        wait_for(lambda: snapshot() == "EXPIRED", "first expiry")
        stop()
        launch(mode)
        ready(mode, "refreshed")
        assert refreshes.count(mode) == 1 and not snapshot("request")
        key()
        wait_for(lambda: snapshot() == "EXPIRED", "second expiry")
        stop()
        fail_next = True
        launch(mode)
        capture(f"{mode}-refresh-failure", "Authorization failed")
        assert refreshes.count(mode) == 2 and not snapshot("request") and not snapshot("authorized")
        key()
        ready(mode, "retry-recovered")
        assert refreshes.count(mode) == 3 and exchanges.count(mode) == 1 and not snapshot("request")
        stop()
    assert not failures, failures
    print(f"PASS: form/JSON PKCE, custom parsers, callback/helper, Keychain restart, refresh retention and 503 Retry; artifacts {ARTIFACTS}", flush=True)
finally:
    stop()
    service = "xcast.oauth." + hashlib.sha256(str(EXTENSION).encode()).hexdigest()
    for mode in modes:
        subprocess.run(["security", "delete-generic-password", "-s", service, "-a", mode], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    server.shutdown()
    subprocess.run([str(FIXTURE), "source", original_source], check=False)
    log.close()
