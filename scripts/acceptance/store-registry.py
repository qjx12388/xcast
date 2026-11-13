#!/usr/bin/env python3
"""Exercise registry publishing against an isolated, disposable PostgreSQL container."""
from concurrent.futures import ThreadPoolExecutor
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
    result = subprocess.run(args, text=True, capture_output=True, **kwargs)
    if result.returncode:
        raise RuntimeError(f"{Path(args[0]).name} failed ({result.returncode}): {result.stderr}")
    return result.stdout.strip()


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
            if "/shared" in path or "/store/portal" in path:
                assert response.headers.get("Cache-Control") == "no-store"
            body = response.read()
            return response.status, json.loads(body) if body else None
    except urllib.error.HTTPError as exc:
        if "/shared" in path or "/store/portal" in path:
            assert exc.headers.get("Cache-Control") == "no-store"
        return exc.code, exc.read().decode()


def decide(base, operator, kind, name, version, status="approved", revision=0, reason="Inspected immutable acceptance fixture"):
    return json_request(base, f"/v1/store/portal/releases/{kind}/{name}/{version}/decision", operator,
                        "POST", {"status":status,"reason":reason,"expected_revision":revision})


def check_operations(base, first, second, operator, server_command, env):
    portal = "/v1/store/portal"
    assert json_request(base, portal + "/me")[0] == 401
    assert not json_request(base, portal + "/me", first)[1]["is_operator"]
    assert json_request(base, portal + "/me", operator)[1]["is_operator"]
    assert json_request(base, portal + "/audit", first)[0] == 403
    profile = {"display_name":"<script>window.xcastInjected=true</script>","website":"https://example.invalid","support_url":"https://example.invalid/support"}
    assert json_request(base, portal + "/profile", first, "PUT", {**profile,"website":"javascript:alert(1)"})[0] == 400
    assert json_request(base, portal + "/profile", first, "PUT", profile)[0] == 200
    publisher = json_request(base, portal + "/me", first)[1]["account_id"]
    public_profile = json_request(base, "/v1/store/publishers/"+publisher)[1]
    assert public_profile["display_name"] == profile["display_name"] and "email" not in public_profile
    fixture = {"name":"operations-fixture","version":"1.0.0","image":"unused",
               "min_xcast_version":"0.1.0","publisher_account_id":publisher}
    def submit(version, who=first, name="operations-fixture"):
        owner = json_request(base, portal + "/me", who)[1]["account_id"]
        host = env.get("XCAST_OCI_PUBLIC_REGISTRY", "localhost:5002")
        image = f"{host}/publishers/{owner}/{name}@sha256:" + hashlib.sha256(version.encode()).hexdigest()
        return json_request(base,f"/v1/store/containers/{name}/versions/{version}",who,"POST",{**fixture,"name":name,"version":version,"image":image})
    assert submit("1.0.0")[0] == 201
    assert submit("1.0.0",operator,"operator-own")[0] == 201
    assert decide(base,operator,"containers","operator-own","1.0.0")[0] == 403
    assert decide(base,operator,"containers","operator-own","1.0.0","withdrawn")[0] == 200
    assert decide(base,first,"containers","operations-fixture","1.0.0")[0] == 403
    assert decide(base,second,"containers","operations-fixture","1.0.0","withdrawn")[0] == 403
    assert decide(base,operator,"containers","operations-fixture","1.0.0",reason=" ")[0] == 400
    assert not json_request(base,portal+"/releases",second)[1]["items"]
    with ThreadPoolExecutor(max_workers=2) as pool:
        statuses=list(pool.map(lambda _:decide(base,operator,"containers","operations-fixture","1.0.0")[0],range(2)))
    assert sorted(statuses) == [200,409], statuses
    assert submit("1.1.0")[0] == 201
    assert decide(base,operator,"containers","operations-fixture","1.1.0","rejected")[0] == 200
    assert decide(base,operator,"containers","operations-fixture","1.1.0","approved",1)[0] == 403
    assert submit("1.1.0")[0] == 409
    assert submit("1.2.0")[0] == 201
    def public_version():
        return next((p["version"] for p in json.loads(request(base,"/v1/store/index")[2])["containers"] if p["name"]=="operations-fixture"),None)
    assert public_version() == "1.0.0", "pending upgrade hid approved release"
    assert decide(base,operator,"containers","operations-fixture","1.2.0")[0] == 200
    assert public_version() == "1.2.0"
    report = {"kind":"containers","name":"operations-fixture","version":"1.2.0","category":"privacy","reason":"Private reproduction steps"}
    assert json_request(base,portal+"/reports",None,"POST",report)[0] == 401
    assert json_request(base,portal+"/reports",second,"POST",{**report,"category":"invalid"})[0] == 400
    with ThreadPoolExecutor(max_workers=2) as pool:
        results=list(pool.map(lambda _:json_request(base,portal+"/reports",second,"POST",report),range(2)))
    assert sorted(r[0] for r in results) == [201,409]
    item=next(r[1] for r in results if r[0]==201)
    assert json_request(base,portal+"/reports",first)[1]["items"] == [], "reporter details leaked to publisher"
    assert len(json_request(base,portal+"/reports",second)[1]["items"]) == 1
    decision_path=portal+f'/reports/{item["id"]}/decision'
    resolution={"status":"resolved","reason":"Withdrawn after inspection","expected_revision":0}
    assert json_request(base,decision_path,second,"POST",resolution)[0] == 403
    assert public_version() == "1.2.0", "report should not automatically take down a package"
    assert decide(base,operator,"containers","operations-fixture","1.2.0","withdrawn",1)[0] == 200
    assert public_version() == "1.0.0", "must fall back to highest approved version"
    with ThreadPoolExecutor(max_workers=2) as pool:
        results=list(pool.map(lambda _:json_request(base,decision_path,operator,"POST",resolution)[0],range(2)))
    assert sorted(results)==[200,409],results
    assert json_request(base,portal+"/reports",second)[1]["items"][0]["resolution"]==resolution["reason"]
    assert decide(base,operator,"containers","operations-fixture","1.2.0","approved",2)[0] == 200
    assert public_version()=="1.2.0"
    assert decide(base,first,"containers","operations-fixture","1.2.0","withdrawn",3)[0] == 200
    assert decide(base,operator,"containers","operations-fixture","1.0.0","withdrawn",1)[0] == 200
    assert public_version() is None
    # Pending limits serialize per publisher, including different package names.
    for n in range(19): assert submit(f"2.0.{n}",name="pending-limit")[0] == 201
    with ThreadPoolExecutor(max_workers=2) as pool:
        statuses=list(pool.map(lambda name:submit("1.0.0",name=name)[0],["pending-race-a","pending-race-b"]))
    assert sorted(statuses)==[201,409], statuses
    with ThreadPoolExecutor(max_workers=2) as pool:
        assert list(pool.map(lambda n:submit(f"2.0.{n}",name="pending-limit")[0],[20,21])) == [409,409]
    assert decide(base,first,"containers","pending-limit","2.0.0","withdrawn")[0] == 200
    assert submit("2.0.20",name="pending-limit")[0] == 201, "quota rejection must roll back immutable artifact"
    rows=json_request(base,portal+"/releases?status=pending",first)[1]["items"]
    assert len(rows)==20 and all(r["status"]=="pending" for r in rows)
    assert json_request(base,portal+"/releases?status=bogus",first)[0]==400
    for n in range(55):
        assert json_request(base,portal+"/profile",first,"PUT",{**profile,"display_name":f"Fixture {n}"})[0]==200
    first_page=json_request(base,portal+"/audit",operator)[1]
    assert len(first_page["items"])==50 and first_page["next_cursor"]
    second_page=json_request(base,portal+f'/audit?before={first_page["next_cursor"]}',operator)[1]
    assert not {r["id"] for r in first_page["items"]}&{r["id"] for r in second_page["items"]}
    actions={r["action"] for r in first_page["items"]+second_page["items"]}
    assert {"approved","rejected","withdrawn","report-resolved","profile-updated"} <= actions
    run(*server_command,"store-operator","registry-operator@example.invalid","revoke",env=env)
    assert json_request(base,portal+"/audit",operator)[0]==403, "revoked role still had access"
    run(*server_command,"store-operator","registry-operator@example.invalid","grant",env=env)
    print("PASS ecosystem operations: independent review, role revocation, concurrent decisions, reject/withdraw/restore, fallback, reports/privacy, quotas, pagination, audit")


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


