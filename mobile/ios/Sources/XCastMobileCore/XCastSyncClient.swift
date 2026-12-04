import CryptoKit
import Foundation
import Security

public enum XCastSyncClientError: Error, Sendable, Equatable, LocalizedError {
    case invalidServerURL(String)
    case missingServerURL
    case missingSession
    case invalidCredentials(String)
    case enterprisePolicyBlocked(String)
    case enterprisePolicyStale
    case invalidOIDCState
    case invalidOIDCResponse(String)
    case encryptionRequired
    case encryptionDowngradeDetected
    case encryptionKeyMismatch
    case recoveryKeyMissing
    case serverError(Int, String)
    case invalidPayload(String)

    public var errorDescription: String? {
        switch self {
        case let .invalidServerURL(msg): return msg
        case .missingServerURL: return "Cloud sync server URL is not configured."
        case .missingSession: return "Sign in required before syncing."
        case let .invalidCredentials(msg): return msg
        case let .enterprisePolicyBlocked(msg): return msg
        case .enterprisePolicyStale: return "Cached enterprise policy expired; refresh before syncing."
        case .invalidOIDCState: return "OIDC state validation failed."
        case let .invalidOIDCResponse(msg): return msg
        case .encryptionRequired: return "Organization policy requires E2EE before syncing."
        case .encryptionDowngradeDetected: return "Server encryption configuration cleared unexpectedly; local data retained."
        case .encryptionKeyMismatch: return "Recovery key does not match the active cloud encryption key."
        case .recoveryKeyMissing: return "Recovery key not found on this device; import your recovery key."
        case let .serverError(status, msg): return "Server returned HTTP \(status): \(msg)"
        case let .invalidPayload(msg): return msg
        }
    }
}

public struct MobileSyncReport: Sendable, Equatable {
    public let downloaded: Int
    public let uploaded: Int
    public let collections: [String]

    public init(downloaded: Int, uploaded: Int, collections: [String]) {
        self.downloaded = downloaded
        self.uploaded = uploaded
        self.collections = collections
    }
}

public struct MobileEncryptionStatus: Sendable, Equatable {
    public let enabled: Bool
    public let keyID: String?
    public let keyVerified: Bool
}

public struct MobileOIDCStartResult: Sendable, Equatable {
    public let authorizationURL: URL
    public let state: String
}

public struct MobileCloudSyncConfig: Sendable, Codable, Equatable {
    public var serverURL: String
    public var teamID: String
    public var accountID: String
    public var pinnedKeyID: String?
    public var cursors: [String: Int64]
    public var syncedRevisions: [String: Int64]
    public var syncedHashes: [String: String]
    public var syncEnabled: Bool

    public init(
        serverURL: String = "",
        teamID: String = "",
        accountID: String = "",
        pinnedKeyID: String? = nil,
        cursors: [String: Int64] = [:],
        syncedRevisions: [String: Int64] = [:],
        syncedHashes: [String: String] = [:],
        syncEnabled: Bool = false
    ) {
        self.serverURL = serverURL
        self.teamID = teamID
        self.accountID = accountID
        self.pinnedKeyID = pinnedKeyID
        self.cursors = cursors
        self.syncedRevisions = syncedRevisions
        self.syncedHashes = syncedHashes
        self.syncEnabled = syncEnabled
    }
}

public protocol XCastSecretStore: Sendable {
    func saveSecret(_ data: Data, account: String) throws
    func loadSecret(account: String) throws -> Data?
    func deleteSecret(account: String) throws
}

public final class InMemorySecretStore: XCastSecretStore, @unchecked Sendable {
    private let lock = NSLock()
    private var secrets: [String: Data] = [:]

    public init() {}

    public func saveSecret(_ data: Data, account: String) throws {
        lock.lock()
        defer { lock.unlock() }
        secrets[account] = data
    }

    public func loadSecret(account: String) throws -> Data? {
        lock.lock()
        defer { lock.unlock() }
        return secrets[account]
    }

