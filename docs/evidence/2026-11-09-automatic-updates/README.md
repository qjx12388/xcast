# Local automatic update acceptance

Uses an ad-hoc signed, disposable copy of the development bundle, an isolated
bundle identifier/data directory, a throwaway Ed25519 key, and a loopback feed.
No production bundle, user data, Keychain signing key, Docker container or public
endpoint is modified. The harness restores the input source and removes its
owned application and preferences. Screenshots contain only fixture windows.

Reproduce after building a bundle with matching loopback feed/public key:

```sh
python3 scripts/acceptance/update-config.py
python3 scripts/acceptance/automatic-updates.py \
  --bundle target/debug/bundle/XCast.app \
  --key-file /private/path/to/disposable-signing-key \
  --output /tmp/xcast-update-evidence
```

`result.json` records the completed native checks. AX tree snapshots accompany
owned-window screenshots, including the exact signature rejection alerts and
native preference controls. This verifies Sparkle integration on this Mac;
Developer ID/notarization, Gatekeeper distribution, clean-Mac execution and a
public HTTPS feed remain unverified.
