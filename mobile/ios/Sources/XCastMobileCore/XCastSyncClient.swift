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
    public var enabledExtendedCollections: Set<String>

    public init(
        serverURL: String = "",
        teamID: String = "",
        accountID: String = "",
        pinnedKeyID: String? = nil,
        cursors: [String: Int64] = [:],
        syncedRevisions: [String: Int64] = [:],
        syncedHashes: [String: String] = [:],
        syncEnabled: Bool = false,
        enabledExtendedCollections: Set<String> = []
    ) {
        self.serverURL = serverURL
        self.teamID = teamID
        self.accountID = accountID
        self.pinnedKeyID = pinnedKeyID
        self.cursors = cursors
        self.syncedRevisions = syncedRevisions
        self.syncedHashes = syncedHashes
        self.syncEnabled = syncEnabled
        self.enabledExtendedCollections = enabledExtendedCollections
    }

    enum CodingKeys: String, CodingKey {
        case serverURL, teamID, accountID, pinnedKeyID, cursors, syncedRevisions, syncedHashes, syncEnabled, enabledExtendedCollections
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.serverURL = try c.decodeIfPresent(String.self, forKey: .serverURL) ?? ""
        self.teamID = try c.decodeIfPresent(String.self, forKey: .teamID) ?? ""
        self.accountID = try c.decodeIfPresent(String.self, forKey: .accountID) ?? ""
        self.pinnedKeyID = try c.decodeIfPresent(String.self, forKey: .pinnedKeyID)
        self.cursors = try c.decodeIfPresent([String: Int64].self, forKey: .cursors) ?? [:]
        self.syncedRevisions = try c.decodeIfPresent([String: Int64].self, forKey: .syncedRevisions) ?? [:]
        self.syncedHashes = try c.decodeIfPresent([String: String].self, forKey: .syncedHashes) ?? [:]
        self.syncEnabled = try c.decodeIfPresent(Bool.self, forKey: .syncEnabled) ?? false
        self.enabledExtendedCollections = try c.decodeIfPresent(Set<String>.self, forKey: .enabledExtendedCollections) ?? []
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

private struct RotateEncryptionRequestDTO: Codable {
    let old_key_id: String
    let new_key_id: String
    let verifier: XCastSyncEnvelope
    let items: [EnableEncryptionSnapshotItemDTO]
}

public actor XCastSyncClient {
    private static let syncedCollections: [(collection: String, kind: XCastEntryKind)] = [
        ("quicklinks", .quicklink),
        ("snippets", .snippet),
        ("notes", .note),
    ]
    public static let extendedSyncCollections: [String] = [
        "ai_commands",
        "ai_agents",
        "ai_projects",
        "mcp_configs",
    ]
    // Must stay synchronized with Rust `sync_config::SYNC_COLLECTIONS` so key rotation re-encrypts every server collection.
    private static let allServerCollections: [String] = [
        "settings",
        "quicklinks",
        "snippets",
        "notes",
        "note_assets",
        "ai_commands",
        "ai_agents",
        "ai_projects",
        "ai_chats",
        "mcp_configs",
        "themes",
        "window_layouts",
        "dictation_styles",
    ]
    private static let maxRotationPayloadBytes = 64 * 1024 * 1024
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

    private func validateSSOAuthURL(
        _ obj: [String: Any],
        label: String
    ) throws -> (url: URL, state: String, query: [String: String]) {
        guard let authStr = obj["authorization_url"] as? String,
              let state = obj["state"] as? String,
              !state.isEmpty,
              let authURL = URL(string: authStr),
              let authScheme = authURL.scheme?.lowercased(),
              authScheme == "https" || (authScheme == "http" && Self.isLoopbackHost(authURL.host)),
              let comps = URLComponents(url: authURL, resolvingAgainstBaseURL: false) else {
            throw XCastSyncClientError.invalidOIDCResponse("Invalid \(label) authorization URL")
        }
        let queryMap = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).compactMap { item in
            item.value.map { (item.name, $0) }
        })
        return (authURL, state, queryMap)
    }

    private func completeSSOCallback(
        endpointSuffix: String,
        teamID: String,
        callbackURL: URL,
        expectedState: String,
        label: String
    ) async throws {
        let base = try requireOriginURL()
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        guard let comps = URLComponents(url: callbackURL, resolvingAgainstBaseURL: false) else {
            throw XCastSyncClientError.invalidOIDCResponse("Invalid \(label) callback URL")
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
            throw XCastSyncClientError.invalidOIDCResponse("\(label) callback missing authorization code")
        }
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sso/\(cleanTeam)/\(endpointSuffix)",
            method: "POST",
            bodyObject: ["code": code, "state": expectedState]
        )
        guard status == 200 else {
            throw XCastSyncClientError.invalidOIDCResponse(errorMessage(from: data) ?? "\(label) callback exchange failed")
        }
        let parsed = try parseJSONObject(data)
        guard let token = parsed["token"] as? String, !token.isEmpty else {
            throw XCastSyncClientError.invalidOIDCResponse("Server did not return a session token")
        }
        try await finalizeLogin(base: base, token: token, teamID: cleanTeam)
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
        let (authURL, state, queryMap) = try validateSSOAuthURL(obj, label: "OIDC")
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
        try await completeSSOCallback(
            endpointSuffix: "oidc/callback",
            teamID: teamID,
            callbackURL: callbackURL,
            expectedState: expectedState,
            label: "OIDC"
        )
    }

    public func startSAMLLogin(teamID: String, redirectURI: String = "xcast://oauth") async throws -> MobileOIDCStartResult {
        let base = try requireOriginURL()
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sso/\(cleanTeam)/saml/start",
            method: "POST",
            bodyObject: ["redirect_uri": redirectURI]
        )
        guard status == 200 else {
            throw XCastSyncClientError.invalidOIDCResponse(errorMessage(from: data) ?? "SAML start failed")
        }
        let obj = try parseJSONObject(data)
        let (authURL, state, queryMap) = try validateSSOAuthURL(obj, label: "SAML")
        guard queryMap["RelayState"] == state,
              let samlRequest = queryMap["SAMLRequest"], !samlRequest.isEmpty else {
            throw XCastSyncClientError.invalidOIDCResponse("SAML start parameters missing AuthnRequest or RelayState")
        }
        return MobileOIDCStartResult(authorizationURL: authURL, state: state)
    }

    public func completeSAMLLogin(teamID: String, callbackURL: URL, expectedState: String) async throws {
        try await completeSSOCallback(
            endpointSuffix: "saml/exchange",
            teamID: teamID,
            callbackURL: callbackURL,
            expectedState: expectedState,
            label: "SAML"
        )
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
           let key = try loadOrRecoverKey(scope: scope, expectedKeyID: keyID, accountID: accountID, verifier: verifier) {
            verified = (try? key.verify(account: accountID, verifier: verifier)) != nil
        } else {
            verified = false
        }
        return MobileEncryptionStatus(enabled: enc.key_id != nil, keyID: enc.key_id, keyVerified: verified)
    }

    public func setExtendedCollectionEnabled(_ collection: String, enabled: Bool) throws {
        guard Self.extendedSyncCollections.contains(collection) else {
            throw XCastSyncClientError.invalidPayload("Unsupported extended collection: \(collection)")
        }
        var config = try loadConfig()
        if enabled {
            config.enabledExtendedCollections.insert(collection)
        } else {
            config.enabledExtendedCollections.remove(collection)
        }
        try saveConfig(config)
    }

    public func rotateRecoveryKey() async throws -> MobileRotationResult {
        let (base, token) = try requireSession()
        _ = try await refreshAndEnforcePolicy(base: base, token: token)
        let accountID = try await fetchAccountID(base: base, token: token)
        let enc = try await fetchEncryptionConfig(base: base, token: token)
        var config = try loadConfig()

        guard let oldKeyID = enc.key_id, let oldVerifier = enc.verifier else {
            throw XCastSyncClientError.encryptionRequired
        }
        if let pinned = config.pinnedKeyID, pinned != oldKeyID {
            throw XCastSyncClientError.encryptionKeyMismatch
        }
        let scope = "\(base.absoluteString)\n\(accountID)"
        guard let oldKey = try loadOrRecoverKey(
            scope: scope,
            expectedKeyID: oldKeyID,
            accountID: accountID,
            verifier: oldVerifier
        ) else {
            throw XCastSyncClientError.recoveryKeyMissing
        }
        try oldKey.verify(account: accountID, verifier: oldVerifier)

        let newKey = try XCastSyncKey.generate()
        try saveKey(newKey, scope: scope, pending: true)

        var snapshot: [EnableEncryptionSnapshotItemDTO] = []
        for collection in Self.allServerCollections {
            var cursor: Int64 = 0
            while true {
                let (data, status) = try await requestJSON(
                    base: base,
                    path: "/v1/sync/\(collection)?after=\(cursor)",
                    method: "GET",
                    token: token
                )
                guard status == 200 else {
                    throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Rotation pull failed")
                }
                let page = try JSONDecoder().decode(ChangesDTO.self, from: data)
                for item in page.items {
                    guard item.revision > cursor else {
                        throw XCastSyncClientError.invalidPayload("Invalid sync revision sequence")
                    }
                    guard let envelope = item.payload else {
                        throw XCastSyncClientError.invalidPayload("Missing encrypted payload")
                    }
                    let plainData = try oldKey.open(
                        account: accountID,
                        collection: collection,
                        itemID: item.item_id,
                        deleted: item.deleted,
                        envelope: envelope
                    )
                    let wrapper = try parseJSONObject(plainData)
                    guard let localID = wrapper["id"] as? String, !localID.isEmpty else {
                        throw XCastSyncClientError.invalidPayload("Encrypted identity missing")
                    }
                    guard try oldKey.remoteID(account: accountID, collection: collection, localID: localID) == item.item_id else {
                        throw XCastSyncClientError.invalidPayload("Encrypted identity mismatch")
                    }
                    let newRemoteID = try newKey.remoteID(account: accountID, collection: collection, localID: localID)
                    let newEnvelope = try newKey.seal(
                        account: accountID,
                        collection: collection,
                        itemID: newRemoteID,
                        deleted: item.deleted,
                        plaintext: plainData
                    )
                    cursor = item.revision
                    snapshot.append(EnableEncryptionSnapshotItemDTO(
                        collection: collection,
                        item_id: item.item_id,
                        expected_revision: item.revision,
                        encrypted_id: newRemoteID,
                        payload: newEnvelope,
                        deleted: item.deleted
                    ))
                }
                if page.items.count < 500 {
                    break
                }
            }
        }

        let newVerifier = try newKey.makeVerifier(account: accountID)
        let reqDTO = RotateEncryptionRequestDTO(
            old_key_id: oldKeyID,
            new_key_id: newKey.keyID,
            verifier: newVerifier,
            items: snapshot
        )
        let encoded = try JSONEncoder().encode(reqDTO)
        guard encoded.count <= Self.maxRotationPayloadBytes else {
            throw XCastSyncClientError.invalidPayload("Rotation snapshot exceeds 64 MiB limit")
        }
        let (respData, respStatus) = try await sendRequest(
            base: base,
            path: "/v1/sync-encryption/rotate",
            method: "POST",
            token: token,
            bodyData: encoded
        )
        guard respStatus == 204 || respStatus == 200 else {
            throw XCastSyncClientError.serverError(respStatus, errorMessage(from: respData) ?? "Key rotation failed")
        }

        try saveKey(newKey, scope: scope, pending: false)
        try? secrets.deleteSecret(account: keyAccount(scope: scope, pending: true))
        config.pinnedKeyID = newKey.keyID
        config.accountID = accountID
        config.cursors = [:]
        config.syncedRevisions = [:]
        config.syncedHashes = [:]
        try saveConfig(config)
        return MobileRotationResult(
            newKeyID: newKey.keyID,
            recoveryKey: newKey.exportBase64(),
            reencryptedCount: snapshot.count
        )
    }

    public func wipeCloudSync() async throws {
        let (base, token) = try requireSession()
        let accountID = try await fetchAccountID(base: base, token: token)
        let scope = "\(base.absoluteString)\n\(accountID)"
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sync",
            method: "DELETE",
            token: token
        )
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Cloud wipe failed")
        }
        try? secrets.deleteSecret(account: keyAccount(scope: scope, pending: false))
        try? secrets.deleteSecret(account: keyAccount(scope: scope, pending: true))
        var config = try loadConfig()
        config.pinnedKeyID = nil
        config.cursors = [:]
        config.syncedRevisions = [:]
        config.syncedHashes = [:]
        config.syncEnabled = false
        try saveConfig(config)
    }

    public func listSessions() async throws -> [MobileSessionInfo] {
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sessions",
            method: "GET",
            token: token
        )
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to list device sessions")
        }
        return try JSONDecoder().decode([MobileSessionInfo].self, from: data)
    }

    public func renameCurrentSession(_ deviceName: String) async throws {
        let clean = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty, clean.count <= 100 else {
            throw XCastSyncClientError.invalidPayload("Device name must be 1..=100 characters")
        }
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sessions/current",
            method: "PATCH",
            token: token,
            bodyObject: ["device_name": clean]
        )
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to rename session")
        }
    }

    public func revokeSession(id: String) async throws {
        let cleanID = try normalizedUUID(id, label: "Session ID")
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sessions/\(cleanID)",
            method: "DELETE",
            token: token
        )
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to revoke session")
        }
    }

    public func revokeOtherSessions() async throws {
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/sessions/others",
            method: "DELETE",
            token: token
        )
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to revoke other sessions")
        }
    }

    // MARK: - TOTP 2FA Management

    /// Starts TOTP 2FA enrollment (or rotates an existing secret when `currentCode` is supplied).
    /// Returned secret, `otpauth://` URI, and one-time recovery codes remain strictly in memory.
    public func setupTOTP(currentCode: String? = nil) async throws -> MobileTOTPSetupInfo {
        let (base, token) = try requireSession()
        let body: [String: Any]?
        if let clean = currentCode?.trimmingCharacters(in: .whitespacesAndNewlines), !clean.isEmpty {
            body = ["current_code": clean]
        } else {
            body = nil
        }
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/account/2fa/setup",
            method: "POST",
            token: token,
            bodyObject: body
        )
        if status == 401 {
            throw XCastSyncClientError.invalidCredentials(errorMessage(from: data) ?? "Current 2FA code required or invalid")
        }
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "2FA setup blocked by organization policy")
        }
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to start 2FA setup")
        }
        let obj = try parseJSONObject(data)
        guard let secret = obj["secret"] as? String, !secret.isEmpty,
              let otpauthURL = obj["otpauth_url"] as? String, otpauthURL.hasPrefix("otpauth://totp/"),
              let recoveryCodes = obj["recovery_codes"] as? [String],
              !recoveryCodes.isEmpty,
              recoveryCodes.allSatisfy({ !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) else {
            throw XCastSyncClientError.invalidPayload("Invalid 2FA setup payload from server")
        }
        return MobileTOTPSetupInfo(secret: secret, otpauthURL: otpauthURL, recoveryCodes: recoveryCodes)
    }

    /// Confirms pending TOTP 2FA enrollment using a 6-digit authenticator code.
    @discardableResult
    public func confirmTOTP(code: String) async throws -> Bool {
        let clean = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else {
            throw XCastSyncClientError.invalidPayload("2FA confirmation code is required")
        }
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/account/2fa/confirm",
            method: "POST",
            token: token,
            bodyObject: ["code": clean]
        )
        if status == 401 {
            throw XCastSyncClientError.invalidCredentials(errorMessage(from: data) ?? "Invalid 2FA code")
        }
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "2FA confirmation blocked by organization policy")
        }
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to confirm 2FA")
        }
        let obj = try parseJSONObject(data)
        guard (obj["enabled"] as? Bool) == true else {
            throw XCastSyncClientError.invalidPayload("Server did not confirm 2FA activation")
        }
        return true
    }

    /// Disables TOTP 2FA on the signed-in account.
    /// Matches server `DELETE /v1/account/2fa` (`TotpCodeBody { code }`), which validates either a
    /// current TOTP code or a one-time recovery code against the authenticated bearer session.
    /// `password` is optional for API ergonomics and is not transmitted by the server contract.
    public func disableTOTP(password: String? = nil, code: String) async throws {
        _ = password
        let clean = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else {
            throw XCastSyncClientError.invalidPayload("2FA or recovery code is required to disable 2FA")
        }
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/account/2fa",
            method: "DELETE",
            token: token,
            bodyObject: ["code": clean]
        )
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "Organization policy requires 2FA")
        }
        if status == 401 {
            throw XCastSyncClientError.invalidCredentials(errorMessage(from: data) ?? "Invalid 2FA or recovery code")
        }
        guard status == 204 || status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to disable 2FA")
        }
    }

    // MARK: - Team Sharing & Invitations

    public func listTeams() async throws -> [MobileTeamSummary] {
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/teams",
            method: "GET",
            token: token
        )
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to list teams")
        }
        let decoded = try JSONDecoder().decode([MobileTeamSummary].self, from: data)
        return try decoded.map { team in
            let cleanID = try normalizedUUID(team.id, label: "Team ID")
            return MobileTeamSummary(id: cleanID, name: team.name, role: team.role)
        }
    }

    public func listTeamSharedItems(teamID: String) async throws -> [MobileTeamSharedItem] {
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        let (base, token) = try requireSession()
        var (data, status) = try await requestJSON(
            base: base,
            path: "/v2/teams/\(cleanTeam)/shared",
            method: "GET",
            token: token
        )
        if status == 404 {
            (data, status) = try await requestJSON(
                base: base,
                path: "/v1/teams/\(cleanTeam)/shared",
                method: "GET",
                token: token
            )
        }
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "Team access denied")
        }
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to list team shared items")
        }
        guard let rows = try JSONSerialization.jsonObject(with: data) as? [[String: Any]] else {
            throw XCastSyncClientError.invalidPayload("Expected JSON array of shared items")
        }
        var seenIDs = Set<String>()
        var result: [MobileTeamSharedItem] = []
        result.reserveCapacity(rows.count)
        for row in rows {
            guard let rawID = row["id"] as? String,
                  let rawPublisherID = row["publisher_id"] as? String else {
                throw XCastSyncClientError.invalidPayload("Shared item missing id or publisher_id")
            }
            let rowID = try normalizedUUID(rawID, label: "Shared item ID")
            let publisherID = try normalizedUUID(rawPublisherID, label: "Publisher ID")
            guard seenIDs.insert(rowID).inserted else {
                throw XCastSyncClientError.invalidPayload("Duplicate shared item ID in team catalog")
            }
            let (entry, snippetKeyword) = try decodeTeamSharedPayload(row: row, expectedID: rowID)
            result.append(
                MobileTeamSharedItem(
                    id: rowID,
                    teamID: cleanTeam,
                    publisherID: publisherID,
                    entry: entry,
                    snippetKeyword: snippetKeyword
                )
            )
        }
        return result
    }

    public func listTeamInvitations(teamID: String) async throws -> [MobileTeamInvitation] {
        let cleanTeam = try normalizedUUID(teamID, label: "Team ID")
        let (base, token) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/teams/\(cleanTeam)/invitations",
            method: "GET",
            token: token
        )
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(errorMessage(from: data) ?? "Team admin required to view invitations")
        }
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to list team invitations")
        }
        return try JSONDecoder().decode([MobileTeamInvitation].self, from: data)
    }

    public func acceptTeamInvitation(token inviteToken: String) async throws -> MobileAcceptedInvitation {
        let clean = inviteToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let isHex = clean.count == 64 && clean.utf8.allSatisfy { b in
            (b >= 48 && b <= 57) || (b >= 65 && b <= 70) || (b >= 97 && b <= 102)
        }
        guard isHex else {
            throw XCastSyncClientError.invalidPayload("Invitation token must be 64 hexadecimal characters")
        }
        let (base, sessionToken) = try requireSession()
        let (data, status) = try await requestJSON(
            base: base,
            path: "/v1/invitations/accept",
            method: "POST",
            token: sessionToken,
            bodyObject: ["token": clean]
        )
        if status == 403 {
            throw XCastSyncClientError.enterprisePolicyBlocked(
                errorMessage(from: data) ?? "Invitation email does not match signed-in account"
            )
        }
        guard status == 200 else {
            throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Failed to accept team invitation")
        }
        let decoded = try JSONDecoder().decode(MobileAcceptedInvitation.self, from: data)
        let cleanTeam = try normalizedUUID(decoded.teamID, label: "Team ID")
        return MobileAcceptedInvitation(teamID: cleanTeam, role: decoded.role)
    }

    /// Imports a validated shared Quicklink, Snippet, or Note into the local account-free `XCastMobileStore`.
    public func importTeamSharedItem(_ item: MobileTeamSharedItem) throws -> XCastEntry {
        try store.importSharedEntry(item.entry, snippetKeyword: item.snippetKeyword)
    }

    public func syncNow() async throws -> MobileSyncReport {
        let (base, token) = try requireSession()
        let allowedPolicyCats = try await refreshAndEnforcePolicy(base: base, token: token)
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
              let key = try loadOrRecoverKey(
                scope: scope,
                expectedKeyID: expectedKeyID,
                accountID: accountID,
                verifier: verifier
              ),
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

        // Apply decoded changes while keeping dirty local edits pending against stale echoes/tombstones.
        let localEntriesByID = Dictionary(
            (try store.loadState().entries).map { ($0.id, $0) },
            uniquingKeysWith: { first, _ in first }
        )
        for item in decodedPerCollection {
            for rec in item.entries {
                let trackingKey = "\(item.collection)/\(rec.localID)"
                let prevHash = config.syncedHashes[trackingKey]
                let localEntry = localEntriesByID[rec.localID]
                let localHash = try localEntry.map { try entryContentHash($0) }
                let localDirty = localEntry != nil && localHash != prevHash

                if let remoteEntry = rec.entry {
                    let remoteHash = try entryContentHash(remoteEntry)
                    if localDirty && (remoteHash == prevHash || prevHash == nil) {
                        config.syncedRevisions[trackingKey] = rec.revision
                    } else {
                        try store.upsertEntry(remoteEntry)
                        config.syncedHashes[trackingKey] = remoteHash
                        config.syncedRevisions[trackingKey] = rec.revision
                        downloadedCount += 1
                    }
                } else if localDirty {
                    config.syncedRevisions[trackingKey] = rec.revision
                } else {
                    try store.deleteEntry(id: rec.localID)
                    config.syncedHashes.removeValue(forKey: trackingKey)
                    config.syncedRevisions.removeValue(forKey: trackingKey)
                    downloadedCount += 1
                }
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

        // Sync opt-in extended collections when enabled and permitted by enterprise policy.
        for extCol in Self.extendedSyncCollections where config.enabledExtendedCollections.contains(extCol) {
            if let allowedPolicyCats, !allowedPolicyCats.isEmpty, !allowedPolicyCats.contains(extCol) {
                throw XCastSyncClientError.enterprisePolicyBlocked(
                    "Sync category '\(extCol)' is disabled by organization policy."
                )
            }
            let (dl, ul) = try await syncExtendedCollection(
                collection: extCol,
                base: base,
                token: token,
                accountID: accountID,
                key: key,
                config: &config
            )
            downloadedCount += dl
            uploadedCount += ul
            appliedCollections.append(extCol)
        }

        _ = try? store.refreshWidgetSnapshot(maxItems: 8)
        try saveConfig(config)
        return MobileSyncReport(downloaded: downloadedCount, uploaded: uploadedCount, collections: appliedCollections)
    }

    // MARK: - Private helpers

    private func finalizeLogin(base: URL, token: String, teamID: String?) async throws {
        do {
            _ = try await refreshAndEnforcePolicy(base: base, token: token)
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

    @discardableResult
    private func refreshAndEnforcePolicy(base: URL, token: String) async throws -> Set<String>? {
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
            return env.policy?.allowed_sync_categories.map(Set.init)
        } else {
            try? FileManager.default.removeItem(at: policyURL)
            return nil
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

    private func saveKey(_ key: XCastSyncKey, scope: String, pending: Bool = false) throws {
        try secrets.saveSecret(Data(key.exportBase64().utf8), account: keyAccount(scope: scope, pending: pending))
    }

    private func loadKey(scope: String, pending: Bool = false) throws -> XCastSyncKey? {
        guard let data = try secrets.loadSecret(account: keyAccount(scope: scope, pending: pending)),
              let text = String(data: data, encoding: .utf8) else {
            return nil
        }
        return try XCastSyncKey.parse(base64Encoded: text)
    }

    private func loadOrRecoverKey(
        scope: String,
        expectedKeyID: String,
        accountID: String,
        verifier: XCastSyncEnvelope
    ) throws -> XCastSyncKey? {
        if let key = try loadKey(scope: scope, pending: false), key.keyID == expectedKeyID {
            return key
        }
        if let pendingKey = try loadKey(scope: scope, pending: true), pendingKey.keyID == expectedKeyID {
            try pendingKey.verify(account: accountID, verifier: verifier)
            try saveKey(pendingKey, scope: scope, pending: false)
            try? secrets.deleteSecret(account: keyAccount(scope: scope, pending: true))
            return pendingKey
        }
        return try loadKey(scope: scope, pending: false)
    }

    private func keyAccount(scope: String, pending: Bool = false) -> String {
        let digest = Data(SHA256.hash(data: Data(scope.utf8))).map { String(format: "%02x", $0) }.joined()
        return pending ? "private-sync-key-pending:\(digest)" : "private-sync-key:\(digest)"
    }

    private func syncExtendedCollection(
        collection: String,
        base: URL,
        token: String,
        accountID: String,
        key: XCastSyncKey,
        config: inout MobileCloudSyncConfig
    ) async throws -> (Int, Int) {
        var cursor = config.cursors[collection] ?? 0
        var downloaded = 0
        var uploaded = 0

        var pulled: [(localID: String, payload: [String: Any]?, rev: Int64)] = []
        while true {
            let (data, status) = try await requestJSON(
                base: base,
                path: "/v1/sync/\(collection)?after=\(cursor)",
                method: "GET",
                token: token
            )
            guard status == 200 else {
                throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Extended sync pull failed")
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
                guard try key.remoteID(account: accountID, collection: collection, localID: localID) == item.item_id else {
                    throw XCastSyncClientError.invalidPayload("Encrypted identity mismatch")
                }
                if item.deleted {
                    pulled.append((localID, nil, item.revision))
                } else {
                    guard let obj = wrapper["payload"] as? [String: Any] else {
                        throw XCastSyncClientError.invalidPayload("Missing extended document payload")
                    }
                    pulled.append((localID, obj, item.revision))
                }
                cursor = item.revision
            }
            if page.items.count < 500 {
                break
            }
        }

        for rec in pulled {
            let trackKey = "\(collection)/\(rec.localID)"
            if let obj = rec.payload {
                if let hash = try applyExtendedRemote(collection: collection, localID: rec.localID, payload: obj) {
                    config.syncedHashes[trackKey] = hash
                    config.syncedRevisions[trackKey] = rec.rev
                    downloaded += 1
                }
            } else {
                try deleteExtendedLocal(collection: collection, localID: rec.localID)
                config.syncedHashes.removeValue(forKey: trackKey)
                config.syncedRevisions.removeValue(forKey: trackKey)
                downloaded += 1
            }
        }
        config.cursors[collection] = cursor

        let localWire = try collectExtendedLocalWireItems(collection: collection)
        for (localID, wireObj, hash) in localWire {
            let trackKey = "\(collection)/\(localID)"
            if config.syncedHashes[trackKey] == hash {
                continue
            }
            let expectedRev = config.syncedRevisions[trackKey]
            let remoteID = try key.remoteID(account: accountID, collection: collection, localID: localID)
            let plainData = try JSONSerialization.data(withJSONObject: ["id": localID, "payload": wireObj])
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
                throw XCastSyncClientError.serverError(status, errorMessage(from: data) ?? "Extended sync upload failed")
            }
            let ack = try JSONDecoder().decode(RemoteItemDTO.self, from: data)
            config.syncedHashes[trackKey] = hash
            config.syncedRevisions[trackKey] = ack.revision
            uploaded += 1
        }
        return (downloaded, uploaded)
    }

    private func applyExtendedRemote(collection: String, localID: String, payload: [String: Any]) throws -> String? {
        switch collection {
        case "ai_commands":
            guard let title = payload["title"] as? String,
                  let prompt = payload["prompt"] as? String else {
                return nil
            }
            let model = payload["model_override"] as? String
            let updated = (payload["updated_at_unix"] as? NSNumber)?.int64Value ?? Int64(Date().timeIntervalSince1970)
            let cmd = MobileAICommandSummary(id: localID, title: title, prompt: prompt, model: model, updatedAtUnix: updated)
            try store.upsertAICommand(cmd)
            return try canonicalJSONHash(["id": localID, "title": title, "prompt": prompt, "model_override": model as Any])
        case "ai_agents":
            guard let name = payload["name"] as? String else { return nil }
            let desc = (payload["description"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                ?? (payload["instructions"] as? String ?? "")
            let agent = MobileAIAgentSummary(id: localID, name: name, description: desc)
            try store.upsertAIAgent(agent)
            return try canonicalJSONHash(["id": localID, "name": name, "description": desc])
        case "ai_projects":
            guard let name = payload["name"] as? String else { return nil }
            let instructions = payload["instructions"] as? String ?? ""
            let proj = MobileAIProjectSummary(id: localID, name: name, instructions: instructions)
            try store.upsertAIProject(proj)
            return try canonicalJSONHash(["id": localID, "name": name, "instructions": instructions])
        case "mcp_configs":
            let transport = (payload["transport"] as? String)?.lowercased() ?? ""
            if transport == "stdio" {
                // Desktop stdio MCP servers do not run on iOS; skip gracefully without failing sync.
                return nil
            }
            let name = (payload["name"] as? String) ?? localID
            guard let rawURL = payload["url"] as? String,
                  let mcp = try? store.validateRemoteMCP(
                      transport: transport.isEmpty ? "streamable_http" : transport,
                      name: name,
                      urlString: rawURL,
                      description: payload["description"] as? String ?? ""
                  ) else {
                return nil
            }
            try store.upsertRemoteMCP(mcp)
            return try canonicalJSONHash(["name": mcp.name, "transport": "streamable_http", "url": mcp.url, "description": mcp.description])
        default:
            return nil
        }
    }

    private func deleteExtendedLocal(collection: String, localID: String) throws {
        switch collection {
        case "ai_commands": try store.deleteAICommand(id: localID)
        case "ai_agents": try store.deleteAIAgent(id: localID)
        case "ai_projects": try store.deleteAIProject(id: localID)
        case "mcp_configs": try store.deleteRemoteMCP(name: localID)
        default: break
        }
    }

    private func collectExtendedLocalWireItems(collection: String) throws -> [(String, [String: Any], String)] {
        let state = try store.loadState()
        switch collection {
        case "ai_commands":
            return try state.aiCommands.map { cmd in
                var wire: [String: Any] = [
                    "id": cmd.id,
                    "title": cmd.title,
                    "subtitle": "",
                    "prompt": cmd.prompt,
                    "builtin": false,
                    "updated_at_unix": cmd.updatedAtUnix,
                ]
                if let m = cmd.model { wire["model_override"] = m }
                let hash = try canonicalJSONHash(["id": cmd.id, "title": cmd.title, "prompt": cmd.prompt, "model_override": cmd.model as Any])
                return (cmd.id, wire, hash)
            }
        case "ai_agents":
            return try state.aiAgents.map { agent in
                let wire: [String: Any] = [
                    "id": agent.id,
                    "name": agent.name,
                    "description": agent.description,
                    "instructions": agent.description,
                    "builtin": false,
                ]
                let hash = try canonicalJSONHash(["id": agent.id, "name": agent.name, "description": agent.description])
                return (agent.id, wire, hash)
            }
        case "ai_projects":
            return try state.aiProjects.map { proj in
                let wire: [String: Any] = [
                    "id": proj.id,
                    "name": proj.name,
                    "description": "",
                    "instructions": proj.instructions,
                ]
                let hash = try canonicalJSONHash(["id": proj.id, "name": proj.name, "instructions": proj.instructions])
                return (proj.id, wire, hash)
            }
        case "mcp_configs":
            return try state.remoteMCPs.compactMap { mcp in
                guard mcp.url.hasPrefix("https://") else { return nil }
                // Omit any client headers/credentials matching Rust `sanitize_mcp_server_for_sync`.
                let wire: [String: Any] = [
                    "name": mcp.name,
                    "transport": "streamable_http",
                    "url": mcp.url,
                    "headers": [String: String](),
                    "description": mcp.description,
                ]
                let hash = try canonicalJSONHash(["name": mcp.name, "transport": "streamable_http", "url": mcp.url, "description": mcp.description])
                return (mcp.name, wire, hash)
            }
        default:
            return []
        }
    }

    private func canonicalJSONHash(_ object: [String: Any]) throws -> String {
        let filtered = object.filter { !($0.value is NSNull) }
        let data = try JSONSerialization.data(withJSONObject: filtered, options: [.sortedKeys])
        return Data(SHA256.hash(data: data)).map { String(format: "%02x", $0) }.joined()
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

    private func decodeTeamSharedPayload(
        row: [String: Any],
        expectedID: String
    ) throws -> (XCastEntry, String?) {
        let entryObj: [String: Any]
        var snippetKeyword: String?
        if let doc = row["document"] as? [String: Any] {
            if doc["version"] != nil || doc["entry"] != nil || doc["metadata"] != nil {
                guard let version = doc["version"] as? Int, version == 2,
                      let inner = doc["entry"] as? [String: Any] else {
                    throw XCastSyncClientError.invalidPayload("Unsupported shared content document version")
                }
                entryObj = inner
                if let meta = doc["metadata"] as? [String: Any],
                   let kw = meta["snippet_keyword"] as? String,
                   !kw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    snippetKeyword = kw
                }
            } else {
                entryObj = doc
            }
        } else if let legacyEntry = row["entry"] as? [String: Any] {
            entryObj = legacyEntry
        } else {
            throw XCastSyncClientError.invalidPayload("Shared item missing document or entry payload")
        }

        guard let rawEntryID = entryObj["id"] as? String,
              let kindRaw = entryObj["kind"] as? String,
              let kind = XCastEntryKind(rawValue: kindRaw),
              let title = entryObj["title"] as? String,
              let target = entryObj["target"] as? String else {
            throw XCastSyncClientError.invalidPayload("Invalid shared item entry fields")
        }
        let cleanEntryID = try normalizedUUID(rawEntryID, label: "Shared entry ID")
        guard cleanEntryID == expectedID else {
            throw XCastSyncClientError.invalidPayload("Shared item identity mismatch")
        }
        let subtitle = (entryObj["subtitle"] as? String) ?? ""
        let entry = XCastEntry(
            id: cleanEntryID,
            kind: kind,
            title: title,
            subtitle: subtitle,
            target: target
        )
        do {
            try XCastMobileStore.validateSharedImportEntry(entry)
        } catch {
            throw XCastSyncClientError.invalidPayload(error.localizedDescription)
        }
        return (entry, snippetKeyword)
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