    public func deleteSecret(account: String) throws {
        lock.lock()
        defer { lock.unlock() }
        secrets.removeValue(forKey: account)
    }
}

public final class KeychainSecretStore: XCastSecretStore, @unchecked Sendable {
    private let service: String

    public init(service: String = "dev.xcast.mobile") {
        self.service = service
    }

    public func saveSecret(_ data: Data, account: String) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(query as CFDictionary)
        var addQuery = query
        addQuery[kSecValueData as String] = data
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw XCastSyncClientError.invalidPayload("Keychain write failed (\(status))")
        }
    }

    public func loadSecret(account: String) throws -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess, let data = item as? Data else {
            throw XCastSyncClientError.invalidPayload("Keychain read failed (\(status))")
        }
        return data
    }

    public func deleteSecret(account: String) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw XCastSyncClientError.invalidPayload("Keychain delete failed (\(status))")
        }
    }
}

public protocol XCastHTTPTransport: Sendable {
    func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse)
}

private final class NoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest
    ) async -> URLRequest? {
        nil
    }
}

public final class URLSessionTransport: XCastHTTPTransport, @unchecked Sendable {
    private let session: URLSession
    private let delegate = NoRedirectDelegate()

    public init(timeoutSeconds: TimeInterval = 30) {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = timeoutSeconds
        config.timeoutIntervalForResource = timeoutSeconds
        config.httpShouldSetCookies = false
        self.session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
    }

    public func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else {
            throw XCastSyncClientError.invalidPayload("Invalid HTTP response")
        }
        return (data, http)
    }
}

private struct StoredSessionRecord: Codable {
    let server: String
    let token: String
}

private struct ManagedPolicyEnvelopeDTO: Codable {
    let managed: Bool?
    let policy: PolicyDTO?
}

private struct PolicyDTO: Codable {
    let org_id: String?
    let sync_allowed: Bool?
    let sync_require_e2ee: Bool?
    let allowed_sync_categories: [String]?
}

private struct EncryptionConfigDTO: Codable {
    let key_id: String?
    let verifier: XCastSyncEnvelope?
}

private struct RemoteItemDTO: Codable {
    let item_id: String
    let payload: XCastSyncEnvelope?
    let deleted: Bool
    let revision: Int64
}

private struct ChangesDTO: Codable {
    let items: [RemoteItemDTO]
    let next_cursor: Int64
}

private struct PutItemRequestDTO: Codable {
    let payload: XCastSyncEnvelope?
    let deleted: Bool
    let expected_revision: Int64?
}

private struct EnableEncryptionRequestDTO: Codable {
    let key_id: String
    let verifier: XCastSyncEnvelope
    let items: [EnableEncryptionSnapshotItemDTO]
}

private struct EnableEncryptionSnapshotItemDTO: Codable {
    let collection: String
    let item_id: String
    let expected_revision: Int64
    let encrypted_id: String
    let payload: XCastSyncEnvelope?
    let deleted: Bool
}

