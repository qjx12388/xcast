#!/usr/bin/env python3
"""Exercise registry publishing against an isolated, disposable PostgreSQL container."""
import hashlib
import argparse
import io
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]


def run(*args, **kwargs):
    return subprocess.run(args, check=True, text=True, capture_output=True, **kwargs).stdout.strip()


def request(base, path, token=None, data=None, min_version="0.1.0"):
    headers = {}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if data is not None:
        headers["X-XCast-Min-Version"] = min_version
    req = urllib.request.Request(base + path, data=data, headers=headers)
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=10) as response:
            return response.status, response.headers, response.read()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.headers, exc.read()


def archive_for(version):
    data = io.BytesIO()
    manifest = json.dumps({"name": "store-fixture", "version": version,
                           "commands": [{"name": "hello", "mode": "view"}]}).encode()
    with tarfile.open(fileobj=data, mode="w:gz") as archive:
        for name, content in (("package.json", manifest), ("dist/hello.js", b"fixture")):
            info = tarfile.TarInfo(name)
            info.size = len(content)
            archive.addfile(info, io.BytesIO(content))
    return data.getvalue()


def json_request(base, path, token=None, method="GET", data=None):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(base + path, method=method, headers=headers,
                                 data=None if data is None else json.dumps(data).encode())
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=10) as response:
            if "/shared" in path:
                assert response.headers.get("Cache-Control") == "no-store"
            body = response.read()
            return response.status, json.loads(body) if body else None
    except urllib.error.HTTPError as exc:
        if "/shared" in path:
            assert exc.headers.get("Cache-Control") == "no-store"
        return exc.code, exc.read().decode()


