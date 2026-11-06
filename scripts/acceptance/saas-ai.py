#!/usr/bin/env python3
"""Isolated SaaS AI acceptance: PostgreSQL -> XCast -> mock streaming provider.

This is intentionally opt-in because it launches the real macOS bundle. It uses
an ephemeral Docker PostgreSQL container and restores the SaaS Keychain item.
Run after ``scripts/bundle-macos.sh`` with ``XCAST_REAL_WINDOW=1``.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib, json, os, re, shutil, signal, subprocess, tempfile, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BUNDLE = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-saas-ai-", dir="/tmp"))
EXTENSION = ARTIFACTS / "extension"
EXTENSION.mkdir(); (EXTENSION / "dist").mkdir()
DB_NAME = "xcast_acceptance"
EMAIL = "saas-ai-acceptance@example.invalid"
TEAM = "11111111-1111-4111-8111-111111111111"
KEYCHAIN_SERVICE = f"dev.xcast.xcast.saas.acceptance.{ARTIFACTS.name}"
TOKEN = None
PASSWORD = "acceptance-password-123"
provider = None; server = None; docker_id = None; gui = None; extension_proc = None

class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_POST(self):
        if self.path != "/chat": self.send_error(404); return
        length = int(self.headers.get("Content-Length", "0")); body = self.rfile.read(length)
        ARTIFACTS.joinpath("provider-request.json").write_bytes(body)
        self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.end_headers()
        for chunk in ("SAAS ", "STREAM"):
            payload = {"choices": [{"delta": {"content": chunk}}]}
            self.wfile.write(f"data: {json.dumps(payload)}\n\n".encode()); self.wfile.flush()
        self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()

def run(cmd, **kw):
    return subprocess.run(cmd, check=True, text=True, **kw)

def psql(sql):
    run(["docker", "exec", docker_id, "psql", "-U", "postgres", "-d", DB_NAME, "-v", "ON_ERROR_STOP=1", "-c", sql], stdout=subprocess.PIPE)

def wait_http(url, seconds=30):
    import urllib.request
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            urllib.request.urlopen(url, timeout=1); return
        except Exception: time.sleep(.25)
    raise RuntimeError(f"timeout waiting for {url}")

def osa(lines):
    subprocess.run(["osascript", "-e", 'tell application "System Events"\n' + "\n".join(lines) + "\nend tell"], check=True)

def main():
    global provider, server, docker_id, TOKEN, gui
    headless = os.environ.get("XCAST_HEADLESS") == "1"
    if not headless and os.environ.get("XCAST_REAL_WINDOW") != "1":
        raise SystemExit("set XCAST_HEADLESS=1 or XCAST_REAL_WINDOW=1 to run the acceptance")
    if not BUNDLE.exists() or shutil.which("docker") is None:
        raise SystemExit("bundle and Docker are required")
    try:
        provider = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        postgres_image = os.environ.get("XCAST_POSTGRES_IMAGE", "postgres:17-alpine")
        docker_id = subprocess.check_output(["docker", "run", "-d", "-P", "-e", "POSTGRES_PASSWORD=postgres", postgres_image], text=True).strip()
        port = subprocess.check_output(["docker", "port", docker_id, "5432/tcp"], text=True).strip().rsplit(":", 1)[1]
        database_url = f"postgres://postgres:postgres@127.0.0.1:{port}/{DB_NAME}"
        for _ in range(120):
            ready = subprocess.run(["docker", "exec", docker_id, "pg_isready", "-U", "postgres"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0
            if ready and subprocess.run(["docker", "exec", docker_id, "psql", "-U", "postgres", "-c", "SELECT 1"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0: break
            time.sleep(.5)
        else: raise RuntimeError("postgres did not start")
        for _ in range(30):
            if subprocess.run(["docker", "exec", docker_id, "createdb", "-U", "postgres", DB_NAME], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0: break
            time.sleep(.5)
        else: raise RuntimeError("postgres did not accept createdb")
        server_env = {**os.environ, "DATABASE_URL": database_url, "XCAST_BIND": "127.0.0.1:0", "XCAST_AI_ENDPOINT": f"http://127.0.0.1:{provider.server_port}/chat", "XCAST_AI_MODEL": "acceptance-model"}
        # Create credentials through the normal SaaS login path.  A second
        # provisioned token remains available only for HTTP entitlement probes.
        run(["cargo", "run", "-q", "-p", "xcast-server", "--", "provision", EMAIL], env=server_env, stdout=subprocess.PIPE)
        run(["cargo", "run", "-q", "-p", "xcast-server", "--", "set-password", EMAIL, "--password-stdin"], env=server_env, input=f"{PASSWORD}\n{PASSWORD}\n", stdout=subprocess.PIPE)
        token_out = subprocess.check_output(["cargo", "run", "-q", "-p", "xcast-server", "--", "provision", EMAIL], env=server_env, text=True)
        TOKEN = re.search(r"Token \(shown once\): ([A-Za-z0-9]+)", token_out).group(1)
        account = subprocess.check_output(["docker", "exec", docker_id, "psql", "-U", "postgres", "-d", DB_NAME, "-At", "-c", f"SELECT id FROM accounts WHERE email='{EMAIL}'"], text=True).strip()
        psql(f"INSERT INTO teams(id,name) VALUES('{TEAM}','acceptance') ON CONFLICT DO NOTHING; INSERT INTO team_members(team_id,account_id,role) VALUES('{TEAM}','{account}','owner') ON CONFLICT DO NOTHING; INSERT INTO team_billing(team_id,plan,status) VALUES('{TEAM}','pro','active') ON CONFLICT DO NOTHING;")
        # The worker deliberately reads only its normal Keychain session item.
        EXTENSION.joinpath("package.json").write_text(json.dumps({"name":"saas-ai-acceptance","type":"module","commands":[{"name":"run","title":"SaaS AI Acceptance","mode":"no-view"}]}))
        EXTENSION.joinpath("dist/run.js").write_text('''import {AI,LocalStorage} from "@raycast/api"; export default async function Command(){await LocalStorage.setItem("started",true); try{const request=AI.ask("acceptance prompt"); const chunks=[]; request.on("data", chunk=>chunks.push(chunk)); const data=await request; await LocalStorage.setItem("result",JSON.stringify({data,chunks,loading:false}));}catch(error){await LocalStorage.setItem("result",JSON.stringify({error:String(error?.message??error),loading:false})); throw error;}}''')
        env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"), "XCAST_TEAM_ID": TEAM, "XCAST_SYNC_URL": "http://127.0.0.1:8787", "XCAST_SAAS_KEYCHAIN_SERVICE": KEYCHAIN_SERVICE, "XCAST_AI_AVAILABLE": "1"}
        # XCAST_BIND=0 is not discoverable; use a fixed private port for the child.
        server_env["XCAST_BIND"] = "127.0.0.1:18787"
        server_log = open(ARTIFACTS / "server.log", "w")
        server_proc = subprocess.Popen(["cargo", "run", "-q", "-p", "xcast-server"], env=server_env, stdout=server_log, stderr=subprocess.STDOUT)
        wait_http("http://127.0.0.1:18787/health")
        env["XCAST_SYNC_URL"] = "http://127.0.0.1:18787"; run([str(BUNDLE), "extension-add", str(EXTENSION)], env=env)
        login_env = {**env, "XCAST_SYNC_URL": "http://127.0.0.1:18787"}
        subprocess.run([str(BUNDLE), "login", EMAIL], input=f"{PASSWORD}\n", text=True, env=login_env, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if headless:
            # View commands are intentionally long-lived: the host keeps the
            # worker available for navigation/actions.  Drive the real worker
            # asynchronously and stop it after the observable SDK side effect
            # has landed, instead of waiting for a process that has no natural
            # EOF in headless mode.
            extension_log = open(ARTIFACTS / "extension-run.log", "w")
            extension_proc = subprocess.Popen([str(BUNDLE), "extension-run", str(EXTENSION), "run"], env=env,
                                              stdout=extension_log, stderr=subprocess.STDOUT)
        else:
            gui = subprocess.Popen([str(BUNDLE)], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            time.sleep(2); osa([f"set p to first application process whose unix id is {gui.pid}", "set frontmost of p to true", 'keystroke "a" using {command down}', 'keystroke "SaaS AI Acceptance"']); time.sleep(.3); osa(['key code 36'])
        # Rust canonicalizes the extension path before deriving its storage ID
        # (/tmp is /private/tmp on macOS).
        result = ARTIFACTS / "data" / "extensions" / hashlib.sha256(str(EXTENSION.resolve()).encode()).hexdigest() / "storage.json"
        deadline = time.time() + 20
        while time.time() < deadline:
            if result.exists() and "SAAS STREAM" in result.read_text(): break
            if extension_proc is not None and extension_proc.poll() not in (None, 0) and not result.exists():
                log = (ARTIFACTS / "extension-run.log").read_text(errors="replace")
                raise AssertionError(f"extension-run exited before AI result (code {extension_proc.returncode}): {log}")
            time.sleep(.2)
        else: raise AssertionError("sandbox AI result missing")
        if extension_proc is not None:
            extension_proc.wait(timeout=5)
            if extension_proc.returncode != 0:
                raise AssertionError(f"extension-run failed ({extension_proc.returncode}): {(ARTIFACTS / 'extension-run.log').read_text(errors='replace')}")
        stored = json.loads(json.loads(result.read_text())["result"])
        assert stored["data"] == "SAAS STREAM"
        assert stored["chunks"] == ["SAAS ", "STREAM"]
        import urllib.error, urllib.request
        auth_req = urllib.request.Request(f"http://127.0.0.1:18787/v1/teams/{TEAM}/entitlements", headers={"Authorization": f"Bearer {TOKEN}"})
        entitlements = json.loads(urllib.request.urlopen(auth_req).read())
        assert entitlements["usage"]["aiRequests"] == 1
        try:
            urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:18787/v1/teams/{TEAM}/entitlements", headers={"Authorization": "Bearer invalid"}))
            raise AssertionError("invalid bearer unexpectedly authorized")
        except urllib.error.HTTPError as error:
            assert error.code == 401
        psql(f"UPDATE team_billing SET plan='free' WHERE team_id='{TEAM}'")
        ai_url = f"http://127.0.0.1:18787/v1/teams/{TEAM}/ai/chat"
        for _ in range(19):
            request = urllib.request.Request(ai_url, data=b'{"messages":[{"role":"user","content":"quota"}]}', headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
            urllib.request.urlopen(request).read()
        request = urllib.request.Request(ai_url, data=b'{"messages":[{"role":"user","content":"quota"}]}', headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
        try:
            urllib.request.urlopen(request)
            raise AssertionError("free-plan quota unexpectedly allowed request 21")
        except urllib.error.HTTPError as error:
            assert error.code == 402
        print(f"PASS SaaS server/provider/worker streaming acceptance; artifacts: {ARTIFACTS}")
    finally:
        if extension_proc and extension_proc.poll() is None:
            extension_proc.terminate()
            try: extension_proc.wait(timeout=5)
            except subprocess.TimeoutExpired: extension_proc.kill(); extension_proc.wait(timeout=5)
        if gui: gui.terminate(); gui.wait(timeout=10)
        if 'server_proc' in locals(): server_proc.terminate(); server_proc.wait(timeout=10)
        if 'server_log' in locals(): server_log.close()
        if provider: provider.shutdown(); provider.server_close()
        if docker_id: subprocess.run(["docker", "rm", "-f", docker_id], stdout=subprocess.DEVNULL)
        subprocess.run(["security", "delete-generic-password", "-s", KEYCHAIN_SERVICE, "-a", "session"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

if __name__ == "__main__": main()
