#!/usr/bin/env python3
"""End-to-end SaaS authentication acceptance in disposable PostgreSQL.

The script starts only an ephemeral postgres container and a local mail stub.
It never uses a configured user database.  Run after ``cargo build -p
xcast-server``.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import html
import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SERVER = ROOT / "target/debug/xcast-server"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-saas-auth-", dir="/tmp"))
DB_NAME = "xcast_acceptance"
EMAIL = "auth-acceptance@example.invalid"
PASSWORD = "correct horse battery staple"
NEW_PASSWORD = "new correct horse battery staple"
docker_id = None
mail = None
server = None
server_proc = None


class MailStub(BaseHTTPRequestHandler):
    messages = []
    fail = False

    def log_message(self, *_):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        if self.path != "/send":
            self.send_error(404)
            return
        if type(self).fail:
            self.send_error(503)
            return
        type(self).messages.append(json.loads(body))
        self.send_response(202)
        self.end_headers()


def run(command, **kwargs):
    return subprocess.run(command, check=True, text=True, **kwargs)


def wait_for(url, seconds=30):
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            urllib.request.urlopen(url, timeout=1).read()
            return
        except Exception:
            time.sleep(0.2)
    raise RuntimeError(f"timed out waiting for {url}")


def request(method, path, body=None, token=None, expected=None):
    data = None if body is None else json.dumps(body).encode()
    headers = {"Content-Type": "application/json"} if data is not None else {}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(f"http://127.0.0.1:{server_port}{path}", data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as response:
            status, raw = response.status, response.read()
    except urllib.error.HTTPError as error:
        status, raw = error.code, error.read()
    if expected is not None and status != expected:
        raise AssertionError(f"{method} {path}: expected {expected}, got {status}: {raw!r}")
    try:
        return status, json.loads(raw) if raw else None
    except json.JSONDecodeError:
        return status, raw.decode()


def psql(sql):
    return subprocess.check_output(
        ["docker", "exec", docker_id, "psql", "-U", "postgres", "-d", DB_NAME,
         "-v", "ON_ERROR_STOP=1", "-At", "-c", sql], text=True).strip()


def latest_token(kind):
    if not MailStub.messages:
        raise AssertionError("mail stub received no message")
    body = html.unescape(MailStub.messages[-1]["html"])
    pattern = r"/v1/auth/verify\?token=([^\"&<]+)" if kind == "verify" else r"/reset-password\?token=([^\"&<]+)"
    match = re.search(pattern, body)
    if not match:
        raise AssertionError(f"could not find {kind} token in mail: {body}")
    return match.group(1)


def wait_postgres():
    for _ in range(80):
        if subprocess.run(["docker", "exec", docker_id, "pg_isready", "-U", "postgres"], stdout=subprocess.DEVNULL).returncode == 0:
            return
        time.sleep(0.25)
    raise RuntimeError("postgres did not become ready")


def main():
    global docker_id, mail, server, server_proc, server_port
    if not SERVER.exists():
        raise SystemExit("build first: cargo build -p xcast-server")
    if shutil.which("docker") is None:
        raise SystemExit("Docker is required")
    server_port = int(os.environ.get("XCAST_AUTH_PORT", "18789"))
    mail = ThreadingHTTPServer(("127.0.0.1", 0), MailStub)
    threading.Thread(target=mail.serve_forever, daemon=True).start()
    try:
        docker_id = subprocess.check_output([
            "docker", "run", "-d", "-P", "-e", "POSTGRES_PASSWORD=postgres", "postgres:17-alpine"
        ], text=True).strip()
        wait_postgres()
        for _ in range(40):
            if subprocess.run(["docker", "exec", docker_id, "createdb", "-U", "postgres", DB_NAME], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
                break
            time.sleep(0.25)
        else:
            raise RuntimeError("postgres database initialization did not finish")
        db_port = subprocess.check_output(["docker", "port", docker_id, "5432/tcp"], text=True).strip().rsplit(":", 1)[1]
        env = {
            **os.environ,
            "DATABASE_URL": f"postgres://postgres:postgres@127.0.0.1:{db_port}/{DB_NAME}",
            "XCAST_BIND": f"127.0.0.1:{server_port}",
            "XCAST_EMAIL_ENDPOINT": f"http://127.0.0.1:{mail.server_port}/send",
            "XCAST_EMAIL_API_KEY": "acceptance-key",
            "XCAST_EMAIL_FROM": "noreply@example.invalid",
            "XCAST_PUBLIC_URL": f"http://127.0.0.1:{server_port}",
        }
        log = ARTIFACTS / "server.log"
        server_proc = subprocess.Popen([str(SERVER)], env=env, stdout=log.open("w"), stderr=subprocess.STDOUT)
        wait_for(f"http://127.0.0.1:{server_port}/health")

        request("POST", "/v1/auth/register", {"email": EMAIL, "password": PASSWORD}, expected=202)
        verify = latest_token("verify")
        request("GET", f"/v1/auth/verify?token={urllib.parse.quote(verify)}", expected=200)
        request("GET", f"/v1/auth/verify?token={urllib.parse.quote(verify)}", expected=400)
        request("POST", "/v1/auth/register", {"email": EMAIL, "password": PASSWORD}, expected=202)
        status, login = request("POST", "/v1/login", {"email": EMAIL, "password": PASSWORD}, expected=200)
        token = login["token"]
        _, team = request("POST", "/v1/teams", {"name": "Auth acceptance"}, token, 201)
        team_id = team["id"]
        _, teams = request("GET", "/v1/teams", token=token, expected=200)
        assert any(item["id"] == team_id for item in teams)

        request("POST", "/v1/auth/forgot-password", {"email": EMAIL}, expected=202)
        reset = latest_token("reset")
        request("POST", "/v1/auth/forgot-password", {"email": EMAIL}, expected=202)
        replacement = latest_token("reset")
        request("POST", "/v1/auth/reset-password", {"token": reset, "password": NEW_PASSWORD}, expected=400)
        request("POST", "/v1/auth/reset-password", {"token": replacement, "password": NEW_PASSWORD}, expected=200)
        request("GET", "/v1/teams", token=token, expected=401)
        _, login = request("POST", "/v1/login", {"email": EMAIL, "password": NEW_PASSWORD}, expected=200)
        new_token = login["token"]
        request("GET", "/v1/teams", token=new_token, expected=200)
        request("POST", "/v1/auth/reset-password", {"token": replacement, "password": PASSWORD}, expected=400)
        request("POST", "/v1/auth/forgot-password", {"email": "unknown@example.invalid"}, expected=202)

        pending = "pending-acceptance@example.invalid"
        request("POST", "/v1/auth/register", {"email": pending, "password": PASSWORD}, expected=202)
        pending_first = latest_token("verify")
        request("POST", "/v1/auth/register", {"email": pending, "password": PASSWORD}, expected=202)
        pending_second = latest_token("verify")
        request("GET", f"/v1/auth/verify?token={pending_first}", expected=400)
        request("GET", f"/v1/auth/verify?token={pending_second}", expected=200)

        failed = "mail-failure@example.invalid"
        MailStub.fail = True
        request("POST", "/v1/auth/register", {"email": failed, "password": PASSWORD}, expected=502)
        assert psql(f"SELECT count(*) FROM accounts WHERE email='{failed}'") == "0"
        MailStub.fail = False
        request("POST", "/v1/auth/register", {"email": failed, "password": PASSWORD}, expected=202)
        failed_verify = latest_token("verify")
        request("GET", f"/v1/auth/verify?token={failed_verify}", expected=200)

        concurrent_email = "concurrent-acceptance@example.invalid"
        request("POST", "/v1/auth/register", {"email": concurrent_email, "password": PASSWORD}, expected=202)
        concurrent_verify = latest_token("verify")
        request("GET", f"/v1/auth/verify?token={concurrent_verify}", expected=200)
        request("POST", "/v1/auth/forgot-password", {"email": concurrent_email}, expected=202)
        concurrent_reset = latest_token("reset")
        results = []
        def consume():
            results.append(request("POST", "/v1/auth/reset-password", {"token": concurrent_reset, "password": NEW_PASSWORD})[0])
        workers = [threading.Thread(target=consume) for _ in range(2)]
        for worker in workers: worker.start()
        for worker in workers: worker.join()
        assert sorted(results) == [200, 400], results

        request("POST", "/v1/auth/forgot-password", {"email": concurrent_email}, expected=202)
        expired = latest_token("reset")
        digest = __import__("hashlib").sha256(expired.encode()).hexdigest()
        assert psql(f"UPDATE email_tokens SET expires_at=now()-interval '1 second' WHERE token_hash='{digest}'") == "UPDATE 1"
        request("POST", "/v1/auth/reset-password", {"token": expired, "password": PASSWORD}, expected=400)
        print(f"PASS: auth e2e (artifacts: {ARTIFACTS})")
        print("PASS: concurrent single-use and expiry")
    finally:
        if server_proc:
            server_proc.terminate(); server_proc.wait(timeout=10)
        if mail:
            mail.shutdown(); mail.server_close()
        if docker_id:
            subprocess.run(["docker", "rm", "-f", docker_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
