#!/usr/bin/env python3
"""Exercise signed safety, private OCI policy and real Docker push/pull in disposable services."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import importlib.util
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
spec = importlib.util.spec_from_file_location("registry_checks", ROOT / "scripts/acceptance/store-registry.py")
checks = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checks)
run, api, decide = checks.run, checks.json_request, checks.decide


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def http(base, path, token=None, method="GET", body=None, content_type=None):
    headers = {}
    if token:
        headers["Authorization"] = "Basic " + base64.b64encode(("xcast:" + token).encode()).decode()
    if content_type:
        headers["Content-Type"] = content_type
    request = urllib.request.Request(base + path, method=method, data=body, headers=headers)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        response = opener.open(request, timeout=40)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.code, response.headers, response.read()


def upload(base, repo, token, content):
    digest = "sha256:" + hashlib.sha256(content).hexdigest()
    status, headers, _ = http(base, f"/v2/{repo}/blobs/uploads/", token, "POST", b"")
    assert status == 202, status
    location = headers["Location"]
    join = "&" if "?" in location else "?"
    result = http(base, location + join + "digest=" + digest, token, "PUT", content, "application/octet-stream")
    assert result[0] == 201, result[0]
    return digest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--docker", action="store_true", help="exercise the actual Compose topology")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    subprocess.run(["cargo", "build", "-p", "xcast-server", "-p", "xcast-desktop"], cwd=ROOT, check=True)
    server, desktop = [ROOT / "target/debug" / name for name in ("xcast-server", "xcast-desktop")]
    containers = []
    process = None
    compose = None
    with tempfile.TemporaryDirectory(prefix="xcast-safety-", dir="/tmp") as work:
        work = Path(work)
        env = {k:v for k,v in os.environ.items() if not k.startswith("XCAST_")}
        gateway_port, api_port = port(), port()
        host = f"localhost:{gateway_port}"
        base = f"http://127.0.0.1:{api_port}"
        key = work / "key.hex"
        key.write_text(secrets.token_hex(32)); key.chmod(0o444 if args.docker else 0o600)
        env.update(POSTGRES_PASSWORD=secrets.token_hex(24), XCAST_STORE_SIGNING_KEY_FILE=str(key),
                   XCAST_PORT=str(api_port), XCAST_REGISTRY_PORT=str(gateway_port), XCAST_POSTGRES_PORT="0",
                   XCAST_OCI_PUBLIC_REGISTRY=host, XCAST_DATA_DIR=str(work / "data"))
        try:
            if args.docker:
                compose = ["docker", "compose", "--env-file", "/dev/null", "-f", str(ROOT / "compose.yaml"), "-p", "xcast-safety-" + secrets.token_hex(5)]
                subprocess.run([*compose, "up", "-d", "--build", "--wait", "--wait-timeout", "180"], env=env, check=True)
                command = [*compose, "exec", "-T", "server", "xcast-server"]
                pg = [*compose, "exec", "-T", "postgres", "psql", "-U", "xcast", "-Atc"]
            else:
                registry = run("docker", "run", "-d", "--rm", "-p", f"127.0.0.1:{gateway_port}:5000", "registry:3")
                containers.append(registry)
                # Raw registry is exposed only for this isolated fixture; the app gateway uses a separate port.
                raw_port = gateway_port
                gateway_port = api_port
                host = f"localhost:{gateway_port}"
                db = run("docker", "run", "-d", "--rm", "-e", "POSTGRES_PASSWORD=" + env["POSTGRES_PASSWORD"], "-p", "127.0.0.1::5432", "postgres:17-alpine")
                containers.append(db)
                for _ in range(100):
                    if subprocess.run(["docker", "exec", db, "pg_isready", "-h", "127.0.0.1", "-U", "postgres"], capture_output=True).returncode == 0:
                        break
                    time.sleep(.2)
                db_port = run("docker", "port", db, "5432/tcp").rsplit(":", 1)[1]
                env.update(DATABASE_URL=f"postgres://postgres:{env['POSTGRES_PASSWORD']}@127.0.0.1:{db_port}/postgres",
                           XCAST_OCI_UPSTREAM=f"http://127.0.0.1:{raw_port}", XCAST_OCI_PUBLIC_REGISTRY=host,
                           XCAST_BIND=f"127.0.0.1:{api_port}")
                command = [str(server)]
                pg = ["docker", "exec", db, "psql", "-U", "postgres", "-Atc"]
            def provision(email):
                return run(*command, "provision", email, env=env).split("Token (shown once): ")[1]
            author = provision("safety-author@example.invalid")
            other = provision("safety-other@example.invalid")
            operator = provision("safety-operator@example.invalid")
            run(*command, "store-operator", "safety-operator@example.invalid", "grant", env=env)
            public = run(*command, "store-public-key", env=env)
            if not args.docker:
                process = subprocess.Popen([str(server)], env=env, stdout=(work / "server.log").open("w"), stderr=subprocess.STDOUT)
            for _ in range(100):
                try:
                    if checks.request(base, "/health")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(.1)
            author_id = api(base, "/v1/store/portal/me", author)[1]["account_id"]
            repo = f"publishers/{author_id}/safety-demo"
            env.update(XCAST_STORE_URL=base, XCAST_STORE_PUBLIC_KEY=public, XCAST_STORE_TOKEN=author)
            docker_config = work / "docker-config"; docker_config.mkdir(mode=0o700)
            # A dummy file credential prevents Docker auto-selecting the macOS keychain helper.
            (docker_config / "config.json").write_text(json.dumps({"auths":{"xcast-fixture.invalid":{"auth":"eDpm"}}}))
            (docker_config / "config.json").chmod(0o600)
            docker_env = {**env, "DOCKER_CONFIG":str(docker_config)}
            def docker(*args, **kw):
                return subprocess.run(["docker", *args], env=docker_env, text=True, capture_output=True, **kw)
            login = docker("login", host, "--username", "xcast", "--password-stdin", input=author)
            assert login.returncode == 0, login.stderr
            invalid = docker("login", host, "--username", "xcast", "--password-stdin", input="invalid-session")
            assert invalid.returncode != 0, "invalid login accepted"
            assert docker("login", host, "--username", "xcast", "--password-stdin", input=author).returncode == 0
            build = work / "image"; build.mkdir()
            (build / "Dockerfile").write_text("FROM scratch\nCOPY fixture /fixture\n")
            (build / "fixture").write_text("safety acceptance fixture")
            image = f"{host}/{repo}:fixture"
            assert docker("build", "-t", image, str(build)).returncode == 0
            push = docker("push", image)
            assert push.returncode == 0, push.stderr + push.stdout
            inspect = json.loads(run("docker", "image", "inspect", image))[0]
            image_digest = next(d for d in inspect["RepoDigests"] if d.startswith(host + "/" + repo + "@"))
            digest = image_digest.rsplit("@", 1)[1]
            path = f"/v2/{repo}/manifests/{digest}"
            assert http(base, path)[0] == 401
            assert http(base, path, other)[0] == 403
            assert http(base, path, author)[0] == 200
            assert http(base, path, operator)[0] == 200
            assert http(base, f"/v2/{repo}/blobs/uploads/?mount=sha256:abc&from=other", author, "POST", b"")[0] == 400
            assert http(base, f"/v2/{repo}/tags/list")[0] == 403
            assert http(base, path, author, "DELETE")[0] == 403
            manifest = json.loads(http(base, path, author)[2])
            roots = [manifest]
            for child in manifest.get("manifests", []):
                roots.append(json.loads(http(base, f"/v2/{repo}/manifests/{child['digest']}", author)[2]))
            blobs = [m["config"]["digest"] for m in roots if "config" in m]
            layer = next(m["layers"][0]["digest"] for m in roots if m.get("layers"))
            blobs.append(layer)
            assert all(http(base, f"/v2/{repo}/blobs/{b}")[0] == 401 for b in blobs)
            private = upload(base, repo, author, b"pending-private-layer")
            release = {"name":"safety-demo", "version":"1.0.0", "min_xcast_version":"0.1.0", "image":image_digest, "publisher_account_id":author_id}
            release_path = "/v1/store/containers/safety-demo/versions/"
            assert api(base, release_path + "1.0.0", author, "POST", release)[0] == 201
            assert decide(base, operator, "containers", "safety-demo", "1.0.0")[0] == 200
            assert http(base, path)[0] == 200
            assert all(http(base, f"/v2/{repo}/blobs/{b}")[0] == 200 for b in blobs)
            assert http(base, f"/v2/{repo}/blobs/{private}")[0] == 401
            # Remove credentials to prove a real anonymous Docker client can pull approved content.
            docker("logout", host)
            pull = docker("pull", image_digest)
            assert pull.returncode == 0, pull.stderr + pull.stdout
            def safety(scope="version", disabled=True, revision=0, token=operator, version="1.0.0", reason="Acceptance security incident"):
                return api(base, f"/v1/store/portal/releases/containers/safety-demo/{version}/safety", token, "POST",
                           {"scope":scope,"disabled":disabled,"reason":reason,"expected_revision":revision})
            assert safety(token=author)[0] == 403
            assert safety(reason=" ")[0] == 400
            with ThreadPoolExecutor(max_workers=2) as pool:
                result = list(pool.map(lambda _: safety(), range(2)))
            assert sorted(r[0] for r in result) == [200, 409], result
            assert http(base, path)[0] == 401
            assert http(base, f"/v2/{repo}/blobs/{layer}")[0] == 401
            assert json.loads(checks.request(base, "/v1/store/index")[2])["containers"] == []
            status, headers, signed = checks.request(base, "/v1/store/safety")
            assert status == 200 and headers["Cache-Control"] == "no-store"
            (work / "safety.json").write_bytes(signed)
            (work / "signature").write_bytes(bytes.fromhex(headers["X-XCast-Signature"]))
            (work / "public.der").write_bytes(bytes.fromhex("302a300506032b6570032100" + public))
            run("openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(work / "public.der"), "-keyform", "DER", "-rawin", "-in", str(work / "safety.json"), "-sigfile", str(work / "signature"))
            assert safety(disabled=False, revision=1)[0] == 200
            assert http(base, path)[0] == 200
            assert decide(base, operator, "containers", "safety-demo", "1.0.0", "withdrawn", 1)[0] == 200
            assert http(base, path)[0] == 401
            assert http(base, f"/v2/{repo}/blobs/{layer}")[0] == 401
            assert decide(base, operator, "containers", "safety-demo", "1.0.0", "approved", 2)[0] == 200
            assert safety(scope="package")[0] == 200
            assert api(base, release_path + "2.0.0", author, "POST", {**release,"version":"2.0.0"})[0] == 409
            assert docker("login", host, "--username", "xcast", "--password-stdin", input=author).returncode == 0
            (build / "fixture").write_text("safety acceptance fixture v2")
            assert docker("build", "-t", image, str(build)).returncode == 0
            assert docker("push", image).returncode == 0
            inspect = json.loads(run("docker", "image", "inspect", image))[0]
            next_digest = next(d for d in inspect["RepoDigests"] if d.startswith(host + "/" + repo + "@"))
            assert next_digest != image_digest
            newer = {**release,"version":"2.0.0","image":next_digest}
            assert api(base, release_path + "2.0.0", author, "POST", newer)[0] == 201
            assert decide(base, operator, "containers", "safety-demo", "2.0.0")[0] == 200
            assert json.loads(checks.request(base, "/v1/store/index")[2])["containers"] == []
            assert http(base, path)[0] == 401
            assert http(base, f"/v2/{repo}/manifests/{next_digest.rsplit(chr(64),1)[1]}")[0] == 401
            assert safety(scope="package", disabled=False, revision=1)[0] == 200
            run(*command, "store-operator", "safety-author@example.invalid", "grant", env=env)
            assert safety(scope="package", token=author, revision=2)[0] == 200
            assert safety(scope="package", token=author, disabled=False, revision=3)[0] == 403
            assert safety(scope="package", disabled=False, revision=3)[0] == 200
            # Archive workers use the real desktop host and a signed install receipt.
            content = b"module.exports = function () { setInterval(() => {}, 1000); };"
            package = {"name":"worker-safety", "version":"1.0.0", "commands":[{"name":"hello","mode":"no-view"}]}
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w:gz") as archive:
                for name, raw in (("package.json", json.dumps(package).encode()), ("dist/hello.js", content)):
                    info = tarfile.TarInfo(name); info.size = len(raw); archive.addfile(info, io.BytesIO(raw))
            assert checks.request(base, "/v1/store/extensions/worker-safety/versions/1.0.0", author, data.getvalue())[0] == 201
            assert decide(base, operator, "extensions", "worker-safety", "1.0.0")[0] == 200
            run(str(desktop), "extension-store", "install", "worker-safety", env=env)
            installed = Path(env["XCAST_DATA_DIR"]) / "store/extensions/worker-safety"
            def disable_worker():
                return api(base, "/v1/store/portal/releases/extensions/worker-safety/1.0.0/safety", operator, "POST", {"scope":"version","disabled":True,"reason":"Worker security incident","expected_revision":0})
            assert disable_worker()[0] == 200
            denied = subprocess.run([str(desktop), "extension-run", str(installed), "hello"], env=env, capture_output=True, text=True, timeout=15)
            assert denied.returncode != 0 and "Worker security incident" in denied.stderr, denied.stderr
            # Snapshots must not make local tools depend on the store or an account.
            local = work / "local"; local.mkdir(); (local / "package.json").write_text(json.dumps({**package,"name":"local-safety"}))
            run(str(desktop), "list", env={**env,"XCAST_STORE_URL":"http://127.0.0.1:1"})
            if args.docker:
                registry_id = run(*compose,"ps","-q","registry",env=env)
                bindings = json.loads(run("docker","inspect",registry_id))[0]["HostConfig"]["PortBindings"]
                assert not bindings, bindings
            summary = {"mode":"compose" if args.docker else "native-server", "checks":["real Docker login and push", "anonymous approved Docker pull", "pending and withdrawn digest and layers blocked", "private layers isolated", "publisher and operator access", "cross-repo mounts and deletion blocked", "safety role and reason validation", "concurrent revision conflict", "signed safety manifest", "version disable and restoration", "package suspension covers future versions", "independent restoration", "desktop archive launch denied", "local features offline"]}
            if args.output:
                args.output.mkdir(parents=True, exist_ok=True)
                (args.output / (summary["mode"] + ".json")).write_text(json.dumps(summary, indent=2) + "\n")
            print(json.dumps(summary, indent=2))
        finally:
            if process:
                process.terminate(); process.wait(timeout=10)
            if compose:
                subprocess.run([*compose,"down","-v","--remove-orphans"],env=env,check=True,stdout=subprocess.DEVNULL)
            for container in containers:
                subprocess.run(["docker","rm","-f",container],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
