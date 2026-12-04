#!/usr/bin/env python3
"""Live PostgreSQL & cross-client OIDC SSO + E2EE sync acceptance test.

Exercises end-to-end interoperability across:
  1. xcast-server (PostgreSQL 17, verified domain + OIDC PKCE + RS256/EdDSA JWKS)
  2. Device A: target/debug/xcast-desktop (`sso-login`, CLI entries, `encryption enable/export`, `sync`)
  3. Device B: target/debug/xcast-launcher (`sso-login`, `encryption import/status`, `sync`)

Modes:
  --database-url URL   Use an existing PostgreSQL database instead of Docker.
  (default)            Start a disposable `postgres:17-alpine` container via Docker.
"""
from __future__ import annotations

import argparse
import http.server
import importlib.util
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "target/debug/xcast-desktop"
LAUNCHER = ROOT / "target/debug/xcast-launcher"
R12_SCRIPT = Path(__file__).resolve().with_name("r9-r10-r12-server-live.py")

PLAINTEXT_MARKERS = [
    "secret-marker-link-A",
    "deploy-secret-marker-snippet-A",
    "confidential-marker-note-A",
    "secret-marker-link-B",
    "device-b-marker-note-B",
    "ios-interop-marker-body",
    "offline-after-rotate-marker-B",
]


def load_r12_helpers():
    spec = importlib.util.spec_from_file_location("xcast_r12_live", R12_SCRIPT)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"failed to load helpers from {R12_SCRIPT}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def run_cli(
    cmd: list[str],
    env: dict[str, str],
    *,
    input_text: str | None = None,
    timeout: float = 30.0,
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        cmd,
        env=env,
        input=input_text,
        text=True,
        capture_output=True,
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise AssertionError(
            f"command {cmd} failed (exit {proc.returncode}):\n"
            f"--- stdout ---\n{proc.stdout}\n--- stderr ---\n{proc.stderr}"
        )
    return proc


def run_oidc_sso_cli(
    live,
    idp,
    binary: Path,
    team_id: str,
    env: dict[str, str],
    auth_url_file: Path,
    *,
    email: str,
    sub: str,
    alg: str,
) -> str:
    if auth_url_file.exists():
        auth_url_file.unlink()
    proc = subprocess.Popen(
        [str(binary), "sso-login", team_id],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        deadline = time.time() + 15.0
        auth_url = ""
        while time.time() < deadline:
            if proc.poll() is not None:
                stdout, stderr = proc.communicate()
                raise AssertionError(
                    f"{binary.name} sso-login exited early ({proc.returncode}):\n"
                    f"--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
                )
            if auth_url_file.exists():
                candidate = auth_url_file.read_text(encoding="utf-8").strip()
                if candidate:
                    auth_url = candidate
                    break
            time.sleep(0.05)
        if not auth_url:
            raise AssertionError(f"timed out waiting for {auth_url_file} from {binary.name}")

        parsed = urllib.parse.urlparse(auth_url)
        params = urllib.parse.parse_qs(parsed.query)
        redirect_uri = (params.get("redirect_uri") or [""])[0]
        state = (params.get("state") or [""])[0]
        assert redirect_uri == idp.redirect_uri, (
            f"{binary.name}: unexpected redirect_uri {redirect_uri!r} != {idp.redirect_uri!r}"
        )
        assert state, f"{binary.name}: missing state in {auth_url!r}"

        code = idp.issue_code(auth_url, email=email, sub=sub, alg=alg)
        cb_url = (
            f"{redirect_uri}?code={urllib.parse.quote(code)}"
            f"&state={urllib.parse.quote(state)}"
        )
        with live._DIRECT_OPENER.open(cb_url, timeout=10) as resp:
            assert resp.status == 200, f"unexpected callback HTTP status {resp.status}"
            _ = resp.read()

        stdout, stderr = proc.communicate(timeout=20)
        if proc.returncode != 0:
            raise AssertionError(
                f"{binary.name} sso-login failed (exit {proc.returncode}):\n"
                f"--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
            )
        return stdout
    except Exception:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)
        raise


