# XCast roadmap

The repository is an initial working foundation, not a Raycast replacement yet. Each milestone should ship with a tested compatibility matrix and a reproducible macOS build.

The active user-selected scope is **local Mac use, a Docker API, and both
extension sharing and team Quicklink/Snippet sharing**. See
[self-hosting](self-hosting.md). Paid Apple distribution signing/notarization,
App Store release and hosted SaaS deployment are deferred; they do not block
local use. Existing optional billing/AI infrastructure is outside this delivery.

1. **Local launcher:** native text input with IME and accessibility support; in-app Quicklink and Snippet management; app index updates; file search, clipboard history, notes, calculator, window management, and local preferences. Measure cold start and search latency on representative libraries.
2. **Extension compatibility:** implement the public `@raycast/api` surface against a pinned SDK version, React component rendering, extension storage, OAuth, permissions, process lifecycle, and compatibility tests using published extensions. The current Node worker is an experimental protocol only.
3. **Self-hostable service:** connect desktop sync to the API with device identity, conflict copies, encrypted transport and backup/restore; add account login, token rotation and revocation, and an operator guide. Preserve local use without an account.
4. **Hosted SaaS:** tenancy, regional deployment, billing, subscription entitlements, AI provider configuration, team administration, metering, and operational monitoring. Publish data retention and portability rules before onboarding customers.
5. **Release quality:** code signing, notarization, auto-update, keyboard and screen-reader testing, security review of untrusted extension execution, and public compatibility reports. Windows and Linux follow a stable macOS baseline.
