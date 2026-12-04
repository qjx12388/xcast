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
import zlib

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
    expected_prefixes = [f"{i:03d}_" for i in range(1, 16)]
    names = [f.name for f in files]
    assert len(files) >= 15, f"expected >= 15 migrations, found {names}"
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

    m12 = (MIGRATIONS_DIR / "012_enterprise_oidc_states.sql").read_text("utf-8")
    for required_token in ("sso_oidc_states", "oidc_jwks_uri"):
        assert required_token in m12, f"missing OIDC schema token {required_token!r} in 012 migration"

    m13 = (MIGRATIONS_DIR / "013_enterprise_scim_groups.sql").read_text("utf-8")
    for required_token in ("scim_groups", "scim_group_members"):
        assert required_token in m13, f"missing SCIM Groups schema token {required_token!r} in 013 migration"

    m14 = (MIGRATIONS_DIR / "014_enterprise_saml_scim_ext.sql").read_text("utf-8")
    for required_token in (
        "saml_certificate_pem",
        "saml_sp_entity_id",
        "saml_acs_url",
        "scim_enterprise",
    ):
        assert required_token in m14, f"missing SAML/SCIM ext token {required_token!r} in 014 migration"
    m15 = (MIGRATIONS_DIR / "015_enterprise_saml_states.sql").read_text("utf-8")
    assert "sso_saml_states" in m15, "missing sso_saml_states in 015 migration"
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


