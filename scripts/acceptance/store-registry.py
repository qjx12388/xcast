#!/usr/bin/env python3
"""Exercise registry publishing against an isolated, disposable PostgreSQL container."""
import hashlib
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


def main():
    subprocess.run(["cargo", "build", "-p", "xcast-server", "-p", "xcast-desktop"], cwd=ROOT, check=True)
    server = ROOT / "target/debug/xcast-server"
    desktop = ROOT / "target/debug/xcast-desktop"
    container = ""
    process = None
    with tempfile.TemporaryDirectory(prefix="xcast-registry-test-") as temp:
        temp = Path(temp)
        key = temp / "key"
        key.write_text(secrets.token_hex(32))
        key.chmod(0o600)
        password = secrets.token_hex(24)
        try:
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
            env = os.environ.copy()
            env["DATABASE_URL"] = f"postgres://postgres:{password}@127.0.0.1:{port}/postgres"
            env["XCAST_STORE_SIGNING_KEY_FILE"] = str(key)
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                app_port = sock.getsockname()[1]
            env["XCAST_BIND"] = f"127.0.0.1:{app_port}"
            base = f"http://127.0.0.1:{app_port}"
            first = run(str(server), "provision", "registry-one@example.invalid", env=env).split("Token (shown once): ")[1]
            second = run(str(server), "provision", "registry-two@example.invalid", env=env).split("Token (shown once): ")[1]
            pubkey = bytes.fromhex(run(str(server), "store-public-key", env=env))
            process = subprocess.Popen([str(server)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            for _ in range(100):
                try:
                    status, headers, data = request(base, "/v1/store/index")
                    break
                except (OSError, urllib.error.URLError):
                    if process.poll() is not None:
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
            print("PASS registry: signature, publish, download, ownership, authentication, immutability, malformed archive, latest version")
            print("PASS desktop: signed catalog, search, install, update, remove")
        finally:
            if process:
                process.terminate()
                process.wait(timeout=10)
            if container:
                subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