def check_sharing(base, first, second, desktop, env, temp, native_output=None):
    status, team = json_request(base, "/v1/teams", first, "POST", {"name": "Sharing acceptance"})
    assert status == 201, (status, team)
    path = f'/v1/teams/{team["id"]}/shared'
    link = {"id": "link:original", "kind": "quicklink", "title": "Shared Docs",
            "subtitle": "Documentation", "target": "https://example.invalid/{query}"}
    snippet = {**link, "kind": "snippet", "title": "Shared Greeting", "target": "Hello\nTeam"}
    assert json_request(base, path)[0] == 401
    assert json_request(base, path, second)[0] == 403
    assert json_request(base, path, second, "POST", link)[0] == 403
    status, member = json_request(base, f'/v1/teams/{team["id"]}/members', first, "POST",
                                  {"email": "registry-two@example.invalid", "role": "member"})
    assert status == 201, (status, member)
    status, shared = json_request(base, path, first, "POST", link)
    assert status == 201 and shared["entry"]["id"] != link["id"], (status, shared)
    for invalid in ({**link, "kind": "extension"}, {**link, "kind": "script_command"},
                    {**link, "target": "file:///tmp/unsafe"}, {**snippet, "target": "x" * 65_537}):
        assert json_request(base, path, second, "POST", invalid)[0] == 400
    assert json_request(base, path + "/" + shared["id"], second)[1] == shared["entry"]
    assert json_request(base, path + "/" + shared["id"], second, "DELETE")[0] == 404

    isolated = {**env, "XCAST_SYNC_URL": base, "XCAST_SYNC_TOKEN": second,
                "XCAST_SAAS_KEYCHAIN_SERVICE": "dev.xcast.acceptance." + secrets.token_hex(12),
                "XCAST_DATA_DIR": str(temp / "sharing-desktop")}
    run(str(desktop), "add-link", "Shared Docs", "https://local.invalid", env=isolated)
    run(str(desktop), "add-snippet", "Shared Greeting", "Original local text", env=isolated)
    originals = json.loads(run(str(desktop), "list", env=isolated))
    local_snippet = next(entry for entry in originals if entry["kind"] == "snippet")
    published = json.loads(run(str(desktop), "sharing", "publish", team["id"], local_snippet["id"], env=isolated))
    assert published["entry"]["target"] == "Original local text"
    status, remote_snippet = json_request(base, path, second, "POST", snippet)
    assert status == 201
    copies = [json.loads(run(str(desktop), "sharing", "import", team["id"], share_id, env=isolated))
              for share_id in (shared["id"], remote_snippet["id"], remote_snippet["id"])]
    assert len({entry["id"] for entry in copies}) == 3
    assert all(entry["title"].endswith(" (shared copy)") for entry in copies)
    entries = json.loads(run(str(desktop), "list", env=isolated))
    assert all(entry in entries for entry in originals), "import overwrote a local item"
    assert len(json.loads(run(str(desktop), "sharing", "list", team["id"], env=isolated))) == 3
    # Private sync has not received any team snapshots implicitly.
    assert json_request(base, "/v1/sync/quicklinks?after=0", first)[1]["items"] == []
    if native_output:
        subprocess.run(["python3", str(ROOT / "scripts/acceptance/sharing-window.py"),
                        "--output", str(native_output), "--team", team["id"]], env=isolated, check=True)
    # Native removal may already have removed this member-owned snapshot.
    assert json_request(base, path + "/" + published["id"], first, "DELETE")[0] in (204, 404)
    run(str(desktop), "sharing", "remove", team["id"], remote_snippet["id"], env=isolated)
    before_sync = json.loads(run(str(desktop), "list", env=isolated))
    # Different accounts and failed authentication cannot revoke this account's imports.
    assert json.loads(run(str(desktop), "sharing", "sync", env={**isolated, "XCAST_SYNC_TOKEN": first}))["removed"] == 0
    denied = subprocess.run([str(desktop), "sharing", "sync"], env={**isolated, "XCAST_SYNC_TOKEN": "invalid"}, capture_output=True)
    assert denied.returncode != 0
    offline = subprocess.run([str(desktop), "sharing", "sync"], env={**isolated, "XCAST_SYNC_URL": "http://127.0.0.1:1"}, capture_output=True)
    assert offline.returncode != 0
    assert json.loads(run(str(desktop), "list", env=isolated)) == before_sync
    # UUID casing accepted by the server must not appear to be lost membership.
    case_copy = json.loads(run(str(desktop), "sharing", "import", team["id"].upper(), shared["id"].upper(), env=isolated))
    result = json.loads(run(str(desktop), "sharing", "sync", env=isolated))
    assert result == {"removed": 2, "preserved": 0}, result
    entries = json.loads(run(str(desktop), "list", env=isolated))
    assert case_copy in entries
    assert all(entry in entries for entry in originals)
    assert not any(entry["target"] == snippet["target"] for entry in entries)
    status, _ = json_request(base, f'/v1/teams/{team["id"]}/members/{member["account_id"]}', first, "DELETE")
    assert status == 204
    for method, suffix, data in (("GET", "", None), ("GET", "/" + shared["id"], None), ("POST", "", link)):
        assert json_request(base, path + suffix, second, method, data)[0] == 403
    denied = subprocess.run([str(desktop), "sharing", "import", team["id"], shared["id"]],
                            env=isolated, capture_output=True)
    assert denied.returncode != 0
    remaining = json.loads(run(str(desktop), "list", env=isolated))
    assert all(entry in remaining for entry in entries), "revocation removed local copies"
    result = json.loads(run(str(desktop), "sharing", "sync", env=isolated))
    assert result["removed"] >= 1 and result["preserved"] == 0, result
    # Launching the native UI also indexes applications in this isolated database.
    local_items = [entry for entry in json.loads(run(str(desktop), "list", env=isolated))
                   if entry["kind"] in ("quicklink", "snippet")]
    assert local_items == originals, local_items
    assert json_request(base, path + "/" + shared["id"], first, "DELETE")[0] == 204
    assert json_request(base, path + "/" + shared["id"], first)[0] == 404
    status, retained = json_request(base, path, first, "POST", {**snippet, "title": "Persistent snapshot"})
    assert status == 201
    # Exercise the exact per-team boundary in an independent team.
    status, bounded = json_request(base, "/v1/teams", first, "POST", {"name": "Limit acceptance"})
    assert status == 201
    bounded_path = f'/v1/teams/{bounded["id"]}/shared'
    for _ in range(500):
        assert json_request(base, bounded_path, first, "POST", link)[0] == 201
    assert json_request(base, bounded_path, first, "POST", link)[0] == 409
    assert len(json_request(base, bounded_path, first)[1]) == 500
    print("PASS sharing: membership, validation, snapshots, CLI publish/import/remove, tracked revocation, account isolation, auth/offline safety, no-store")
    return path + "/" + retained["id"], retained["entry"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--docker", action="store_true", help="build and exercise the full Compose stack")
    parser.add_argument("--native-output", type=Path, help="also exercise native sharing UI; requires an unlocked Mac")
    options = parser.parse_args()
    subprocess.run(["cargo", "build", "-p", "xcast-server", "-p", "xcast-desktop"], cwd=ROOT, check=True)
    server = ROOT / "target/debug/xcast-server"
    desktop = ROOT / "target/debug/xcast-desktop"
    container = ""
    process = None
    compose = None
    # macOS Unix-domain socket paths have a short length limit.
    with tempfile.TemporaryDirectory(prefix="xcast-registry-test-", dir="/tmp") as temp:
        temp = Path(temp)
        key = temp / "key"
        key.write_text(secrets.token_hex(32))
        key.chmod(0o600)
        password = secrets.token_hex(24)
        try:
            env = os.environ.copy()
            if options.docker:
                key.chmod(0o444)  # The containing temporary directory remains private.
                env.update(POSTGRES_PASSWORD=password, XCAST_STORE_SIGNING_KEY_FILE=str(key),
                           XCAST_PORT="0", XCAST_POSTGRES_PORT="0")
                compose = ["docker", "compose", "--env-file", "/dev/null", "-f", str(ROOT / "compose.yaml"),
                           "-p", "xcast-acceptance-" + secrets.token_hex(6)]
                subprocess.run([*compose, "up", "-d", "--build", "--wait", "--wait-timeout", "120"], env=env, check=True)
                app_port = run(*compose, "port", "server", "8787", env=env).rsplit(":", 1)[1]
                base = f"http://127.0.0.1:{app_port}"
                server_command = [*compose, "exec", "-T", "server", "xcast-server"]
            else:
                container = run("docker", "run", "-d", "--rm", "-e", "POSTGRES_PASSWORD=" + password,
                            "-p", "127.0.0.1::5432", "postgres:17-alpine")
                for _ in range(100):
                    ready = subprocess.run(["docker", "exec", container, "pg_isready", "-U", "postgres"],
                                       capture_output=True).returncode == 0
                    if ready:
                        break
                    time.sleep(.2)
                else:
                    raise RuntimeError("PostgreSQL did not start")
                port = run("docker", "port", container, "5432/tcp").split(":")[-1]
                env["DATABASE_URL"] = f"postgres://postgres:{password}@127.0.0.1:{port}/postgres"
                env["XCAST_STORE_SIGNING_KEY_FILE"] = str(key)
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1", 0))
                    app_port = sock.getsockname()[1]
                env["XCAST_BIND"] = f"127.0.0.1:{app_port}"
                base = f"http://127.0.0.1:{app_port}"
                server_command = [str(server)]
            first = run(*server_command, "provision", "registry-one@example.invalid", env=env).split("Token (shown once): ")[1]
            second = run(*server_command, "provision", "registry-two@example.invalid", env=env).split("Token (shown once): ")[1]
            pubkey = bytes.fromhex(run(*server_command, "store-public-key", env=env))
            if not options.docker:
                process = subprocess.Popen([str(server)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            for _ in range(100):
                try:
                    status, headers, data = request(base, "/v1/store/index")
                    break
                except (OSError, urllib.error.URLError):
                    if process and process.poll() is not None:
                        raise RuntimeError("server stopped before accepting requests")
                    time.sleep(.2)
            else:
                raise RuntimeError("server did not start")
            assert status == 200 and json.loads(data)["packages"] == [], (status, data)
            (temp / "public.der").write_bytes(bytes.fromhex("302a300506032b6570032100") + pubkey)
            (temp / "index").write_bytes(data)
            (temp / "signature").write_bytes(bytes.fromhex(headers["X-XCast-Signature"]))
            run("openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(temp / "public.der"),
                "-keyform", "DER", "-rawin", "-in", str(temp / "index"), "-sigfile", str(temp / "signature"))
            extension = temp / "extension"
            (extension / "dist").mkdir(parents=True)
            manifest = {"name": "store-fixture", "version": "1.0.0", "commands": [{"name": "hello", "mode": "view"}]}
            (extension / "package.json").write_text(json.dumps(manifest))
            (extension / "dist/hello.js").write_text("throw new Error('never execute this fixture')")
            env["XCAST_STORE_URL"] = base
            env["XCAST_STORE_TOKEN"] = first
            env["XCAST_STORE_PUBLIC_KEY"] = pubkey.hex()
            env["XCAST_DATA_DIR"] = str(temp / "desktop-data")
            published = json.loads(run("python3", str(ROOT / "scripts/publish-extension.py"), str(extension), "--min-version", "0.1.0", env=env))
            path = "/v1/store/extensions/store-fixture/versions/1.0.0"
            status, _, archive = request(base, published["tarball_path"])
            assert status == 200 and hashlib.sha256(archive).hexdigest() == published["sha256"]
            assert request(base, path, first, archive)[0] == 409
            assert request(base, path, second, archive)[0] == 403
            assert request(base, path, None, archive)[0] == 401
            assert request(base, "/v1/store/extensions/store-fixture/versions/0.9.0", first, archive_for("0.9.0"))[0] == 409
            assert request(base, "/v1/store/extensions/bad/versions/1.0.0", first, b"not gzip")[0] == 400
            catalog = json.loads(run(str(desktop), "extension-store", "search", "fixture", env=env))
            assert catalog["packages"] == [published]
            assert json.loads(run(str(desktop), "extension-store", "search", "no-such-item", env=env))["packages"] == []
            run(str(desktop), "extension-store", "install", "store-fixture", env=env)
            installed = json.loads(run(str(desktop), "extension-store", "installed", env=env))
            assert len(installed) == 1 and installed[0]["manifest"] == published
            installed_directory = Path(installed[0]["directory"])
            assert (installed_directory / "dist/hello.js").is_file()
            manifest["version"] = "1.1.0"
            (extension / "package.json").write_text(json.dumps(manifest))
            second_version = json.loads(run("python3", str(ROOT / "scripts/publish-extension.py"), str(extension), "--min-version", "0.1.0", env=env))
            status, headers, index = request(base, "/v1/store/index")
            assert status == 200 and json.loads(index)["packages"] == [second_version]
            assert request(base, "/v1/store/extensions/store-fixture/versions/1.1.0", second, archive)[0] == 400
            run(str(desktop), "extension-store", "update", "store-fixture", env=env)
            installed = json.loads(run(str(desktop), "extension-store", "installed", env=env))
            assert installed[0]["manifest"] == second_version
            run(str(desktop), "extension-store", "remove", "store-fixture", env=env)
            assert json.loads(run(str(desktop), "extension-store", "installed", env=env)) == []
            assert not installed_directory.exists()
            retained_path, retained_entry = check_sharing(base, first, second, desktop, env, temp, options.native_output)
            if compose:
                run(*compose, "restart", "server", env=env)
                run(*compose, "up", "-d", "--wait", "--wait-timeout", "60", env=env)
                app_port = run(*compose, "port", "server", "8787", env=env).rsplit(":", 1)[1]
                base = f"http://127.0.0.1:{app_port}"
                assert json.loads(request(base, "/v1/store/index")[2])["packages"] == [second_version]
                assert json_request(base, "/v1/teams", first)[1][0]["name"] == "Sharing acceptance"
                assert bytes.fromhex(run(*server_command, "store-public-key", env=env)) == pubkey
                assert json_request(base, retained_path, first)[1] == retained_entry
                print("PASS Docker: health, migrations, non-root key access, restart persistence and stable signing key")
            print("PASS registry: signature, publish, download, ownership, authentication, immutability, malformed archive, latest version")
            print("PASS desktop: signed catalog, search, install, update, remove")
        finally:
            if process:
                process.terminate()
                process.wait(timeout=10)
            if container:
                subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if compose:
                subprocess.run([*compose, "down", "-v", "--remove-orphans"], env=env, check=True)


if __name__ == "__main__":
    main()