def assert_postgres_e2ee(
    docker_id: str | None,
    db_url: str,
    db_name: str,
    expected_min_rows: int,
) -> None:
    sql = (
        "SELECT collection, item_id, deleted, COALESCE(payload::text, '') "
        "FROM sync_items ORDER BY revision ASC;"
    )
    if docker_id:
        out = subprocess.check_output(
            ["docker", "exec", docker_id, "psql", "-U", "postgres", "-d", db_name, "-At", "-F", "\t", "-c", sql],
            text=True,
        )
    elif shutil.which("psql"):
        out = subprocess.check_output(
            ["psql", db_url, "-At", "-F", "\t", "-c", sql],
            text=True,
        )
    else:
        return

    rows = [line for line in out.splitlines() if line.strip()]
    assert len(rows) >= expected_min_rows, f"expected >= {expected_min_rows} sync_items rows, got {len(rows)}"
    for line in rows:
        collection, item_id, deleted, payload_raw = line.split("\t", 3)
        assert item_id.startswith("enc:"), f"expected encrypted item_id in {collection}, got {item_id!r}"
        assert deleted in ("f", "false"), f"unexpected deleted row in {collection}: {line!r}"
        payload = json.loads(payload_raw)
        assert payload.get("v") == 1 and payload.get("key_id") and payload.get("nonce") and payload.get("ciphertext"), (
            f"unexpected encrypted envelope in Postgres: {payload}"
        )
    for marker in PLAINTEXT_MARKERS:
        assert marker not in out, f"plaintext marker {marker!r} leaked into Postgres sync_items!"