public actor XCastSyncClient {
    private static let syncedCollections: [(collection: String, kind: XCastEntryKind)] = [
        ("quicklinks", .quicklink),
        ("snippets", .snippet),
        ("notes", .note),
    ]
    private static let sessionAccount = "cloud-session"

    private let store: XCastMobileStore
    private let configURL: URL
    private let policyURL: URL
    private let secrets: any XCastSecretStore
    private let transport: any XCastHTTPTransport

    public init(
        store: XCastMobileStore,
        baseDirectory: URL,
        secrets: any XCastSecretStore = KeychainSecretStore(),
        transport: any XCastHTTPTransport = URLSessionTransport()
    ) {
        self.store = store
        self.configURL = baseDirectory.appendingPathComponent("xcast-cloud-sync-config.json")
        self.policyURL = baseDirectory.appendingPathComponent("xcast-enterprise-policy.json")
        self.secrets = secrets
        self.transport = transport
    }

    public static func validateOriginURL(_ raw: String) throws -> URL {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              var components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              let host = components.host?.lowercased(),
              !host.isEmpty else {
            throw XCastSyncClientError.invalidServerURL("Cloud URL must be a valid HTTPS or localhost origin")
        }
        let isLoopback = host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]"
        guard scheme == "https" || (scheme == "http" && isLoopback) else {
            throw XCastSyncClientError.invalidServerURL("Cloud URL requires HTTPS (or loopback HTTP for local testing)")
        }
        guard components.user == nil,
              components.password == nil,
              components.query == nil,
              components.fragment == nil,
              components.path.isEmpty || components.path == "/" else {
            throw XCastSyncClientError.invalidServerURL("Cloud URL must not contain credentials, paths, queries, or fragments")
        }
        components.path = ""
        guard let url = components.url else {
            throw XCastSyncClientError.invalidServerURL("Invalid Cloud URL")
        }
        return url
    }

    public func loadConfig() throws -> MobileCloudSyncConfig {
        guard FileManager.default.fileExists(atPath: configURL.path) else {
            return MobileCloudSyncConfig()
        }
        let data = try Data(contentsOf: configURL)
        return try JSONDecoder().decode(MobileCloudSyncConfig.self, from: data)
    }

    public func saveConfig(_ config: MobileCloudSyncConfig) throws {
        var normalized = config
        if !normalized.serverURL.isEmpty {
            normalized.serverURL = try Self.validateOriginURL(normalized.serverURL).absoluteString
        }
        let dir = configURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let data = try JSONEncoder().encode(normalized)
        #if os(iOS)
        try data.write(to: configURL, options: [.atomic, .completeFileProtection])
        #else
        try data.write(to: configURL, options: [.atomic])
        #endif
    }

    public func setServerURL(_ raw: String) throws -> URL {
        let origin = try Self.validateOriginURL(raw)
        var config = try loadConfig()
        config.serverURL = origin.absoluteString
        try saveConfig(config)
        return origin
    }

    public func hasSession() throws -> Bool {
        let config = try loadConfig()
        guard !config.serverURL.isEmpty,
              let data = try secrets.loadSecret(account: Self.sessionAccount),
              let rec = try? JSONDecoder().decode(StoredSessionRecord.self, from: data) else {
            return false
        }
        return rec.server == config.serverURL && !rec.token.isEmpty
    }

    public func loginWithPassword(email: String, password: String, totpCode: String? = nil) async throws {
        let base = try requireOriginURL()
        var body: [String: Any] = [
            "email": email.trimmingCharacters(in: .whitespacesAndNewlines),
            "password": password,
        ]
        if let code = totpCode?.trimmingCharacters(in: .whitespacesAndNewlines), !code.isEmpty {
            body["totp_code"] = code
        }
        let (data, status) = try await requestJSON(base: base, path: "/v1/login", method: "POST", bodyObject: body)
        guard status == 200 else {
            throw XCastSyncClientError.invalidCredentials(errorMessage(from: data) ?? "Login failed")
        }
        let parsed = try parseJSONObject(data)
        guard let token = parsed["token"] as? String, !token.isEmpty else {
            throw XCastSyncClientError.invalidCredentials("Server did not return a session token")
        }
        try await finalizeLogin(base: base, token: token, teamID: nil)
    }

    public func startOIDCLogin(teamID: String, redirectURI: String = "xcast://oauth") async throws -> MobileOIDCStartResult {
        let base = try requireOriginURL()
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sso/\(cleanTeam)/oidc/start",
            method: "POST",
            bodyObject: ["redirect_uri": redirectURI]
        )
        guard status == 200 else {
            throw XCastSyncClientError.invalidOIDCResponse(errorMessage(from: data) ?? "OIDC start failed")
        }
        let obj = try parseJSONObject(data)
        guard let authStr = obj["authorization_url"] as? String,
              let state = obj["state"] as? String,
              let authURL = URL(string: authStr),
              let authScheme = authURL.scheme?.lowercased(),
              authScheme == "https" || (authScheme == "http" && Self.isLoopbackHost(authURL.host)),
              let comps = URLComponents(url: authURL, resolvingAgainstBaseURL: false) else {
            throw XCastSyncClientError.invalidOIDCResponse("Invalid OIDC authorization URL")
        }
        let queryMap = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).compactMap { item in
            item.value.map { (item.name, $0) }
        })
        guard queryMap["state"] == state,
              queryMap["response_type"] == "code",
              queryMap["code_challenge_method"] == "S256",
              let challenge = queryMap["code_challenge"], challenge.count == 43,
              queryMap["redirect_uri"] == redirectURI else {
            throw XCastSyncClientError.invalidOIDCResponse("OIDC start parameters failed PKCE validation")
        }
        return MobileOIDCStartResult(authorizationURL: authURL, state: state)
    }

    public func completeOIDCLogin(teamID: String, callbackURL: URL, expectedState: String) async throws {
        let base = try requireOriginURL()
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        guard let comps = URLComponents(url: callbackURL, resolvingAgainstBaseURL: false) else {
            throw XCastSyncClientError.invalidOIDCResponse("Invalid OIDC callback URL")
        }
        let params = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).compactMap { item in
            item.value.map { (item.name, $0) }
        })
        if let err = params["error"], !err.isEmpty {
            throw XCastSyncClientError.invalidOIDCResponse(params["error_description"] ?? err)
        }
        guard params["state"] == expectedState else {
            throw XCastSyncClientError.invalidOIDCState
        }
        guard let code = params["code"], !code.isEmpty else {
            throw XCastSyncClientError.invalidOIDCResponse("OIDC callback missing authorization code")
        }
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sso/\(cleanTeam)/oidc/callback",
            method: "POST",
            bodyObject: ["code": code, "state": expectedState]
        )
        guard status == 200 else {
            throw XCastSyncClientError.invalidOIDCResponse(errorMessage(from: data) ?? "OIDC callback exchange failed")
        }
        let parsed = try parseJSONObject(data)
        guard let token = parsed["token"] as? String, !token.isEmpty else {
            throw XCastSyncClientError.invalidOIDCResponse("Server did not return a session token")
        }
        try await finalizeLogin(base: base, token: token, teamID: cleanTeam)
    }

    public func logout() async {
        if let base = try? requireOriginURL(),
           let token = try? loadSessionToken(expectedBase: base) {
            _ = try? await requestJSON(base: base, path: "/v1/tokens/current", method: "DELETE", token: token)
        }
        try? secrets.deleteSecret(account: Self.sessionAccount)
        try? FileManager.default.removeItem(at: policyURL)
        if var config = try? loadConfig() {
            config.syncEnabled = false
            try? saveConfig(config)
        }
    }

    public func enableEncryption() async throws -> String {
        let (base, token) = try requireSession()
        let accountID = try await fetchAccountID(base: base, token: token)
        let scope = "\(base.absoluteString)\n\(accountID)"
        let config = try await fetchEncryptionConfig(base: base, token: token)
        if let existingKeyID = config.key_id {
            guard let verifier = config.verifier,
                  let key = try loadKey(scope: scope),
                  key.keyID == existingKeyID else {
                throw XCastSyncClientError.encryptionKeyMismatch
            }
            try key.verify(account: accountID, verifier: verifier)
            try pinKeyID(existingKeyID)
            return key.exportBase64()
        }
        let key = try XCastSyncKey.generate()
        try saveKey(key, scope: scope)
        let verifier = try key.makeVerifier(account: accountID)
        let payload = EnableEncryptionRequestDTO(
            key_id: key.keyID,
            verifier: verifier,
            items: []
        )
        let (data, status) = try await requestEncodable(
            base: base,
            path: "/v1/sync-encryption",
            method: "PUT",
            token: token,
            body: payload
        )
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to enable E2EE")
        }
        try pinKeyID(key.keyID)
        return key.exportBase64()
    }

    public func importRecoveryKey(_ base64Key: String) async throws {
        let key = try XCastSyncKey.parse(base64Encoded: base64Key)
        let (base, token) = try requireSession()
        let accountID = try await fetchAccountID(base: base, token: token)
        let enc = try await fetchEncryptionConfig(base: base, token: token)
        guard enc.key_id == key.keyID, let verifier = enc.verifier else {
            throw XCastSyncClientError.encryptionKeyMismatch
        }
        try key.verify(account: accountID, verifier: verifier)
        let scope = "\(base.absoluteString)\n\(accountID)"
        try saveKey(key, scope: scope)
        var config = try loadConfig()
        if config.pinnedKeyID != nil, config.pinnedKeyID != key.keyID {
            config.cursors = [:]
            config.syncedRevisions = [:]
            config.syncedHashes = [:]
        }
        config.pinnedKeyID = key.keyID
        config.accountID = accountID
        try saveConfig(config)
    }

    public func exportRecoveryKey() async throws -> String {
        let (base, token) = try requireSession()
        let accountID = try await fetchAccountID(base: base, token: token)
        let enc = try await fetchEncryptionConfig(base: base, token: token)
        let scope = "\(base.absoluteString)\n\(accountID)"
        guard let key = try loadKey(scope: scope) else {
            throw XCastSyncClientError.recoveryKeyMissing
        }
        if let keyID = enc.key_id {
            guard key.keyID == keyID, let verifier = enc.verifier else {
                throw XCastSyncClientError.encryptionKeyMismatch
            }
            try key.verify(account: accountID, verifier: verifier)
        }
        return key.exportBase64()
    }

    public func encryptionStatus() async throws -> MobileEncryptionStatus {
        let (base, token) = try requireSession()
        let accountID = try await fetchAccountID(base: base, token: token)
        let enc = try await fetchEncryptionConfig(base: base, token: token)
        let scope = "\(base.absoluteString)\n\(accountID)"
        let verified: Bool
        if let keyID = enc.key_id,
           let verifier = enc.verifier,
           let key = try loadKey(scope: scope),
           key.keyID == keyID {
            verified = (try? key.verify(account: accountID, verifier: verifier)) != nil
        } else {
            verified = false
        }
        return MobileEncryptionStatus(enabled: enc.key_id != nil, keyID: enc.key_id, keyVerified: verified)
    }

    public func syncNow() async throws -> MobileSyncReport {
        let (base, token) = try requireSession()
        try await refreshAndEnforcePolicy(base: base, token: token)
        let accountID = try await fetchAccountID(base: base, token: token)
        let enc = try await fetchEncryptionConfig(base: base, token: token)
        var config = try loadConfig()

        guard let expectedKeyID = enc.key_id else {
            if config.pinnedKeyID != nil {
                throw XCastSyncClientError.encryptionDowngradeDetected
            }
            throw XCastSyncClientError.encryptionRequired
        }
        if let pinned = config.pinnedKeyID, pinned != expectedKeyID {
            throw XCastSyncClientError.encryptionKeyMismatch
        }
        let scope = "\(base.absoluteString)\n\(accountID)"
        guard let verifier = enc.verifier,
              let key = try loadKey(scope: scope),
              key.keyID == expectedKeyID else {
            throw XCastSyncClientError.recoveryKeyMissing
        }
        try key.verify(account: accountID, verifier: verifier)
        config.pinnedKeyID = expectedKeyID
        config.accountID = accountID

        var downloadedCount = 0
        var uploadedCount = 0
        var appliedCollections: [String] = []
        var decodedPerCollection: [(collection: String, nextCursor: Int64, entries: [(localID: String, entry: XCastEntry?, revision: Int64)])] = []

        // Decode all remote pages before touching local state so malformed remote payloads fail atomically.
        for (collection, kind) in Self.syncedCollections {
            var cursor = config.cursors[collection] ?? 0
            var parsedEntries: [(String, XCastEntry?, Int64)] = []
            while true {
                let (data, status) = try await requestJSON(
                    base: base,
                    path: "/v1/sync/\(collection)?after=\(cursor)",
                    method: "GET",
                    token: token
                )
                guard status == 200 else {
                    throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Sync pull failed")
                }
                let page = try JSONDecoder().decode(ChangesDTO.self, from: data)
                for item in page.items {
                    guard item.revision > cursor else {
                        throw XCastSyncClientError.invalidPayload("Invalid sync revision sequence")
                    }
                    guard let envelope = item.payload else {
                        throw XCastSyncClientError.invalidPayload("Missing encrypted payload")
                    }
                    let plain = try key.open(
                        account: accountID,
                        collection: collection,
                        itemID: item.item_id,
                        deleted: item.deleted,
                        envelope: envelope
                    )
                    let wrapper = try parseJSONObject(plain)
                    guard let localID = wrapper["id"] as? String, !localID.isEmpty else {
                        throw XCastSyncClientError.invalidPayload("Encrypted identity missing")
                    }
                    let expectedRemoteID = try key.remoteID(account: accountID, collection: collection, localID: localID)
                    guard expectedRemoteID == item.item_id else {
                        throw XCastSyncClientError.invalidPayload("Encrypted identity mismatch")
                    }
                    if item.deleted {
                        parsedEntries.append((localID, nil, item.revision))
                    } else {
                        guard let docObj = wrapper["payload"] as? [String: Any] else {
                            throw XCastSyncClientError.invalidPayload("Missing content document payload")
                        }
                        let entry = try decodeContentEntry(docObj, expectedID: localID, expectedKind: kind)
                        parsedEntries.append((localID, entry, item.revision))
                    }
                    cursor = item.revision
                }
                if page.items.count < 500 {
                    break
                }
            }
            decodedPerCollection.append((collection, cursor, parsedEntries))
        }

        // Apply decoded changes and upload dirty local records.
        for item in decodedPerCollection {
            for rec in item.entries {
                if let remoteEntry = rec.entry {
                    try store.upsertEntry(remoteEntry)
                    let hash = try entryContentHash(remoteEntry)
                    config.syncedHashes["\(item.collection)/\(remoteEntry.id)"] = hash
                    config.syncedRevisions["\(item.collection)/\(remoteEntry.id)"] = rec.revision
                } else {
                    try store.deleteEntry(id: rec.localID)
                    config.syncedHashes.removeValue(forKey: "\(item.collection)/\(rec.localID)")
                    config.syncedRevisions.removeValue(forKey: "\(item.collection)/\(rec.localID)")
                }
                downloadedCount += 1
            }
            config.cursors[item.collection] = item.nextCursor
            appliedCollections.append(item.collection)
        }

        let currentEntries = try store.loadState().entries
        for (collection, kind) in Self.syncedCollections {
            let entriesForCol = currentEntries.filter { $0.kind == kind }
            for entry in entriesForCol {
                let trackingKey = "\(collection)/\(entry.id)"
                let hash = try entryContentHash(entry)
                if config.syncedHashes[trackingKey] == hash {
                    continue
                }
                let expectedRev = config.syncedRevisions[trackingKey]
                let remoteID = try key.remoteID(account: accountID, collection: collection, localID: entry.id)
                let plainData = try encodePlainSyncWrapper(entry: entry)
                let envelope = try key.seal(
                    account: accountID,
                    collection: collection,
                    itemID: remoteID,
                    deleted: false,
                    plaintext: plainData
                )
                let putBody = PutItemRequestDTO(payload: envelope, deleted: false, expected_revision: expectedRev)
                let (data, status) = try await requestEncodable(
                    base: base,
                    path: "/v1/sync/\(collection)/\(remoteID)",
                    method: "PUT",
                    token: token,
                    body: putBody
                )
                guard status == 200 else {
                    throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Sync upload failed")
                }
                let ack = try JSONDecoder().decode(RemoteItemDTO.self, from: data)
                config.syncedHashes[trackingKey] = hash
                config.syncedRevisions[trackingKey] = ack.revision
                uploadedCount += 1
            }
        }

        _ = try? store.refreshWidgetSnapshot(maxItems: 8)
        try saveConfig(config)
        return MobileSyncReport(downloaded: downloadedCount, uploaded: uploadedCount, collections: appliedCollections)
    }

    // MARK: - Private helpers

    private func finalizeLogin(base: URL, token: String, teamID: String?) async throws {
        do {
            try await refreshAndEnforcePolicy(base: base, token: token)
        } catch {
            _ = try? await requestJSON(base: base, path: "/v1/tokens/current", method: "DELETE", token: token)
            throw error
        }
        let rec = StoredSessionRecord(server: base.absoluteString, token: token)
        try secrets.saveSecret(try JSONEncoder().encode(rec), account: Self.sessionAccount)
        var config = try loadConfig()
        config.serverURL = base.absoluteString
        if let teamID {
            config.teamID = teamID
        }
        try saveConfig(config)
    }

    private func refreshAndEnforcePolicy(base: URL, token: String) async throws {
        let (data, status) = try await requestJSON(base: base, path: "/v1/enterprise/policy", method: "GET", token: token)
        guard status == 200 else {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "Organization policy blocked access (HTTP \(status))")
        }
        let env = try JSONDecoder().decode(ManagedPolicyEnvelopeDTO.self, from: data)
        if env.managed == true {
            if let syncAllowed = env.policy?.sync_allowed, !syncAllowed {
                throw XCastSyncClientError.enterprisePolicyBlocked("Cloud Sync is disabled by organization enterprise policy.")
            }
            #if os(iOS)
            try data.write(to: policyURL, options: [.atomic, .completeFileProtection])
            #else
            try data.write(to: policyURL, options: [.atomic])
            #endif
        } else {
            try? FileManager.default.removeItem(at: policyURL)
        }
    }

    private func requireOriginURL() throws -> URL {
        let config = try loadConfig()
        guard !config.serverURL.isEmpty else {
            throw XCastSyncClientError.missingServerURL
        }
        return try Self.validateOriginURL(config.serverURL)
    }

    private func loadSessionToken(expectedBase: URL) throws -> String {
        guard let data = try secrets.loadSecret(account: Self.sessionAccount),
              let rec = try? JSONDecoder().decode(StoredSessionRecord.self, from: data),
              rec.server == expectedBase.absoluteString,
              !rec.token.isEmpty else {
            throw XCastSyncClientError.missingSession
        }
        return rec.token
    }

    private func requireSession() throws -> (URL, String) {
        let base = try requireOriginURL()
        let token = try loadSessionToken(expectedBase: base)
        return (base, token)
    }

    private func fetchAccountID(base: URL, token: String) async throws -> String {
        let (data, status) = try await requestJSON(base: base, path: "/v1/account", method: "GET", token: token)
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Account lookup failed")
        }
        let obj = try parseJSONObject(data)
        guard let idStr = obj["id"] as? String else {
            throw XCastSyncClientError.invalidPayload("Account ID missing")
        }
        return try normalizedUUID(idStr, label: "Account ID")
    }

    private func fetchEncryptionConfig(base: URL, token: String) async throws -> EncryptionConfigDTO {
        let (data, status) = try await requestJSON(base: base, path: "/v1/sync-encryption", method: "GET", token: token)
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Encryption status failed")
        }
        return try JSONDecoder().decode(EncryptionConfigDTO.self, from: data)
    }

    private func saveKey(_ key: XCastSyncKey, scope: String) throws {
        try secrets.saveSecret(Data(key.exportBase64().utf8), account: keyAccount(scope: scope))
    }

    private func loadKey(scope: String) throws -> XCastSyncKey? {
        guard let data = try secrets.loadSecret(account: keyAccount(scope: scope)),
              let text = String(data: data, encoding: .utf8) else {
            return nil
        }
        return try XCastSyncKey.parse(base64Encoded: text)
    }

    private func keyAccount(scope: String) -> String {
        let digest = Data(SHA256.hash(data: Data(scope.utf8))).map { String(format: "%02x", $0) }.joined()
        return "private-sync-key:\(digest)"
    }

    private func pinKeyID(_ keyID: String) throws {
        var config = try loadConfig()
        config.pinnedKeyID = keyID
        try saveConfig(config)
    }

    private func decodeContentEntry(_ doc: [String: Any], expectedID: String, expectedKind: XCastEntryKind) throws -> XCastEntry {
        let entryObj: [String: Any]
        if doc["version"] != nil || doc["entry"] != nil || doc["metadata"] != nil {
            guard let version = doc["version"] as? Int, version == 2,
                  let inner = doc["entry"] as? [String: Any] else {
                throw XCastSyncClientError.invalidPayload("Unsupported content document version")
            }
            entryObj = inner
        } else {
            entryObj = doc
        }
        guard let id = entryObj["id"] as? String,
              let kindRaw = entryObj["kind"] as? String,
              let kind = XCastEntryKind(rawValue: kindRaw),
              let title = entryObj["title"] as? String,
              let target = entryObj["target"] as? String else {
            throw XCastSyncClientError.invalidPayload("Invalid synced content entry")
        }
        let subtitle = (entryObj["subtitle"] as? String) ?? ""
        guard id == expectedID, kind == expectedKind else {
            throw XCastSyncClientError.invalidPayload("Remote content identity mismatch")
        }
        return XCastEntry(id: id, kind: kind, title: title, subtitle: subtitle, target: target)
    }

    private func encodePlainSyncWrapper(entry: XCastEntry) throws -> Data {
        let entryDict: [String: Any] = [
            "id": entry.id,
            "kind": entry.kind.rawValue,
            "title": entry.title,
            "subtitle": entry.subtitle,
            "target": entry.target,
        ]
        return try JSONSerialization.data(withJSONObject: ["id": entry.id, "payload": entryDict])
    }

    private func entryContentHash(_ entry: XCastEntry) throws -> String {
        let canonical = [entry.id, entry.kind.rawValue, entry.title, entry.subtitle, entry.target]
        let data = try JSONEncoder().encode(canonical)
        return Data(SHA256.hash(data: data)).map { String(format: "%02x", $0) }.joined()
    }

    private func requestJSON(
        base: URL,
        path: String,
        method: String,
        token: String? = nil,
        bodyObject: [String: Any]? = nil
    ) async throws -> (Data, Int) {
        let bodyData = try bodyObject.map { try JSONSerialization.data(withJSONObject: $0) }
        return try await sendRequest(base: base, path: path, method: method, token: token, bodyData: bodyData)
    }

    private func requestEncodable<T: Encodable>(
        base: URL,
        path: String,
        method: String,
        token: String,
        body: T
    ) async throws -> (Data, Int) {
        let data = try JSONEncoder().encode(body)
        return try await sendRequest(base: base, path: path, method: method, token: token, bodyData: data)
    }

    private func sendRequest(
        base: URL,
        path: String,
        method: String,
        token: String?,
        bodyData: Data?
    ) async throws -> (Data, Int) {
        guard let url = URL(string: "\(base.absoluteString)\(path)") else {
            throw XCastSyncClientError.invalidServerURL("Invalid endpoint path")
        }
        var req = URLRequest(url: url)
        req.httpMethod = method
        if let token {
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        }
        if let bodyData {
            req.httpBody = bodyData
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        let (data, http) = try await transport.send(req)
        return (data, http.statusCode)
    }

    private func parseJSONObject(_ data: Data) throws -> [String: Any] {
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw XCastSyncClientError.invalidPayload("Expected JSON object")
        }
        return obj
    }

    private func errorMessage(from data: Data) -> String? {
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return nil
        }
        return (obj["error"] as? String) ?? (obj["message"] as? String)
    }

    private func normalizedUUID(_ raw: String, label: String) throws -> String {
        guard let uuid = UUID(uuidString: raw.trimmingCharacters(in: .whitespacesAndNewlines)) else {
            throw XCastSyncClientError.invalidPayload("\(label) must be a valid UUID")
        }
        return uuid.uuidString.lowercased()
    }

    private static func isLoopbackHost(_ host: String?) -> Bool {
        guard let h = host?.lowercased() else { return false }
        return h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]"
    }
}
