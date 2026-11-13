# XCast roadmap

XCast is an independently developed macOS launcher. Raycast is a reference
for the local user experience, not an extension ABI or SDK compatibility
requirement. Third-party XCast extensions run in Docker and connect to the local
desktop app. Local features must remain usable without an account.

The actionable inventory is in [remaining tasks](remaining-tasks.md), and the
[current status](continuation-plan.md) links to recorded acceptance evidence.
Historical SDK and comparison documents remain as development records; they
are not release gates for the independent extension platform.

1. **Local launcher:** complete and validate searchable applications, files,
   clipboard history, text expansion, scripts, notes, quicklinks, calculator,
   window management and preferences. Validate configurable global shortcuts
   and periodic application-index refresh in real use, and measure startup and
   search latency.
2. **Docker extension platform:** define and document the XCast extension
   protocol, connect a native UI to container-hosted commands, and provide a
   usable SDK, example and lifecycle management. Host operations require
   explicit local authorization; Docker isolation alone cannot grant access to
   macOS resources. Verify the complete flow on an actual Docker runtime.
3. **Optional local service:** maintain account-free local use; keep private
   sync, sharing and the existing registry optional. A Docker account API is
   not itself an extension execution environment.
4. **Release quality:** verify an independently runnable local bundle on a
   clean Mac, broader keyboard/VoiceOver and real-device interaction, resource
   limits and independent security review. Developer ID and notarization are
   separate distribution work, not prerequisites for local development.