def b64url_encode(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def _read_der_tlv(buf: bytes, pos: int) -> tuple[int, bytes, int]:
    tag = buf[pos]
    pos += 1
    length = buf[pos]
    pos += 1
    if length & 0x80:
        num = length & 0x7F
        length = int.from_bytes(buf[pos : pos + num], "big")
        pos += num
    end = pos + length
    return tag, buf[pos:end], end


def rsa_jwk_from_spki_der(der: bytes, kid: str) -> dict:
    tag, top, end = _read_der_tlv(der, 0)
    assert tag == 0x30 and end == len(der), "invalid RSA SPKI DER"
    _, _, pos = _read_der_tlv(top, 0)
    tag, bitstr, _ = _read_der_tlv(top, pos)
    assert tag == 0x03 and bitstr[0] == 0, "invalid RSA SPKI bitstring"
    tag, rsa_seq, _ = _read_der_tlv(bitstr[1:], 0)
    assert tag == 0x30, "invalid RSA key sequence"
    t1, n_bytes, pos2 = _read_der_tlv(rsa_seq, 0)
    t2, e_bytes, _ = _read_der_tlv(rsa_seq, pos2)
    assert t1 == 0x02 and t2 == 0x02, "invalid RSA modulus/exponent integers"
    n_bytes = n_bytes.lstrip(b"\x00") or b"\x00"
    e_bytes = e_bytes.lstrip(b"\x00") or b"\x00"
    return {
        "kty": "RSA",
        "kid": kid,
        "use": "sig",
        "alg": "RS256",
        "n": b64url_encode(n_bytes),
        "e": b64url_encode(e_bytes),
    }


def ed25519_jwk_from_spki_der(der: bytes, kid: str) -> dict:
    tag, top, end = _read_der_tlv(der, 0)
    assert tag == 0x30 and end == len(der), "invalid Ed25519 SPKI DER"
    _, _, pos = _read_der_tlv(top, 0)
    tag, bitstr, _ = _read_der_tlv(top, pos)
    assert tag == 0x03 and bitstr[0] == 0, "invalid Ed25519 SPKI bitstring"
    raw = bitstr[1:]
    assert len(raw) == 32, f"expected 32-byte Ed25519 key, got {len(raw)}"
    return {
        "kty": "OKP",
        "crv": "Ed25519",
        "kid": kid,
        "use": "sig",
        "alg": "EdDSA",
        "x": b64url_encode(raw),
    }


def find_openssl_ed25519() -> str:
    candidates: list[str] = []
    which_exe = shutil.which("openssl")
    if which_exe:
        candidates.append(which_exe)
    for extra in (
        "/opt/homebrew/opt/openssl@3/bin/openssl",
        "/opt/homebrew/bin/openssl",
        "/usr/local/opt/openssl@3/bin/openssl",
        "/usr/local/bin/openssl",
        "/usr/bin/openssl",
    ):
        if extra not in candidates and Path(extra).exists():
            candidates.append(extra)
    for exe in candidates:
        res = subprocess.run(
            [exe, "genpkey", "-algorithm", "Ed25519"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if res.returncode == 0:
            return exe
    raise RuntimeError(f"no openssl binary supporting Ed25519 found in {candidates}")


class OidcKeyring:
    def __init__(self, workdir: Path):
        self.workdir = workdir
        self.openssl = find_openssl_ed25519()
        self._lock = threading.Lock()
        self._counter = 0

        self.rsa_pem = workdir / "oidc_rsa.pem"
        self.ed_pem = workdir / "oidc_ed25519.pem"
        subprocess.run(
            [
                self.openssl,
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
                str(self.rsa_pem),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        rsa_der = subprocess.check_output(
            [self.openssl, "pkey", "-in", str(self.rsa_pem), "-pubout", "-outform", "DER"]
        )
        self.rsa_kid = "rsa-key-1"
        self.rsa_jwk = rsa_jwk_from_spki_der(rsa_der, self.rsa_kid)

        subprocess.run(
            [self.openssl, "genpkey", "-algorithm", "Ed25519", "-out", str(self.ed_pem)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        ed_der = subprocess.check_output(
            [self.openssl, "pkey", "-in", str(self.ed_pem), "-pubout", "-outform", "DER"]
        )
        self.ed_kid = "ed-key-1"
        self.ed_jwk = ed25519_jwk_from_spki_der(ed_der, self.ed_kid)

    def jwks_payload(self) -> dict:
        return {"keys": [self.rsa_jwk, self.ed_jwk]}

    def sign_jwt(self, alg: str, claims: dict) -> str:
        if alg == "RS256":
            kid = self.rsa_kid
            key_path = self.rsa_pem
        elif alg == "EdDSA":
            kid = self.ed_kid
            key_path = self.ed_pem
        else:
            raise ValueError(f"unsupported JWT alg: {alg}")

        header = {"alg": alg, "kid": kid, "typ": "JWT"}
        h_b64 = b64url_encode(json.dumps(header, separators=(",", ":")).encode("utf-8"))
        p_b64 = b64url_encode(json.dumps(claims, separators=(",", ":")).encode("utf-8"))
        signing_input = f"{h_b64}.{p_b64}".encode("ascii")

        with self._lock:
            self._counter += 1
            msg_path = self.workdir / f"jwt_input_{self._counter}.bin"
        try:
            msg_path.write_bytes(signing_input)
            if alg == "RS256":
                sig = subprocess.check_output(
                    [self.openssl, "dgst", "-sha256", "-sign", str(key_path), str(msg_path)]
                )
            else:
                sig = subprocess.check_output(
                    [self.openssl, "pkeyutl", "-sign", "-inkey", str(key_path), "-rawin", "-in", str(msg_path)]
                )
        finally:
            msg_path.unlink(missing_ok=True)
        return f"{h_b64}.{p_b64}.{b64url_encode(sig)}"


class MockOidcIdp:
    def __init__(self, workdir: Path, client_id: str, client_secret: str):
        self.keyring = OidcKeyring(workdir)
        self.client_id = client_id
        self.client_secret = client_secret
        self.pending_codes: dict[str, dict] = {}
        self._lock = threading.Lock()
        parent = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def _send_json(self, status: int, obj: dict) -> None:
                raw = json.dumps(obj).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def do_GET(self):
                if self.path == "/jwks.json":
                    self._send_json(200, parent.keyring.jwks_payload())
                    return
                self._send_json(404, {"error": "not_found"})

            def do_POST(self):
                if self.path != "/token":
                    self._send_json(404, {"error": "not_found"})
                    return
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length).decode("utf-8", errors="replace")
                form = urllib.parse.parse_qs(raw, keep_blank_values=True)
                if form.get("grant_type") != ["authorization_code"]:
                    self._send_json(400, {"error": "unsupported_grant_type"})
                    return
                if form.get("client_id") != [parent.client_id]:
                    self._send_json(401, {"error": "invalid_client"})
                    return
                if form.get("client_secret") != [parent.client_secret]:
                    self._send_json(401, {"error": "invalid_client_secret"})
                    return
                if form.get("redirect_uri") != [parent.redirect_uri]:
                    self._send_json(400, {"error": "invalid_redirect_uri"})
                    return
                code = (form.get("code") or [""])[0]
                code_verifier = (form.get("code_verifier") or [""])[0]
                with parent._lock:
                    record = parent.pending_codes.pop(code, None)
                if record is None:
                    self._send_json(400, {"error": "invalid_grant"})
                    return
                computed_challenge = b64url_encode(
                    hashlib.sha256(code_verifier.encode("ascii")).digest()
                )
                if not hmac.compare_digest(computed_challenge, record["code_challenge"]):
                    self._send_json(400, {"error": "invalid_pkce"})
                    return
                now = int(time.time())
                claims = {
                    "iss": parent.issuer,
                    "sub": record["sub"],
                    "aud": parent.client_id,
                    "nonce": record["nonce"],
                    "iat": now,
                    "exp": now + 300,
                    "email": record["email"],
                    "email_verified": record["email_verified"],
                    "jti": secrets.token_hex(16),
                }
                id_token = parent.keyring.sign_jwt(record["alg"], claims)
                self._send_json(
                    200,
                    {
                        "token_type": "Bearer",
                        "access_token": f"mock-access-{secrets.token_hex(8)}",
                        "id_token": id_token,
                    },
                )

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_port
        self.issuer = f"http://127.0.0.1:{self.port}"
        self.redirect_uri = f"{self.issuer}/callback"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def issue_code(
        self,
        authorization_url: str,
        *,
        email: str,
        sub: str,
        alg: str = "RS256",
        email_verified: bool = True,
    ) -> str:
        parsed = urllib.parse.urlparse(authorization_url)
        params = urllib.parse.parse_qs(parsed.query)
        assert params.get("response_type") == ["code"], f"unexpected response_type: {params}"
        assert params.get("client_id") == [self.client_id], f"unexpected client_id: {params}"
        assert params.get("redirect_uri") == [self.redirect_uri], f"unexpected redirect_uri: {params}"
        assert params.get("code_challenge_method") == ["S256"], f"unexpected PKCE method: {params}"
        code_challenge = (params.get("code_challenge") or [""])[0]
        nonce = (params.get("nonce") or [""])[0]
        state = (params.get("state") or [""])[0]
        assert code_challenge and nonce and state, f"missing OIDC start query params: {params}"

        code = f"auth-code-{secrets.token_urlsafe(16)}"
        with self._lock:
            self.pending_codes[code] = {
                "code_challenge": code_challenge,
                "nonce": nonce,
                "email": email,
                "sub": sub,
                "alg": alg,
                "email_verified": email_verified,
            }
        return code

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


def sign_saml_xml_rsa256(
    openssl_bin: str,
    key_pem: Path,
    cert_pem_str: str,
    *,
    issuer: str,
    email: str,
    assertion_id: str,
    sp_entity: str,
    acs_url: str,
    not_before_unix: int,
    not_on_or_after_unix: int,
    in_response_to: str | None = None,
) -> tuple[str, str]:
    """Build and RSA-SHA256 sign a SAML 2.0 XML Response matching exc-c14n."""
    nb = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(not_before_unix))
    na = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(not_on_or_after_unix))
    ns_samlp = "urn:oasis:names:tc:SAML:2.0:protocol"
    ns_saml = "urn:oasis:names:tc:SAML:2.0:assertion"
    ns_dsig = "http://www.w3.org/2000/09/xmldsig#"
    ns_c14n = "http://www.w3.org/2001/10/xml-exc-c14n#"
    cert_b64 = "".join(
        line.strip() for line in cert_pem_str.splitlines() if not line.startswith("-----")
    )
    irt_attr = f' InResponseTo="{html.escape(in_response_to)}"' if in_response_to else ""
    subject_cond = (
        f'<saml:Subject><saml:NameID>{html.escape(email)}</saml:NameID>'
        f'<saml:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer">'
        f'<saml:SubjectConfirmationData{irt_attr} NotOnOrAfter="{na}" Recipient="{html.escape(acs_url)}"></saml:SubjectConfirmationData>'
        f"</saml:SubjectConfirmation></saml:Subject>"
        f'<saml:Conditions NotBefore="{nb}" NotOnOrAfter="{na}">'
        f"<saml:AudienceRestriction><saml:Audience>{html.escape(sp_entity)}</saml:Audience></saml:AudienceRestriction>"
        f"</saml:Conditions>"
    )
    open_tag = (
        f'<saml:Assertion xmlns:saml="{ns_saml}" ID="{html.escape(assertion_id)}" '
        f'IssueInstant="{nb}" Version="2.0">'
    )
    issuer_el = f"<saml:Issuer>{html.escape(issuer)}</saml:Issuer>"
    c14n_assertion = f"{open_tag}{issuer_el}{subject_cond}</saml:Assertion>".encode("utf-8")
    digest_b64 = base64.b64encode(hashlib.sha256(c14n_assertion).digest()).decode("ascii")

    signed_info = (
        f'<ds:SignedInfo xmlns:ds="{ns_dsig}">'
        f'<ds:CanonicalizationMethod Algorithm="{ns_c14n}"></ds:CanonicalizationMethod>'
        f'<ds:SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"></ds:SignatureMethod>'
        f'<ds:Reference URI="#{html.escape(assertion_id)}">'
        f"<ds:Transforms>"
        f'<ds:Transform Algorithm="http://www.w3.org/2000/09/xmldsig#enveloped-signature"></ds:Transform>'
        f'<ds:Transform Algorithm="{ns_c14n}"></ds:Transform>'
        f"</ds:Transforms>"
        f'<ds:DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></ds:DigestMethod>'
        f"<ds:DigestValue>{digest_b64}</ds:DigestValue>"
        f"</ds:Reference></ds:SignedInfo>"
    )
    sig_raw = subprocess.check_output(
        [openssl_bin, "dgst", "-sha256", "-sign", str(key_pem)],
        input=signed_info.encode("utf-8"),
    )
    sig_b64 = base64.b64encode(sig_raw).decode("ascii")
    sig_el = (
        f'<ds:Signature xmlns:ds="{ns_dsig}">{signed_info}'
        f"<ds:SignatureValue>{sig_b64}</ds:SignatureValue>"
        f"<ds:KeyInfo><ds:X509Data><ds:X509Certificate>{cert_b64}</ds:X509Certificate></ds:X509Data></ds:KeyInfo>"
        f"</ds:Signature>"
    )
    raw_xml = (
        f'<samlp:Response xmlns:samlp="{ns_samlp}" Destination="{html.escape(acs_url)}" '
        f'ID="_resp_{html.escape(assertion_id)}"{irt_attr} IssueInstant="{nb}" Version="2.0">'
        f'<samlp:Status><samlp:StatusCode Value="urn:oasis:names:tc:SAML:2.0:status:Success"/></samlp:Status>'
        f"{open_tag}{issuer_el}{sig_el}{subject_cond}</saml:Assertion>"
        f"</samlp:Response>"
    )
    return base64.b64encode(raw_xml.encode("utf-8")).decode("ascii"), raw_xml


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


_NO_REDIRECT_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirectHandler())


def http_post_no_redirect(base_url: str, path: str, body: bytes, content_type: str, expected: int):
    req = urllib.request.Request(
        f"{base_url}{path}",
        data=body,
        headers={"Content-Type": content_type},
        method="POST",
    )
    try:
        with _NO_REDIRECT_OPENER.open(req, timeout=10) as resp:
            status, hdrs, raw = resp.status, {k.lower(): v for k, v in resp.headers.items()}, resp.read()
    except urllib.error.HTTPError as err:
        status, hdrs, raw = err.code, {k.lower(): v for k, v in err.headers.items()}, err.read()
    assert status == expected, f"POST {path}: expected {expected}, got {status}: {raw!r}"
    return status, hdrs, raw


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

    # 5. Loopback HTTP harness helper roundtrip & OIDC key/JWT crypto self-test
    _run_http_client_self_test()
    with tempfile.TemporaryDirectory(prefix="xcast-oidc-selftest-", dir="/tmp") as td:
        ring = OidcKeyring(Path(td))
        assert ring.rsa_jwk["kty"] == "RSA" and ring.rsa_jwk["alg"] == "RS256"
        assert ring.ed_jwk["kty"] == "OKP" and ring.ed_jwk["crv"] == "Ed25519"
        for alg in ("RS256", "EdDSA"):
            tok = ring.sign_jwt(alg, {"iss": "https://idp.example", "sub": "u1", "nonce": "n1"})
            assert len(tok.split(".")) == 3

    # 6. SQL migration static sanity + Track 4/OIDC/SCIM schema tokens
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


def http_req_full(
    base_url: str,
    method: str,
    path: str,
    body=None,
    token: str | None = None,
    extra_headers: dict[str, str] | None = None,
    expected: int | tuple[int, ...] | None = None,
):
    data = (
        None
        if body is None
        else (bytes(body) if isinstance(body, (bytes, bytearray)) else json.dumps(body).encode("utf-8"))
    )
    headers: dict[str, str] = {}
    if data is not None and "Content-Type" not in (extra_headers or {}):
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if extra_headers:
        headers.update(extra_headers)
    req = urllib.request.Request(f"{base_url}{path}", data=data, headers=headers, method=method)
    try:
        with _DIRECT_OPENER.open(req, timeout=10) as resp:
            status, raw, resp_headers = resp.status, resp.read(), {k.lower(): v for k, v in resp.headers.items()}
    except urllib.error.HTTPError as err:
        status, raw, resp_headers = err.code, err.read(), {k.lower(): v for k, v in err.headers.items()}
    if expected is not None:
        allowed = (expected,) if isinstance(expected, int) else expected
        assert status in allowed, f"{method} {path}: expected {allowed}, got {status}: {raw!r}"
    if not raw:
        return status, None, resp_headers
    try:
        return status, json.loads(raw), resp_headers
    except json.JSONDecodeError:
        return status, raw.decode("utf-8", errors="replace"), resp_headers


def http_req(
    base_url: str,
    method: str,
    path: str,
    body=None,
    token: str | None = None,
    extra_headers: dict[str, str] | None = None,
    expected: int | tuple[int, ...] | None = None,
):
    status, parsed, _ = http_req_full(
        base_url,
        method,
        path,
        body=body,
        token=token,
        extra_headers=extra_headers,
        expected=expected,
    )
    return status, parsed


def assert_scim_headers(resp_headers: dict[str, str], label: str) -> None:
    ct = resp_headers.get("content-type", "").lower()
    cc = resp_headers.get("cache-control", "").lower()
    assert "application/scim+json" in ct, f"{label}: expected application/scim+json Content-Type, got {ct!r}"
    assert "no-store" in cc, f"{label}: expected Cache-Control no-store, got {cc!r}"


def assert_no_store_headers(resp_headers: dict[str, str], label: str) -> None:
    cc = resp_headers.get("cache-control", "").lower()
    assert "no-store" in cc, f"{label}: expected Cache-Control no-store, got {cc!r}"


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
    idp = None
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
            pg_image = os.environ.get("XCAST_PG_IMAGE", "postgres:17-alpine")
            docker_id = subprocess.check_output(
                ["docker", "run", "-d", "-P", "-e", "POSTGRES_PASSWORD=postgres", pg_image],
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
            "XCAST_ALLOW_INSECURE_OIDC_LOOPBACK": "1",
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

        # SAML 2.0 XML-DSig (RSA-SHA256 X.509 cert pinning, exc-c14n, form-urlencoded binding, replay & tamper checks)
        saml_key_pem = artifacts / "saml_idp_key.pem"
        saml_cert_pem_path = artifacts / "saml_idp_cert.pem"
        subprocess.run(
            [
                find_openssl_ed25519(),
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                str(saml_key_pem),
                "-out",
                str(saml_cert_pem_path),
                "-days",
                "2",
                "-subj",
                "/CN=idp.corp.example",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        saml_cert_pem = saml_cert_pem_path.read_text("utf-8")
        cert_der = subprocess.check_output(
            [find_openssl_ed25519(), "x509", "-in", str(saml_cert_pem_path), "-outform", "DER"]
        )
        expected_cert_sha = hashlib.sha256(cert_der).hexdigest()
        saml_sp_entity = "https://sp.xcast.corp.example"
        saml_acs_url = f"{base_url}/v1/sso/{team_id}/acs"
        http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {
                "protocol": "saml",
                "entity_id": "https://idp.corp.example/saml",
                "sso_url": "https://idp.corp.example/saml/sso",
                "saml_certificate_pem": saml_cert_pem,
                "saml_sp_entity_id": saml_sp_entity,
                "saml_acs_url": saml_acs_url,
                "enforced": True,
                "default_role": "member",
            },
            owner_tok,
            expected=204,
        )
        _, saml_cfg = http_req(base_url, "GET", f"/v1/teams/{team_id}/sso", token=owner_tok, expected=200)
        assert saml_cfg["saml_xml_configured"] is True and saml_cfg["certificate_sha256"] == expected_cert_sha, saml_cfg
        assert saml_cfg["saml_sp_entity_id"] == saml_sp_entity and saml_cfg["saml_acs_url"] == saml_acs_url, saml_cfg

        saml_b64, saml_raw_xml = sign_saml_xml_rsa256(
            find_openssl_ed25519(),
            saml_key_pem,
            saml_cert_pem,
            issuer="https://idp.corp.example/saml",
            email="Saml-Xml-User@corp.example",
            assertion_id="_saml_live_1",
            sp_entity=saml_sp_entity,
            acs_url=saml_acs_url,
            not_before_unix=now - 30,
            not_on_or_after_unix=now + 180,
        )
        saml_form = urllib.parse.urlencode({"SAMLResponse": saml_b64, "device_name": "SAML XML Live"}).encode("utf-8")
        _, saml_acs_resp = http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/acs",
            saml_form,
            extra_headers={"Content-Type": "application/x-www-form-urlencoded"},
            expected=200,
        )
        _, saml_acct = http_req(base_url, "GET", "/v1/account", token=saml_acs_resp["token"], expected=200)
        assert saml_acct["email"] == "saml-xml-user@corp.example"
        # Replayed assertion & tampered XML must fail 401
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/acs",
            saml_form,
            extra_headers={"Content-Type": "application/x-www-form-urlencoded"},
            expected=401,
        )
        tampered_saml_b64 = base64.b64encode(
            saml_raw_xml.replace("_saml_live_1", "_saml_live_2").replace("Saml-Xml-User@corp.example", "evil@corp.example").encode("utf-8")
        ).decode("ascii")
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/acs",
            {"saml_response": tampered_saml_b64},
            expected=401,
        )

        # SP-initiated SAML 2.0 metadata + AuthnRequest redirect + InResponseTo check + 303 redirect + one-time exchange
        _, saml_meta, meta_hdrs = http_req_full(base_url, "GET", f"/v1/sso/{team_id}/saml/metadata", expected=200)
        assert "application/samlmetadata+xml" in meta_hdrs.get("content-type", ""), meta_hdrs
        assert "<md:EntityDescriptor" in saml_meta and saml_sp_entity in saml_meta and saml_acs_url in saml_meta and "HTTP-POST" in saml_meta, saml_meta
        sp_redirect = "http://127.0.0.1:18443/callback"
        _, sp_start, start_hdrs = http_req_full(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/saml/start",
            {"redirect_uri": sp_redirect},
            expected=200,
        )
        assert start_hdrs.get("cache-control") == "no-store", start_hdrs
        sp_auth_parsed = urllib.parse.urlparse(sp_start["authorization_url"])
        sp_params = urllib.parse.parse_qs(sp_auth_parsed.query)
        assert sp_params.get("RelayState") == [sp_start["state"]], sp_params
        authn_xml = zlib.decompress(base64.b64decode(sp_params["SAMLRequest"][0]), -zlib.MAX_WBITS).decode("utf-8")
        assert f'ID="{sp_start["request_id"]}"' in authn_xml, authn_xml
        assert f'AssertionConsumerServiceURL="{saml_acs_url}"' in authn_xml and saml_sp_entity in authn_xml, authn_xml

        wrong_irt_b64, _ = sign_saml_xml_rsa256(
            find_openssl_ed25519(),
            saml_key_pem,
            saml_cert_pem,
            issuer="https://idp.corp.example/saml",
            email="sp-saml-user@corp.example",
            assertion_id="_saml_sp_wrong_irt",
            sp_entity=saml_sp_entity,
            acs_url=saml_acs_url,
            not_before_unix=now - 30,
            not_on_or_after_unix=now + 180,
            in_response_to="_wrong_req_id",
        )
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/acs",
            urllib.parse.urlencode({"SAMLResponse": wrong_irt_b64, "RelayState": sp_start["state"]}).encode("utf-8"),
            extra_headers={"Content-Type": "application/x-www-form-urlencoded"},
            expected=401,
        )

        sp_saml_b64, _ = sign_saml_xml_rsa256(
            find_openssl_ed25519(),
            saml_key_pem,
            saml_cert_pem,
            issuer="https://idp.corp.example/saml",
            email="sp-saml-user@corp.example",
            assertion_id="_saml_sp_live_1",
            sp_entity=saml_sp_entity,
            acs_url=saml_acs_url,
            not_before_unix=now - 30,
            not_on_or_after_unix=now + 180,
            in_response_to=sp_start["request_id"],
        )
        sp_form = urllib.parse.urlencode({"SAMLResponse": sp_saml_b64, "RelayState": sp_start["state"]}).encode("utf-8")
        _, acs_hdrs, _ = http_post_no_redirect(
            base_url,
            f"/v1/sso/{team_id}/acs",
            sp_form,
            "application/x-www-form-urlencoded",
            303,
        )
        assert acs_hdrs.get("cache-control") == "no-store", acs_hdrs
        loc = acs_hdrs.get("location", "")
        assert loc.startswith(f"{sp_redirect}?"), loc
        loc_q = urllib.parse.parse_qs(urllib.parse.urlparse(loc).query)
        assert loc_q.get("state") == [sp_start["state"]], loc_q
        ex_code = loc_q["code"][0]
        _, sp_tok_resp = http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/saml/exchange",
            {"code": ex_code, "state": sp_start["state"], "device_name": "SAML SP Live"},
            expected=200,
        )
        _, sp_acct = http_req(base_url, "GET", "/v1/account", token=sp_tok_resp["token"], expected=200)
        assert sp_acct["email"] == "sp-saml-user@corp.example", sp_acct
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/saml/exchange",
            {"code": ex_code, "state": sp_start["state"], "device_name": "SAML SP Live"},
            expected=401,
        )

        # SAML IdP Metadata XML import (POST /v1/teams/{team}/sso/import-metadata): valid import, preservation, RBAC & XXE rejection
        cert_b64_raw = "".join(
            line.strip() for line in saml_cert_pem.splitlines() if not line.startswith("-----")
        )
        imported_entity_id = "https://idp-imported.corp.example/saml"
        imported_redirect_url = "https://idp-imported.corp.example/sso/redirect"
        idp_metadata_xml = (
            '<?xml version="1.0" encoding="UTF-8"?>'
            f'<md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" entityID="{imported_entity_id}">'
            '<md:IDPSSODescriptor protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">'
            '<md:KeyDescriptor use="encryption"><ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">'
            '<ds:X509Data><ds:X509Certificate>IGNORED_ENCRYPTION_CERT</ds:X509Certificate></ds:X509Data></ds:KeyInfo></md:KeyDescriptor>'
            '<md:KeyDescriptor use="signing"><ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">'
            f'<ds:X509Data><ds:X509Certificate>\n{cert_b64_raw[:64]}\n{cert_b64_raw[64:]}\n</ds:X509Certificate></ds:X509Data></ds:KeyInfo></md:KeyDescriptor>'
            '<md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="https://idp-imported.corp.example/sso/post"/>'
            f'<md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="{imported_redirect_url}"/>'
            '</md:IDPSSODescriptor></md:EntityDescriptor>'
        )
        # Member and auditor cannot import SSO metadata
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/sso/import-metadata",
            {"metadata_xml": idp_metadata_xml},
            member_tok,
            expected=403,
        )
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/sso/import-metadata",
            {"metadata_xml": idp_metadata_xml},
            auditor_tok,
            expected=403,
        )
        # XXE / DOCTYPE and invalid certificate rejected with 400
        xxe_metadata = f'<!DOCTYPE md:EntityDescriptor [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>{idp_metadata_xml}'
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/sso/import-metadata",
            {"metadata_xml": xxe_metadata},
            owner_tok,
            expected=400,
        )
        bad_cert_metadata = idp_metadata_xml.replace(cert_b64_raw[:64], "!!!bad-base64!!!")
        http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/sso/import-metadata",
            {"metadata_xml": bad_cert_metadata},
            owner_tok,
            expected=400,
        )
        # Valid import omitting optional fields preserves enforced/default_role/sp_entity_id/acs_url
        _, imported_sso = http_req(
            base_url,
            "POST",
            f"/v1/teams/{team_id}/sso/import-metadata",
            {"metadata_xml": idp_metadata_xml},
            owner_tok,
            expected=200,
        )
        assert imported_sso["configured"] is True and imported_sso["protocol"] == "saml", imported_sso
        assert imported_sso["entity_id"] == imported_entity_id, imported_sso
        assert imported_sso["sso_url"] == imported_redirect_url, imported_sso
        assert imported_sso["certificate_sha256"] == expected_cert_sha, imported_sso
        assert imported_sso["saml_xml_configured"] is True, imported_sso
        assert imported_sso["enforced"] is True and imported_sso["default_role"] == "member", imported_sso
        assert imported_sso["saml_sp_entity_id"] == saml_sp_entity and imported_sso["saml_acs_url"] == saml_acs_url, imported_sso
        _, imported_sso_get = http_req(base_url, "GET", f"/v1/teams/{team_id}/sso", token=owner_tok, expected=200)
        assert imported_sso_get["entity_id"] == imported_entity_id and imported_sso_get["sso_url"] == imported_redirect_url, imported_sso_get
        # Live ACS verification using the newly imported IdP metadata issuer & cert
        imported_saml_b64, _ = sign_saml_xml_rsa256(
            find_openssl_ed25519(),
            saml_key_pem,
            saml_cert_pem,
            issuer=imported_entity_id,
            email="imported-meta-user@corp.example",
            assertion_id="_saml_imported_meta_1",
            sp_entity=saml_sp_entity,
            acs_url=saml_acs_url,
            not_before_unix=now - 30,
            not_on_or_after_unix=now + 180,
        )
        _, imported_acs_resp = http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/acs",
            urllib.parse.urlencode({"SAMLResponse": imported_saml_b64}).encode("utf-8"),
            extra_headers={"Content-Type": "application/x-www-form-urlencoded"},
            expected=200,
        )
        _, imported_acct = http_req(base_url, "GET", "/v1/account", token=imported_acs_resp["token"], expected=200)
        assert imported_acct["email"] == "imported-meta-user@corp.example", imported_acct

        _, scim_tok_obj = http_req(base_url, "POST", f"/v1/teams/{team_id}/scim-tokens", {"label": "okta-prod"}, owner_tok, expected=201)
        scim_tok = scim_tok_obj["token"]

        # SCIM 2.0 RFC 7644 §4 Discovery Endpoints (unauthenticated + valid bearer + invalid bearer 401)
        _, spc_pub, spc_pub_hdrs = http_req_full(base_url, "GET", "/v1/scim/v2/ServiceProviderConfig", expected=200)
        assert_scim_headers(spc_pub_hdrs, "GET /v1/scim/v2/ServiceProviderConfig (public)")
        assert spc_pub["schemas"] == ["urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig"], spc_pub
        assert spc_pub["patch"]["supported"] is True
        assert spc_pub["bulk"] == {"supported": True, "maxOperations": 100, "maxPayloadSize": 1048576}, spc_pub
        assert spc_pub["filter"] == {"supported": True, "maxResults": 200}, spc_pub
        assert spc_pub["changePassword"]["supported"] is False
        assert spc_pub["sort"]["supported"] is False
        assert spc_pub["etag"]["supported"] is False
        assert spc_pub["authenticationSchemes"][0]["type"] == "oauthbearertoken", spc_pub

        _, spc_auth, spc_auth_hdrs = http_req_full(
            base_url, "GET", "/v1/scim/v2/ServiceProviderConfig", token=scim_tok, expected=200
        )
        assert_scim_headers(spc_auth_hdrs, "GET /v1/scim/v2/ServiceProviderConfig (bearer)")
        assert spc_auth == spc_pub
        _, _, spc_bad_hdrs = http_req_full(
            base_url,
            "GET",
            "/v1/scim/v2/ServiceProviderConfig",
            token="invalid-scim-bearer-token-0000000000000000",
            expected=401,
        )
        assert_scim_headers(spc_bad_hdrs, "GET /v1/scim/v2/ServiceProviderConfig (invalid bearer)")

        _, rts, rts_hdrs = http_req_full(base_url, "GET", "/v1/scim/v2/ResourceTypes", token=scim_tok, expected=200)
        assert_scim_headers(rts_hdrs, "GET /v1/scim/v2/ResourceTypes")
        assert rts["schemas"] == ["urn:ietf:params:scim:api:messages:2.0:ListResponse"] and rts["totalResults"] == 2, rts
        rt_by_id = {rt["id"]: rt for rt in rts["Resources"]}
        assert set(rt_by_id.keys()) == {"User", "Group"}, rt_by_id
        assert rt_by_id["User"]["schemaExtensions"] == [
            {"schema": "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User", "required": False}
        ], rt_by_id["User"]
        _, rt_user, rt_user_hdrs = http_req_full(base_url, "GET", "/v1/scim/v2/ResourceTypes/User", expected=200)
        assert_scim_headers(rt_user_hdrs, "GET /v1/scim/v2/ResourceTypes/User")
        assert rt_user["id"] == "User"
        http_req_full(base_url, "GET", "/v1/scim/v2/ResourceTypes/Unknown", expected=404)

        _, schemas_doc, schemas_hdrs = http_req_full(base_url, "GET", "/v1/scim/v2/Schemas", token=scim_tok, expected=200)
        assert_scim_headers(schemas_hdrs, "GET /v1/scim/v2/Schemas")
        assert schemas_doc["schemas"] == ["urn:ietf:params:scim:api:messages:2.0:ListResponse"] and schemas_doc["totalResults"] == 3, schemas_doc
        schema_ids = [s["id"] for s in schemas_doc["Resources"]]
        assert schema_ids == [
            "urn:ietf:params:scim:schemas:core:2.0:User",
            "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User",
            "urn:ietf:params:scim:schemas:core:2.0:Group",
        ], schema_ids
        _, user_schema, user_schema_hdrs = http_req_full(
            base_url,
            "GET",
            "/v1/scim/v2/Schemas/urn:ietf:params:scim:schemas:core:2.0:User",
            expected=200,
        )
        assert_scim_headers(user_schema_hdrs, "GET /v1/scim/v2/Schemas/{id}")
        assert user_schema["id"] == "urn:ietf:params:scim:schemas:core:2.0:User"
        http_req_full(base_url, "GET", "/v1/scim/v2/Schemas/urn:unknown", expected=404)
        # SCIM verified-domain enforcement & Enterprise User Extension & RFC 7644 patch validation
        ent_schema = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User"
        http_req(base_url, "POST", "/v1/scim/v2/Users", {"userName": "outsider@unverified.example", "active": True, "xcastRole": "member"}, scim_tok, expected=403)
        _, scim_created, scim_created_hdrs = http_req_full(
            base_url,
            "POST",
            "/v1/scim/v2/Users",
            {
                "schemas": ["urn:ietf:params:scim:schemas:core:2.0:User", ent_schema],
                "userName": "scim-user@corp.example",
                "externalId": "scim-ext-1",
                "active": True,
                "xcastRole": "member",
                ent_schema: {
                    "employeeNumber": "E-1001",
                    "department": "Engineering",
                    "organization": "XCast Corp",
                    "manager": {"value": "mgr-001", "displayName": "VP Eng"},
                },
            },
            scim_tok,
            extra_headers={"Content-Type": "application/scim+json"},
            expected=201,
        )
        assert_scim_headers(scim_created_hdrs, "POST /v1/scim/v2/Users Enterprise")
        assert scim_created["userName"] == "scim-user@corp.example" and scim_created["active"] is True
        assert ent_schema in scim_created["schemas"]
        assert scim_created[ent_schema]["employeeNumber"] == "E-1001"
        assert scim_created[ent_schema]["department"] == "Engineering"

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

        # SCIM 2.0 Users GET/filter & Enterprise User PATCH & Groups CRUD/PATCH + Bulk
        scim_user_id = str(scim_created["id"])
        _, scim_ent_patched, _ = http_req_full(
            base_url,
            "PATCH",
            f"/v1/scim/v2/Users/{scim_user_id}",
            {
                "Operations": [
                    {"op": "replace", "path": f"{ent_schema}:department", "value": "Security"},
                    {"op": "remove", "path": f"{ent_schema}:organization"},
                ]
            },
            scim_tok,
            extra_headers={"Content-Type": "application/scim+json"},
            expected=200,
        )
        assert scim_ent_patched[ent_schema]["department"] == "Security"
        assert "organization" not in scim_ent_patched[ent_schema]
        _, scim_get, scim_get_hdrs = http_req_full(base_url, "GET", f"/v1/scim/v2/Users/{scim_user_id}", token=scim_tok, expected=200)
        assert_scim_headers(scim_get_hdrs, "GET /v1/scim/v2/Users/{id}")
        assert scim_get["id"] == scim_user_id and scim_get["userName"] == "scim-user@corp.example"
        assert scim_get[ent_schema]["department"] == "Security" and "organization" not in scim_get[ent_schema]

        _, scim_filt, scim_filt_hdrs = http_req_full(
            base_url,
            "GET",
            "/v1/scim/v2/Users?filter=userName%20eq%20%22scim-user%40corp.example%22",
            token=scim_tok,
            expected=200,
        )
        assert_scim_headers(scim_filt_hdrs, "GET /v1/scim/v2/Users?filter=...")
        assert scim_filt["totalResults"] == 1 and scim_filt["Resources"][0]["id"] == scim_user_id

        _, scim_bad_filt, scim_bad_hdrs = http_req_full(
            base_url,
            "GET",
            "/v1/scim/v2/Users?filter=invalid",
            token=scim_tok,
            expected=400,
        )
        assert_scim_headers(scim_bad_hdrs, "GET /v1/scim/v2/Users?filter=invalid")
        assert scim_bad_filt.get("scimType") == "invalidFilter", f"unexpected invalid filter error: {scim_bad_filt}"

        _, grp_created, grp_created_hdrs = http_req_full(
            base_url,
            "POST",
            "/v1/scim/v2/Groups",
            {
                "schemas": ["urn:ietf:params:scim:schemas:core:2.0:Group"],
                "displayName": "Engineering",
                "externalId": "grp-eng-1",
                "members": [{"value": member_id}, {"value": scim_user_id}],
            },
            scim_tok,
            extra_headers={"Content-Type": "application/scim+json"},
            expected=201,
        )
        assert_scim_headers(grp_created_hdrs, "POST /v1/scim/v2/Groups")
        group_id = str(grp_created["id"])
        assert {m["value"] for m in grp_created["members"]} == {member_id, scim_user_id}

        _, grp_dup, grp_dup_hdrs = http_req_full(
            base_url,
            "POST",
            "/v1/scim/v2/Groups",
            {"displayName": "Engineering"},
            scim_tok,
            expected=409,
        )
        assert_scim_headers(grp_dup_hdrs, "POST /v1/scim/v2/Groups duplicate")
        assert grp_dup.get("scimType") == "uniqueness", f"unexpected duplicate group error: {grp_dup}"

        _, grp_list, grp_list_hdrs = http_req_full(base_url, "GET", "/v1/scim/v2/Groups", token=scim_tok, expected=200)
        assert_scim_headers(grp_list_hdrs, "GET /v1/scim/v2/Groups")
        assert grp_list["totalResults"] == 1 and grp_list["Resources"][0]["id"] == group_id

        _, grp_filt, _ = http_req_full(
            base_url,
            "GET",
            "/v1/scim/v2/Groups?filter=displayName%20eq%20%22Engineering%22",
            token=scim_tok,
            expected=200,
        )
        assert grp_filt["totalResults"] == 1 and grp_filt["Resources"][0]["id"] == group_id

        _, grp_get, grp_get_hdrs = http_req_full(base_url, "GET", f"/v1/scim/v2/Groups/{group_id}", token=scim_tok, expected=200)
        assert_scim_headers(grp_get_hdrs, "GET /v1/scim/v2/Groups/{id}")
        assert grp_get["displayName"] == "Engineering"

        _, grp_patched, grp_patched_hdrs = http_req_full(
            base_url,
            "PATCH",
            f"/v1/scim/v2/Groups/{group_id}",
            {
                "schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
                "Operations": [
                    {"op": "replace", "path": "displayName", "value": "Platform Engineering"},
                    {"op": "add", "path": "members", "value": [{"value": auditor_id}]},
                    {"op": "remove", "path": f'members[value eq "{member_id}"]'},
                ],
            },
            scim_tok,
            expected=200,
        )
        assert_scim_headers(grp_patched_hdrs, "PATCH /v1/scim/v2/Groups/{id} add/remove")
        assert grp_patched["displayName"] == "Platform Engineering"
        assert {m["value"] for m in grp_patched["members"]} == {scim_user_id, auditor_id}

        _, grp_replaced_members, _ = http_req_full(
            base_url,
            "PATCH",
            f"/v1/scim/v2/Groups/{group_id}",
            {
                "Operations": [
                    {"op": "replace", "path": "members", "value": [{"value": member_id}, {"value": scim_user_id}]},
                ]
            },
            scim_tok,
            expected=200,
        )
        assert {m["value"] for m in grp_replaced_members["members"]} == {member_id, scim_user_id}

        _, grp_put, grp_put_hdrs = http_req_full(
            base_url,
            "PUT",
            f"/v1/scim/v2/Groups/{group_id}",
            {
                "displayName": "Core Engineering",
                "externalId": "grp-core-1",
                "members": [{"value": member_id}, {"value": scim_user_id}],
            },
            scim_tok,
            expected=200,
        )
        assert_scim_headers(grp_put_hdrs, "PUT /v1/scim/v2/Groups/{id}")
        assert grp_put["displayName"] == "Core Engineering" and grp_put["externalId"] == "grp-core-1"
        assert {m["value"] for m in grp_put["members"]} == {member_id, scim_user_id}

        http_req(base_url, "DELETE", f"/v1/scim/v2/Users/{scim_user_id}", token=scim_tok, expected=204)
        _, grp_after_user_del = http_req(base_url, "GET", f"/v1/scim/v2/Groups/{group_id}", token=scim_tok, expected=200)
        assert {m["value"] for m in grp_after_user_del["members"]} == {member_id}, (
            f"expected deleted user removed from group members, got {grp_after_user_del['members']}"
        )

        http_req(base_url, "DELETE", f"/v1/scim/v2/Groups/{group_id}", token=scim_tok, expected=204)
        http_req(base_url, "GET", f"/v1/scim/v2/Groups/{group_id}", token=scim_tok, expected=404)

        # SCIM 2.0 /Bulk endpoint (RFC 7644 §3.7) with bulkId references & failOnErrors early termination
        _, bulk_resp, bulk_hdrs = http_req_full(
            base_url,
            "POST",
            "/v1/scim/v2/Bulk",
            {
                "schemas": ["urn:ietf:params:scim:api:messages:2.0:BulkRequest"],
                "failOnErrors": 1,
                "Operations": [
                    {
                        "method": "POST",
                        "path": "/Users",
                        "bulkId": "u1",
                        "data": {
                            "userName": "bulk-user@corp.example",
                            "active": True,
                            "xcastRole": "member",
                            ent_schema: {"department": "Infra", "costCenter": "CC-9"},
                        },
                    },
                    {
                        "method": "POST",
                        "path": "/Groups",
                        "bulkId": "g1",
                        "data": {
                            "displayName": "Bulk Security",
                            "members": [{"value": "bulkId:u1"}],
                        },
                    },
                    {
                        "method": "PATCH",
                        "path": "/Users/bulkId:u1",
                        "data": {
                            "Operations": [
                                {"op": "replace", "path": f"{ent_schema}:division", "value": "Cloud"}
                            ]
                        },
                    },
                    {"method": "DELETE", "path": "/Groups/bulkId:g1"},
                    {"method": "DELETE", "path": "/Users/bulkId:u1"},
                ],
            },
            scim_tok,
            extra_headers={"Content-Type": "application/scim+json"},
            expected=200,
        )
        assert_scim_headers(bulk_hdrs, "POST /v1/scim/v2/Bulk")
        assert bulk_resp["schemas"] == ["urn:ietf:params:scim:api:messages:2.0:BulkResponse"], bulk_resp
        assert [op["status"] for op in bulk_resp["Operations"]] == ["201", "201", "200", "204", "204"], bulk_resp
        assert bulk_resp["Operations"][0]["bulkId"] == "u1" and "/v1/scim/v2/Users/" in bulk_resp["Operations"][0]["location"]

        _, bulk_fail, _ = http_req_full(
            base_url,
            "POST",
            "/v1/scim/v2/Bulk",
            {
                "schemas": ["urn:ietf:params:scim:api:messages:2.0:BulkRequest"],
                "failOnErrors": 1,
                "Operations": [
                    {
                        "method": "POST",
                        "path": "/Users",
                        "bulkId": "bad",
                        "data": {"userName": "outsider@unverified.example", "active": True, "xcastRole": "member"},
                    },
                    {
                        "method": "POST",
                        "path": "/Users",
                        "bulkId": "never",
                        "data": {"userName": "never-created@corp.example", "active": True, "xcastRole": "member"},
                    },
                ],
            },
            scim_tok,
            extra_headers={"Content-Type": "application/scim+json"},
            expected=200,
        )
        assert len(bulk_fail["Operations"]) == 1 and bulk_fail["Operations"][0]["status"] == "403", bulk_fail

        # R12: OIDC PKCE + RS256/EdDSA JWKS SSO verification (after SAML ACS check above)
        oidc_client_id = "xcast-oidc-live-client"
        oidc_client_secret = "oidc-live-client-secret-987654"
        idp = MockOidcIdp(artifacts, oidc_client_id, oidc_client_secret)
        oidc_cfg_base = {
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
        http_req(
            base_url,
            "PUT",
            f"/v1/teams/{team_id}/sso",
            {**oidc_cfg_base, "oidc_client_secret": oidc_client_secret},
            owner_tok,
            expected=204,
        )
        _, sso_cfg_1 = http_req(base_url, "GET", f"/v1/teams/{team_id}/sso", token=owner_tok, expected=200)
        assert "oidc_client_secret" not in sso_cfg_1
        assert sso_cfg_1["protocol"] == "oidc" and sso_cfg_1["oidc_has_client_secret"] is True

        # Second PUT omitting oidc_client_secret must preserve existing secret (verified by mock IdP /token)
        http_req(base_url, "PUT", f"/v1/teams/{team_id}/sso", oidc_cfg_base, owner_tok, expected=204)
        _, sso_cfg_2 = http_req(base_url, "GET", f"/v1/teams/{team_id}/sso", token=owner_tok, expected=200)
        assert "oidc_client_secret" not in sso_cfg_2 and sso_cfg_2["oidc_has_client_secret"] is True

        # Flow 1: RS256 ID token + state replay prevention
        _, start_rsa, start_rsa_hdrs = http_req_full(base_url, "POST", f"/v1/sso/{team_id}/oidc/start", {}, expected=200)
        assert_no_store_headers(start_rsa_hdrs, "POST /v1/sso/{team}/oidc/start")
        code_rsa = idp.issue_code(start_rsa["authorization_url"], email="oidc-rsa@corp.example", sub="sub-rsa-1", alg="RS256")
        _, cb_rsa, cb_rsa_hdrs = http_req_full(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/oidc/callback",
            {"code": code_rsa, "state": start_rsa["state"]},
            expected=200,
        )
        assert_no_store_headers(cb_rsa_hdrs, "POST /v1/sso/{team}/oidc/callback")
        assert cb_rsa["email"] == "oidc-rsa@corp.example" and str(cb_rsa["team_id"]) == team_id
        _, oidc_rsa_acct = http_req(base_url, "GET", "/v1/account", token=cb_rsa["token"], expected=200)
        assert oidc_rsa_acct["email"] == "oidc-rsa@corp.example"
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/oidc/callback",
            {"code": code_rsa, "state": start_rsa["state"]},
            expected=401,
        )

        # Flow 2: EdDSA ID token
        _, start_ed, start_ed_hdrs = http_req_full(base_url, "POST", f"/v1/sso/{team_id}/oidc/start", {}, expected=200)
        assert_no_store_headers(start_ed_hdrs, "POST /v1/sso/{team}/oidc/start (EdDSA)")
        code_ed = idp.issue_code(start_ed["authorization_url"], email="oidc-ed@corp.example", sub="sub-ed-1", alg="EdDSA")
        _, cb_ed, cb_ed_hdrs = http_req_full(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/oidc/callback",
            {"code": code_ed, "state": start_ed["state"]},
            expected=200,
        )
        assert_no_store_headers(cb_ed_hdrs, "POST /v1/sso/{team}/oidc/callback (EdDSA)")
        assert cb_ed["email"] == "oidc-ed@corp.example"
        http_req(base_url, "GET", "/v1/account", token=cb_ed["token"], expected=200)

        # Flow 3: Unverified domain rejected (403)
        _, start_unv = http_req(base_url, "POST", f"/v1/sso/{team_id}/oidc/start", {}, expected=200)
        code_unv = idp.issue_code(start_unv["authorization_url"], email="outsider@unverified.example", sub="sub-unv-1", alg="RS256")
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/oidc/callback",
            {"code": code_unv, "state": start_unv["state"]},
            expected=403,
        )

        # Flow 4: Disabled team member rejected (403)
        http_req(
            base_url,
            "PATCH",
            f"/v1/scim/v2/Users/{cb_rsa['account_id']}",
            {"Operations": [{"op": "replace", "path": "active", "value": False}]},
            scim_tok,
            expected=200,
        )
        _, start_dis = http_req(base_url, "POST", f"/v1/sso/{team_id}/oidc/start", {}, expected=200)
        code_dis = idp.issue_code(start_dis["authorization_url"], email="oidc-rsa@corp.example", sub="sub-rsa-1", alg="RS256")
        http_req(
            base_url,
            "POST",
            f"/v1/sso/{team_id}/oidc/callback",
            {"code": code_dis, "state": start_dis["state"]},
            expected=403,
        )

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
        assert any(row["action"].startswith("scim.group") for row in asc), (
            f"missing scim.group.* audit events in {[r['action'] for r in asc]}"
        )
        assert any(row["action"].startswith("sso.oidc") for row in asc), (
            f"missing sso.oidc.* audit events in {[r['action'] for r in asc]}"
        )
        assert any(row["action"] == "sso.import_metadata" for row in asc), (
            f"missing sso.import_metadata audit event in {[r['action'] for r in asc]}"
        )
        _, auditor_audit = http_req(base_url, "GET", f"/v1/teams/{team_id}/audit-logs?limit=500", token=auditor_tok, expected=200)
        auditor_asc = parse_and_verify_audit_response(auditor_audit, team_id)
        assert len(auditor_asc) == len(asc)
        _, web_js = http_req(base_url, "GET", "/store/app.js", expected=200)
        assert isinstance(web_js, str) and "enterprisePanel" in web_js and "/saml/metadata" in web_js and "/sso/import-metadata" in web_js and "/audit-logs/prune" in web_js, "store web console missing Enterprise Admin module"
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
        if idp is not None:
            idp.close()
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
