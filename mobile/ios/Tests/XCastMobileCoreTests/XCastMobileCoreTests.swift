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

    func testSyncClientLoginPolicyOIDCAndBidirectionalE2EESync() async throws {
        actor MockTransport: XCastHTTPTransport {
            var policyStatus = 200
            var policyBodyData: Data = Data(#"{"managed":false}"#.utf8)
            var revokedCount = 0
            var accountID = "11111111-1111-1111-1111-111111111111"
            var keyID: String?
            var verifier: XCastSyncEnvelope?
            var revisionSeq: Int64 = 0
            var itemsByCollection: [String: [[String: Any]]] = [:]
            var lastLoginTOTP: String?

            func setPolicy(status: Int, jsonObject: [String: Any]) {
                policyStatus = status
                policyBodyData = (try? JSONSerialization.data(withJSONObject: jsonObject)) ?? Data("{}".utf8)
            }

            func clearKeyID() { keyID = nil }
            func getLastLoginTOTP() -> String? { lastLoginTOTP }
            func getRevokedCount() -> Int { revokedCount }

            func dumpItemsText() throws -> String {
                let data = try JSONSerialization.data(withJSONObject: itemsByCollection)
                return String(decoding: data, as: UTF8.self)
            }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                guard let url = request.url else {
                    throw XCastSyncClientError.invalidPayload("Missing URL")
                }
                let method = request.httpMethod ?? "GET"
                let path = url.path
                let bodyObj: [String: Any] = request.httpBody
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]

                func reply(_ status: Int, _ json: Any) -> (Data, HTTPURLResponse) {
                    let data = (try? JSONSerialization.data(withJSONObject: json)) ?? Data("{}".utf8)
                    let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!
                    return (data, resp)
                }

                if method == "POST", path == "/v1/login" {
                    lastLoginTOTP = bodyObj["totp_code"] as? String
                    return reply(200, ["token": "tok-pw-1"])
                }
                if method == "POST", path.hasSuffix("/oidc/start") {
                    let redir = (bodyObj["redirect_uri"] as? String) ?? "xcast://oauth"
                    let challenge = String(repeating: "c", count: 43)
                    let encoded = redir.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? redir
                    return reply(200, [
                        "authorization_url": "https://idp.example/authorize?response_type=code&client_id=xcast&state=state-1234567890123456&code_challenge=\(challenge)&code_challenge_method=S256&redirect_uri=\(encoded)",
                        "state": "state-1234567890123456",
                    ])
                }
                if method == "POST", path.hasSuffix("/oidc/callback") {
                    return reply(200, ["token": "tok-oidc-1"])
                }
                if method == "GET", path == "/v1/enterprise/policy" {
                    let resp = HTTPURLResponse(url: url, statusCode: policyStatus, httpVersion: "HTTP/1.1", headerFields: nil)!
                    return (policyBodyData, resp)
                }
                if method == "DELETE", path == "/v1/tokens/current" {
                    revokedCount += 1
                    return (Data(), HTTPURLResponse(url: url, statusCode: 204, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "GET", path == "/v1/account" {
                    return reply(200, ["id": accountID, "email": "alice@corp.example"])
                }
                if method == "GET", path == "/v1/sync-encryption" {
                    var payload: [String: Any] = [:]
                    if let keyID { payload["key_id"] = keyID }
                    if let verifier, let vData = try? JSONEncoder().encode(verifier),
                       let vObj = try? JSONSerialization.jsonObject(with: vData) {
                        payload["verifier"] = vObj
                    }
                    return reply(200, payload)
                }
                if method == "PUT", path == "/v1/sync-encryption" {
                    keyID = bodyObj["key_id"] as? String
                    if let vObj = bodyObj["verifier"],
                       let vData = try? JSONSerialization.data(withJSONObject: vObj),
                       let decoded = try? JSONDecoder().decode(XCastSyncEnvelope.self, from: vData) {
                        verifier = decoded
                    }
                    return (Data(), HTTPURLResponse(url: url, statusCode: 204, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "GET", path.hasPrefix("/v1/sync/") {
                    let col = String(path.dropFirst("/v1/sync/".count))
                    let afterStr = URLComponents(url: url, resolvingAgainstBaseURL: false)?
                        .queryItems?.first(where: { $0.name == "after" })?.value ?? "0"
                    let after = Int64(afterStr) ?? 0
                    let items = (itemsByCollection[col] ?? []).filter { ($0["revision"] as? Int64 ?? 0) > after }
                    let nextCursor = items.last?["revision"] as? Int64 ?? after
                    return reply(200, ["items": items, "next_cursor": nextCursor])
                }
                if method == "PUT", path.hasPrefix("/v1/sync/") {
                    let rest = String(path.dropFirst("/v1/sync/".count))
                    let parts = rest.split(separator: "/", maxSplits: 1).map(String.init)
                    let col = parts[0]
                    let itemID = parts[1]
                    revisionSeq += 1
                    var row: [String: Any] = [
                        "item_id": itemID,
                        "deleted": (bodyObj["deleted"] as? Bool) ?? false,
                        "revision": revisionSeq,
                    ]
                    if let payload = bodyObj["payload"] {
                        row["payload"] = payload
                    }
                    var list = itemsByCollection[col] ?? []
                    list.removeAll(where: { ($0["item_id"] as? String) == itemID })
                    list.append(row)
                    itemsByCollection[col] = list
                    return reply(200, row)
                }
                return reply(404, ["error": "not found"])
            }
        }

        let (dirA, storeA) = try makeTempStore()
        let (dirB, storeB) = try makeTempStore()
        defer {
            try? FileManager.default.removeItem(at: dirA)
            try? FileManager.default.removeItem(at: dirB)
        }

        let transport = MockTransport()
        let secretsA = InMemorySecretStore()
        let secretsB = InMemorySecretStore()
        let clientA = XCastSyncClient(store: storeA, baseDirectory: dirA, secrets: secretsA, transport: transport)
        let clientB = XCastSyncClient(store: storeB, baseDirectory: dirB, secrets: secretsB, transport: transport)

        // Reject insecure HTTP remote origin
        await XCTAssertThrowsErrorAsync(try await clientA.setServerURL("http://remote.example"))
        _ = try await clientA.setServerURL("https://sync.acme.example")
        _ = try await clientB.setServerURL("https://sync.acme.example")

        // Password + 2FA login
        try await clientA.loginWithPassword(email: "alice@corp.example", password: "secret", totpCode: "123456")
        let seenTOTP = await transport.getLastLoginTOTP()
        XCTAssertEqual(seenTOTP, "123456")
        let signedInA = try await clientA.hasSession()
        XCTAssertTrue(signedInA)

        // Enable E2EE & upload local Quicklink + Snippet + Note on Device A
        try storeA.upsertEntry(XCastEntry(id: "link:portal", kind: .quicklink, title: "Portal", target: "https://portal.acme.example"))
        try storeA.upsertEntry(XCastEntry(id: "snippet:sig", kind: .snippet, title: "Sig", target: "ios-secret-snippet"))
        try storeA.upsertEntry(XCastEntry(id: "note:runbook", kind: .note, title: "Runbook", target: "ios-secret-note-body"))
        let recoveryKey = try await clientA.enableEncryption()
        let repA = try await clientA.syncNow()
        XCTAssertEqual(repA.uploaded, 3)

        // Ensure wire items are enc:... with zero plaintext
        let dumpedText = try await transport.dumpItemsText()
        XCTAssertFalse(dumpedText.contains("ios-secret-note-body"))
        XCTAssertFalse(dumpedText.contains("ios-secret-snippet"))
        XCTAssertTrue(dumpedText.contains("enc:"))

        // OIDC PKCE start/complete on Device B + state mismatch rejection
        let teamUUID = "22222222-2222-2222-2222-222222222222"
        let start = try await clientB.startOIDCLogin(teamID: teamUUID, redirectURI: "xcast://oauth")
        let badCallback = URL(string: "xcast://oauth?code=c1&state=wrong-state")!
        await XCTAssertThrowsErrorAsync(try await clientB.completeOIDCLogin(teamID: teamUUID, callbackURL: badCallback, expectedState: start.state))
        let goodCallback = URL(string: "xcast://oauth?code=c1&state=\(start.state)")!
        try await clientB.completeOIDCLogin(teamID: teamUUID, callbackURL: goodCallback, expectedState: start.state)

        // Wrong recovery key fails closed; valid key syncs all 3 items cleanly
        let wrongKey = try XCastSyncKey.generate().exportBase64()
        await XCTAssertThrowsErrorAsync(try await clientB.importRecoveryKey(wrongKey))
        try await clientB.importRecoveryKey(recoveryKey)
        let repB = try await clientB.syncNow()
        XCTAssertEqual(repB.downloaded, 3)
        let syncedB = try storeB.search(query: "", limit: 20)
        XCTAssertEqual(Set(syncedB.map(\.id)), ["link:portal", "snippet:sig", "note:runbook"])

        // Downgrade detection if server key_id is unexpectedly cleared
        await transport.clearKeyID()
        await XCTAssertThrowsErrorAsync(try await clientB.syncNow())

        // Fail-closed managed policy rejection revokes token without saving session
        await transport.setPolicy(status: 403, jsonObject: ["error": "IP blocked"])
        await XCTAssertThrowsErrorAsync(try await clientB.loginWithPassword(email: "blocked@corp.example", password: "pw"))
        let revCount = await transport.getRevokedCount()
        XCTAssertGreaterThanOrEqual(revCount, 1)

        // Logout preserves local items for offline account-free use
        await clientB.logout()
        let signedInB = try await clientB.hasSession()
        XCTAssertFalse(signedInB)
        XCTAssertEqual(try storeB.search(query: "", limit: 20).count, 3)
    }

    private func XCTAssertThrowsErrorAsync<T>(
        _ expression: @autoclosure () async throws -> T
    ) async {
        do {
            _ = try await expression()
            XCTFail("Expected async expression to throw")
        } catch {
        }
    }
}
