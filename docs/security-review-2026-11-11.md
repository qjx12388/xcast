# Docker extension, accessibility and updater security review — 2026-11-11

This is an internal source review by the implementation team, scoped to the
files and trust assumptions below. It is not an independent penetration test,
a sandbox certification, or an approval of third-party extensions. The earlier
[extension, script and Store review](security-review-2026-11-10.md) remains
separate and is not superseded.

## Accessibility, launcher, application index and updates

### Scope and threat model

Reviewed `accessibility.rs`, `accessibility.m`, `launcher_hotkey.rs`,
`app_catalog.rs`, `updater.rs`, their relevant launcher call sites, and the
update bundle/configuration scripts. The local XCast process, macOS, the
application bundle, the configured update verification key, and an authorized
release operator are trusted. Other applications and extension-provided UI
content are not automatically trusted. An app with macOS Accessibility access
can inspect and operate XCast's exposed UI; that OS permission is a significant
trust grant and is not an XCast-specific per-action authorization. A malicious
process with the same user account's full filesystem or code-execution access
is not contained by this design. For the build-cache finding below, an attacker
able to alter a reused build cache but not the release signing identity is
considered separately.

### Confirmed findings

| Severity | Finding and effect | Status and limits |
| --- | --- | --- |
| MEDIUM | The original `scripts/sparkle.sh` trusted an extracted cache by existence before bundle re-signing, permitting poisoned build-cache contents to enter a signed release. | Fixed on 2026-11-11: each invocation verifies a private snapshot of the pinned archive and extracts into its own directory. Extracted caches are never reused. See the [regression evidence](evidence/2026-11-11-cache-concurrency-fixes/README.md). Full code execution as the build user remains outside this boundary. |
| CRITICAL / HIGH / LOW | No additional confirmed finding at these severities in the reviewed scope. | Absence of a finding is not proof of absence. |

A temporary isolated copy of `scripts/sparkle.sh` accepted a cache containing
an arbitrary text fixture as `Sparkle.framework/Sparkle` and exited successfully
without downloading an archive. This checks cache-hit behavior, not execution of
a poisoned release bundle.

The regression script reproduced that original acceptance of poisoned bytes
before the fix. Cached and downloaded archive corruption now fails before
extraction; parallel invocations use separate extraction directories. This
remediation does not change Sparkle's runtime signature policy.

### Controls and limits observed

- The AX bridge publishes the launcher's own semantic tree, not a general
  authorization service. Password form fields publish a fixed mask and masked
  text inputs publish bullets rather than their contents. Other visible data,
  including clipboard entries, is intentionally exposed to authorized AX
  clients. AX events are checked against the current scene; the allowed
  transition carries only edits to the same field. These are source
  observations, not a human VoiceOver or adversarial accessibility audit.
- Hotkey settings are parsed against supported keys, require a modifier, and
  are read with a 4 KiB limit. Writes use a unique owner-only temporary file
  and rename. Registration failure falls back to the default where possible.
  The hotkey is global; conflicts with other software remain possible.
- Application discovery scans the standard system and user Applications roots,
  limits directory recursion, avoids descending through symlinked directories,
  and preserves manually defined entries. An `.app` path, including an `.app`
  symlink, is indexed by name; this is discovery, not a signature or trust
  check. Launching an indexed application relies on the user and macOS policy.
- The update settings are configured into the bundle; the build script requires
  both a 32-byte Ed25519 public key and HTTPS feed, except for loopback HTTP
  acceptance. It sets signed-feed and verify-before-extraction options; the
  embedded Sparkle framework is responsible for signature verification,
  installation and relaunch. This review did not independently reimplement or
  audit Sparkle cryptography. Production feed/key custody, Developer ID,
  notarization, real deployment and clean-Mac first-install behavior remain
  separately unaccepted. Local use does not require an update feed or account.

## Docker extension boundary

### Scope and threat model