def run_live(database_url_arg: str | None) -> None:
    live = load_r12_helpers()
    for binary in (live.SERVER, DESKTOP, LAUNCHER):
        if not binary.exists():
            raise SystemExit(
                f"missing binary {binary}; build first with: "
                "cargo build --locked -p xcast-server -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders"
            )

    docker_id = None
    mail = None
    idp = None
    server_proc = None
    artifacts = Path(tempfile.mkdtemp(prefix="xcast-client-oidc-sync-", dir="/tmp"))
    keychain_service = f"dev.xcast.acceptance.client-oidc.{uuid.uuid4()}"
    db_name = "xcast_live_client_sync"
    server_port = int(os.environ.get("XCAST_CLIENT_LIVE_PORT", str(pick_free_port())))
    base_url = f"http://127.0.0.1:{server_port}"

    try:
        mail = live.ThreadingHTTPServer(("127.0.0.1", 0), live.MailStub)
        threading.Thread(target=mail.serve_forever, daemon=True).start()

        if database_url_arg:
            db_url = database_url_arg
        else:
            if shutil.which("docker") is None:
                raise SystemExit("docker or --database-url is required")
            pg_image = os.environ.get("XCAST_PG_IMAGE", "postgres:17-alpine")
            docker_id = subprocess.check_output(
                ["docker", "run", "-d", "-P", "-e", "POSTGRES_PASSWORD=postgres", pg_image],
                text=True,
            ).strip()
            for _ in range(80):
                if (
                    subprocess.run(
                        ["docker", "exec", docker_id, "pg_isready", "-U", "postgres"],
                        stdout=subprocess.DEVNULL,
                    ).returncode
                    == 0
                ):
                    break
                time.sleep(0.25)
            else:
                raise RuntimeError("postgres container did not become ready")
            for _ in range(40):
                if (
                    subprocess.run(
                        ["docker", "exec", docker_id, "createdb", "-U", "postgres", db_name],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    ).returncode
                    == 0
                ):
                    break
                time.sleep(0.25)
            db_port = (
                subprocess.check_output(["docker", "port", docker_id, "5432/tcp"], text=True)
                .strip()
                .rsplit(":", 1)[1]
            )
            db_url = f"postgres://postgres:postgres@127.0.0.1:{db_port}/{db_name}"

        server_env = {
            **os.environ,
            "DATABASE_URL": db_url,
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
            "XCAST_BIND": f"127.0.0.1:{server_port}",
            "XCAST_EMAIL_ENDPOINT": f"http://127.0.0.1:{mail.server_port}/send",
            "XCAST_EMAIL_API_KEY": "live-test-key",
            "XCAST_EMAIL_FROM": "noreply@example.invalid",
            "XCAST_PUBLIC_URL": base_url,
            "XCAST_TRUST_PROXY": "1",
            "XCAST_ALLOW_TOKEN_DOMAIN_VERIFY": "1",
            "XCAST_ALLOW_INSECURE_OIDC_LOOPBACK": "1",
        }
        server_log = artifacts / "server.log"
        server_proc = subprocess.Popen(
            [str(live.SERVER)],
            env=server_env,
            stdout=server_log.open("w"),
            stderr=subprocess.STDOUT,
        )
        live.wait_http(f"{base_url}/health")

        # Configure org team + verified domain + OIDC IdP
        owner_tok, _ = live.register_and_login(
            base_url,
            "owner-client-live@example.invalid",
            "correct horse battery staple",
        )
        _, team = live.http_req(
            base_url,
            "POST",
            "/v1/teams",
            {"name": "Cross-Client OIDC Org"},
            owner_tok,
            expected=201,
        )
        team_id = str(team["id"])
        _, dom = live.http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/domains",
            {"domain": "corp.example", "capture_mode": "enforce_sso"},
            owner_tok,
            expected=201,
        )
        live.http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/domains/{dom['id']}/verify",
            {"proof_token": dom["verification_token"]},
            owner_tok,
            expected=204,
        )

        oidc_client_id = "xcast-cross-client-oidc"
        oidc_client_secret = "oidc-cross-client-secret-777"
        idp = live.MockOidcIdp(artifacts, oidc_client_id, oidc_client_secret)
        port_a = pick_free_port()
        idp.redirect_uri = f"http://127.0.0.1:{port_a}/callback"
        sso_cfg_base = {
            "protocol": "oidc",
            "enforced": True,
            "default_role": "member",
            "oidc_issuer": idp.issuer,
            "oidc_client_id": oidc_client_id,
            "oidc_authorization_endpoint": f"{idp.issuer}/authorize",
            "oidc_token_endpoint": f"{idp.issuer}/token",
            "oidc_jwks_uri": f"{idp.issuer}/jwks.json",
            "oidc_redirect_uri": idp.redirect_uri,
        }
        live.http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {**sso_cfg_base, "oidc_client_secret": oidc_client_secret},
            owner_tok,
            expected=204,
        )

        # Device A: xcast-desktop (OIDC RS256 -> E2EE enable/export -> upload 3 entries)
        dir_a = artifacts / "device-a-desktop"
        dir_a.mkdir()
        auth_a = artifacts / "auth-a.url"
        env_a = {
            **os.environ,
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
            "XCAST_DATA_DIR": str(dir_a),
            "XCAST_SYNC_URL": base_url,
            "XCAST_SAAS_KEYCHAIN_SERVICE": keychain_service,
            "XCAST_OAUTH_TEST_NO_BROWSER": "1",
            "XCAST_SSO_AUTH_URL_FILE": str(auth_a),
        }
        run_oidc_sso_cli(
            live,
            idp,
            DESKTOP,
            team_id,
            env_a,
            auth_a,
            email="alice@corp.example",
            sub="sub-alice-e2ee",
            alg="RS256",
        )
        acct_a = json.loads(run_cli([str(DESKTOP), "account"], env_a).stdout)
        assert acct_a["email"] == "alice@corp.example", f"unexpected Device A account: {acct_a}"

        run_cli(
            [str(DESKTOP), "add-link", "Acme Portal", "https://portal.corp.example/secret-marker-link-A"],
            env_a,
        )
        run_cli(
            [str(DESKTOP), "add-snippet", "Deploy Sig", "deploy-secret-marker-snippet-A"],
            env_a,
        )
        run_cli(
            [str(DESKTOP), "add-note", "Runbook Alpha", "confidential-marker-note-A"],
            env_a,
        )

        run_cli([str(DESKTOP), "encryption", "enable"], env_a)
        recovery_key = run_cli([str(DESKTOP), "encryption", "export"], env_a).stdout.strip()
        assert recovery_key, "expected non-empty recovery key from xcast-desktop encryption export"
        run_cli([str(DESKTOP), "sync"], env_a)

        assert_postgres_e2ee(docker_id, db_url, db_name, expected_min_rows=3)

        # Device B: xcast-launcher (OIDC EdDSA -> import recovery key -> download 3 entries)
        port_b = pick_free_port()
        idp.redirect_uri = f"http://127.0.0.1:{port_b}/callback"
        live.http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {**sso_cfg_base, "oidc_redirect_uri": idp.redirect_uri},
            owner_tok,
            expected=204,
        )
        dir_b = artifacts / "device-b-launcher"
        dir_b.mkdir()
        auth_b = artifacts / "auth-b.url"
        env_b = {
            **os.environ,
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
            "XCAST_DATA_DIR": str(dir_b),
            "XCAST_SYNC_URL": base_url,
            "XCAST_OAUTH_TEST_NO_BROWSER": "1",
            "XCAST_SSO_AUTH_URL_FILE": str(auth_b),
        }
        sso_b_out = run_oidc_sso_cli(
            live,
            idp,
            LAUNCHER,
            team_id,
            env_b,
            auth_b,
            email="alice@corp.example",
            sub="sub-alice-e2ee",
            alg="EdDSA",
        )
        assert "Logged in via SSO" in sso_b_out, f"unexpected Device B SSO output: {sso_b_out!r}"

        run_cli([str(LAUNCHER), "encryption", "import"], env_b, input_text=f"{recovery_key}\n")
        enc_status = run_cli([str(LAUNCHER), "encryption", "status"], env_b).stdout
        assert "Private sync encryption: enabled" in enc_status and "Recovery key verified: true" in enc_status, (
            f"unexpected Device B encryption status:\n{enc_status}"
        )

        sync_b_down = run_cli([str(LAUNCHER), "sync"], env_b).stdout
        assert "Sync complete" in sync_b_down, f"unexpected Device B sync output:\n{sync_b_down}"

        db_b = dir_b / "xcast.sqlite"
        with sqlite3.connect(db_b) as conn:
            rows_b = {
                title: (kind, target)
                for kind, title, target in conn.execute(
                    "SELECT kind, title, target FROM entries"
                ).fetchall()
            }
        assert rows_b.get("Acme Portal") == ("quicklink", "https://portal.corp.example/secret-marker-link-A"), (
            f"Device B missing synced quicklink: {rows_b}"
        )
        assert rows_b.get("Deploy Sig") == ("snippet", "deploy-secret-marker-snippet-A"), (
            f"Device B missing synced snippet: {rows_b}"
        )
        assert rows_b.get("Runbook Alpha") == ("note", "confidential-marker-note-A"), (
            f"Device B missing synced note: {rows_b}"
        )

        # Bidirectional sync: seed Quicklink + Note on Device B -> upload -> download on Device A
        note_b_id = f"note:{uuid.uuid4()}"
        with sqlite3.connect(db_b) as conn:
            for eid, kind, title, subtitle, target in [
                ("link:Beta Link", "quicklink", "Beta Link", "https://beta.corp.example/secret-marker-link-B", "https://beta.corp.example/secret-marker-link-B"),
                (note_b_id, "note", "Field Note Beta", "device-b-marker-note-B", "device-b-marker-note-B"),
            ]:
                conn.execute(
                    "INSERT INTO entries (id, kind, title, subtitle, target, updated_at) VALUES (?, ?, ?, ?, ?, unixepoch())",
                    (eid, kind, title, subtitle, target),
                )
                conn.execute(
                    "INSERT INTO sync_items (id, kind, pending, deleted, local_version) VALUES (?, ?, 1, 0, 1)",
                    (eid, kind),
                )
            conn.commit()

        sync_b_up = run_cli([str(LAUNCHER), "sync"], env_b).stdout
        assert "uploaded=2" in sync_b_up, f"expected uploaded=2 from Device B sync, got:\n{sync_b_up}"
        assert_postgres_e2ee(docker_id, db_url, db_name, expected_min_rows=5)

        run_cli([str(DESKTOP), "sync"], env_a)
        list_a = json.loads(run_cli([str(DESKTOP), "list"], env_a).stdout)
        by_title_a = {item["title"]: (item["kind"], item["target"]) for item in list_a}
        assert by_title_a.get("Beta Link") == ("quicklink", "https://beta.corp.example/secret-marker-link-B"), (
            f"Device A missing Device B quicklink: {by_title_a}"
        )
        assert by_title_a.get("Field Note Beta") == ("note", "device-b-marker-note-B"), (
            f"Device A missing Device B note: {by_title_a}"
        )

        # Live iOS XCastSyncClient (OIDC PKCE + E2EE) + MCP + AI interop against PG17 server.
        if sys.platform == "darwin" and shutil.which("swift"):
            class IosToolStub(http.server.BaseHTTPRequestHandler):
                def log_message(self, *_):
                    pass

                def do_GET(self):
                    parsed = urllib.parse.urlparse(self.path)
                    if parsed.path == "/authorize":
                        full_auth_url = f"{idp.issuer}/authorize?{parsed.query}"
                        code = idp.issue_code(
                            full_auth_url,
                            email="alice@corp.example",
                            sub="sub-alice-e2ee",
                            alg="RS256",
                        )
                        state = (urllib.parse.parse_qs(parsed.query).get("state") or [""])[0]
                        loc = f"xcast://oauth?code={urllib.parse.quote(code)}&state={urllib.parse.quote(state)}"
                        self.send_response(302)
                        self.send_header("Location", loc)
                        self.send_header("Content-Length", "0")
                        self.end_headers()
                        return
                    self.send_response(404)
                    self.end_headers()

                def do_POST(self):
                    n = int(self.headers.get("Content-Length", "0"))
                    req_obj = json.loads(self.rfile.read(n) or b"{}")
                    if self.path == "/mcp":
                        resp = {
                            "jsonrpc": "2.0",
                            "id": req_obj.get("id", 1),
                            "result": {"tools": [{"name": "live_ping", "description": "Live PG17 fixture MCP"}]},
                        }
                    elif self.path == "/v1/chat/completions":
                        resp = {"choices": [{"message": {"content": "live-ios-byok-pong"}}]}
                    else:
                        self.send_response(404)
                        self.end_headers()
                        return
                    raw = json.dumps(resp).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(raw)))
                    self.end_headers()
                    self.wfile.write(raw)

            ios_stub = http.server.ThreadingHTTPServer(("127.0.0.1", 0), IosToolStub)
            threading.Thread(target=ios_stub.serve_forever, daemon=True).start()
            try:
                idp.redirect_uri = "xcast://oauth"
                live.http_req(
                    base_url,
                    "PUT",
                    f"/v1/teams/{team_id}/sso",
                    {
                        **sso_cfg_base,
                        "oidc_authorization_endpoint": f"http://127.0.0.1:{ios_stub.server_port}/authorize",
                        "oidc_redirect_uri": "xcast://oauth",
                    },
                    owner_tok,
                    expected=204,
                )
                ios_env = {
                    **os.environ,
                    "XCAST_LIVE_SERVER_URL": base_url,
                    "XCAST_LIVE_TEAM_ID": team_id,
                    "XCAST_LIVE_RECOVERY_KEY": recovery_key,
                    "XCAST_LIVE_MCP_URL": f"http://127.0.0.1:{ios_stub.server_port}/mcp",
                    "XCAST_LIVE_AI_URL": f"http://127.0.0.1:{ios_stub.server_port}",
                    "NO_PROXY": "127.0.0.1,localhost",
                    "no_proxy": "127.0.0.1,localhost",
                }
                ios_res = subprocess.run(
                    [
                        "swift",
                        "test",
                        "--package-path",
                        str(ROOT / "mobile/ios"),
                        "--filter",
                        "testLiveServerInteropWithDesktopAndLauncher",
                    ],
                    env=ios_env,
                    text=True,
                    capture_output=True,
                    timeout=120,
                )
                assert ios_res.returncode == 0, (
                    f"iOS live interop test failed:\n{ios_res.stdout}\n{ios_res.stderr}"
                )
            finally:
                ios_stub.shutdown()
                ios_stub.server_close()

            run_cli([str(LAUNCHER), "sync"], env_b)
            with sqlite3.connect(db_b) as conn:
                rows_b_ios = {
                    title: (kind, target)
                    for kind, title, target in conn.execute("SELECT kind, title, target FROM entries").fetchall()
                }
            assert rows_b_ios.get("iOS Live Note") == ("note", "ios-interop-marker-body"), (
                f"Device B launcher missing synced iOS Live Note: {rows_b_ios}"
            )

        # Key rotation + offline edit + fail-closed pin mismatch -> rotated key import -> resumed sync
        run_cli([str(DESKTOP), "encryption", "rotate"], env_a)
        rotated_key = run_cli([str(DESKTOP), "encryption", "export"], env_a).stdout.strip()
        assert rotated_key and rotated_key != recovery_key, "expected distinct rotated recovery key"

        offline_note_id = f"note:{uuid.uuid4()}"
        with sqlite3.connect(db_b) as conn:
            conn.execute(
                "INSERT INTO entries (id, kind, title, subtitle, target, updated_at) VALUES (?, ?, ?, ?, ?, unixepoch())",
                (offline_note_id, "note", "Offline Rotation Note", "offline-after-rotate-marker-B", "offline-after-rotate-marker-B"),
            )
            conn.execute(
                "INSERT INTO sync_items (id, kind, pending, deleted, local_version) VALUES (?, ?, 1, 0, 1)",
                (offline_note_id, "note"),
            )
            conn.commit()

        # Re-authenticate Device B via SSO (rotation revokes sibling tokens) and verify fail-closed pin mismatch.
        port_b2 = pick_free_port()
        idp.redirect_uri = f"http://127.0.0.1:{port_b2}/callback"
        live.http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {**sso_cfg_base, "oidc_redirect_uri": idp.redirect_uri},
            owner_tok,
            expected=204,
        )
        auth_b2 = artifacts / "auth-b2.url"
        env_b2 = {**env_b, "XCAST_SSO_AUTH_URL_FILE": str(auth_b2)}
        run_oidc_sso_cli(
            live,
            idp,
            LAUNCHER,
            team_id,
            env_b2,
            auth_b2,
            email="alice@corp.example",
            sub="sub-alice-e2ee",
            alg="EdDSA",
        )
        pin_fail = subprocess.run(
            [str(LAUNCHER), "sync"],
            env=env_b2,
            text=True,
            capture_output=True,
            timeout=30,
        )
        assert pin_fail.returncode != 0, f"expected sync to fail closed on rotated key pin mismatch, got: {pin_fail.stdout}"

        run_cli([str(LAUNCHER), "encryption", "import"], env_b2, input_text=f"{rotated_key}\n")
        sync_b_rot = run_cli([str(LAUNCHER), "sync"], env_b2).stdout
        assert "Sync complete" in sync_b_rot, f"expected Device B post-rotation sync to succeed, got:\n{sync_b_rot}"
        assert_postgres_e2ee(docker_id, db_url, db_name, expected_min_rows=7)

        run_cli([str(DESKTOP), "sync"], env_a)
        list_a_rot = json.loads(run_cli([str(DESKTOP), "list"], env_a).stdout)
        by_title_a_rot = {item["title"]: (item["kind"], item["target"]) for item in list_a_rot}
        assert by_title_a_rot.get("Offline Rotation Note") == ("note", "offline-after-rotate-marker-B"), (
            f"Device A missing Device B offline post-rotation note: {by_title_a_rot}"
        )

        # Cross-client Team Sharing v2: publish on Device A -> list/import on Device B -> remove -> sync revoke
        pub_out = json.loads(
            run_cli([str(DESKTOP), "sharing", "publish", team_id, "link:Acme Portal"], env_a).stdout
        )
        share_id = pub_out["id"]
        shared_list = json.loads(
            run_cli([str(LAUNCHER), "sharing", "list", team_id], env_b2).stdout
        )
        assert any(row["id"] == share_id for row in shared_list), (
            f"Device B missing published team item {share_id} in {shared_list}"
        )
        imported_out = json.loads(
            run_cli([str(LAUNCHER), "sharing", "import", team_id, share_id], env_b2).stdout
        )
        imported_entry = imported_out.get("entry") if isinstance(imported_out.get("entry"), dict) else imported_out
        assert imported_entry["title"] == "Acme Portal (shared copy)", (
            f"unexpected imported team copy: {imported_out}"
        )
        with sqlite3.connect(db_b) as conn:
            shared_titles = {row[0] for row in conn.execute("SELECT title FROM entries").fetchall()}
        assert "Acme Portal (shared copy)" in shared_titles, (
            f"Device B SQLite missing imported shared copy: {shared_titles}"
        )
        run_cli([str(DESKTOP), "sharing", "remove", team_id, share_id], env_a)
        revoked_out = json.loads(run_cli([str(LAUNCHER), "sharing", "sync"], env_b2).stdout)
        assert revoked_out.get("removed") == 1, f"expected 1 revoked shared copy, got {revoked_out}"
        with sqlite3.connect(db_b) as conn:
            post_revoke_titles = {row[0] for row in conn.execute("SELECT title FROM entries").fetchall()}
        assert "Acme Portal (shared copy)" not in post_revoke_titles and "Acme Portal" in post_revoke_titles

        # Remote wipe clears cloud sync state while keeping local Device B SQLite entries intact.
        wipe_out = run_cli([str(LAUNCHER), "encryption", "wipe"], env_b2).stdout
        assert "local data on this device was preserved" in wipe_out, f"unexpected wipe output: {wipe_out!r}"
        assert_postgres_e2ee(docker_id, db_url, db_name, expected_min_rows=0)
        if docker_id:
            row_count = int(
                subprocess.check_output(
                    ["docker", "exec", docker_id, "psql", "-U", "postgres", "-d", db_name, "-At", "-c", "SELECT COUNT(*) FROM sync_items;"],
                    text=True,
                ).strip()
            )
            assert row_count == 0, f"expected 0 sync_items rows after wipe, got {row_count}"
        with sqlite3.connect(db_b) as conn:
            local_titles = {row[0] for row in conn.execute("SELECT title FROM entries").fetchall()}
        assert {"Acme Portal", "Beta Link", "Offline Rotation Note"}.issubset(local_titles), (
            f"local Device B entries were not preserved across wipe: {local_titles}"
        )

        print("CLIENT_OIDC_SYNC_LIVE_OK items=7 ios_interop=1 rotated_and_wiped=1")
    finally:
        if server_proc is not None:
            server_proc.terminate()
            try:
                server_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server_proc.kill()
        if docker_id:
            subprocess.run(
                ["docker", "rm", "-f", docker_id],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        if idp is not None:
            idp.close()
        if mail is not None:
            mail.shutdown()
        if sys.platform == "darwin" and shutil.which("security"):
            for _ in range(20):
                res = subprocess.run(
                    ["security", "delete-generic-password", "-s", keychain_service],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                if res.returncode != 0:
                    break
        shutil.rmtree(artifacts, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--database-url", help="PostgreSQL connection string for live server run")
    args = parser.parse_args()
    run_live(args.database_url)


if __name__ == "__main__":
    main()
