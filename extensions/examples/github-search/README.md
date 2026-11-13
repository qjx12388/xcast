# GitHub Repository Search

A working independent `@xcast/sdk` extension: search public repositories, open a
result or copy its URL. No XCast or GitHub account is needed. GitHub's anonymous
rate limit applies. The view shows loading, empty, timeout and API errors, and
offers **Retry Search**. It debounces input, cancels stale requests and returns
at most 20 results. Example query: `repo:rust-lang/rust`.

## Run in Docker

From the XCast repository root, with Docker running:

```sh
export XCAST_EXTENSION=examples/github-search
export XCAST_RUNTIME_TOKEN="$(openssl rand -hex 32)"
export XCAST_RUNTIME_PORT=8791
docker compose -p xcast-github -f compose.extensions.yaml up --build -d
```

In XCast, open **Docker Extensions → Add Connection**, enter
`http://127.0.0.1:8791` and the token above, then **Save and Connect**. Run
**Search GitHub Repositories**. Choose another free port if 8791 is occupied.
The separate Compose project gives this example its own data volume.

`dist/search.js` is the command entry; `dist/search-api.mjs` contains the bounded
GitHub request and response validation. These are committed runnable ES modules;
no transpilation or dependency installation is needed. React and `@xcast/sdk`
are resolved by the runtime. The SDK is repository source, not an npm release.

```sh
node --test extensions/examples/github-search/search.test.mjs
```

## Publish for review

Build and push the image to your authenticated OCI namespace, then submit its
digest with `scripts/publish-extension.py --image REGISTRY/REPOSITORY@sha256:DIGEST
--name github-search --version 0.1.0 --min-version VERSION`. Set `XCAST_STORE_URL`
and the private `XCAST_STORE_TOKEN` first; replace `VERSION` with the XCast
version you verified. Publication requires a different operator's approval.
See [publishing](../../../docs/extension-registry.md) and
[operations](../../../docs/ecosystem-operations.md). Increment the manifest and
submission version together for each release.

The declared host permissions are `browser.open` and `clipboard.write`; native
consent still applies. GitHub HTTPS runs inside the container, whose Node process
can access its own network and filesystem. Host capability checks do not provide
an OS sandbox. The example's interface text is English and is extension-authored.
Stop it with `docker compose -p xcast-github -f compose.extensions.yaml down`;
omit `-v` to retain data.
