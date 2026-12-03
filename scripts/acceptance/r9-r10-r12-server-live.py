#!/usr/bin/env python3
"""Live PostgreSQL & offline self-test acceptance suite for R9, R10, and R12 on xcast-server.

Modes:
  --self-test             Run offline cryptographic vector, audit hash-chain, and SQL
                          migration hygiene checks (no Docker/PostgreSQL required).
  --database-url URL      Run full live HTTP + SQL end-to-end tests against a running
                          PostgreSQL database (creates and cleans up a temporary DB).
  (default)               Start a disposable `postgres:17-alpine` container via Docker,
                          run `target/debug/xcast-server` against it, and clean up.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import hmac
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import html
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
SERVER = ROOT / "target/debug/xcast-server"
MIGRATIONS_DIR = ROOT / "crates/xcast-server/migrations"


# ---------------------------------------------------------------------------
# Cryptographic helpers matching crates/xcast-server/src/enterprise.rs
# ---------------------------------------------------------------------------

def hotp_sha1(secret_bytes: bytes, counter: int, digits: int = 6) -> str:
    msg = counter.to_bytes(8, "big")
    digest = hmac.new(secret_bytes, msg, hashlib.sha1).digest()
    offset = digest[-1] & 0x0F
    code = (
        ((digest[offset] & 0x7F) << 24)
        | (digest[offset + 1] << 16)
        | (digest[offset + 2] << 8)
        | digest[offset + 3]
    )
    return f"{code % (10 ** digits):0{digits}d}"


def totp_sha1(secret_base32: str, unix_time: int, digits: int = 6) -> str:
    padded = secret_base32.strip().upper().replace(" ", "")
    padded += "=" * ((8 - len(padded) % 8) % 8)
    secret = base64.b32decode(padded)
    return hotp_sha1(secret, unix_time // 30, digits=digits)


def sign_sso_assertion(
    team_id: str,
    assertion_id: str,
    issuer: str,
    email: str,
    not_before: int,
    not_on_or_after: int,
    shared_secret: str,
) -> str:
    secret_hash_hex = hashlib.sha256(shared_secret.strip().encode("utf-8")).hexdigest()
    canonical = f"{assertion_id.strip()}|{issuer.strip()}|{email.strip().lower()}|{not_before}|{not_on_or_after}|{team_id}"
    return hmac.new(
        secret_hash_hex.encode("utf-8"),
        canonical.encode("utf-8"),
        hashlib.sha256,
    ).hexdigest()


def compute_audit_hash(
    prev_hash: str,
    team_id: str,
    actor_id: str | None,
    actor_kind: str,
    action: str,
    target: str | None,
    outcome: str,
    source_ip: str | None,
    details: dict,
) -> str:
    canonical = json.dumps(
        {
            "prev": prev_hash,
            "team": team_id,
            "actor_id": actor_id or "",
            "actor_kind": actor_kind,
            "action": action,
            "target": target or "",
            "outcome": outcome,
            "source_ip": source_ip or "",
            "details": details,
        },
        separators=(",", ":"),
        sort_keys=True,
        ensure_ascii=False,
    ).encode("utf-8")
    return hashlib.sha256(canonical).hexdigest()


def verify_audit_chain(entries_asc: list[dict], start_prev: str | None = None) -> None:
    expected_prev = start_prev or ("0" * 64)
    for row in entries_asc:
        assert row["prev_hash"] == expected_prev, (
            f"audit chain break at seq={row.get('seq')}: "
            f"expected prev={expected_prev}, got {row['prev_hash']}"
        )
        recomputed = compute_audit_hash(
            row["prev_hash"],
            str(row.get("team_id") or row["_team_id"]),
            row.get("actor_id"),
            row["actor_kind"],
            row["action"],
            row.get("target"),
            row["outcome"],
            row.get("source_ip"),
            row.get("details", {}),
        )
        assert hmac.compare_digest(recomputed, row["entry_hash"]), (
            f"audit hash mismatch at seq={row.get('seq')}: "
            f"recomputed={recomputed}, stored={row['entry_hash']}"
        )
        expected_prev = row["entry_hash"]


def parse_and_verify_audit_response(audit: dict, team_id: str) -> list[dict]:
    assert isinstance(audit, dict), f"expected audit object, got {type(audit)}"
    assert "checkpoint" in audit, f"missing checkpoint field in audit response: {audit}"
    assert isinstance(audit.get("entries"), list), f"missing entries list in audit response: {audit}"
    checkpoint = audit["checkpoint"]
    if checkpoint is not None:
        assert isinstance(checkpoint, dict), f"invalid checkpoint type: {checkpoint}"
        assert isinstance(checkpoint.get("last_pruned_seq"), int) and not isinstance(checkpoint.get("last_pruned_seq"), bool), (
            f"invalid checkpoint last_pruned_seq: {checkpoint}"
        )
        lph = checkpoint.get("last_pruned_hash")
        assert isinstance(lph, str) and len(lph) == 64 and all(c in "0123456789abcdef" for c in lph), (
            f"invalid checkpoint last_pruned_hash: {checkpoint}"
        )
        start_prev = lph
    else:
        start_prev = None
    asc = [{**row, "_team_id": team_id} for row in reversed(audit["entries"])]
    verify_audit_chain(asc, start_prev=start_prev)
    return asc


def validate_prune_response(resp: dict, expected_retention_days: int | None = None) -> None:
    assert isinstance(resp, dict), f"expected prune response object, got {type(resp)}"
    retention = resp.get("retention_days")
    pruned = resp.get("pruned")
    assert isinstance(retention, int) and not isinstance(retention, bool) and retention >= 30, (
        f"invalid retention_days in prune response: {resp}"
    )
    if expected_retention_days is not None:
        assert retention == expected_retention_days, (
            f"expected retention_days={expected_retention_days}, got {retention}"
        )
    assert isinstance(pruned, int) and not isinstance(pruned, bool) and pruned >= 0, (
        f"invalid pruned count in prune response: {resp}"
    )


def assert_post_rotation_sessions(sessions: list[dict]) -> None:
    assert isinstance(sessions, list) and len(sessions) >= 2, (
        f"expected rotating + sibling sessions, got {sessions}"
    )
    active = [s for s in sessions if s.get("revoked_at") is None]
    revoked = [s for s in sessions if s.get("revoked_at") is not None]
    assert len(active) == 1 and active[0].get("current") is True, (
        f"expected sole active session to be current rotating session, got {sessions}"
    )
    assert len(revoked) >= 1 and all(s.get("current") is False for s in revoked), (
        f"expected sibling sessions to be revoked, got {sessions}"
    )


def check_sql_migrations() -> int:
    files = sorted(MIGRATIONS_DIR.glob("*.sql"))
    expected_prefixes = [f"{i:03d}_" for i in range(1, 12)]
    names = [f.name for f in files]
    assert len(files) >= 11, f"expected >= 11 migrations, found {names}"
    for prefix in expected_prefixes:
        assert any(n.startswith(prefix) for n in names), f"missing migration {prefix}*"

    for sql_file in files:
        content = sql_file.read_text("utf-8")
        assert content.strip(), f"empty migration: {sql_file.name}"
        stripped = re.sub(r"--[^\n]*", "", content)
        # Verify balanced parentheses outside single-quoted literals.
        depth = 0
        in_sq = False
        i = 0
        while i < len(stripped):
            ch = stripped[i]
            if ch == "'":
                if in_sq and i + 1 < len(stripped) and stripped[i + 1] == "'":
                    i += 2
                    continue
                in_sq = not in_sq
            elif not in_sq:
                if ch == "(":
                    depth += 1
                elif ch == ")":
                    depth -= 1
                    assert depth >= 0, f"unmatched ')' in {sql_file.name}"
            i += 1
        assert not in_sq, f"unclosed string literal in {sql_file.name}"
        assert depth == 0, f"unbalanced parens ({depth}) in {sql_file.name}"
        assert stripped.rstrip().endswith(";"), f"missing trailing semicolon in {sql_file.name}"
        assert not re.search(r"\bDROP\s+TABLE\b", stripped, re.IGNORECASE), (
            f"unexpected DROP TABLE in {sql_file.name}"
        )

    m11 = (MIGRATIONS_DIR / "011_r12_enterprise_iam_policy.sql").read_text("utf-8")
    for required_token in (
        "pending_secret_base32",
        "pending_recovery_hashes",
        "'auditor'",
        "enterprise_audit_checkpoints",
        "last_pruned_seq",
        "last_pruned_hash",
        "enterprise_domains_verified_unique_idx",
    ):
        assert required_token in m11, f"missing Track 4 schema token {required_token!r} in 011 migration"
    return len(files)


def _run_http_client_self_test() -> None:
    class EchoHandler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length) if length else b""
            auth = self.headers.get("Authorization")
            real_ip = self.headers.get("X-Real-Ip")
            if self.path == "/v1/tokens":
                if auth != "Bearer owner-secret":
                    self.send_response(401)
                    self.end_headers()
                    return
                self.send_response(200)
                self.end_headers()
                self.wfile.write(json.dumps({"token": "sibling-secret", "empty_body": raw == b""}).encode("utf-8"))
                return
            if self.path == "/v1/scim/v2/Users":
                payload = json.loads(raw)
                if payload.get("userName", "").endswith("@unverified.example"):
                    self.send_response(403)
                    self.end_headers()
                    self.wfile.write(json.dumps({"error": "unverified domain"}).encode("utf-8"))
                    return
                self.send_response(201)
                self.end_headers()
                return
            if self.path == "/v1/policy-probe":
                status = 200 if real_ip == "203.0.113.10" else 403
                self.send_response(status)
                self.end_headers()
                return
            self.send_response(404)
            self.end_headers()

    srv = ThreadingHTTPServer(("127.0.0.1", 0), EchoHandler)
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    try:
        base = f"http://127.0.0.1:{srv.server_port}"
        _, tok_resp = http_req(base, "POST", "/v1/tokens", None, "owner-secret", expected=200)
        assert tok_resp["token"] == "sibling-secret" and tok_resp["empty_body"] is True
        http_req(base, "POST", "/v1/tokens", None, "revoked-secret", expected=401)
        http_req(base, "POST", "/v1/scim/v2/Users", {"userName": "x@unverified.example"}, expected=403)
        http_req(base, "POST", "/v1/policy-probe", None, extra_headers={"X-Real-Ip": "198.51.100.5"}, expected=403)
        http_req(base, "POST", "/v1/policy-probe", None, extra_headers={"X-Real-Ip": "203.0.113.10"}, expected=200)
        try:
            http_req(base, "POST", "/v1/tokens", None, "revoked-secret", expected=200)
            raise AssertionError("http_req did not reject mismatched status")
        except AssertionError as exc:
            if "did not reject" in str(exc):
                raise
    finally:
        srv.shutdown()
        srv.server_close()


def self_test() -> None:
    # 1. Official RFC 6238 SHA-1 vector at t=59: 8-digit = 94287082, 6-digit = 287082
    secret = b"12345678901234567890"
    b32 = base64.b32encode(secret).decode("ascii").rstrip("=")
    assert hotp_sha1(secret, 59 // 30, digits=8) == "94287082"
    assert totp_sha1(b32, 59, digits=6) == "287082"
    # Non-destructive TOTP rotation: unpadded/spaced secrets & distinct rotated secret steps
    rotated_secret = b"ABCDEFGHIJ1234567890"
    rotated_b32 = base64.b32encode(rotated_secret).decode("ascii").rstrip("=")
    assert totp_sha1(f" {b32.lower()} ", 59, digits=6) == "287082"
    assert totp_sha1(b32, 59, digits=6) != totp_sha1(rotated_b32, 59, digits=6)
    assert len({totp_sha1(b32, ts, digits=6) for ts in (30, 60, 90)}) >= 2

    # 2. SSO HMAC-SHA256 signature consistency
    team_id = "11111111-1111-1111-1111-111111111111"
    sig = sign_sso_assertion(
        team_id,
        "assert-001",
        "https://idp.acme.test/saml",
        "Alice@Acme.Test",
        1700000000,
        1700000300,
        "super-secret-idp-shared-key",
    )
    sig_lower = sign_sso_assertion(
        team_id,
        "assert-001",
        "https://idp.acme.test/saml",
        "alice@acme.test",
        1700000000,
        1700000300,
        "super-secret-idp-shared-key",
    )
    assert len(sig) == 64 and sig == sig_lower

    # 3. Audit hash-chain verify + prune checkpoint continuation + tamper detection
    p0 = "0" * 64
    actor_id = "22222222-2222-2222-2222-222222222222"
    h1 = compute_audit_hash(p0, team_id, actor_id, "user", "policy.update", "org", "success", "203.0.113.10", {"v": 1, "a": 2})
    h2 = compute_audit_hash(h1, team_id, None, "scim", "scim.user.deactivate", "bob@acme.test", "success", None, {})
    h3 = compute_audit_hash(h2, team_id, actor_id, "user", "audit.prune", None, "success", "203.0.113.10", {"retention_days": 90, "pruned": 1})
    e1 = {"seq": 1, "prev_hash": p0, "actor_id": actor_id, "actor_kind": "user", "action": "policy.update", "target": "org", "outcome": "success", "source_ip": "203.0.113.10", "details": {"v": 1, "a": 2}, "entry_hash": h1}
    e2 = {"seq": 2, "prev_hash": h1, "actor_id": None, "actor_kind": "scim", "action": "scim.user.deactivate", "target": "bob@acme.test", "outcome": "success", "source_ip": None, "details": {}, "entry_hash": h2}
    e3 = {"seq": 3, "prev_hash": h2, "actor_id": actor_id, "actor_kind": "user", "action": "audit.prune", "target": None, "outcome": "success", "source_ip": "203.0.113.10", "details": {"retention_days": 90, "pruned": 1}, "entry_hash": h3}

    asc_full = parse_and_verify_audit_response({"team_id": team_id, "checkpoint": None, "entries": [e3, e2, e1]}, team_id)
    assert [r["seq"] for r in asc_full] == [1, 2, 3]
    asc_pruned = parse_and_verify_audit_response(
        {"team_id": team_id, "checkpoint": {"last_pruned_seq": 1, "last_pruned_hash": h1}, "entries": [e3, e2]},
        team_id,
    )
    assert [r["seq"] for r in asc_pruned] == [2, 3]
    verify_audit_chain([], start_prev=h1)

    for bad_audit in (
        {"team_id": team_id, "entries": [e1]},
        {"team_id": team_id, "checkpoint": None, "entries": [e3, e2]},
        {"team_id": team_id, "checkpoint": {"last_pruned_seq": 1, "last_pruned_hash": "bad"}, "entries": [e2]},
        {"team_id": team_id, "checkpoint": None, "entries": [{**e1, "details": {"v": 999}}]},
        {"team_id": team_id, "checkpoint": None, "entries": [{**e1, "source_ip": "198.51.100.1"}]},
    ):
        try:
            parse_and_verify_audit_response(bad_audit, team_id)
            raise AssertionError(f"invalid/tampered audit payload was not caught: {bad_audit}")
        except AssertionError as exc:
            if "not caught" in str(exc):
                raise

    # 4. Track 4 prune & session-rotation response validators
    validate_prune_response({"retention_days": 90, "pruned": 0}, expected_retention_days=90)
    for bad_prune in (
        {"retention_days": 90},
        {"retention_days": 0, "pruned": 0},
        {"retention_days": 90, "pruned": -1},
        {"retention_days": True, "pruned": 0},
    ):
        try:
            validate_prune_response(bad_prune)
            raise AssertionError(f"invalid prune payload was not caught: {bad_prune}")
        except AssertionError as exc:
            if "not caught" in str(exc):
                raise

    assert_post_rotation_sessions([
        {"id": "s1", "current": True, "revoked_at": None},
        {"id": "s2", "current": False, "revoked_at": "2026-12-02T00:00:00Z"},
    ])
    for bad_sessions in (
        [{"id": "s1", "current": True, "revoked_at": None}],
        [
            {"id": "s1", "current": True, "revoked_at": None},
            {"id": "s2", "current": False, "revoked_at": None},
        ],
        [
            {"id": "s1", "current": True, "revoked_at": "2026-12-02T00:00:00Z"},
            {"id": "s2", "current": False, "revoked_at": "2026-12-02T00:00:00Z"},
        ],
    ):
        try:
            assert_post_rotation_sessions(bad_sessions)
            raise AssertionError(f"invalid post-rotation session state was not caught: {bad_sessions}")
        except AssertionError as exc:
            if "not caught" in str(exc):
                raise

    # 5. Loopback HTTP harness helper roundtrip
    _run_http_client_self_test()

    # 6. SQL migration static sanity + Track 4 schema tokens
    count = check_sql_migrations()
    print(f"R9_R10_R12_SELF_TEST_OK migrations={count}")


# ---------------------------------------------------------------------------
# Live Postgres + xcast-server HTTP acceptance harness
# ---------------------------------------------------------------------------

class MailStub(BaseHTTPRequestHandler):
    messages: list[dict] = []

    def log_message(self, *_):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        if self.path != "/send":
            self.send_error(404)
            return
        type(self).messages.append(json.loads(body))
        self.send_response(202)
        self.end_headers()


_DIRECT_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def wait_http(url: str, seconds: float = 30.0) -> None:
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            _DIRECT_OPENER.open(url, timeout=1).read()
            return
        except Exception:
            time.sleep(0.2)
    raise RuntimeError(f"timed out waiting for {url}")


def http_req(
    base_url: str,
    method: str,
    path: str,
    body=None,
    token: str | None = None,
    extra_headers: dict[str, str] | None = None,
    expected: int | tuple[int, ...] | None = None,
):
    data = None if body is None else json.dumps(body).encode("utf-8")
    headers: dict[str, str] = {}
    if data is not None:
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if extra_headers:
        headers.update(extra_headers)
    req = urllib.request.Request(f"{base_url}{path}", data=data, headers=headers, method=method)
    try:
        with _DIRECT_OPENER.open(req, timeout=10) as resp:
            status, raw = resp.status, resp.read()
    except urllib.error.HTTPError as err:
        status, raw = err.code, err.read()
    if expected is not None:
        allowed = (expected,) if isinstance(expected, int) else expected
        assert status in allowed, f"{method} {path}: expected {allowed}, got {status}: {raw!r}"
    if not raw:
        return status, None
    try:
        return status, json.loads(raw)
    except json.JSONDecodeError:
        return status, raw.decode("utf-8", errors="replace")


def register_and_login(base_url: str, email: str, password: str) -> tuple[str, str]:
    MailStub.messages.clear()
    http_req(base_url, "POST", "/v1/auth/register", {"email": email, "password": password}, expected=202)
    body = html.unescape(MailStub.messages[-1]["html"])
    m = re.search(r"/v1/auth/verify\?token=([^\"&<]+)", body)
    assert m, f"missing verify token in mail: {body}"
    http_req(base_url, "GET", f"/v1/auth/verify?token={urllib.parse.quote(m.group(1))}", expected=200)
    _, login = http_req(base_url, "POST", "/v1/login", {"email": email, "password": password}, expected=200)
    return login["token"], str(login["account_id"])


def make_envelope(key_id: str, size: int = 32) -> dict:
    return {
        "v": 1,
        "key_id": key_id,
        "nonce": base64.b64encode(os.urandom(12)).decode("ascii"),
        "ciphertext": base64.b64encode(os.urandom(size)).decode("ascii"),
    }


def run_live(database_url_arg: str | None) -> None:
    if not SERVER.exists():
        raise SystemExit("build server first: cargo build --locked -p xcast-server")

    docker_id = None
    mail = None
    server_proc = None
    artifacts = Path(tempfile.mkdtemp(prefix="xcast-live-r9-12-", dir="/tmp"))
    server_port = int(os.environ.get("XCAST_LIVE_PORT", "18791"))
    base_url = f"http://127.0.0.1:{server_port}"

    try:
        mail = ThreadingHTTPServer(("127.0.0.1", 0), MailStub)
        threading.Thread(target=mail.serve_forever, daemon=True).start()

        if database_url_arg:
            db_url = database_url_arg
        else:
            if shutil.which("docker") is None:
                raise SystemExit("docker or --database-url is required for live mode")
            docker_id = subprocess.check_output(
                ["docker", "run", "-d", "-P", "-e", "POSTGRES_PASSWORD=postgres", "postgres:17-alpine"],
                text=True,
            ).strip()
            for _ in range(80):
                if subprocess.run(["docker", "exec", docker_id, "pg_isready", "-U", "postgres"], stdout=subprocess.DEVNULL).returncode == 0:
                    break
                time.sleep(0.25)
            else:
                raise RuntimeError("postgres container did not become ready")
            for _ in range(40):
                if subprocess.run(["docker", "exec", docker_id, "createdb", "-U", "postgres", "xcast_live_r9_12"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
                    break
                time.sleep(0.25)
            db_port = subprocess.check_output(["docker", "port", docker_id, "5432/tcp"], text=True).strip().rsplit(":", 1)[1]
            db_url = f"postgres://postgres:postgres@127.0.0.1:{db_port}/xcast_live_r9_12"

        env = {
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
        }
        log_path = artifacts / "server.log"
        server_proc = subprocess.Popen([str(SERVER)], env=env, stdout=log_path.open("w"), stderr=subprocess.STDOUT)
        wait_http(f"{base_url}/health")

        # Accounts & Team setup
        owner_tok, owner_id = register_and_login(base_url, "owner-live@example.invalid", "correct horse battery staple")
        member_tok, member_id = register_and_login(base_url, "member-live@example.invalid", "correct horse battery staple 2")
        auditor_tok, auditor_id = register_and_login(base_url, "auditor-live@example.invalid", "correct horse battery staple 3")
        _, team = http_req(base_url, "POST", "/v1/teams", {"name": "Live Corp"}, owner_tok, expected=201)
        team_id = str(team["id"])

        # R9: AI Metering
        _, topup = http_req(base_url, "POST", f"/v1/teams/{team_id}/ai/topup", {"idempotencyKey": "topup-live-0001", "amountCents": 1500, "note": "seed"}, owner_tok, expected=200)
        assert topup["balanceCents"] == 1500 and topup["applied"] is True
        _, limit_resp = http_req(base_url, "PUT", f"/v1/teams/{team_id}/ai/spending-limit", {"spendingLimitCents": 2500}, owner_tok, expected=200)
        assert limit_resp["spendingLimitCents"] == 2500
        _, ledger = http_req(base_url, "GET", f"/v1/teams/{team_id}/ai/ledger", token=owner_tok, expected=200)
        assert ledger["balanceCents"] == 1500 and len(ledger["entries"]) == 1

        # R10: E2EE Sync + Sessions + Key Rotation (revoking sibling sessions) + Wipe
        k1 = hashlib.sha256(b"key-one").hexdigest()
        k2 = hashlib.sha256(b"key-two").hexdigest()
        http_req(base_url, "PUT", "/v1/sync-encryption", {"key_id": k1, "verifier": make_envelope(k1), "items": []}, owner_tok, expected=204)
        enc_id_1 = "enc:" + hashlib.sha256(b"item-1").hexdigest()
        _, sync_put = http_req(base_url, "PUT", f"/v1/sync/ai_commands/{enc_id_1}", {"payload": make_envelope(k1), "deleted": False, "expected_revision": None}, owner_tok, expected=200)
        rev1 = sync_put["revision"]
        _, sessions = http_req(base_url, "GET", "/v1/sessions", token=owner_tok, expected=200)
        sess_id = sessions[0]["id"]
        http_req(base_url, "PATCH", f"/v1/sessions/{sess_id}", {"device_name": "Workstation Mac"}, owner_tok, expected=204)
        _, sibling_tok_obj = http_req(base_url, "POST", "/v1/tokens", None, owner_tok, expected=200)
        sibling_tok = sibling_tok_obj["token"]
        http_req(base_url, "GET", "/v1/account", token=sibling_tok, expected=200)
        enc_id_2 = "enc:" + hashlib.sha256(b"item-2").hexdigest()
        http_req(
            base_url,
            "POST",
            "/v1/sync-encryption/rotate",
            {
                "old_key_id": k1,
                "new_key_id": k2,
                "verifier": make_envelope(k2),
                "items": [{"collection": "ai_commands", "item_id": enc_id_1, "expected_revision": rev1, "encrypted_id": enc_id_2, "payload": make_envelope(k2), "deleted": False}],
            },
            owner_tok,
            expected=204,
        )
        _, enc_state = http_req(base_url, "GET", "/v1/sync-encryption", token=owner_tok, expected=200)
        assert enc_state["key_id"] == k2 and enc_state["rotation_count"] == 1
        _, sync_changes = http_req(base_url, "GET", "/v1/sync/ai_commands?after=0", token=owner_tok, expected=200)
        assert len(sync_changes["items"]) == 1 and sync_changes["items"][0]["item_id"] == enc_id_2
        http_req(base_url, "GET", "/v1/account", token=sibling_tok, expected=401)
        http_req(base_url, "GET", "/v1/sync/ai_commands?after=0", token=sibling_tok, expected=401)
        _, sessions_after = http_req(base_url, "GET", "/v1/sessions", token=owner_tok, expected=200)
        assert_post_rotation_sessions(sessions_after)
        http_req(base_url, "DELETE", "/v1/sync", token=owner_tok, expected=204)

        # R10: Invitations + Shared Assets/Items + Read-Only Auditor RBAC
        _, invite = http_req(base_url, "POST", f"/v1/teams/{team_id}/invitations", {"email": "member-live@example.invalid", "role": "member"}, owner_tok, expected=201)
        http_req(base_url, "POST", "/v1/invitations/accept", {"token": invite["token"]}, member_tok, expected=200)
        _, cmd_asset = http_req(base_url, "POST", f"/v1/teams/{team_id}/assets", {"kind": "ai_command", "payload": {"title": "Review", "prompt": "Check diff"}}, owner_tok, expected=201)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/assets/{cmd_asset['id']}", token=member_tok, expected=200)
        # Private extension gated behind Pro on Free team
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/assets",
            {"kind": "private_extension", "payload": {"name": "corp-ext", "version": "1.0.0", "sha256": "a" * 64}},
            owner_tok,
            expected=402,
        )
        http_req(base_url, "POST", f"/v1/teams/{team_id}/members", {"email": "auditor-live@example.invalid", "role": "auditor"}, owner_tok, expected=201)
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/shared",
            {"id": "ql-live", "kind": "quicklink", "title": "Team Docs", "subtitle": "Internal", "target": "https://example.invalid/docs"},
            owner_tok,
            expected=201,
        )
        http_req(base_url, "GET", f"/v1/teams/{team_id}/assets", token=auditor_tok, expected=200)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/shared", token=auditor_tok, expected=200)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/audit-logs?limit=50", token=auditor_tok, expected=200)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/audit-logs?limit=50", token=member_tok, expected=403)
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/assets",
            {"kind": "ai_command", "payload": {"title": "Auditor Cmd", "prompt": "Should fail"}},
            auditor_tok,
            expected=403,
        )
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/shared",
            {"id": "ql-auditor", "kind": "quicklink", "title": "Denied", "subtitle": "", "target": "https://example.invalid"},
            auditor_tok,
            expected=403,
        )
        http_req(
            base_url,
            "POST",
            f"/v2/teams/{team_id}/shared",
            {"version": 2, "entry": {"id": "ql-auditor-v2", "kind": "quicklink", "title": "Denied V2", "subtitle": "", "target": "https://example.invalid"}, "metadata": {"tags": [], "snippet_keyword": ""}},
            auditor_tok,
            expected=403,
        )
        http_req(base_url, "DELETE", f"/v1/teams/{team_id}/assets/{cmd_asset['id']}", token=auditor_tok, expected=403)
        http_req(base_url, "POST", f"/v1/teams/{team_id}/ai/chat", {"messages": [{"role": "user", "content": "hello"}]}, auditor_tok, expected=403)
        http_req(base_url, "POST", f"/v1/teams/{team_id}/audit-logs/prune", None, auditor_tok, expected=403)

        # R12: TOTP 2FA setup, login check, anti-replay, non-destructive rotation, recovery code, disable
        now_totp = int(time.time())
        if now_totp % 30 >= 22:
            time.sleep(30 - (now_totp % 30) + 1)
            now_totp = int(time.time())
        _, setup = http_req(base_url, "POST", "/v1/account/2fa/setup", {}, owner_tok, expected=200)
        code_m1 = totp_sha1(setup["secret"], now_totp - 30)
        code_0 = totp_sha1(setup["secret"], now_totp)
        code_p1 = totp_sha1(setup["secret"], now_totp + 30)
        bad_current_code = "111111" if "000000" in {code_m1, code_0, code_p1} else "000000"
        http_req(base_url, "POST", "/v1/account/2fa/confirm", {"code": code_m1}, owner_tok, expected=200)
        http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple"}, expected=401)
        # Replaying same step after confirm must fail; recovery code must succeed once
        http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": code_m1}, expected=401)
        _, relogin = http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": setup["recovery_codes"][0]}, expected=200)
        owner_tok = relogin["token"]
        # Active 2FA rotation rejects missing/invalid current_code while keeping active 2FA intact
        http_req(base_url, "POST", "/v1/account/2fa/setup", {}, owner_tok, expected=401)
        http_req(base_url, "POST", "/v1/account/2fa/setup", {"current_code": bad_current_code}, owner_tok, expected=401)
        http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple"}, expected=401)
        _, relogin_active = http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": code_0}, expected=200)
        owner_tok = relogin_active["token"]
        # Start non-destructive rotation with valid current_code; pending secret is inactive until confirm
        _, setup2 = http_req(base_url, "POST", "/v1/account/2fa/setup", {"current_code": code_p1}, owner_tok, expected=200)
        assert setup2["secret"] != setup["secret"]
        new_code_0 = totp_sha1(setup2["secret"], now_totp)
        http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": new_code_0}, expected=401)
        _, relogin_preconfirm = http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": setup["recovery_codes"][1]}, expected=200)
        owner_tok = relogin_preconfirm["token"]
        http_req(base_url, "POST", "/v1/account/2fa/confirm", {"code": new_code_0}, owner_tok, expected=200)
        # Promoted secret replaces old secret/recovery codes
        http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": setup["recovery_codes"][2]}, expected=401)
        new_code_p1 = totp_sha1(setup2["secret"], now_totp + 30)
        _, relogin2 = http_req(base_url, "POST", "/v1/login", {"email": "owner-live@example.invalid", "password": "correct horse battery staple", "totp_code": new_code_p1}, expected=200)
        owner_tok = relogin2["token"]
        http_req(base_url, "DELETE", "/v1/account/2fa", {"code": setup2["recovery_codes"][0]}, owner_tok, expected=204)

        # R12: Domain capture + SSO + Break-glass + SCIM + IP Allowlist + Audit prune & hash-chain + CLI reset-lockout
        http_req(base_url, "POST", f"/v1/teams/{team_id}/domains", {"domain": "gmail.com", "capture_mode": "enforce_sso"}, owner_tok, expected=400)
        _, dom = http_req(base_url, "POST", f"/v1/teams/{team_id}/domains", {"domain": "corp.example", "capture_mode": "enforce_sso"}, owner_tok, expected=201)
        http_req(base_url, "POST", f"/v1/teams/{team_id}/domains/{dom['id']}/verify", {"proof_token": dom["verification_token"]}, owner_tok, expected=204)

        idp_secret = "idp-signing-secret-123456"
        http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {"protocol": "saml", "entity_id": "https://idp.corp.example", "sso_url": "https://idp.corp.example/sso", "certificate_sha256": "b" * 64, "assertion_secret": idp_secret, "enforced": True, "default_role": "member"},
            owner_tok,
            expected=204,
        )
        now = int(time.time())
        sig = sign_sso_assertion(team_id, "sso-live-1", "https://idp.corp.example", "sso-user@corp.example", now - 10, now + 120, idp_secret)
        assertion = {"assertion_id": "sso-live-1", "issuer": "https://idp.corp.example", "email": "sso-user@corp.example", "not_before": now - 10, "not_on_or_after": now + 120, "signature_hex": sig}
        _, sso_resp = http_req(base_url, "POST", f"/v1/sso/{team_id}/acs", assertion, expected=200)
        sso_user_id = str(sso_resp["account_id"])
        sso_user_tok = sso_resp["token"]
        http_req(base_url, "POST", f"/v1/sso/{team_id}/acs", assertion, expected=401)

        _, scim_tok_obj = http_req(base_url, "POST", f"/v1/teams/{team_id}/scim-tokens", {"label": "okta-prod"}, owner_tok, expected=201)
        scim_tok = scim_tok_obj["token"]
        # SCIM verified-domain enforcement & RFC 7644 patch validation
        http_req(base_url, "POST", "/v1/scim/v2/Users", {"userName": "outsider@unverified.example", "active": True, "xcastRole": "member"}, scim_tok, expected=403)
        _, scim_created = http_req(base_url, "POST", "/v1/scim/v2/Users", {"userName": "scim-user@corp.example", "externalId": "scim-ext-1", "active": True, "xcastRole": "member"}, scim_tok, expected=201)
        assert scim_created["userName"] == "scim-user@corp.example" and scim_created["active"] is True
        http_req(base_url, "PATCH", f"/v1/scim/v2/Users/{sso_user_id}", {"Operations": [{"op": "merge", "path": "active", "value": False}]}, scim_tok, expected=400)
        http_req(base_url, "PATCH", f"/v1/scim/v2/Users/{sso_user_id}", {"Operations": [{"op": "replace", "path": "emails", "value": []}]}, scim_tok, expected=400)
        http_req(base_url, "PATCH", f"/v1/scim/v2/Users/{sso_user_id}", {"Operations": []}, scim_tok, expected=400)
        http_req(
            base_url,
            "PATCH",
            f"/v1/scim/v2/Users/{sso_user_id}",
            {"Operations": [{"op": "Replace", "path": "active", "value": False}, {"op": "replace", "value": {"xcastRole": "auditor"}}]},
            scim_tok,
            expected=200,
        )
        http_req(base_url, "GET", "/v1/teams", token=sso_user_tok, expected=401)

        # Policy + IP allowlist
        http_req(base_url, "PUT", f"/v1/teams/{team_id}/policy", {"org_id": "live-corp", "ip_allowlist": ["203.0.113.0/24"], "sync_require_e2ee": True, "audit_retention_days": 90}, owner_tok, expected=200)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/policy", token=owner_tok, extra_headers={"X-Real-Ip": "198.51.100.5"}, expected=403)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/policy", token=owner_tok, extra_headers={"X-Real-Ip": "203.0.113.10"}, expected=200)
        http_req(base_url, "GET", "/v1/enterprise/policy", token=owner_tok, extra_headers={"X-Real-Ip": "198.51.100.5"}, expected=403)
        _, eff = http_req(base_url, "GET", "/v1/enterprise/policy", token=owner_tok, extra_headers={"X-Real-Ip": "203.0.113.10"}, expected=200)
        assert eff["managed"] is True

        # CLI break-glass reset-lockout restores non-IP access cleanly
        subprocess.run([str(SERVER), "enterprise", "reset-lockout", team_id], env=env, check=True)
        http_req(base_url, "GET", f"/v1/teams/{team_id}/policy", token=owner_tok, extra_headers={"X-Real-Ip": "198.51.100.5"}, expected=200)

        # Audit retention pruning + checkpoint + tamper-evident hash chain (owner & auditor)
        _, prune_resp = http_req(base_url, "POST", f"/v1/teams/{team_id}/audit-logs/prune", None, owner_tok, expected=200)
        validate_prune_response(prune_resp, expected_retention_days=90)
        _, audit = http_req(base_url, "GET", f"/v1/teams/{team_id}/audit-logs?limit=500", token=owner_tok, expected=200)
        asc = parse_and_verify_audit_response(audit, team_id)
        assert any(
            row["action"] == "audit.prune"
            and row["details"] == {"retention_days": 90, "pruned": prune_resp["pruned"]}
            for row in asc
        ), f"missing audit.prune event in {asc}"
        _, auditor_audit = http_req(base_url, "GET", f"/v1/teams/{team_id}/audit-logs?limit=500", token=auditor_tok, expected=200)
        auditor_asc = parse_and_verify_audit_response(auditor_audit, team_id)
        assert len(auditor_asc) == len(asc)
        print(f"R9_R10_R12_LIVE_OK audit_events={len(asc)}")
    finally:
        if server_proc is not None:
            server_proc.terminate()
            try:
                server_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server_proc.kill()
        if docker_id:
            subprocess.run(["docker", "rm", "-f", docker_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if mail is not None:
            mail.shutdown()
        shutil.rmtree(artifacts, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run offline cryptographic & migration checks")
    parser.add_argument("--database-url", help="PostgreSQL connection string for live server run")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    else:
        run_live(args.database_url)


if __name__ == "__main__":
    main()
