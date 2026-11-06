#!/usr/bin/env python3
"""Isolated macOS OAuth acceptance with a local PKCE provider (no real credentials).

Build scripts/bundle-macos.sh first. Uses existing Accessibility/screen grants.
Native callbacks use a PID-targeted Apple event; browser consent and a deployed
HTTPS relay/CIMD document are not covered. Restores input source and removes
only the fixture's Keychain records. Artifacts remain in /tmp/xcast-oauth-window-*.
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
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-oauth-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
FIXTURE = ARTIFACTS / "input-fixture"
CALLBACK = ARTIFACTS / "oauth-callback"
for source, output in [("text-expansion-fixture.swift", FIXTURE), ("oauth-callback.swift", CALLBACK)]:
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
subprocess.run([str(CALLBACK), "--check"], check=True)
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
methods = ["App", "AppURI", "Web", "Loopback", "ClientIdMetadataDocument"]
grants, exchanges, revocations = {}, [], []
gui = None
log = (ARTIFACTS / "launcher.log").open("w")


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        query = parse_qs(urlsplit(self.path).query)
        assert all(len(value) == 1 for value in query.values())
        request = {key: value[0] for key, value in query.items()}
        assert request["response_type"] == "code"
        assert request["code_challenge_method"] == "S256"
        code = "fixture-" + request["state"]
        grants[code] = request
        denied = request.get("deny") == "yes"
        result = {"state": request["state"], **({"error": "access_denied"} if denied else {"code": code})}
        self.send_response(302)
        self.send_header("Location", request["redirect_uri"] + ("&" if "?" in request["redirect_uri"] else "?") + urlencode(result))
        self.end_headers()

    def do_POST(self):
        form = {key: values[0] for key, values in parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode()).items()}
        if self.path == "/revoke":
            assert form["token"] == "fixture-refresh"
            assert form["token_type_hint"] == "refresh_token"
            revocations.append(form)
            response = {}
        else:
            request = grants.pop(form["code"])
            assert form["grant_type"] == "authorization_code"
            assert form["redirect_uri"] == request["redirect_uri"]
            assert form["client_id"] == request["client_id"]
            challenge = base64.urlsafe_b64encode(hashlib.sha256(form["code_verifier"].encode()).digest()).decode().rstrip("=")
            assert challenge == request["code_challenge"]
            exchanges.append(form)
            response = {"access_token": "fixture-access", "refresh_token": "fixture-refresh", "expires_in": 3600, "scope": "read"}
        body = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
endpoint = f"http://127.0.0.1:{server.server_port}"
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"), "XCAST_OAUTH_TEST_NO_BROWSER": "1",
       "XCAST_OAUTH_WEB_REDIRECT": "https://auth.xcast.example/redirect?packageName=oauth-acceptance",
       "XCAST_OAUTH_CLIENT_METADATA_URL": "https://auth.xcast.example/client.json"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
EXTENSION.joinpath("package.json").write_text(json.dumps({"name": "oauth-acceptance", "type": "module", "commands": [
    {"name": method, "title": f"OAuth Acceptance {method}", "mode": "view"} for method in methods]}))
for method in methods:
    EXTENSION.joinpath(f"dist/{method}.js").write_text('''
import React from "react";
import {Action, ActionPanel, List, LocalStorage, OAuth, closeMainWindow, PopToRootType} from "@raycast/api";
const method = METHOD;
const endpoint = ENDPOINT;
const client = new OAuth.PKCEClient({providerName:"OAuth Acceptance", providerId:method,
  redirectMethod:OAuth.RedirectMethod[method], revocationEndpoint:endpoint+"/revoke"});
export default function Command() {
  const [phase, setPhase] = React.useState("CHECKING");
  const save = async value => { await LocalStorage.setItem("phase", value); setPhase(value); };
  React.useEffect(() => { void client.getTokens().then(async token => {
    const other = new OAuth.PKCEClient({providerName:"OAuth Acceptance", providerId:"unused", redirectMethod:OAuth.RedirectMethod.App});
    if (await other.getTokens()) throw new Error("providerId isolation failed");
    await save(token?.accessToken ? "RESTORED" : "SIGNED OUT");
  }).catch(error => save("ERROR "+error.message)); }, []);
  async function signIn(denied=false) {
    try {
      await save("AUTHORIZING");
      const request = await client.authorizationRequest({endpoint:endpoint+"/authorize", scope:"read",
        ...(method === "ClientIdMetadataDocument" ? {} : {clientId:"xcast-test-client"}),
        extraParameters: denied ? {deny:"yes"} : {}});
      await LocalStorage.setItem("request", request.toURL());
      if (method !== "Loopback") await closeMainWindow({popToRootType:PopToRootType.Suspended});
      const {authorizationCode} = await client.authorize(request);
      await client.setTokens(await client.exchangeCode({endpoint:endpoint+"/token", authorizationCode}));
      const tokens = await client.getTokens();
      if (tokens.accessToken !== "fixture-access" || tokens.isExpired() || !(tokens.updatedAt instanceof Date)) throw new Error("invalid stored tokens");
      await save("AUTHORIZED");
    } catch(error) { await save("ERROR "+error.message); }
  }
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title:"Sign In", onAction:()=>signIn()}),
    React.createElement(Action, {title:"Sign Out", shortcut:{modifiers:["cmd"],key:"d"}, onAction:async()=>{await client.removeTokens();await save("SIGNED OUT");}}),
    React.createElement(Action, {title:"Deny Authorization", shortcut:{modifiers:["cmd"],key:"e"}, onAction:()=>signIn(true)}));
  return React.createElement(List, null, React.createElement(List.Item, {title:method+" "+phase, actions}));
}
'''.replace("METHOD", json.dumps(method)).replace("ENDPOINT", json.dumps(endpoint)))


def snapshot(key="phase"):
    try:
        return json.loads(STORAGE.read_text()).get(key)
    except (FileNotFoundError, json.JSONDecodeError):
        return None


def wait_for(predicate, label, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}; phase={snapshot()}")


def key(code, command=False):
    subprocess.run([str(CALLBACK), "--activate", str(gui.pid)], check=True)
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "300", "40"], check=True)
    time.sleep(.3)
    # System Events produces the same key event path as normal AppKit input;
    # CGEvent.postToPid can leave GPUI's Return action untriggered.
    script = f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
tell targetProcess to key code {code}{" using {command down}" if command else ""}
end tell'''
    subprocess.run(["osascript", "-e", script], check=True, stdout=subprocess.DEVNULL)
    time.sleep(.3)


def capture(label, expected):
    path = ARTIFACTS / f"{label}.png"
    subprocess.run([str(CALLBACK), "--activate", str(gui.pid)], check=True)

    def visible():
        window = subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True, text=True)
        if window.returncode:
            return False
        subprocess.run(["screencapture", "-x", "-l", window.stdout.strip(), str(path)], check=True)
        text = subprocess.check_output([str(CALLBACK), "--read", str(path)], text=True)
        return expected in text

    wait_for(visible, f"{label} visible text {expected}")
    print(f"PASS: {label}", flush=True)


def launch(method, phase="SIGNED OUT"):
    global gui
    # The preceding process may have left this same phase in LocalStorage.
    # Require a fresh initialization before sending keys to the new window.
    if STORAGE.exists():
        values = json.loads(STORAGE.read_text())
        values.pop("phase", None)
        STORAGE.write_text(json.dumps(values))
    gui = subprocess.Popen([str(BINARY)], env={**ENV, "XCAST_DEV_LAUNCH": f"OAuth Acceptance {method}"}, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: (ARTIFACTS / "data/oauth.sock").exists() and snapshot() == phase, "extension initial state")
    capture(f"{method}-initial", f"{method} {phase}")


def stop():
    global gui
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
        gui = None


def forward(url, accepted):
    result = subprocess.run([str(BINARY), "oauth-callback", url], env=ENV, capture_output=True, text=True)
    assert (result.returncode == 0) == accepted, result.stderr


def authorize(method, denied=False):
    previous = snapshot("request")
    key(14 if denied else 36, denied)
    wait_for(lambda: snapshot("request") and snapshot("request") != previous, "authorization request")
    request_url = snapshot("request")
    request = {key: values[0] for key, values in parse_qs(urlsplit(request_url).query).items()}
    time.sleep(.4)
    forward("xcast://oauth?state=not-a-pending-request&code=bad", False)
    if method == "App":
        forward(f"xcast://oauth?package_name=other&state={request['state']}&code=bad", False)
    connection = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=5)
    parts = urlsplit(request_url)
    connection.request("GET", parts.path + "?" + parts.query)
    response = connection.getresponse()
    assert response.status == 302
    callback = response.getheader("Location")
    connection.close()
    if method == "Web":
        assert request["redirect_uri"] == ENV["XCAST_OAUTH_WEB_REDIRECT"]
        # Simulate the configured relay forwarding the provider's result.
        callback = "xcast://oauth?" + urlsplit(callback).query
    if method == "ClientIdMetadataDocument":
        assert request["client_id"] == ENV["XCAST_OAUTH_CLIENT_METADATA_URL"]
    if method == "Loopback":
        callback_parts = urlsplit(callback)
        connection = http.client.HTTPConnection("127.0.0.1", 18443, timeout=5)
        connection.request("GET", callback_parts.path + "?" + callback_parts.query)
        assert connection.getresponse().status == 200
        connection.close()
    else:
        subprocess.run([str(CALLBACK), str(gui.pid), callback], check=True)
    expected = "ERROR OAuth provider denied authorization: access_denied" if denied else "AUTHORIZED"
    wait_for(lambda: snapshot() == expected, f"{method} result")
    forward(callback, False)
    if method != "Loopback":
        # The extension hid its window before authorization. Verify callback
        # delivery restores it before capture() explicitly activates the app.
        wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0,
            f"{method} callback restores the hidden window")
    capture(f"{method}-denied" if denied else f"{method}-authorized", "access_denied" if denied else f"{method} AUTHORIZED")


try:
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    for method in methods:
        launch(method)
        authorize(method)
        if method == "App":
            stop()
            launch(method, "RESTORED")
            capture("App-restored-after-restart", "App RESTORED")
        before = len(revocations)
        key(2, True)
        wait_for(lambda: snapshot() == "SIGNED OUT" and len(revocations) == before + 1, "local logout and provider revocation")
        expected_client = ENV["XCAST_OAUTH_CLIENT_METADATA_URL"] if method == "ClientIdMetadataDocument" else "xcast-test-client"
        assert revocations[-1]["client_id"] == expected_client
        capture(f"{method}-signed-out", f"{method} SIGNED OUT")
        if method == "App":
            before = len(exchanges)
            authorize(method, denied=True)
            assert len(exchanges) == before
        stop()
    assert len(exchanges) == len(methods)
    print(f"PASS: {len(exchanges)} exact PKCE exchanges, provider namespaces, denial/replay, persistence and revocation; artifacts {ARTIFACTS}", flush=True)
finally:
    stop()
    service = "xcast.oauth." + hashlib.sha256(str(EXTENSION).encode()).hexdigest()
    for method in methods:
        subprocess.run(["security", "delete-generic-password", "-s", service, "-a", method], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    server.shutdown()
    subprocess.run([str(FIXTURE), "source", original_source], check=False)
    log.close()
