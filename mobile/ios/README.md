# XCast iOS & iPadOS Client (`R11`: `MOB-01`–`MOB-03`)

Swift 6 package (`iOS 18.0+`, App Group `group.com.xcast.shared`) implementing the mobile core, E2EE sync wire compatibility, adaptive iPhone/iPad UI, custom System Keyboard extension controller, Share Extension ingestion, Home/Lock Screen Widgets, Control Center control, and App Intents / Shortcuts / Action Button integration.

## Security & Account-Free Boundaries

1. **100% Account-Free Local Use:** Home, Unified Search, Notes, Snippets, Quicklinks, Swipe/Suggestions keyboard, Emoji, Share Extension capture, Local Widgets, and Offline Shortcuts run without an XCast account.
2. **Interoperable E2EE:** `XCastSyncCrypto` implements ChaCha20-Poly1305 + HMAC-SHA256 matching `crates/xcast-desktop/src/crypto.rs` byte-for-byte.
3. **Keyboard Safety (`MOB-02`):**
   - `isSecureTextEntry == true` immediately disables snippets, Quicklinks, AI rewrite, dictation handoff, GIF lookup, suggestions, and learning.
   - `hasFullAccess == false` keeps offline typing, swipe, suggestions, emoji, snippets, and Quicklinks working while disabling network/mic handoff (`xcast://handoff`).
4. **Remote MCP Boundary (`MOB-01`):** Only remote HTTPS MCP endpoints (`http` / `streamable_http` / `sse` over `https://`) are accepted. Local `stdio` MCP servers and desktop AI Extensions do **not** run on iOS.

## Multi-Target Xcode App & Extensions Project

`mobile/ios/XCastMobile.xcodeproj` (`scheme: XCastMobile`) links the local Swift 6 package across 4 targets with App Group entitlement (`group.com.xcast.shared`):

- `XCastMobileApp` (`com.xcast.mobile`): host SwiftUI app (`CFBundleURLTypes`: `xcast`, `NSMicrophoneUsageDescription`, `NSSpeechRecognitionUsageDescription`).
- `XCastKeyboardExtension` (`com.xcast.mobile.keyboard`): custom keyboard extension (`RequestsOpenAccess = false` by default; offline typing/swipe/snippets work without full access).
- `XCastShareExtension` (`com.xcast.mobile.share`): Share Sheet extension accepting URLs and plain text.
- `XCastWidgetsExtension` (`com.xcast.mobile.widgets`): Home/Lock Screen Widget and iOS 18 Control Center search widget.

## External Acceptance Boundary

- Swift 6 package unit tests (`swift test --package-path mobile/ios`) run on macOS and the multi-target `XCastMobile.xcodeproj` builds cleanly (`CODE_SIGNING_ALLOWED=NO`) against `iPhoneSimulator` (`iOS 18.0` deployment target).
- Physical iPhone/iPad testing, live Third-Party Keyboard host-app switching, Xcode app-bundle signing/provisioning, and TestFlight distribution remain external Xcode/device acceptance gates.
