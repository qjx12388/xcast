#!/usr/bin/env python3
"""Submit a built extension for review without executing it."""
import argparse
import io
import json
import os
from pathlib import Path
import re
import sys
import tarfile
import urllib.error
import urllib.parse
import urllib.request

LIMIT = 64 * 1024 * 1024
UNPACKED_LIMIT = 256 * 1024 * 1024


def package(directory):
    manifest_path = directory / "package.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    name = manifest.get("name", "")
    version = manifest.get("version", "")
    if not isinstance(name, str) or not re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,127}", name):
        raise ValueError("package.json name must be a lowercase store slug")
    if not isinstance(version, str) or not version or len(version) > 128 or not re.fullmatch(r"[0-9A-Za-z.+-]+", version):
        raise ValueError("package.json version must be a semantic version")
    if (directory / "dist").is_symlink() or not (directory / "dist").is_dir():
        raise ValueError("dist directory missing; build the extension first")
    if manifest_path.is_symlink():
        raise ValueError("package.json must not be a symlink")
    files = []
    total = 0
    paths = [manifest_path]
    for folder in ("dist", "assets"):
        root = directory / folder
        if root.exists() or root.is_symlink():
            if root.is_symlink() or not root.is_dir():
                raise ValueError(f"{folder} must be a regular directory")
            paths.extend(sorted(root.rglob("*")))
    for path in paths:
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise ValueError(f"unsupported file type: {path.relative_to(directory)}")
        if path.is_file():
            total += path.stat().st_size
            files.append(path)
            if len(files) > 4096 or total > UNPACKED_LIMIT:
                raise ValueError("package exceeds uncompressed size or file count limit")
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz", format=tarfile.PAX_FORMAT) as archive:
        for path in files:
            relative = path.relative_to(directory).as_posix()
            info = archive.gettarinfo(str(path), arcname=relative)
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            with path.open("rb") as source:
                archive.addfile(info, source)
    payload = buffer.getvalue()
    if len(payload) > LIMIT:
        raise ValueError("package exceeds compressed size limit")
    return name, version, payload


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, nargs="?", help="built extension directory")
    parser.add_argument("--image", help="OCI repository@sha256:digest; push image before publishing")
    parser.add_argument("--name", help="Docker extension slug")
    parser.add_argument("--version", help="Docker extension semantic version")
    parser.add_argument("--min-version", required=True, help="minimum supported XCast version")
    args = parser.parse_args()
    base = os.environ.get("XCAST_STORE_URL", "")
    token = os.environ.get("XCAST_STORE_TOKEN", "")
    url = urllib.parse.urlsplit(base)
    if not url.hostname or url.username or url.password or url.query or url.fragment or url.path not in ("", "/"):
        raise ValueError("XCAST_STORE_URL must be a registry origin")
    if url.scheme != "https" and not (url.scheme == "http" and url.hostname in ("127.0.0.1", "localhost", "::1")):
        raise ValueError("registry must use HTTPS except on loopback")
    if not token or "\n" in token or "\r" in token:
        raise ValueError("set XCAST_STORE_TOKEN to a publisher bearer token")
    if args.image:
        if args.directory or not args.name or not args.version:
            raise ValueError("--image requires --name and --version, without a directory")
        if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,127}", args.name) or not re.fullmatch(r"[0-9A-Za-z.+-]{1,128}", args.version):
            raise ValueError("invalid Docker extension name or version")
        name, version = args.name, args.version
        payload = json.dumps({"name":name,"version":version,"image":args.image,
            "min_xcast_version":args.min_version,"publisher_account_id":"00000000-0000-0000-0000-000000000000"}).encode()
    else:
        if not args.directory:
            raise ValueError("provide a built extension directory or --image")
        name, version, payload = package(args.directory.resolve(strict=True))
    kind = "containers" if args.image else "extensions"
    endpoint = f"{base.rstrip('/')}/v1/store/{kind}/{name}/versions/{version}"
    request = urllib.request.Request(endpoint, data=payload, method="POST", headers={
        "Authorization": f"Bearer {token}", "Content-Type": "application/json" if args.image else "application/gzip",
        "X-XCast-Min-Version": args.min_version,
    })
    try:
        handlers = [NoRedirect]
        if url.hostname in ("127.0.0.1", "localhost", "::1"):
            handlers.append(urllib.request.ProxyHandler({}))
        with urllib.request.build_opener(*handlers).open(request, timeout=60) as response:
            result = json.load(response)
    except urllib.error.HTTPError as exc:
        try:
            detail = json.loads(exc.read(4096)).get("error", "request rejected")
        except (ValueError, AttributeError):
            detail = "request rejected"
        raise ValueError(f"publish failed ({exc.code}): {detail}") from None
    print("Submitted for review; approval is required before public discovery or download.", file=sys.stderr)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, json.JSONDecodeError) as exc:
        print(str(exc), file=sys.stderr)
        sys.exit(1)