Reviewed `container_runtime.rs`, `remote_extensions.rs`, `remote_files.rs`, and
the documented runtime contract. Extension images, extension content and
remote protocol messages are untrusted; the desktop host, macOS and Docker
daemon are trusted. A daemon administrator can inspect container metadata,
including the runtime token. The gateway and extension sharing a container are
not a strong isolation boundary from each other. Containers have network
access: host-call restrictions do not prevent a container from making its own
network requests or transmitting information it already possesses.

### Findings and controls

No CRITICAL, HIGH, MEDIUM or LOW finding was confirmed in this reviewed Docker
scope. This conclusion is limited to the inspected implementation and tests;
it does not certify Docker or third-party images.

- Managed containers bind their service to loopback and run as UID/GID
  1000:1000 with a read-only root filesystem, limited writable temporary and
  named data volumes, dropped capabilities, no-new-privileges, and CPU,
  memory and process limits. These controls depend on Docker and its host;
  they are not a promise that an arbitrary image cannot exploit the runtime.
  A named data volume persists across restarts. Upgrade snapshots use a separate
  network-disabled helper; failure and recovery retain data for inspection.
- Remote connections accept HTTPS or HTTP to a loopback IP, reject credentials
  and non-origin URL components, and do not follow redirects. Tokens are saved
  in a local owner-only file as plaintext, and are also available to the Docker
  daemon for managed containers. Host operations are denied by default.
  Declared clipboard and selected-file access and HTTPS browser opening require
  the corresponding user confirmation; clipboard write approval applies to the
  session, while reads and browser opening prompt for each request. The browser
  may subsequently follow redirects. These checks do not restrict the
  container's independent network access.
- File grants are limited to paths selected through the native picker in the
  current session, with at most 64 files and 512 KiB per read. The host retains
  opened regular-file descriptors, so later replacement of a selected pathname
  does not redirect that grant; in-place edits to the opened file remain
  visible. Metadata and no-follow checks reduce races during selection, but do
  not establish an absolute defense against concurrent parent-directory
  manipulation by a local attacker.

### Evidence and remaining work

The [real Docker matrix](evidence/2026-11-11-docker-extension-matrix/README.md)
exercised seven control messages and denial of five unsupported host calls via
the actual host modules, plus image conflict, port validation, snapshot-failure
recovery and one cross-process lock interleaving. It did not exercise a native
window, every race, or every snapshot failure mode. The earlier
[native host-capability acceptance](evidence/2026-11-10-docker-host-capabilities/README.md)
covers selected permission prompts and cancellation with a real container.
Neither result is an exhaustive adversarial audit. Independent external
security testing remains outstanding and has not been accepted.

## AI history and OAuth hardening addendum — 2026-11-11

Internal implementation review and owned-fixture acceptance, not an independent
audit. AI history uses ChaCha20-Poly1305 with an independent random Keychain key,
authenticated context, bounded validated legacy migration, private atomic writes
and no plaintext fallback. Key creation is serialized across processes. No-history
mode persists across restart; clear removes current/saved history, not old backups,
filesystem snapshots or provider records. Loss of the Keychain key prevents recovery.

Docker host OAuth now withholds credentials and codes from the default SDK path.
Manifest-bound scopes and API rules, DNS address validation/pinning, redirect
blocking and bounded request/response processing restrict the broker. Native
credential inventory, local-first disconnect, durable failed revocation and
compare-before-store prevent late refresh resurrection. The credential/index lock
spans processes, but is released during provider revocation. Tests cover stale
refresh, pending-use rejection, automatic refresh, native deny/allow and restart/retry.

Approved API providers are trusted credential recipients. Literal response echo
blocking does not prevent deliberate encoded credential disclosure. Approved API
content can be exfiltrated by a malicious extension. Legacy raw-token consent,
previously copied tokens, same-user host compromise and in-flight requests are not
contained. Providers without revocation endpoints require website revocation;
HTTP success is not evidence that a public provider invalidated every session.
DNS lookup uses the system resolver; the request timeout does not bound the
preceding system DNS lookup. Public-provider integration, human VoiceOver,
physical keyboard/IME, clean-Mac installation and notarization remain unverified.
See [verification evidence](evidence/2026-11-11-private-history-oauth-broker/README.md).
