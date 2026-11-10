# macOS release signing

For the current local-only scope, run `scripts/bundle-macos.sh` (or `--release`).
These modes use ad-hoc signing by default and need no Apple Developer membership,
Developer ID certificate or notarization. They depend on this checkout and Node
on PATH for extensions. The Docker sharing service also needs no Apple account;
see [self-hosting](self-hosting.md). Public distribution is deferred.

The optional `--production` mode below supports distribution outside the Mac App
Store. An Apple Account email alone is not a Developer ID certificate.

Production distribution requires an Apple Developer ID Application certificate and
its private key in the macOS keychain, plus Apple notarization credentials stored
in a `notarytool` keychain profile. The signing identity must be valid for the
intended Apple Developer team and must match the app's bundle identifier. This
machine must also have Xcode command-line tools, Rust, npm, and a portable
Node.js 22.15 or newer binary for every architecture in the Rust executable.
The Node binary must only link Apple system libraries. Supply the matching Node
license file; the official Node distribution contains `LICENSE`.

Create a notarization keychain profile with `xcrun notarytool store-credentials`
using an Apple-supported App Store Connect API key or Apple ID credentials.
Keep the private signing key and notarization credentials out of this repository.
Then run:

```sh
export XCAST_CODESIGN_IDENTITY='Developer ID Application: Name (TEAMID)'
export XCAST_NOTARY_PROFILE='your-notary-keychain-profile'
export XCAST_NODE_PATH='/absolute/path/to/node'
export XCAST_NODE_LICENSE_PATH='/absolute/path/to/Node-LICENSE'
scripts/bundle-macos.sh --production
```

The script builds the release app, packages the extension bridge and its locked
npm dependencies, and embeds Node and the four native helpers. It signs the helpers
and signs Node with the JIT entitlement, then
signs the app with hardened runtime and a secure timestamp. It submits an archive
for notarization, requires an accepted result, staples the ticket, checks
Gatekeeper and the signature, and produces `target/release/bundle/XCast.app` and
`target/release/bundle/XCast.zip`. The output path follows Cargo's configured
target directory. A failed run leaves the previous bundle in place until the
new app has passed those checks. Network access is required for npm, timestamping,
and notarization. The notarization profile may also be configured to use a
non-default keychain with `notarytool`'s normal keychain configuration.

The normal `scripts/bundle-macos.sh` and `--release` modes remain development
bundles; they do not claim production notarization. Review the Node distribution
and bundled npm licenses for the intended distribution. Extension execution
still uses the restricted worker and host-mediated actions described in
`docs/compatibility.md`; code signing does not make extensions trustworthy.