def check_container_catalog(base, first, second, operator, desktop, env, temp):
    publisher = json_request(base, "/v1/store/portal/me", first)[1]["account_id"]
    image = f"{env.get('XCAST_OCI_PUBLIC_REGISTRY','localhost:5002')}/publishers/{publisher}/container-fixture@sha256:" + hashlib.sha256(b"1.0.0").hexdigest()
    published = json.loads(run("python3", str(ROOT / "scripts/publish-extension.py"),
        "--image", image, "--name", "container-fixture", "--version", "1.0.0", "--min-version", "0.1.0", env=env))
    assert decide(base, operator, "containers", "container-fixture", "1.0.0")[0] == 200
    assert published["publisher_account_id"] != "00000000-0000-0000-0000-000000000000"
    path = "/v1/store/containers/container-fixture/versions/"
    def publish(version, token=first, **changes):
        body = {**published, "version": version, "image":image.split("@")[0]+"@sha256:"+hashlib.sha256(version.encode()).hexdigest(), **changes}
        return json_request(base, path + version, token, "POST", body)[0]
    assert publish("1.1.0", None) == 401
    assert publish("1.1.0", second) == 403
    assert publish("1.2.0", image=image) == 409
    assert publish("1.0.0") == 409
    assert publish("0.9.0") == 409
    assert publish("1.1.0", image="demo:latest") == 400
    assert publish("1.1.0", name="wrong-name") == 400
    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(lambda _: publish("1.1.0"), range(2)))
    assert sorted(results) == [201, 409], results
    assert decide(base, operator, "containers", "container-fixture", "1.1.0")[0] == 200
    status, headers, data = request(base, "/v1/store/index")
    assert status == 200
    container = json.loads(data)["containers"]
    assert len(container) == 1 and container[0]["version"] == "1.1.0"
    assert container[0]["publisher_account_id"] == published["publisher_account_id"]
    (temp / "index").write_bytes(data)
    (temp / "signature").write_bytes(bytes.fromhex(headers["X-XCast-Signature"]))
    run("openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(temp / "public.der"),
        "-keyform", "DER", "-rawin", "-in", str(temp / "index"), "-sigfile", str(temp / "signature"))
    assert json.loads(run(str(desktop), "extension-store", "search", "container-fixture", env=env))["containers"] == container
    assert json.loads(run(str(desktop), "extension-store", "search", "absent", env=env))["containers"] == []
    print("PASS Docker catalog: auth, publisher identity, ownership, digest pinning, downgrade, concurrent immutability, signed discovery")


