import CryptoKit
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
                if method == "POST", path.hasSuffix("/saml/start") {
                    let redir = (bodyObj["redirect_uri"] as? String) ?? "xcast://oauth"
                    let encoded = redir.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? redir
                    return reply(200, [
                        "authorization_url": "https://idp.example/saml?SAMLRequest=fZJNT8MwDIbv&RelayState=samlstate1234567890&redirect_uri=\(encoded)",
                        "state": "samlstate1234567890",
                    ])
                }
                if method == "POST", path.hasSuffix("/saml/exchange") {
                    return reply(200, ["token": "tok-saml-1"])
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

        // OIDC PKCE & SAML start/complete on Device B + state mismatch rejection
        let teamUUID = "22222222-2222-2222-2222-222222222222"
        let start = try await clientB.startOIDCLogin(teamID: teamUUID, redirectURI: "xcast://oauth")
        let badCallback = URL(string: "xcast://oauth?code=c1&state=wrong-state")!
        await XCTAssertThrowsErrorAsync(try await clientB.completeOIDCLogin(teamID: teamUUID, callbackURL: badCallback, expectedState: start.state))
        let goodCallback = URL(string: "xcast://oauth?code=c1&state=\(start.state)")!
        try await clientB.completeOIDCLogin(teamID: teamUUID, callbackURL: goodCallback, expectedState: start.state)

        let samlStart = try await clientB.startSAMLLogin(teamID: teamUUID, redirectURI: "xcast://oauth")
        let badSamlCallback = URL(string: "xcast://oauth?code=s1&state=wrong-state")!
        await XCTAssertThrowsErrorAsync(try await clientB.completeSAMLLogin(teamID: teamUUID, callbackURL: badSamlCallback, expectedState: samlStart.state))
        let goodSamlCallback = URL(string: "xcast://oauth?code=s1&state=\(samlStart.state)")!
        try await clientB.completeSAMLLogin(teamID: teamUUID, callbackURL: goodSamlCallback, expectedState: samlStart.state)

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

    func testSyncRotationWipeSessionsExtendedCollectionsAndLiveClients() async throws {
        actor LifecycleMockTransport: XCastHTTPTransport {
            var accountID = "11111111-1111-1111-1111-111111111111"
            var keyID: String?
            var verifier: XCastSyncEnvelope?
            var revisionSeq: Int64 = 0
            var itemsByCollection: [String: [[String: Any]]] = [:]
            var deviceNames: [String: String] = ["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa": "iPhone Test"]
            var revokedIDs: Set<String> = []
            var wipeCount = 0
            var lastIdempotencyKey: String?

            func seedRemoteSetting(key: XCastSyncKey) throws {
                let raw = Data(#"{"id":"theme","payload":{"theme":"dark"}}"#.utf8)
                let rid = try key.remoteID(account: accountID, collection: "settings", localID: "theme")
                let env = try key.seal(account: accountID, collection: "settings", itemID: rid, deleted: false, plaintext: raw)
                let envObj = try JSONSerialization.jsonObject(with: try JSONEncoder().encode(env))
                revisionSeq += 1
                itemsByCollection["settings"] = [[
                    "item_id": rid,
                    "deleted": false,
                    "revision": revisionSeq,
                    "payload": envObj,
                ]]
            }

            func getKeyID() -> String? { keyID }
            func getWipeCount() -> Int { wipeCount }
            func getLastIdempotencyKey() -> String? { lastIdempotencyKey }

            func itemsDataFor(collection: String) throws -> Data {
                try JSONSerialization.data(withJSONObject: itemsByCollection[collection] ?? [])
            }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                guard let url = request.url else {
                    throw XCastSyncClientError.invalidPayload("Missing URL")
                }
                let method = request.httpMethod ?? "GET"
                let path = url.path
                let bodyObj: [String: Any] = request.httpBody
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]

                func reply(_ status: Int, _ json: Any, contentType: String = "application/json") -> (Data, HTTPURLResponse) {
                    let data = (try? JSONSerialization.data(withJSONObject: json)) ?? Data("{}".utf8)
                    let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": contentType])!
                    return (data, resp)
                }

                if method == "POST", path == "/v1/login" {
                    return reply(200, ["token": "tok-ios-1"])
                }
                if method == "GET", path == "/v1/enterprise/policy" {
                    return reply(200, ["managed": false])
                }
                if method == "GET", path == "/v1/account" {
                    return reply(200, ["id": accountID, "email": "ios@corp.example"])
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
                if method == "POST", path == "/v1/sync-encryption/rotate" {
                    guard keyID == (bodyObj["old_key_id"] as? String) else {
                        return reply(409, ["error": "old_key_id mismatch"])
                    }
                    keyID = bodyObj["new_key_id"] as? String
                    if let vObj = bodyObj["verifier"],
                       let vData = try? JSONSerialization.data(withJSONObject: vObj),
                       let decoded = try? JSONDecoder().decode(XCastSyncEnvelope.self, from: vData) {
                        verifier = decoded
                    }
                    for item in (bodyObj["items"] as? [[String: Any]]) ?? [] {
                        guard let col = item["collection"] as? String,
                              let oldID = item["item_id"] as? String,
                              let newID = item["encrypted_id"] as? String else { continue }
                        revisionSeq += 1
                        var list = itemsByCollection[col] ?? []
                        list.removeAll(where: { ($0["item_id"] as? String) == oldID })
                        list.append([
                            "item_id": newID,
                            "deleted": (item["deleted"] as? Bool) ?? false,
                            "revision": revisionSeq,
                            "payload": item["payload"] as Any,
                        ])
                        itemsByCollection[col] = list
                    }
                    return (Data(), HTTPURLResponse(url: url, statusCode: 204, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "DELETE", path == "/v1/sync" {
                    wipeCount += 1
                    itemsByCollection.removeAll()
                    keyID = nil
                    verifier = nil
                    return (Data(), HTTPURLResponse(url: url, statusCode: 204, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "GET", path == "/v1/sessions" {
                    let s1: [String: Any] = [
                        "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                        "device_name": deviceNames["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"] ?? "iPhone",
                        "created_at": "2026-12-03T18:00:00Z",
                        "expires_at": "2026-12-10T18:00:00Z",
                        "current": true,
                    ]
                    var s2: [String: Any] = [
                        "id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                        "device_name": "Old iPad",
                        "created_at": "2026-12-01T18:00:00Z",
                        "expires_at": "2026-12-10T18:00:00Z",
                        "current": false,
                    ]
                    if revokedIDs.contains("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb") {
                        s2["revoked_at"] = "2026-12-03T18:05:00Z"
                    }
                    let data = try JSONSerialization.data(withJSONObject: [s1, s2])
                    return (data, HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "PATCH", path == "/v1/sessions/current" {
                    deviceNames["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"] = bodyObj["device_name"] as? String
                    return (Data(), HTTPURLResponse(url: url, statusCode: 204, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }
                if method == "DELETE", path.hasPrefix("/v1/sessions/") {
                    let tail = String(path.dropFirst("/v1/sessions/".count))
                    if tail == "others" {
                        revokedIDs.insert("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb")
                    } else {
                        revokedIDs.insert(tail)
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
                if path == "/mcp" {
                    let rpcMethod = bodyObj["method"] as? String
                    if rpcMethod == "tools/list" {
                        let sse = "data: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"tools\":[{\"name\":\"search_docs\",\"description\":\"Search documentation\"}]}}\n\n"
                        return (Data(sse.utf8), HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "text/event-stream"])!)
                    }
                    if rpcMethod == "tools/call" {
                        return reply(200, ["jsonrpc": "2.0", "id": 2, "result": ["content": [["type": "text", "text": "matched-doc"]]]])
                    }
                }
                if path == "/v1/chat/completions" {
                    return reply(200, ["choices": [["message": ["content": "BYOK reply"]]]])
                }
                if path.hasSuffix("/ai/chat") {
                    lastIdempotencyKey = request.value(forHTTPHeaderField: "Idempotency-Key")
                    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hosted \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Team Reply\"}}]}\n\ndata: [DONE]\n\n"
                    return (Data(sse.utf8), HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "text/event-stream"])!)
                }
                return reply(404, ["error": "not found"])
            }
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = LifecycleMockTransport()
        let secrets = InMemorySecretStore()
        let client = XCastSyncClient(store: store, baseDirectory: dir, secrets: secrets, transport: transport)

        _ = try await client.setServerURL("https://sync.acme.example")
        try await client.loginWithPassword(email: "ios@corp.example", password: "secret")
        let initialKeyStr = try await client.enableEncryption()
        let initialKey = try XCastSyncKey.parse(base64Encoded: initialKeyStr)

        // Seed opaque desktop setting on server + local extended AI/MCP items on iOS.
        try await transport.seedRemoteSetting(key: initialKey)
        try store.upsertEntry(XCastEntry(id: "note:local-keep", kind: .note, title: "Local Keep", target: "Preserved on wipe"))
        try store.upsertAICommand(MobileAICommandSummary(id: "cmd-1", title: "Summarize", prompt: "Summarize clipboard"))
        try store.upsertRemoteMCP(MobileRemoteMcpConfig(name: "DocsMCP", url: "https://mcp.acme.example/mcp"))
        try await client.setExtendedCollectionEnabled("ai_commands", enabled: true)
        try await client.setExtendedCollectionEnabled("mcp_configs", enabled: true)

        let syncReport = try await client.syncNow()
        XCTAssertGreaterThanOrEqual(syncReport.uploaded, 3)

        // Key rotation re-encrypts quicklinks, extended items, and opaque desktop settings.
        let rotated = try await client.rotateRecoveryKey()
        XCTAssertNotEqual(rotated.recoveryKey, initialKeyStr)
        XCTAssertEqual(rotated.reencryptedCount, 4)
        let activeKeyID = await transport.getKeyID()
        XCTAssertEqual(activeKeyID, rotated.newKeyID)

        let settingsRaw = try await transport.itemsDataFor(collection: "settings")
        let settingsRows = try XCTUnwrap(try JSONSerialization.jsonObject(with: settingsRaw) as? [[String: Any]])
        XCTAssertEqual(settingsRows.count, 1)
        let rotatedKey = try XCastSyncKey.parse(base64Encoded: rotated.recoveryKey)
        let envData = try JSONSerialization.data(withJSONObject: settingsRows[0]["payload"] as Any)
        let rotatedEnv = try JSONDecoder().decode(XCastSyncEnvelope.self, from: envData)
        let plainSetting = try rotatedKey.open(
            account: "11111111-1111-1111-1111-111111111111",
            collection: "settings",
            itemID: settingsRows[0]["item_id"] as! String,
            deleted: false,
            envelope: rotatedEnv
        )
        XCTAssertTrue(String(decoding: plainSetting, as: UTF8.self).contains("dark"))

        // Sessions list/rename/revoke.
        let sessions = try await client.listSessions()
        XCTAssertEqual(sessions.count, 2)
        try await client.renameCurrentSession("iPhone Studio")
        try await client.revokeOtherSessions()
        let refreshedSessions = try await client.listSessions()
        XCTAssertEqual(refreshedSessions.first(where: { $0.current })?.deviceName, "iPhone Studio")
        XCTAssertNotNil(refreshedSessions.first(where: { !$0.current })?.revokedAt)

        // Remote HTTPS MCP + AI clients.
        let mcpClient = XCastRemoteMCPClient(transport: transport)
        await XCTAssertThrowsErrorAsync(try await mcpClient.listTools(serverURL: "http://mcp.insecure.example/mcp"))
        let tools = try await mcpClient.listTools(serverURL: "https://mcp.acme.example/mcp")
        XCTAssertEqual(tools, [MobileMCPTool(name: "search_docs", description: "Search documentation")])
        let callOut = try await mcpClient.callTool(serverURL: "https://mcp.acme.example/mcp", name: "search_docs", arguments: ["q": "sync"])
        XCTAssertEqual(callOut, "matched-doc")

        let aiClient = XCastMobileAIClient(transport: transport)
        let byokReply = try await aiClient.sendBYOKChat(endpointURL: "https://ai.acme.example", apiKey: "sk-test", model: "gpt-4o-mini", prompt: "Hi")
        XCTAssertEqual(byokReply, "BYOK reply")
        let hostedReply = try await aiClient.sendHostedTeamChat(serverOrigin: "https://sync.acme.example", sessionToken: "tok-ios-1", teamID: "22222222-2222-2222-2222-222222222222", prompt: "Hi")
        XCTAssertEqual(hostedReply, "Hosted Team Reply")
        let idemKey = await transport.getLastIdempotencyKey()
        XCTAssertNotNil(idemKey)

        // Cloud wipe removes remote server data and clears local key material while keeping local SQLite/JSON entries.
        try await client.wipeCloudSync()
        let wipeCount = await transport.getWipeCount()
        XCTAssertEqual(wipeCount, 1)
        let stAfterWipe = try await client.encryptionStatus()
        XCTAssertFalse(stAfterWipe.enabled)
        XCTAssertEqual(try store.search(query: "Local Keep", limit: 10).count, 1)
    }

    func testLiveServerInteropWithDesktopAndLauncher() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let serverURL = env["XCAST_LIVE_SERVER_URL"], !serverURL.isEmpty,
              let teamID = env["XCAST_LIVE_TEAM_ID"], !teamID.isEmpty,
              let recoveryKey = env["XCAST_LIVE_RECOVERY_KEY"], !recoveryKey.isEmpty else {
            return
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = URLSessionTransport(timeoutSeconds: 30)
        let client = XCastSyncClient(
            store: store,
            baseDirectory: dir,
            secrets: InMemorySecretStore(),
            transport: transport
        )
        _ = try await client.setServerURL(serverURL)
        let oidcStart = try await client.startOIDCLogin(teamID: teamID, redirectURI: "xcast://oauth")
        let (_, authHTTP) = try await transport.send(URLRequest(url: oidcStart.authorizationURL))
        guard (300..<400).contains(authHTTP.statusCode),
              let location = authHTTP.value(forHTTPHeaderField: "Location"),
              let callbackURL = URL(string: location) else {
            XCTFail("Expected 302 Location callback from mock IdP, got HTTP \(authHTTP.statusCode)")
            return
        }
        try await client.completeOIDCLogin(teamID: teamID, callbackURL: callbackURL, expectedState: oidcStart.state)
        try await client.importRecoveryKey(recoveryKey)

        let downReport = try await client.syncNow()
        XCTAssertGreaterThanOrEqual(downReport.downloaded, 5)
        let titles = Set(try store.search(query: "", limit: 50).map(\.title))
        XCTAssertTrue(titles.isSuperset(of: ["Acme Portal", "Deploy Sig", "Runbook Alpha", "Beta Link", "Field Note Beta"]), "Missing synced desktop/launcher titles: \(titles)")

        let iosNote = XCastEntry(
            id: "ios-live-note-1",
            kind: .note,
            title: "iOS Live Note",
            subtitle: "ios-interop-marker-body",
            target: "ios-interop-marker-body"
        )
        try store.upsertEntry(iosNote)
        let upReport = try await client.syncNow()
        XCTAssertGreaterThanOrEqual(upReport.uploaded, 1)

        let sessions = try await client.listSessions()
        XCTAssertTrue(sessions.contains(where: \.current))

        if let samlTeam = env["XCAST_LIVE_SAML_TEAM_ID"], !samlTeam.isEmpty {
            let (sDir, sStore) = try makeTempStore()
            defer { try? FileManager.default.removeItem(at: sDir) }
            let samlClient = XCastSyncClient(
                store: sStore,
                baseDirectory: sDir,
                secrets: InMemorySecretStore(),
                transport: transport
            )
            _ = try await samlClient.setServerURL(serverURL)
            let samlStart = try await samlClient.startSAMLLogin(teamID: samlTeam, redirectURI: "xcast://oauth")
            let (_, samlHTTP) = try await transport.send(URLRequest(url: samlStart.authorizationURL))
            guard (300..<400).contains(samlHTTP.statusCode),
                  let samlLoc = samlHTTP.value(forHTTPHeaderField: "Location"),
                  let samlCb = URL(string: samlLoc) else {
                XCTFail("Expected 302 Location callback from mock SAML IdP, got HTTP \(samlHTTP.statusCode)")
                return
            }
            try await samlClient.completeSAMLLogin(teamID: samlTeam, callbackURL: samlCb, expectedState: samlStart.state)
            let samlSessions = try await samlClient.listSessions()
            XCTAssertTrue(samlSessions.contains(where: \.current))
        }
        if let mcpURL = env["XCAST_LIVE_MCP_URL"], !mcpURL.isEmpty {
            let tools = try await XCastRemoteMCPClient().listTools(serverURL: mcpURL)
            XCTAssertFalse(tools.isEmpty)
        }
        if let aiURL = env["XCAST_LIVE_AI_URL"], !aiURL.isEmpty {
            let reply = try await XCastMobileAIClient().sendBYOKChat(
                endpointURL: aiURL,
                apiKey: nil,
                model: "gpt-4o-mini",
                prompt: "ping"
            )
            XCTAssertFalse(reply.isEmpty)
        }
        if env["XCAST_LIVE_TEST_SHARING"] == "1" {
            let teams = try await client.listTeams()
            XCTAssertTrue(teams.contains(where: { $0.id == teamID.lowercased() }))
            let sharedItems = try await client.listTeamSharedItems(teamID: teamID)
            if let first = sharedItems.first {
                let imported = try await client.importTeamSharedItem(first)
                let localHits = try store.search(query: imported.title, limit: 10)
                XCTAssertTrue(localHits.contains(where: { $0.id == imported.id }))
            }
            if let inviteToken = env["XCAST_LIVE_INVITE_TOKEN"], !inviteToken.isEmpty {
                let accepted = try await client.acceptTeamInvitation(token: inviteToken)
                XCTAssertFalse(accepted.teamID.isEmpty)
            }
        }
        if env["XCAST_LIVE_TEST_TOTP"] == "1" {
            let setup = try await client.setupTOTP()
            XCTAssertTrue(setup.otpauthURL.hasPrefix("otpauth://totp/"))
            XCTAssertFalse(setup.recoveryCodes.isEmpty)
            let totpCode = try computeTestTOTP(base32Secret: setup.secret)
            let confirmed = try await client.confirmTOTP(code: totpCode)
            XCTAssertTrue(confirmed)
            // Use a one-time recovery code to avoid same-30s-window replay rejection on immediate disable.
            try await client.disableTOTP(code: setup.recoveryCodes[0])
        }
    }

    func testTOTP2FASetupConfirmRotateAndDisableContract() async throws {
        actor TOTPMockTransport: XCastHTTPTransport {
            var enabled = false
            var pendingSecret: String?
            var activeSecret: String?
            var recoveryCodes: [String] = []
            var require2FAByOrg = false
            var lastSetupBody: [String: String]?
            var lastDisableBody: [String: String]?
            var disableCount = 0

            func setRequire2FAByOrg(_ flag: Bool) { require2FAByOrg = flag }
            func getLastSetupBody() -> [String: String]? { lastSetupBody }
            func getLastDisableBody() -> [String: String]? { lastDisableBody }
            func getDisableCount() -> Int { disableCount }
            func isEnabled() -> Bool { enabled }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let url = request.url!
                let method = request.httpMethod ?? "GET"
                let path = url.path
                let bodyObj: [String: String]? = request.httpBody
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: String] }

                func reply(_ status: Int, _ json: Any? = nil) -> (Data, HTTPURLResponse) {
                    let data = json.flatMap { try? JSONSerialization.data(withJSONObject: $0) } ?? Data()
                    let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!
                    return (data, resp)
                }

                if method == "POST", path == "/v1/login" {
                    return reply(200, ["token": "tok-2fa-1"])
                }
                if method == "GET", path == "/v1/enterprise/policy" {
                    return reply(200, ["managed": false])
                }
                if method == "POST", path == "/v1/account/2fa/setup" {
                    lastSetupBody = bodyObj
                    if enabled {
                        let current = bodyObj?["current_code"]
                        guard current == "123456" else {
                            return reply(401, ["error": "invalid 2FA code"])
                        }
                    }
                    let secret = enabled ? "JBSWY3DPEHPK3PXR" : "JBSWY3DPEHPK3PXP"
                    let codes = enabled
                        ? ["bbbb11112222", "bbbb33334444"]
                        : ["aaaa11112222", "aaaa33334444"]
                    pendingSecret = secret
                    recoveryCodes = codes
                    return reply(200, [
                        "secret": secret,
                        "otpauth_url": "otpauth://totp/XCast:alice@corp.example?secret=\(secret)&issuer=XCast",
                        "recovery_codes": codes,
                    ])
                }
                if method == "POST", path == "/v1/account/2fa/confirm" {
                    guard pendingSecret != nil else {
                        return reply(400, ["error": "start 2FA setup first"])
                    }
                    let code = bodyObj?["code"]
                    guard code == "123456" || code == "654321" else {
                        return reply(401, ["error": "invalid 2FA code"])
                    }
                    activeSecret = pendingSecret
                    pendingSecret = nil
                    enabled = true
                    return reply(200, ["enabled": true])
                }
                if method == "DELETE", path == "/v1/account/2fa" {
                    lastDisableBody = bodyObj
                    if require2FAByOrg {
                        return reply(403, ["error": "organization policy requires 2FA"])
                    }
                    let code = bodyObj?["code"] ?? ""
                    guard code == "654321" || recoveryCodes.contains(code) else {
                        return reply(401, ["error": "invalid 2FA code"])
                    }
                    enabled = false
                    activeSecret = nil
                    recoveryCodes = []
                    disableCount += 1
                    return reply(204, nil)
                }
                return reply(404, ["error": "not found"])
            }
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = TOTPMockTransport()
        let client = XCastSyncClient(store: store, baseDirectory: dir, secrets: InMemorySecretStore(), transport: transport)

        _ = try await client.setServerURL("https://sync.acme.example")
        try await client.loginWithPassword(email: "alice@corp.example", password: "secret")

        // 1. Setup 2FA
        let setup = try await client.setupTOTP()
        XCTAssertEqual(setup.secret, "JBSWY3DPEHPK3PXP")
        XCTAssertTrue(setup.otpauthURL.hasPrefix("otpauth://totp/XCast:"))
        XCTAssertEqual(setup.recoveryCodes, ["aaaa11112222", "aaaa33334444"])
        let firstSetupBody = await transport.getLastSetupBody()
        XCTAssertNil(firstSetupBody)

        // Ensure neither secret nor recovery codes are ever written to disk.
        let diskFiles = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        for fileURL in diskFiles {
            let text = (try? String(contentsOf: fileURL, encoding: .utf8)) ?? ""
            XCTAssertFalse(text.contains(setup.secret), "TOTP secret must never be persisted to disk")
            for code in setup.recoveryCodes {
                XCTAssertFalse(text.contains(code), "Recovery codes must never be persisted to disk")
            }
        }

        // 2. Confirm 2FA (reject empty + wrong code, accept valid code)
        await XCTAssertThrowsErrorAsync(try await client.confirmTOTP(code: "   "))
        await XCTAssertThrowsErrorAsync(try await client.confirmTOTP(code: "000000"))
        let confirmed = try await client.confirmTOTP(code: "123456")
        XCTAssertTrue(confirmed)
        let enabledAfterConfirm = await transport.isEnabled()
        XCTAssertTrue(enabledAfterConfirm)

        // 3. Rotate TOTP secret while enabled requires current_code
        await XCTAssertThrowsErrorAsync(try await client.setupTOTP())
        let rotated = try await client.setupTOTP(currentCode: "123456")
        XCTAssertEqual(rotated.secret, "JBSWY3DPEHPK3PXR")
        let rotateBody = await transport.getLastSetupBody()
        XCTAssertEqual(rotateBody?["current_code"], "123456")
        _ = try await client.confirmTOTP(code: "654321")

        // 4. Org policy blocking disable surfaces enterprisePolicyBlocked
        await transport.setRequire2FAByOrg(true)
        do {
            try await client.disableTOTP(password: "unused-password", code: "bbbb11112222")
            XCTFail("Expected enterprise policy error")
        } catch let err as XCastSyncClientError {
            guard case .enterprisePolicyBlocked = err else {
                XCTFail("Expected enterprisePolicyBlocked, got \(err)")
                return
            }
        }
        // Verify password was never sent over the wire on DELETE /v1/account/2fa.
        let blockedDisableBody = await transport.getLastDisableBody()
        XCTAssertEqual(blockedDisableBody?["code"], "bbbb11112222")
        XCTAssertNil(blockedDisableBody?["password"])

        // 5. Disable 2FA with one-time recovery code succeeds once org policy allows it
        await transport.setRequire2FAByOrg(false)
        await XCTAssertThrowsErrorAsync(try await client.disableTOTP(code: ""))
        try await client.disableTOTP(password: nil, code: "bbbb11112222")
        let disableCount = await transport.getDisableCount()
        XCTAssertEqual(disableCount, 1)
        let enabledAfterDisable = await transport.isEnabled()
        XCTAssertFalse(enabledAfterDisable)

        // Verify test-only RFC 6238 SHA-1 helper matches standard test vector (t=59 -> 287082)
        XCTAssertEqual(try computeTestTOTP(base32Secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", unixSeconds: 59), "287082")
    }

    func testTeamSharingListImportInvitationsAndSchemaValidation() async throws {
        actor SharingMockTransport: XCastHTTPTransport {
            let teamA = "22222222-2222-4222-8222-222222222222"
            let teamB = "33333333-3333-4333-8333-333333333333"
            let pubID = "11111111-1111-4111-8111-111111111111"
            let linkID = "44444444-4444-4444-8444-444444444444"
            let snippetID = "55555555-5555-4555-8555-555555555555"
            let noteID = "66666666-6666-4666-8666-666666666666"
            let inviteID = "77777777-7777-4777-8777-777777777777"
            var useV1Fallback = false
            var injectMaliciousPayload = false
            var acceptedTokens: [String] = []

            func setUseV1Fallback(_ v: Bool) { useV1Fallback = v }
            func setInjectMaliciousPayload(_ v: Bool) { injectMaliciousPayload = v }
            func getAcceptedTokens() -> [String] { acceptedTokens }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let url = request.url!
                let method = request.httpMethod ?? "GET"
                let path = url.path
                let bodyObj: [String: Any] = request.httpBody
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]

                func reply(_ status: Int, _ json: Any? = nil) -> (Data, HTTPURLResponse) {
                    let data = json.flatMap { try? JSONSerialization.data(withJSONObject: $0) } ?? Data()
                    let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!
                    return (data, resp)
                }

                if method == "POST", path == "/v1/login" {
                    return reply(200, ["token": "tok-share-1"])
                }
                if method == "GET", path == "/v1/enterprise/policy" {
                    return reply(200, ["managed": false])
                }
                if method == "DELETE", path == "/v1/tokens/current" {
                    return reply(204, nil)
                }
                if method == "GET", path == "/v1/teams" {
                    return reply(200, [
                        ["id": teamA, "name": "Engineering", "role": "owner"],
                        ["id": teamB, "name": "Design", "role": "member"],
                    ])
                }
                if method == "GET", path == "/v2/teams/\(teamA)/shared" {
                    if useV1Fallback {
                        return reply(404, ["error": "not found"])
                    }
                    if injectMaliciousPayload {
                        return reply(200, [[
                            "id": linkID,
                            "publisher_id": pubID,
                            "document": [
                                "version": 2,
                                "entry": [
                                    "id": linkID,
                                    "kind": "quicklink",
                                    "title": "Evil",
                                    "subtitle": "",
                                    "target": "javascript:alert(1)",
                                ],
                            ],
                        ]])
                    }
                    return reply(200, [
                        [
                            "id": linkID,
                            "publisher_id": pubID,
                            "document": [
                                "version": 2,
                                "entry": [
                                    "id": linkID,
                                    "kind": "quicklink",
                                    "title": "Runbook Portal",
                                    "subtitle": "Ops",
                                    "target": "https://ops.acme.example/runbooks",
                                ],
                                "metadata": [:],
                            ],
                        ],
                        [
                            "id": snippetID,
                            "publisher_id": pubID,
                            "document": [
                                "version": 2,
                                "entry": [
                                    "id": snippetID,
                                    "kind": "snippet",
                                    "title": "Incident Template",
                                    "subtitle": "",
                                    "target": "SEV-1 Status Update",
                                ],
                                "metadata": ["snippet_keyword": ";sev1"],
                            ],
                        ],
                        [
                            "id": noteID,
                            "publisher_id": pubID,
                            "document": [
                                "version": 2,
                                "entry": [
                                    "id": noteID,
                                    "kind": "note",
                                    "title": "Release Checklist",
                                    "subtitle": "v0.1",
                                    "target": "- [ ] Verify smoke tests",
                                ],
                                "metadata": [:],
                            ],
                        ],
                    ])
                }
                if method == "GET", path == "/v1/teams/\(teamA)/shared" {
                    return reply(200, [[
                        "id": linkID,
                        "publisher_id": pubID,
                        "entry": [
                            "id": linkID,
                            "kind": "quicklink",
                            "title": "Legacy Portal",
                            "subtitle": "v1",
                            "target": "https://legacy.acme.example",
                        ],
                    ]])
                }
                if method == "GET", path == "/v1/teams/\(teamA)/invitations" {
                    return reply(200, [[
                        "id": inviteID,
                        "team_id": teamA,
                        "email": "bob@acme.example",
                        "role": "member",
                        "expires_at": "2026-12-11T00:00:00Z",
                        "created_at": "2026-12-04T00:00:00Z",
                    ]])
                }
                if method == "GET", path == "/v1/teams/\(teamB)/invitations" {
                    return reply(403, ["error": "team admin required"])
                }
                if method == "POST", path == "/v1/invitations/accept" {
                    let tok = (bodyObj["token"] as? String) ?? ""
                    acceptedTokens.append(tok)
                    return reply(200, ["team_id": teamB, "role": "member"])
                }
                return reply(404, ["error": "not found"])
            }
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = SharingMockTransport()
        let client = XCastSyncClient(store: store, baseDirectory: dir, secrets: InMemorySecretStore(), transport: transport)

        _ = try await client.setServerURL("https://sync.acme.example")
        try await client.loginWithPassword(email: "alice@acme.example", password: "secret")

        // 1. List teams
        let teams = try await client.listTeams()
        XCTAssertEqual(teams.count, 2)
        XCTAssertEqual(teams[0].name, "Engineering")
        XCTAssertEqual(teams[0].role, "owner")

        // 2. List v2 shared items (quicklink, snippet with keyword metadata, note)
        let shared = try await client.listTeamSharedItems(teamID: transport.teamA)
        XCTAssertEqual(shared.count, 3)
        XCTAssertEqual(shared[1].snippetKeyword, ";sev1")

        // 3. Import all 3 shared items into local store
        let importedLink = try await client.importTeamSharedItem(shared[0])
        let importedSnippet = try await client.importTeamSharedItem(shared[1])
        let importedNote = try await client.importTeamSharedItem(shared[2])
        XCTAssertEqual(importedLink.kind, .quicklink)
        XCTAssertTrue(importedLink.id.hasPrefix("link:shared:"))
        XCTAssertEqual(importedLink.title, "Runbook Portal (shared copy)")
        XCTAssertEqual(importedSnippet.subtitle, ";sev1")
        XCTAssertEqual(importedNote.kind, .note)

        // 4. Schema validation rejects dangerous URLs and non-shareable kinds
        XCTAssertThrowsError(try store.importSharedEntry(XCastEntry(
            id: "x", kind: .quicklink, title: "Bad", target: "javascript:alert(1)"
        )))
        XCTAssertThrowsError(try store.importSharedEntry(XCastEntry(
            id: "x", kind: .quicklink, title: "File", target: "file:///etc/passwd"
        )))
        XCTAssertThrowsError(try store.importSharedEntry(XCastEntry(
            id: "x", kind: .scriptCommand, title: "Shell", target: "/bin/sh"
        )))
        await transport.setInjectMaliciousPayload(true)
        await XCTAssertThrowsErrorAsync(try await client.listTeamSharedItems(teamID: transport.teamA))
        await transport.setInjectMaliciousPayload(false)

        // 5. v1 fallback works cleanly when server does not serve /v2/.../shared
        await transport.setUseV1Fallback(true)
        let legacyItems = try await client.listTeamSharedItems(teamID: transport.teamA)
        XCTAssertEqual(legacyItems.count, 1)
        XCTAssertEqual(legacyItems[0].entry.title, "Legacy Portal")
        await transport.setUseV1Fallback(false)

        // 6. List team invitations & accept invitation token validation
        let invites = try await client.listTeamInvitations(teamID: transport.teamA)
        XCTAssertEqual(invites.count, 1)
        XCTAssertEqual(invites[0].email, "bob@acme.example")
        await XCTAssertThrowsErrorAsync(try await client.listTeamInvitations(teamID: transport.teamB))

        await XCTAssertThrowsErrorAsync(try await client.acceptTeamInvitation(token: "too-short"))
        await XCTAssertThrowsErrorAsync(try await client.acceptTeamInvitation(token: String(repeating: "z", count: 64)))
        let validToken = String(repeating: "a1", count: 32)
        let accepted = try await client.acceptTeamInvitation(token: validToken)
        XCTAssertEqual(accepted.teamID, transport.teamB)
        XCTAssertEqual(accepted.role, "member")
        let seenTokens = await transport.getAcceptedTokens()
        XCTAssertEqual(seenTokens, [validToken])

        // 7. Imported shared items remain usable offline without an account after logout
        await client.logout()
        let offlineEntries = try store.search(query: "shared copy", limit: 20)
        XCTAssertEqual(offlineEntries.count, 3)
    }

    func testPersistentLocalAIConversationHistoryBoundsAndCredentialStripping() async throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        // 1. Account-free creation, multi-turn append, and persistence across store instances
        let conv = try store.createAIConversation(title: "New Chat", model: "gpt-4o-mini")
        let explicitKey = "custom-provider-key-987654321"
        _ = try store.appendAIMessage(
            conversationID: conv.id,
            role: .user,
            content: "Debug header Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.payload.sig and key sk-proj-1234567890abcdefghij and \(explicitKey)",
            redactSecrets: [explicitKey]
        )
        _ = try store.appendAIMessage(
            conversationID: conv.id,
            role: .assistant,
            content: "Never expose x-api-key: secretvalue123456 or AIzaSyDummyGoogleApiKey1234567890",
            redactSecrets: [explicitKey]
        )

        // Verify POSIX 0o600 permissions on ai_conversations.json
        let fileURL = store.aiConversationsFileURL
        XCTAssertEqual(fileURL.lastPathComponent, "ai_conversations.json")
        let attrs = try FileManager.default.attributesOfItem(atPath: fileURL.path)
        let perms = (attrs[.posixPermissions] as? Int) ?? 0
        XCTAssertEqual(perms & 0o777, 0o600)

        // Verify zero credentials persisted in raw JSON on disk
        let rawDisk = try String(contentsOf: fileURL, encoding: .utf8)
        XCTAssertFalse(rawDisk.contains(explicitKey))
        XCTAssertFalse(rawDisk.contains("sk-proj-1234567890abcdefghij"))
        XCTAssertFalse(rawDisk.contains("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9"))
        XCTAssertFalse(rawDisk.contains("secretvalue123456"))
        XCTAssertFalse(rawDisk.contains("AIzaSyDummyGoogleApiKey1234567890"))
        XCTAssertTrue(rawDisk.contains("[REDACTED]"))

        // Reload with a fresh XCastMobileStore instance to verify disk persistence without an account
        let reloadedStore = XCastMobileStore(baseDirectory: dir)
        let loaded = try reloadedStore.loadAIConversations()
        XCTAssertEqual(loaded.count, 1)
        XCTAssertEqual(loaded[0].messages.count, 2)
        XCTAssertEqual(loaded[0].messages[0].role, .user)
        XCTAssertEqual(loaded[0].messages[1].role, .assistant)
        XCTAssertFalse(loaded[0].title.contains(explicitKey))

        // 2. Multi-turn XCastMobileAIClient forwards conversation history in messages array
        actor CaptureAITransport: XCastHTTPTransport {
            var lastMessages: [[String: String]] = []
            func getLastMessages() -> [[String: String]] { lastMessages }
            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let obj = (try? JSONSerialization.jsonObject(with: request.httpBody ?? Data()) as? [String: Any]) ?? [:]
                lastMessages = (obj["messages"] as? [[String: String]]) ?? []
                let body = try JSONSerialization.data(withJSONObject: ["choices": [["message": ["content": "Turn 2 reply"]]]])
                return (body, HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil)!)
            }
        }
        let aiTransport = CaptureAITransport()
        let aiClient = XCastMobileAIClient(transport: aiTransport)
        let turn2 = try await aiClient.sendBYOKChat(
            endpointURL: "https://ai.acme.example",
            apiKey: explicitKey,
            model: "gpt-4o-mini",
            prompt: "Follow-up question",
            history: loaded[0].messages
        )
        XCTAssertEqual(turn2, "Turn 2 reply")
        let capturedMessages = await aiTransport.getLastMessages()
        XCTAssertEqual(capturedMessages.count, 3)
        XCTAssertEqual(capturedMessages[0]["role"], "user")
        XCTAssertEqual(capturedMessages[1]["role"], "assistant")
        XCTAssertEqual(capturedMessages[2]["role"], "user")
        XCTAssertEqual(capturedMessages[2]["content"], "Follow-up question")

        // 3. Enforce max 100 messages per conversation (preserving leading system message)
        let boundedConv = try reloadedStore.createAIConversation(title: "Bounded Chat", model: "gpt-4o-mini")
        _ = try reloadedStore.appendAIMessage(conversationID: boundedConv.id, role: .system, content: "System anchor")
        for idx in 1...115 {
            _ = try reloadedStore.appendAIMessage(
                conversationID: boundedConv.id,
                role: idx % 2 == 0 ? .assistant : .user,
                content: "Message #\(idx)"
            )
        }
        let afterMsgCap = try reloadedStore.loadAIConversations().first(where: { $0.id == boundedConv.id })
        XCTAssertEqual(afterMsgCap?.messages.count, XCastMobileConstants.maxMessagesPerAIConversation)
        XCTAssertEqual(afterMsgCap?.messages.first?.role, .system)
        XCTAssertEqual(afterMsgCap?.messages.first?.content, "System anchor")
        XCTAssertEqual(afterMsgCap?.messages.last?.content, "Message #115")

        // 4. Enforce max 50 conversations
        for idx in 1...60 {
            _ = try reloadedStore.createAIConversation(title: "Session \(idx)", model: "gpt-4o-mini")
        }
        let cappedConvs = try reloadedStore.loadAIConversations()
        XCTAssertEqual(cappedConvs.count, XCastMobileConstants.maxAIConversations)
        XCTAssertEqual(cappedConvs.first?.title, "Session 60")

        // 5. Clear & Delete conversation support
        let clearedTargetID = cappedConvs[0].id
        _ = try reloadedStore.appendAIMessage(conversationID: clearedTargetID, role: .user, content: "Hello")
        let cleared = try reloadedStore.clearAIConversation(id: clearedTargetID)
        XCTAssertEqual(cleared?.messages.count, 0)
        try reloadedStore.deleteAIConversation(id: clearedTargetID)
        let afterDelete = try reloadedStore.loadAIConversations()
        XCTAssertFalse(afterDelete.contains(where: { $0.id == clearedTargetID }))
        try reloadedStore.clearAllAIConversations()
        XCTAssertTrue(try reloadedStore.loadAIConversations().isEmpty)
    }

    func testOfflineCalculatorMathUnitsColorsDatesAndNonInterference() throws {
        // Safe math & percentages
        XCTAssertEqual(XCastMobileCalculator.evaluate("2^3^2")?.result, "512")
        XCTAssertEqual(XCastMobileCalculator.evaluate("-2^2")?.result, "-4")
        XCTAssertEqual(XCastMobileCalculator.evaluate("(-2)^2")?.result, "4")
        XCTAssertEqual(XCastMobileCalculator.evaluate("20% of 150")?.result, "30")
        XCTAssertEqual(XCastMobileCalculator.evaluate("100 + 15%")?.result, "115")
        XCTAssertEqual(XCastMobileCalculator.evaluate("sqrt(81) + 1")?.result, "10")
        XCTAssertEqual(XCastMobileCalculator.evaluate("= 0.1 + 0.2")?.result, "0.3")
        XCTAssertNil(XCastMobileCalculator.evaluate("1 / 0"))

        // Color conversions
        XCTAssertEqual(XCastMobileCalculator.evaluate("#ff5733")?.result, "rgb(255, 87, 51)")
        XCTAssertEqual(XCastMobileCalculator.evaluate("#f53")?.result, "rgb(255, 85, 51)")
        XCTAssertEqual(XCastMobileCalculator.evaluate("#ff5733 to hsl")?.result, "hsl(11, 100%, 60%)")
        XCTAssertEqual(XCastMobileCalculator.evaluate("rgb(255, 87, 51)")?.result, "#ff5733")
        XCTAssertEqual(XCastMobileCalculator.evaluate("hsl(11, 100%, 60%)")?.result, "#ff5833")
        XCTAssertNil(XCastMobileCalculator.evaluate("rgb(300, 0, 0)"))
        XCTAssertNil(XCastMobileCalculator.evaluate("#1234"))

        // Unit conversions
        XCTAssertEqual(XCastMobileCalculator.evaluate("100 km to m")?.result, "100000 m")
        XCTAssertEqual(XCastMobileCalculator.evaluate("0 c to f")?.result, "32 °F")
        XCTAssertEqual(XCastMobileCalculator.evaluate("212 f in c")?.result, "100 °C")
        XCTAssertEqual(XCastMobileCalculator.evaluate("1 gib to mib")?.result, "1024 MiB")
        XCTAssertEqual(XCastMobileCalculator.evaluate("2 h to min")?.result, "120 min")
        XCTAssertNil(XCastMobileCalculator.evaluate("5 kg to m"))

        // Date anchors & properties with deterministic reference date (Wed, Dec 2, 2026 UTC)
        let utc = TimeZone(secondsFromGMT: 0)!
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = utc
        let now = cal.date(from: DateComponents(year: 2026, month: 12, day: 2, hour: 12))!
        XCTAssertEqual(XCastMobileCalculator.evaluate("start of month", now: now, timeZone: utc)?.result, "Tue, Dec 1, 2026")
        XCTAssertEqual(XCastMobileCalculator.evaluate("end of month", now: now, timeZone: utc)?.result, "Thu, Dec 31, 2026")
        XCTAssertEqual(XCastMobileCalculator.evaluate("start of next month", now: now, timeZone: utc)?.result, "Fri, Jan 1, 2027")
        XCTAssertEqual(XCastMobileCalculator.evaluate("end of quarter", now: now, timeZone: utc)?.result, "Thu, Dec 31, 2026")
        XCTAssertEqual(XCastMobileCalculator.evaluate("days until end of month", now: now, timeZone: utc)?.result, "29 days")
        XCTAssertEqual(XCastMobileCalculator.evaluate("day of year", now: now, timeZone: utc)?.result, "Day 336 (Wed, Dec 2, 2026)")
        XCTAssertEqual(XCastMobileCalculator.evaluate("quarter", now: now, timeZone: utc)?.result, "Q4 2026")

        // Non-interference with ordinary search terms & bare numbers
        for ignored in ["Standup", "Docs", "1Password", "2026", "=", "   "] {
            XCTAssertNil(XCastMobileCalculator.evaluate(ignored), "Unexpected eval for \(ignored)")
        }
    }

    func testNoteMarkdownChecklistToggleStatsAndE2EESyncDirtyUpload() async throws {
        actor NoteSyncMockTransport: XCastHTTPTransport {
            let accountID = "11111111-1111-1111-1111-111111111111"
            var keyID: String?
            var verifier: XCastSyncEnvelope?
            var revisionSeq: Int64 = 0
            var itemsByCollection: [String: [[String: Any]]] = [:]

            func dumpItemsText() throws -> String {
                let data = try JSONSerialization.data(withJSONObject: itemsByCollection)
                return String(decoding: data, as: UTF8.self)
            }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let url = request.url!
                let method = request.httpMethod ?? "GET"
                let path = url.path
                let bodyObj: [String: Any] = request.httpBody
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } ?? [:]

                func reply(_ status: Int, _ json: Any) -> (Data, HTTPURLResponse) {
                    let data = (try? JSONSerialization.data(withJSONObject: json)) ?? Data("{}".utf8)
                    return (data, HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }

                if method == "POST", path == "/v1/login" { return reply(200, ["token": "tok-note-1"]) }
                if method == "GET", path == "/v1/enterprise/policy" { return reply(200, ["managed": false]) }
                if method == "GET", path == "/v1/account" { return reply(200, ["id": accountID, "email": "notes@acme.example"]) }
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
                    if let payload = bodyObj["payload"] { row["payload"] = payload }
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

        let note = try storeA.createNote(
            title: "Trip",
            body: "# Prep\n- [ ] Pack charger\n  * [x] Charge iPad"
        )
        let initialStats = XCastMobileMarkdown.stats(for: note.target)
        XCTAssertEqual(initialStats.checklistTotal, 2)
        XCTAssertEqual(initialStats.checklistDone, 1)

        let transport = NoteSyncMockTransport()
        let clientA = XCastSyncClient(store: storeA, baseDirectory: dirA, secrets: InMemorySecretStore(), transport: transport)
        let clientB = XCastSyncClient(store: storeB, baseDirectory: dirB, secrets: InMemorySecretStore(), transport: transport)
        _ = try await clientA.setServerURL("https://sync.acme.example")
        _ = try await clientB.setServerURL("https://sync.acme.example")
        try await clientA.loginWithPassword(email: "notes@acme.example", password: "secret")
        try await clientB.loginWithPassword(email: "notes@acme.example", password: "secret")
        let recoveryKey = try await clientA.enableEncryption()
        let firstSync = try await clientA.syncNow()
        XCTAssertEqual(firstSync.uploaded, 1)

        // Toggle interactive checklist line on Device A and verify E2EE re-upload + Device B convergence
        let toggled = try storeA.toggleNoteChecklist(noteID: note.id, lineIndex: 1)
        XCTAssertEqual(toggled.target, "# Prep\n- [x] Pack charger\n  * [x] Charge iPad")
        XCTAssertEqual(XCastMobileMarkdown.stats(for: toggled.target).checklistDone, 2)

        let secondSync = try await clientA.syncNow()
        XCTAssertEqual(secondSync.uploaded, 1)
        let wireDump = try await transport.dumpItemsText()
        XCTAssertFalse(wireDump.contains("Pack charger"))
        XCTAssertTrue(wireDump.contains("enc:"))

        try await clientB.importRecoveryKey(recoveryKey)
        let pullB = try await clientB.syncNow()
        XCTAssertGreaterThanOrEqual(pullB.downloaded, 1)
        let syncedNote = try XCTUnwrap(storeB.search(query: "Trip", limit: 5).first(where: { $0.id == note.id }))
        XCTAssertEqual(syncedNote.target, "# Prep\n- [x] Pack charger\n  * [x] Charge iPad")
    }

    func testAICommandPresetsRenderAndShareExtensionAICommandIngestion() throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        let presets = MobileAICommandSummary.builtInPresets
        XCTAssertTrue(presets.contains(where: { $0.id == "builtin:summarize" }))
        let summarize = presets.first(where: { $0.id == "builtin:summarize" })!
        XCTAssertEqual(
            summarize.renderPrompt(input: "Release notes ready."),
            "Summarize the following concisely:\n\nRelease notes ready."
        )

        let noPlaceholder = MobileAICommandSummary(id: "custom:1", title: "Review", prompt: "Review carefully")
        XCTAssertEqual(noPlaceholder.renderPrompt(input: "fn main() {}"), "Review carefully\n\nfn main() {}")

        let secret = "sk-ant-api03-secret-token-1234567890"
        let conv = try store.ingestShareToAICommand(
            text: "Summarize with token \(secret)",
            command: summarize
        )
        XCTAssertEqual(conv.title, "Summarize")
        XCTAssertEqual(conv.messages.count, 1)
        XCTAssertFalse(conv.messages[0].content.contains(secret))
        XCTAssertTrue(conv.messages[0].content.contains("[REDACTED]"))

        XCTAssertThrowsError(try store.ingestShareToAICommand(text: "   ", command: summarize))
    }

    func testMarkdownInlineHighlightsSkipCodeSpansAndEdgeCases() {
        XCTAssertEqual(XCastMobileMarkdown.splitInlineHighlights(""), [])
        XCTAssertEqual(
            XCastMobileMarkdown.splitInlineHighlights("Plain note without highlights"),
            [.plain("Plain note without highlights")]
        )
        XCTAssertEqual(
            XCastMobileMarkdown.splitInlineHighlights("Mark ==important== and ==重点 🚀== items."),
            [
                .plain("Mark "),
                .highlighted("important"),
                .plain(" and "),
                .highlighted("重点 🚀"),
                .plain(" items."),
            ]
        )
        // Inline backtick code spans (single and multi-backtick) must never be highlighted.
        XCTAssertEqual(
            XCastMobileMarkdown.splitInlineHighlights("Use `==literal==` or ``==also literal==`` in code, not ==live==."),
            [
                .plain("Use `==literal==` or ``==also literal==`` in code, not "),
                .highlighted("live"),
                .plain("."),
            ]
        )
        // Nested inline code inside highlight stays inside the highlight.
        XCTAssertEqual(
            XCastMobileMarkdown.splitInlineHighlights("==keep `x == y` safe=="),
            [.highlighted("keep `x == y` safe")]
        )
        // Escaped delimiters, triple equals, whitespace-padded equality operators, and multiline runs are ignored.
        XCTAssertEqual(
            XCastMobileMarkdown.splitInlineHighlights(#"\==escaped== and a == b == c and ===triple=== and ==line1"# + "\nline2=="),
            [.plain(#"\==escaped== and a == b == c and ===triple=== and ==line1"# + "\nline2==")]
        )

        // Quick-insert helper matches xcast-core spacing behavior.
        XCTAssertEqual(XCastMobileMarkdown.insertHighlight(in: ""), "==highlight==")
        XCTAssertEqual(XCastMobileMarkdown.insertHighlight(in: "Note"), "Note ==highlight==")
        XCTAssertEqual(XCastMobileMarkdown.insertHighlight(in: "Note "), "Note ==highlight==")
        XCTAssertEqual(XCastMobileMarkdown.insertHighlight(in: "Line 1\n"), "Line 1\n==highlight==")
    }

    func testKeyboardCalculatorOfflineStateScientificFormattingAndSecureFieldLockdown() {
        let offlineContext = KeyboardContext(isSecureField: false, hasFullAccess: false)
        let secureContext = KeyboardContext(isSecureField: true, hasFullAccess: true)

        XCTAssertTrue(KeyboardSurfacePolicy.forContext(offlineContext).allowCalculator)
        XCTAssertFalse(KeyboardSurfacePolicy.forContext(secureContext).allowCalculator)

        // Basic arithmetic + parentheses + operator replacement + duplicate decimal guard
        var calc = KeyboardCalculatorState()
        for key: KeyboardCalculatorKey in [
            .openParen, .digit1, .digit2, .decimal, .decimal, .digit5, .add, .multiply, .digit2, .digit5,
            .closeParen, .divide, .digit3,
        ] {
            calc.press(key)
        }
        // `(12.5*25)/3` -> wait: `.add` replaced by `.multiply`, so `(12.5*25)/3`
        XCTAssertEqual(calc.expression, "(12.5*25)/3")
        XCTAssertEqual(calc.displayExpression, "(12.5×25)÷3")

        calc.press(.clear)
        for key: KeyboardCalculatorKey in [.openParen, .digit2, .add, .digit3, .closeParen, .multiply, .digit4] {
            calc.press(key)
        }
        XCTAssertEqual(calc.livePreviewResult, "20")
        XCTAssertEqual(calc.textToInsert(context: offlineContext), "20")
        // Secure fields must strictly refuse calculator insertion.
        XCTAssertNil(calc.textToInsert(context: secureContext))
        XCTAssertEqual(calc.evaluateAndCommit(), "20")
        XCTAssertEqual(calc.expression, "20")
        XCTAssertNil(calc.errorMessage)

        // Scientific toggle, implicit multiply before functions/constants, auto-closed parens, token backspace
        calc.press(.clear)
        calc.toggleScientificMode()
        XCTAssertTrue(calc.scientificMode)
        for key: KeyboardCalculatorKey in [.digit2, .sqrt, .digit9] {
            calc.press(key)
        }
        XCTAssertEqual(calc.expression, "2*sqrt(9")
        XCTAssertEqual(calc.livePreviewResult, "6")
        XCTAssertEqual(calc.evaluateAndCommit(), "6")

        calc.press(.clear)
        calc.press(.sqrt)
        calc.press(.backspace)
        XCTAssertEqual(calc.expression, "")

        // Power and trig
        calc.press(.digit2)
        calc.press(.power)
        calc.press(.digit8)
        XCTAssertEqual(calc.evaluateAndCommit(), "256")

        // Division by zero surfaces an error cleanly without crashing or replacing expression.
        calc.press(.clear)
        calc.press(.digit5)
        calc.press(.divide)
        calc.press(.digit0)
        XCTAssertNil(calc.livePreviewResult)
        XCTAssertNil(calc.evaluateAndCommit())
        XCTAssertEqual(calc.errorMessage, "Invalid expression")
        XCTAssertNil(calc.textToInsert(context: offlineContext))

        // Reset for secure field wipes all state.
        calc.resetForSecureField()
        XCTAssertEqual(calc.expression, "")
        XCTAssertFalse(calc.scientificMode)
        XCTAssertNil(calc.lastResult)
        XCTAssertNil(calc.errorMessage)
    }

    private func computeTestTOTP(base32Secret: String, unixSeconds: UInt64 = UInt64(Date().timeIntervalSince1970)) throws -> String {
        var bytes: [UInt8] = []
        var buffer: UInt32 = 0
        var bitsLeft = 0
        for ch in base32Secret.uppercased().utf8 {
            if ch == UInt8(ascii: "=") || ch == UInt8(ascii: " ") || ch == UInt8(ascii: "-") { continue }
            let val: UInt32
            if ch >= UInt8(ascii: "A") && ch <= UInt8(ascii: "Z") {
                val = UInt32(ch - UInt8(ascii: "A"))
            } else if ch >= UInt8(ascii: "2") && ch <= UInt8(ascii: "7") {
                val = UInt32(26 + (ch - UInt8(ascii: "2")))
            } else {
                throw XCastSyncClientError.invalidPayload("Invalid Base32 TOTP secret")
            }
            buffer = (buffer << 5) | val
            bitsLeft += 5
            if bitsLeft >= 8 {
                bitsLeft -= 8
                bytes.append(UInt8((buffer >> bitsLeft) & 0xFF))
            }
        }
        var counter = (unixSeconds / 30).bigEndian
        let counterData = withUnsafeBytes(of: &counter) { Data($0) }
        let mac = Data(HMAC<Insecure.SHA1>.authenticationCode(for: counterData, using: SymmetricKey(data: Data(bytes))))
        let offset = Int(mac[mac.count - 1] & 0x0F)
        let binary = (UInt32(mac[offset] & 0x7F) << 24)
            | (UInt32(mac[offset + 1]) << 16)
            | (UInt32(mac[offset + 2]) << 8)
            | UInt32(mac[offset + 3])
        return String(format: "%06u", binary % 1_000_000)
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
