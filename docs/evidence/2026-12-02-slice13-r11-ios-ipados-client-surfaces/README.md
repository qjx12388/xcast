# Slice 13 Evidence (`R11`): iOS/iPadOS Client & System Surfaces

- **Date:** 2026-12-02
- **Roadmap scope:** `R11` (`MOB-01`–`MOB-03`)
- **Non-negotiables preserved:** `Cargo.toml` and `Cargo.lock` completely unchanged; all local mobile features run 100% offline without an account; `stdio` MCP servers and desktop AI Extensions are explicitly excluded on iOS; `isSecureTextEntry` locks down keyboard snippets/AI/dictation/learning; `!hasFullAccess` disables network/mic handoff while retaining offline typing, emoji, snippets, and Quicklinks.

## Summary of Changes

1. **Shared Mobile Domain & Policy Contract (`crates/xcast-core/src/mobile.rs`)**
   - Implemented `MobileCapabilityReport` (`iOS 18.0`, `local_account_free: true`, `supports_e2ee_sync: true`, `supports_remote_https_mcp: true`, `supports_stdio_mcp: false`, `supports_desktop_ai_extensions: false`), `MobileHomeConfig` + `search_mobile_catalog`, and `validate_mobile_remote_mcp` (rejecting `stdio` and non-`https://` URLs).
   - Implemented `KeyboardContext`, `KeyboardSurfacePolicy`, `suggest_completions`, `decode_swipe_candidates`, and `build_handoff_url` / `parse_handoff_url` (`xcast://handoff?...`) blocking handoff on `isSecureTextEntry == true`, blocking dictation/AI handoff when `!hasFullAccess`, and rejecting unsafe return schemes (`javascript`, `data`, `file`).
   - Implemented `ingest_share_payload` (URL scheme validation rejecting `file://`/`javascript:`, `<= 1 MiB` notes), `build_widget_snapshot`, and `validate_shortcut_intent`, plus 4 unit test suites exported from [`crates/xcast-core/src/lib.rs`](../../../crates/xcast-core/src/lib.rs).

2. **Cross-Language E2EE Wire Vector Verification (`crates/xcast-desktop/src/crypto.rs`)**
   - Added `cross_platform_ios_crypto_vector_matches_spec` asserting exact `key_id` (`425ed4e4...`) and HMAC-derived `enc:` identity (`enc:7aa1109e...`) matched byte-for-byte by Swift's `CryptoKit` implementation.

3. **Swift 6 iOS/iPadOS Package (`mobile/ios/`)**
   - [`mobile/ios/Package.swift`](../../../mobile/ios/Package.swift): Swift 6 package targeting `.iOS(.v18)` and `.macOS(.v14)` with `XCastMobileCore`, `XCastMobileUI`, and `XCastMobileCoreTests`.
   - `XCastMobileCore`: [`XCastMobileModels.swift`](../../../mobile/ios/Sources/XCastMobileCore/XCastMobileModels.swift) (`XCastMobileStore` App Group JSON store, LWW merge helper, offline search, Share ingestion, Widget snapshot, Remote HTTPS MCP validator), [`XCastSyncCrypto.swift`](../../../mobile/ios/Sources/XCastMobileCore/XCastSyncCrypto.swift) (`CryptoKit` ChaCha20-Poly1305 AEAD & HMAC-SHA256 wire parity), and [`XCastKeyboardEngine.swift`](../../../mobile/ios/Sources/XCastMobileCore/XCastKeyboardEngine.swift).
   - `XCastMobileUI`: [`HomeView.swift`](../../../mobile/ios/Sources/XCastMobileUI/HomeView.swift) (`NavigationSplitView` iPad layout, searchable Home sections, VoiceOver accessibility labels, hardware shortcuts, explicit cloud/MCP disclosures), [`XCastKeyboardViewController.swift`](../../../mobile/ios/Sources/XCastMobileUI/XCastKeyboardViewController.swift) (`UIInputViewController` enforcing live secure-field & Full-Access boundaries + `xcast://handoff`), and [`XCastSystemSurfaces.swift`](../../../mobile/ios/Sources/XCastMobileUI/XCastSystemSurfaces.swift) (`AppIntents`, `AppShortcutsProvider`, Action Button intent, `WidgetKit` timeline widget, iOS 18 `ControlWidget`, and `XCastShareExtensionProcessor`).
   - [`mobile/ios/Tests/XCastMobileCoreTests/XCastMobileCoreTests.swift`](../../../mobile/ios/Tests/XCastMobileCoreTests/XCastMobileCoreTests.swift) & [`mobile/ios/README.md`](../../../mobile/ios/README.md).

## Open Acceptance Boundaries
- Physical iPhone/iPad testing, third-party host-app keyboard switching, Xcode signed `.xcodeproj` app/extension target bundling/entitlements (`group.com.xcast.shared`), live microphone dictation handoff, and TestFlight distribution remain external Xcode/device acceptance gates.