def check_legacy_migration(command, env):
    run(*command, "-d", "postgres", "-c", "CREATE DATABASE operations_migration_fixture", env=env)
    old = "\n".join(p.read_text() for p in sorted((ROOT/"crates/xcast-server/migrations").glob("00[1-6]_*.sql")))
    fixture = """
    INSERT INTO accounts(id,email) VALUES ('00000000-0000-0000-0000-000000000001','legacy@example.invalid');
    INSERT INTO store_packages VALUES ('legacy-archive','00000000-0000-0000-0000-000000000001','1.0.0');
    INSERT INTO store_versions VALUES ('legacy-archive','1.0.0','{"legacy":true}',decode('616263','hex'));
    INSERT INTO store_container_packages VALUES ('legacy-oci','00000000-0000-0000-0000-000000000001','1.0.0');
    INSERT INTO store_container_versions VALUES ('legacy-oci','1.0.0','{"legacy":true}');
    """
    assertions = """
    DO $$ BEGIN
    IF (SELECT count(*) FROM store_releases WHERE status='approved' AND reason='Previously public; migrated without human review' AND manifest='{"legacy":true}') != 2
      OR (SELECT archive FROM store_versions WHERE name='legacy-archive') != decode('616263','hex')
      OR (SELECT store_operator FROM accounts LIMIT 1) THEN
        RAISE EXCEPTION 'legacy data was not preserved';
    END IF;
    END $$;
    """
    run(*command, "-d", "operations_migration_fixture", env=env,
        input=old+fixture+(ROOT/"crates/xcast-server/migrations/007_store_operations.sql").read_text()+assertions)
    print("PASS migration: existing archive, OCI metadata and account preserved without claiming human review")


