import Foundation
import XCTest
@testable import XCastMobileCore

final class XCastMobileCoreTests: XCTestCase {
    private func makeTempStore() throws -> (URL, XCastMobileStore) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("xcast-ios-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return (dir, XCastMobileStore(baseDirectory: dir))
    }

    func testOfflineStoreSearchShareAndWidgetSnapshotWorkWithoutAccount() throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        let note = try store.ingestSharePayload(.markdownNote(title: "Trip Plan", markdown: "- [ ] Pack charger"))
        XCTAssertEqual(note.kind, .note)

        let link = try store.ingestSharePayload(.url(title: "XCast", url: URL(string: "https://xcast.example")!))
        XCTAssertEqual(link.kind, .quicklink)

        XCTAssertThrowsError(
            try store.ingestSharePayload(.url(title: "Bad", url: URL(string: "file:///etc/passwd")!))
        )

        var cfg = MobileHomeConfig()
        cfg.pinnedIDs = [note.id]
        try store.updateHomeConfig(cfg)

        let hits = try store.search(query: "", limit: 10)
        XCTAssertEqual(hits.first?.id, note.id)

        let searchHits = try store.search(query: "charger", limit: 10)
        XCTAssertEqual(searchHits.map(\.id), [note.id])

        let snap = try store.refreshWidgetSnapshot(maxItems: 4)
        XCTAssertEqual(snap.schemaVersion, 1)
        XCTAssertEqual(snap.items.first?.id, note.id)
        XCTAssertNotNil(store.loadWidgetSnapshot())
    }

    func testCrossPlatformE2EECryptoMatchesRustWireFormat() throws {
        let fixedKeyData = Data(repeating: 0x42, count: 32)
        let key = try XCastSyncKey(rawKey: fixedKeyData)

        XCTAssertEqual(
            key.keyID,
            "425ed4e4a36b30ea21b90e21c712c649e8214c29b7eaf68089d1039c6e55384c"
        )
        XCTAssertEqual(
            try key.remoteID(account: "acct-1", collection: "notes", localID: "note:hello/world"),
            "enc:7aa1109e93a67e466709ee16193fd7a563b94f5afeff070538758baa1018e672"
        )

        let plaintext = Data(#"{"id":"note:1","title":"Private"}"#.utf8)
        let remoteID = try key.remoteID(account: "acct-1", collection: "notes", localID: "note:1")
        let envelope = try key.seal(
            account: "acct-1",
            collection: "notes",
            itemID: remoteID,
            deleted: false,
            plaintext: plaintext
        )
        let opened = try key.open(
            account: "acct-1",
            collection: "notes",
            itemID: remoteID,
            deleted: false,
            envelope: envelope
        )
        XCTAssertEqual(opened, plaintext)

        // Wrong collection, wrong deleted flag, or wrong key must fail AEAD auth.
        XCTAssertThrowsError(
            try key.open(account: "acct-1", collection: "snippets", itemID: remoteID, deleted: false, envelope: envelope)
        )
        XCTAssertThrowsError(
            try key.open(account: "acct-1", collection: "notes", itemID: remoteID, deleted: true, envelope: envelope)
        )
        let other = try XCastSyncKey.generate()
        XCTAssertThrowsError(
            try other.open(account: "acct-1", collection: "notes", itemID: remoteID, deleted: false, envelope: envelope)
        )

        let verifier = try key.makeVerifier(account: "acct-1")
        try key.verify(account: "acct-1", verifier: verifier)
    }

    func testKeyboardPolicySwipeSuggestionsAndHandoffBoundaries() throws {
        let secure = KeyboardSurfacePolicy.forContext(
            KeyboardContext(isSecureField: true, hasFullAccess: true)
        )
        XCTAssertTrue(secure.allowTyping)
        XCTAssertFalse(secure.allowSnippets)
        XCTAssertFalse(secure.allowAIHandoff)
        XCTAssertFalse(secure.allowDictationHandoff)
        XCTAssertFalse(secure.allowLearning)

        let offline = KeyboardContext(isSecureField: false, hasFullAccess: false)
        let offlinePolicy = KeyboardSurfacePolicy.forContext(offline)
        XCTAssertTrue(offlinePolicy.allowSnippets)
        XCTAssertTrue(offlinePolicy.allowEmoji)
        XCTAssertFalse(offlinePolicy.allowAIHandoff)
        XCTAssertFalse(offlinePolicy.allowDictationHandoff)

        XCTAssertEqual(KeyboardTextEngine.suggestCompletions(prefix: "he", limit: 3), ["help", "hello"])
        XCTAssertEqual(KeyboardTextEngine.decodeSwipe(keysPath: "hhweelllloo", limit: 2), ["hello"])

        XCTAssertThrowsError(
            try KeyboardTextEngine.buildHandoffURL(
                context: offline,
                request: KeyboardHandoffRequest(action: .dictation, text: "hi")
            )
        )

        let full = KeyboardContext(isSecureField: false, hasFullAccess: true)
        let req = KeyboardHandoffRequest(action: .aiRewrite, text: "polish paragraph", returnScheme: "xcast-host")
        let url = try KeyboardTextEngine.buildHandoffURL(context: full, request: req)
        let decoded = try KeyboardTextEngine.parseHandoffURL(url)
        XCTAssertEqual(decoded, req)

        let evilURL = URL(string: "xcast://handoff?action=dictation&text=ok&return_scheme=javascript")!
        XCTAssertThrowsError(try KeyboardTextEngine.parseHandoffURL(evilURL))
    }

    func testRemoteMCPValidationAndCapabilitiesAndIntents() throws {
        let caps = MobileCapabilityReport()
        XCTAssertEqual(caps.minIOSVersion, "18.0")
        XCTAssertTrue(caps.localAccountFree)
        XCTAssertTrue(caps.supportsRemoteHTTPSMCP)
        XCTAssertFalse(caps.supportsStdioMCP)
        XCTAssertFalse(caps.supportsDesktopAIExtensions)

        let (_, store) = try makeTempStore()
        let mcp = try store.validateRemoteMCP(transport: "streamable_http", name: "Linear", urlString: "https://mcp.linear.app/sse")
        XCTAssertEqual(mcp.name, "Linear")
        XCTAssertThrowsError(try store.validateRemoteMCP(transport: "stdio", name: "Local", urlString: "npx server"))
        XCTAssertThrowsError(try store.validateRemoteMCP(transport: "http", name: "Plain", urlString: "http://example.com/mcp"))

        try XCastMobileStore.validateShortcutIntent(.startDictation(style: "clean"))
        XCTAssertThrowsError(try XCastMobileStore.validateShortcutIntent(.startDictation(style: "bad")))
    }
}