def check_portal(base, operator, server_command, env, temp, output):
    output=output.resolve(); output.mkdir(parents=True, exist_ok=True)
    run(*server_command,"provision","portal-developer@example.invalid",env=env)
    password=secrets.token_urlsafe(24)
    run(*server_command,"set-password","portal-developer@example.invalid","--password-stdin",env=env,input=password+"\n"+password+"\n")
    fixture={"base":base,"operator":operator,"password":password,"output":str(output),"registry":env.get("XCAST_OCI_PUBLIC_REGISTRY","localhost:5002")}
    code=(ROOT/"scripts/acceptance/store-portal.js").read_text().replace("__XCAST_FIXTURE__",json.dumps(fixture))
    script=temp/"portal.js";script.write_text(code);script.chmod(0o600)
    session="xcast-store-"+secrets.token_hex(4)
    try:
        run("playwright-cli","-s="+session,"open",base+"/store","--browser","chrome",cwd=output)
        completed=subprocess.run(["playwright-cli","-s="+session,"run-code","--filename",str(script)],cwd=output,text=True,capture_output=True)
        result=(completed.stdout+completed.stderr).split("### Ran Playwright code")[0]
        if '"XCAST_PORTAL_ACCEPTANCE_PASSED"' not in result or "### Error" in result:
            # Test credentials are disposable, but never include them in evidence.
            for secret in (operator,password): result=result.replace(secret,"[redacted]")
            raise RuntimeError("Portal browser acceptance failed: "+result)
        print("PASS browser: password login/revocation, developer submit/profile, independent approval, report/resolution, take-down, audit, XSS, four locales, responsive light/dark, dialog keyboard, memory-only credentials")
    finally:
        run("playwright-cli","-s="+session,"close",cwd=output)
        script.unlink(missing_ok=True)


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--docker", action="store_true", help="build and exercise the full Compose stack")
    parser.add_argument("--native-output", type=Path, help="also exercise native sharing UI; requires an unlocked Mac")
    parser.add_argument("--portal-output", type=Path, help="exercise the web console with playwright-cli and capture four locale/viewports")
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
                           XCAST_PORT=str(free_port()), XCAST_POSTGRES_PORT="0", XCAST_REGISTRY_PORT=str(free_port()))
                env["XCAST_OCI_PUBLIC_REGISTRY"] = "localhost:" + env["XCAST_REGISTRY_PORT"]
                compose = ["docker", "compose", "--env-file", "/dev/null", "-f", str(ROOT / "compose.yaml"),
                           "-p", "xcast-acceptance-" + secrets.token_hex(6)]
                subprocess.run([*compose, "up", "-d", "--build", "--wait", "--wait-timeout", "120"], env=env, check=True)
                app_port = env["XCAST_PORT"]
                base = f"http://127.0.0.1:{app_port}"
                server_command = [*compose, "exec", "-T", "server", "xcast-server"]
            else:
                container = run("docker", "run", "-d", "--rm", "-e", "POSTGRES_PASSWORD=" + password,
                            "-p", "127.0.0.1::5432", "postgres:17-alpine")
                for _ in range(100):
                    # The image's temporary initialization server only listens on a Unix socket.
                    ready = subprocess.run(["docker", "exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "postgres"],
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
            pg_command = [*compose,"exec","-T","postgres","psql","-U","xcast","-v","ON_ERROR_STOP=1"] if compose else ["docker","exec","-i",container,"psql","-U","postgres","-v","ON_ERROR_STOP=1"]
            check_legacy_migration(pg_command, env)
            first = run(*server_command, "provision", "registry-one@example.invalid", env=env).split("Token (shown once): ")[1]
            second = run(*server_command, "provision", "registry-two@example.invalid", env=env).split("Token (shown once): ")[1]
            operator = run(*server_command, "provision", "registry-operator@example.invalid", env=env).split("Token (shown once): ")[1]
            run(*server_command, "store-operator", "registry-operator@example.invalid", "grant", env=env)
            pubkey = bytes.fromhex(run(*server_command, "store-public-key", env=env))
            if not options.docker:
                process = subprocess.Popen([str(server)], env=env, stdout=(temp / "server.log").open("w"), stderr=subprocess.STDOUT)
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
            assert request(base, published["tarball_path"])[0] == 404
            assert json.loads(request(base, "/v1/store/index")[2])["packages"] == []
            preview = "/v1/store/portal/releases/extensions/store-fixture/1.0.0/archive"
            assert request(base, preview)[0] == 401
            assert request(base, preview, second)[0] == 404
            assert request(base, preview, first)[0] == 200
            assert request(base, preview, operator)[0] == 200
            assert decide(base, operator, "extensions", "store-fixture", "1.0.0")[0] == 200
            status, download_headers, archive = request(base, published["tarball_path"])
            assert download_headers["Cache-Control"] == "no-store"
            assert status == 200 and hashlib.sha256(archive).hexdigest() == published["sha256"]
            assert decide(base, operator, "extensions", "store-fixture", "1.0.0", "withdrawn", 1)[0] == 200
            denied, denied_headers, _ = request(base, published["tarball_path"])
            assert denied == 404 and denied_headers["Cache-Control"] == "no-store"
            assert decide(base, operator, "extensions", "store-fixture", "1.0.0", "approved", 2)[0] == 200
            assert request(base, published["tarball_path"])[0] == 200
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
            assert json.loads(request(base, "/v1/store/index")[2])["packages"] == [published]
            assert decide(base, operator, "extensions", "store-fixture", "1.1.0")[0] == 200
            status, headers, index = request(base, "/v1/store/index")
            assert status == 200 and json.loads(index)["packages"] == [second_version]
            assert request(base, "/v1/store/extensions/store-fixture/versions/1.1.0", second, archive)[0] == 400
            run(str(desktop), "extension-store", "update", "store-fixture", env=env)
            installed = json.loads(run(str(desktop), "extension-store", "installed", env=env))
            assert installed[0]["manifest"] == second_version
            run(str(desktop), "extension-store", "remove", "store-fixture", env=env)
            assert json.loads(run(str(desktop), "extension-store", "installed", env=env)) == []
            assert not installed_directory.exists()
            check_container_catalog(base, first, second, operator, desktop, env, temp)
            check_operations(base, first, second, operator, server_command, env)
            if options.portal_output:
                check_portal(base, operator, server_command, env, temp, options.portal_output)
            retained_path, retained_entry = check_sharing(base, first, second, desktop, env, temp, options.native_output)
            if compose:
                run(*compose, "restart", "server", env=env)
                run(*compose, "up", "-d", "--wait", "--wait-timeout", "60", env=env)
                app_port = env["XCAST_PORT"]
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
