import Foundation
#if canImport(Darwin)
import Darwin
#endif

public enum XCastMobileConstants {
    public static let minIOSVersion = "18.0"
    public static let appGroupID = "group.com.xcast.shared"
    public static let handoffScheme = "xcast"
    public static let maxNoteBodyBytes = 1024 * 1024
    public static let maxAIConversations = 50
    public static let maxMessagesPerAIConversation = 100
    public static let maxAIMessageBytes = 65_536
    public static let maxAIConversationsFileBytes = 8 * 1024 * 1024
}

public struct MobileCapabilityReport: Sendable, Codable, Equatable {
    public let minIOSVersion: String
    public let localAccountFree: Bool
    public let supportsE2EESync: Bool
    public let supportsRemoteHTTPSMCP: Bool
    public let supportsStdioMCP: Bool
    public let supportsDesktopAIExtensions: Bool

    public init(
        minIOSVersion: String = XCastMobileConstants.minIOSVersion,
        localAccountFree: Bool = true,
        supportsE2EESync: Bool = true,
        supportsRemoteHTTPSMCP: Bool = true,
        supportsStdioMCP: Bool = false,
        supportsDesktopAIExtensions: Bool = false
    ) {
        self.minIOSVersion = minIOSVersion
        self.localAccountFree = localAccountFree
        self.supportsE2EESync = supportsE2EESync
        self.supportsRemoteHTTPSMCP = supportsRemoteHTTPSMCP
        self.supportsStdioMCP = supportsStdioMCP
        self.supportsDesktopAIExtensions = supportsDesktopAIExtensions
    }
}

public enum XCastEntryKind: String, Sendable, Codable, Equatable, CaseIterable {
    case application
    case quicklink
    case snippet
    case note
    case command
    case `extension`
    case calculator
    case file
    case scriptCommand = "script_command"
}

public struct XCastEntry: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var kind: XCastEntryKind
    public var title: String
    public var subtitle: String
    public var target: String
    public var updatedAtUnix: Int64

    public init(
        id: String,
        kind: XCastEntryKind,
        title: String,
        subtitle: String = "",
        target: String,
        updatedAtUnix: Int64 = Int64(Date().timeIntervalSince1970)
    ) {
        self.id = id
        self.kind = kind
        self.title = title
        self.subtitle = subtitle
        self.target = target
        self.updatedAtUnix = updatedAtUnix
    }
}

public enum MobileHomeSectionKind: String, Sendable, Codable, Equatable, CaseIterable {
    case pinned
    case notes
    case snippets
    case quicklinks
    case aiChats = "ai_chats"
    case aiAgents = "ai_agents"
    case aiProjects = "ai_projects"
    case remoteMCP = "remote_mcp"
}

public struct MobileHomeConfig: Sendable, Codable, Equatable {
    public var sections: [MobileHomeSectionKind]
    public var pinnedIDs: [String]
    public var ipadSplitView: Bool
    public var hardwareKeyboardHints: Bool

    public init(
        sections: [MobileHomeSectionKind] = MobileHomeSectionKind.allCases,
        pinnedIDs: [String] = [],
        ipadSplitView: Bool = true,
        hardwareKeyboardHints: Bool = true
    ) {
        self.sections = sections
        self.pinnedIDs = pinnedIDs
        self.ipadSplitView = ipadSplitView
        self.hardwareKeyboardHints = hardwareKeyboardHints
    }
}

public struct MobileRemoteMcpConfig: Sendable, Codable, Equatable, Identifiable {
    public var id: String { name }
    public var name: String
    public var url: String
    public var description: String

    public init(name: String, url: String, description: String = "") {
        self.name = name
        self.url = url
        self.description = description
    }
}

public struct MobileAIChatSummary: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var preview: String
    public var updatedAtUnix: Int64

    public init(id: String, title: String, preview: String, updatedAtUnix: Int64) {
        self.id = id
        self.title = title
        self.preview = preview
        self.updatedAtUnix = updatedAtUnix
    }
}

public struct MobileAIAgentSummary: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var name: String
    public var description: String

    public init(id: String, name: String, description: String) {
        self.id = id
        self.name = name
        self.description = description
    }
}

public struct MobileAIProjectSummary: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var name: String
    public var instructions: String

    public init(id: String, name: String, instructions: String) {
        self.id = id
        self.name = name
        self.instructions = instructions
    }
}

public struct MobileAICommandSummary: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var prompt: String
    public var model: String?
    public var updatedAtUnix: Int64

    public init(
        id: String,
        title: String,
        prompt: String,
        model: String? = nil,
        updatedAtUnix: Int64 = Int64(Date().timeIntervalSince1970)
    ) {
        self.id = id
        self.title = title
        self.prompt = prompt
        self.model = model
        self.updatedAtUnix = updatedAtUnix
    }

    public static let builtInPresets: [MobileAICommandSummary] = [
        MobileAICommandSummary(
            id: "builtin:summarize",
            title: "Summarize",
            prompt: "Summarize the following concisely:\n\n{selection}",
            updatedAtUnix: 0
        ),
        MobileAICommandSummary(
            id: "builtin:fix-grammar",
            title: "Fix Spelling & Grammar",
            prompt: "Fix spelling and grammar while preserving meaning and tone:\n\n{selection}",
            updatedAtUnix: 0
        ),
        MobileAICommandSummary(
            id: "builtin:improve-writing",
            title: "Improve Writing",
            prompt: "Rewrite the following for clarity and conciseness:\n\n{selection}",
            updatedAtUnix: 0
        ),
        MobileAICommandSummary(
            id: "builtin:explain-simply",
            title: "Explain Simply",
            prompt: "Explain this clearly in plain language:\n\n{selection}",
            updatedAtUnix: 0
        ),
        MobileAICommandSummary(
            id: "builtin:draft-reply",
            title: "Draft Reply",
            prompt: "Draft a clear, thoughtful reply to:\n\n{selection}",
            updatedAtUnix: 0
        ),
        MobileAICommandSummary(
            id: "builtin:extract-actions",
            title: "Extract Action Items",
            prompt: "Extract concrete action items and key takeaways from:\n\n{selection}",
            updatedAtUnix: 0
        ),
    ]

    public func renderPrompt(input: String) -> String {
        let cleanInput = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if prompt.contains("{selection}") || prompt.contains("{input}") {
            return prompt
                .replacingOccurrences(of: "{selection}", with: cleanInput)
                .replacingOccurrences(of: "{input}", with: cleanInput)
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard !cleanInput.isEmpty else {
            return prompt
        }
        return "\(prompt.trimmingCharacters(in: .whitespacesAndNewlines))\n\n\(cleanInput)"
    }
}

public struct MobileSessionInfo: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var deviceName: String
    public var createdAt: String
    public var lastUsedAt: String?
    public var expiresAt: String
    public var revokedAt: String?
    public var current: Bool

    enum CodingKeys: String, CodingKey {
        case id
        case deviceName = "device_name"
        case createdAt = "created_at"
        case lastUsedAt = "last_used_at"
        case expiresAt = "expires_at"
        case revokedAt = "revoked_at"
        case current
    }

    public init(
        id: String,
        deviceName: String,
        createdAt: String,
        lastUsedAt: String? = nil,
        expiresAt: String,
        revokedAt: String? = nil,
        current: Bool
    ) {
        self.id = id
        self.deviceName = deviceName
        self.createdAt = createdAt
        self.lastUsedAt = lastUsedAt
        self.expiresAt = expiresAt
        self.revokedAt = revokedAt
        self.current = current
    }
}

public struct MobileRotationResult: Sendable, Equatable {
    public let newKeyID: String
    public let recoveryKey: String
    public let reencryptedCount: Int

    public init(newKeyID: String, recoveryKey: String, reencryptedCount: Int) {
        self.newKeyID = newKeyID
        self.recoveryKey = recoveryKey
        self.reencryptedCount = reencryptedCount
    }
}

/// In-memory-only TOTP enrollment payload returned by `POST /v1/account/2fa/setup`.
/// Intentionally not `Encodable` so secrets and one-time recovery codes are never persisted to disk.
public struct MobileTOTPSetupInfo: Sendable, Equatable {
    public let secret: String
    public let otpauthURL: String
    public let recoveryCodes: [String]

    public init(secret: String, otpauthURL: String, recoveryCodes: [String]) {
        self.secret = secret
        self.otpauthURL = otpauthURL
        self.recoveryCodes = recoveryCodes
    }
}

public struct MobileTeamSummary: Sendable, Codable, Equatable, Identifiable {
    public let id: String
    public let name: String
    public let role: String

    public init(id: String, name: String, role: String) {
        self.id = id
        self.name = name
        self.role = role
    }
}

public struct MobileTeamInvitation: Sendable, Codable, Equatable, Identifiable {
    public let id: String
    public let teamID: String
    public let email: String
    public let role: String
    public let expiresAt: String
    public let createdAt: String

    enum CodingKeys: String, CodingKey {
        case id
        case teamID = "team_id"
        case email
        case role
        case expiresAt = "expires_at"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        teamID: String,
        email: String,
        role: String,
        expiresAt: String,
        createdAt: String
    ) {
        self.id = id
        self.teamID = teamID
        self.email = email
        self.role = role
        self.expiresAt = expiresAt
        self.createdAt = createdAt
    }
}

public struct MobileAcceptedInvitation: Sendable, Codable, Equatable {
    public let teamID: String
    public let role: String

    enum CodingKeys: String, CodingKey {
        case teamID = "team_id"
        case role
    }

    public init(teamID: String, role: String) {
        self.teamID = teamID
        self.role = role
    }
}

public struct MobileTeamSharedItem: Sendable, Codable, Equatable, Identifiable {
    public let id: String
    public let teamID: String
    public let publisherID: String
    public let entry: XCastEntry
    public let snippetKeyword: String?

    public init(
        id: String,
        teamID: String,
        publisherID: String,
        entry: XCastEntry,
        snippetKeyword: String? = nil
    ) {
        self.id = id
        self.teamID = teamID
        self.publisherID = publisherID
        self.entry = entry
        self.snippetKeyword = snippetKeyword
    }
}

public enum MobileAIChatRole: String, Sendable, Codable, Equatable, CaseIterable {
    case system
    case user
    case assistant
}

public struct MobileAIMessage: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var role: MobileAIChatRole
    public var content: String
    public var createdAtUnix: Int64

    public init(
        id: String = UUID().uuidString.lowercased(),
        role: MobileAIChatRole,
        content: String,
        createdAtUnix: Int64 = Int64(Date().timeIntervalSince1970)
    ) {
        self.id = id
        self.role = role
        self.content = content
        self.createdAtUnix = createdAtUnix
    }
}

public struct MobileAIConversation: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var model: String
    public var messages: [MobileAIMessage]
    public var createdAtUnix: Int64
    public var updatedAtUnix: Int64

    public init(
        id: String = "conv:\(UUID().uuidString.lowercased())",
        title: String = "New Chat",
        model: String = "gpt-4o-mini",
        messages: [MobileAIMessage] = [],
        createdAtUnix: Int64 = Int64(Date().timeIntervalSince1970),
        updatedAtUnix: Int64 = Int64(Date().timeIntervalSince1970)
    ) {
        self.id = id
        self.title = title
        self.model = model
        self.messages = messages
        self.createdAtUnix = createdAtUnix
        self.updatedAtUnix = updatedAtUnix
    }
}

public enum XCastMobileValidationError: Error, Sendable, Equatable, LocalizedError {
    case invalidMCPTransport(String)
    case invalidMCPName
    case insecureMCPURL
    case invalidShareURL
    case invalidNoteBody
    case invalidIntent(String)
    case invalidSharedEntry(String)
    case invalidAIMessage(String)

    public var errorDescription: String? {
        switch self {
        case let .invalidMCPTransport(t): return "Unsupported MCP transport: \(t)"
        case .invalidMCPName: return "MCP server name must be 1..=64 characters."
        case .insecureMCPURL: return "Remote MCP server URL must use HTTPS."
        case .invalidShareURL: return "Shared URL must use HTTP or HTTPS."
        case .invalidNoteBody: return "Note content is empty or exceeds the 1 MiB limit."
        case let .invalidIntent(msg): return msg
        case let .invalidSharedEntry(msg): return msg
        case let .invalidAIMessage(msg): return msg
        }
    }
}

public enum SharePayload: Sendable, Equatable {
    case url(title: String, url: URL)
    case text(title: String, body: String)
    case markdownNote(title: String, markdown: String)
}

public struct MobileWidgetItem: Sendable, Codable, Equatable, Identifiable {
    public let id: String
    public let kind: XCastEntryKind
    public let title: String
    public let subtitle: String

    public init(id: String, kind: XCastEntryKind, title: String, subtitle: String) {
        self.id = id
        self.kind = kind
        self.title = title
        self.subtitle = subtitle
    }
}

public struct MobileWidgetSnapshot: Sendable, Codable, Equatable {
    public let schemaVersion: Int
    public let generatedAtUnix: Int64
    public let items: [MobileWidgetItem]

    public init(schemaVersion: Int = 1, generatedAtUnix: Int64, items: [MobileWidgetItem]) {
        self.schemaVersion = schemaVersion
        self.generatedAtUnix = generatedAtUnix
        self.items = items
    }
}

public enum MobileShortcutIntent: Sendable, Equatable {
    case quickSearch(query: String)
    case newNote(title: String, body: String)
    case askAI(prompt: String)
    case startDictation(style: String)
    case runQuicklink(id: String)
    case copySnippet(id: String)
}

public enum MergeDecision: Sendable, Equatable {
    case keepLocal
    case takeRemote
    case deleteLocal
}

public struct XCastMobileState: Sendable, Codable, Equatable {
    public var entries: [XCastEntry]
    public var homeConfig: MobileHomeConfig
    public var remoteMCPs: [MobileRemoteMcpConfig]
    public var aiChats: [MobileAIChatSummary]
    public var aiAgents: [MobileAIAgentSummary]
    public var aiProjects: [MobileAIProjectSummary]
    public var aiCommands: [MobileAICommandSummary]

    public init(
        entries: [XCastEntry] = [],
        homeConfig: MobileHomeConfig = MobileHomeConfig(),
        remoteMCPs: [MobileRemoteMcpConfig] = [],
        aiChats: [MobileAIChatSummary] = [],
        aiAgents: [MobileAIAgentSummary] = [],
        aiProjects: [MobileAIProjectSummary] = [],
        aiCommands: [MobileAICommandSummary] = []
    ) {
        self.entries = entries
        self.homeConfig = homeConfig
        self.remoteMCPs = remoteMCPs
        self.aiChats = aiChats
        self.aiAgents = aiAgents
        self.aiProjects = aiProjects
        self.aiCommands = aiCommands
    }

    enum CodingKeys: String, CodingKey {
        case entries, homeConfig, remoteMCPs, aiChats, aiAgents, aiProjects, aiCommands
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.entries = try c.decodeIfPresent([XCastEntry].self, forKey: .entries) ?? []
        self.homeConfig = try c.decodeIfPresent(MobileHomeConfig.self, forKey: .homeConfig) ?? MobileHomeConfig()
        self.remoteMCPs = try c.decodeIfPresent([MobileRemoteMcpConfig].self, forKey: .remoteMCPs) ?? []
        self.aiChats = try c.decodeIfPresent([MobileAIChatSummary].self, forKey: .aiChats) ?? []
        self.aiAgents = try c.decodeIfPresent([MobileAIAgentSummary].self, forKey: .aiAgents) ?? []
        self.aiProjects = try c.decodeIfPresent([MobileAIProjectSummary].self, forKey: .aiProjects) ?? []
        self.aiCommands = try c.decodeIfPresent([MobileAICommandSummary].self, forKey: .aiCommands) ?? []
    }
}

private struct AIConversationsFileEnvelope: Codable {
    var version: Int
    var conversations: [MobileAIConversation]
}

public final class XCastMobileStore: @unchecked Sendable {
    private let lock = NSLock()
    private let storageURL: URL
    private let widgetSnapshotURL: URL
    private let aiConversationsURL: URL

    public init(baseDirectory: URL) {
        self.storageURL = baseDirectory.appendingPathComponent("xcast-mobile-store.json")
        self.widgetSnapshotURL = baseDirectory.appendingPathComponent("xcast-widget-snapshot.json")
        self.aiConversationsURL = baseDirectory.appendingPathComponent("ai_conversations.json")
    }

    public var baseDirectory: URL {
        storageURL.deletingLastPathComponent()
    }

    public var aiConversationsFileURL: URL {
        aiConversationsURL
    }

    public static func appGroupStore() -> XCastMobileStore? {
        guard let dir = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: XCastMobileConstants.appGroupID
        ) else {
            return nil
        }
        return XCastMobileStore(baseDirectory: dir)
    }

    public func loadState() throws -> XCastMobileState {
        lock.lock()
        defer { lock.unlock() }
        return try readUnlocked()
    }

    public func saveState(_ state: XCastMobileState) throws {
        lock.lock()
        defer { lock.unlock() }
        try writeUnlocked(state)
    }

    public func upsertEntry(_ entry: XCastEntry) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        if let idx = state.entries.firstIndex(where: { $0.id == entry.id }) {
            state.entries[idx] = entry
        } else {
            state.entries.append(entry)
        }
        try writeUnlocked(state)
    }

    public func deleteEntry(id: String) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        state.entries.removeAll(where: { $0.id == id })
        state.homeConfig.pinnedIDs.removeAll(where: { $0 == id })
        try writeUnlocked(state)
    }

    @discardableResult
    public func createNote(title: String, body: String) throws -> XCastEntry {
        let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanTitle.isEmpty,
              cleanTitle.count <= 200,
              !cleanTitle.contains("\0"),
              !body.contains("\0"),
              body.utf8.count <= XCastMobileConstants.maxNoteBodyBytes else {
            throw XCastMobileValidationError.invalidNoteBody
        }
        let now = Int64(Date().timeIntervalSince1970)
        let entry = XCastEntry(
            id: "note:local:\(UUID().uuidString.lowercased())",
            kind: .note,
            title: cleanTitle,
            subtitle: XCastMobileMarkdown.previewSummary(for: body),
            target: body,
            updatedAtUnix: now
        )
        try upsertEntry(entry)
        _ = try? refreshWidgetSnapshot(maxItems: 8)
        return entry
    }

    @discardableResult
    public func updateNoteBody(id: String, body: String) throws -> XCastEntry {
        guard !body.contains("\0"),
              body.utf8.count <= XCastMobileConstants.maxNoteBodyBytes else {
            throw XCastMobileValidationError.invalidNoteBody
        }
        let updatedEntry: XCastEntry = try {
            lock.lock()
            defer { lock.unlock() }
            var state = try readUnlocked()
            guard let idx = state.entries.firstIndex(where: { $0.id == id && $0.kind == .note }) else {
                throw XCastMobileValidationError.invalidNoteBody
            }
            let prev = state.entries[idx]
            let now = Int64(Date().timeIntervalSince1970)
            let next = XCastEntry(
                id: prev.id,
                kind: .note,
                title: prev.title,
                subtitle: XCastMobileMarkdown.previewSummary(for: body),
                target: body,
                updatedAtUnix: max(now, prev.updatedAtUnix + 1)
            )
            state.entries[idx] = next
            try writeUnlocked(state)
            return next
        }()
        _ = try? refreshWidgetSnapshot(maxItems: 8)
        return updatedEntry
    }

    @discardableResult
    public func toggleNoteChecklist(noteID: String, lineIndex: Int) throws -> XCastEntry {
        let state = try loadState()
        guard let existing = state.entries.first(where: { $0.id == noteID && $0.kind == .note }) else {
            throw XCastMobileValidationError.invalidNoteBody
        }
        let toggled = XCastMobileMarkdown.toggleChecklistItem(in: existing.target, lineIndex: lineIndex)
        return try updateNoteBody(id: noteID, body: toggled)
    }

    public func updateHomeConfig(_ config: MobileHomeConfig) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        state.homeConfig = config
        try writeUnlocked(state)
    }

    public func upsertAICommand(_ item: MobileAICommandSummary) throws {
        try upsertElement(in: \.aiCommands, item: item)
    }

    public func deleteAICommand(id: String) throws {
        try deleteElement(in: \.aiCommands, id: id)
    }

    public func upsertAIAgent(_ item: MobileAIAgentSummary) throws {
        try upsertElement(in: \.aiAgents, item: item)
    }

    public func deleteAIAgent(id: String) throws {
        try deleteElement(in: \.aiAgents, id: id)
    }

    public func upsertAIProject(_ item: MobileAIProjectSummary) throws {
        try upsertElement(in: \.aiProjects, item: item)
    }

    public func deleteAIProject(id: String) throws {
        try deleteElement(in: \.aiProjects, id: id)
    }

    public func upsertRemoteMCP(_ item: MobileRemoteMcpConfig) throws {
        try upsertElement(in: \.remoteMCPs, item: item)
    }

    public func deleteRemoteMCP(name: String) throws {
        try deleteElement(in: \.remoteMCPs, id: name)
    }

    public func appendAIChatSummary(_ item: MobileAIChatSummary, maxCount: Int = 50) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        state.aiChats.removeAll(where: { $0.id == item.id })
        state.aiChats.insert(item, at: 0)
        if state.aiChats.count > max(1, maxCount) {
            state.aiChats = Array(state.aiChats.prefix(max(1, maxCount)))
        }
        try writeUnlocked(state)
    }

    private func upsertElement<T: Identifiable>(
        in keyPath: WritableKeyPath<XCastMobileState, [T]>,
        item: T
    ) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        if let idx = state[keyPath: keyPath].firstIndex(where: { $0.id == item.id }) {
            state[keyPath: keyPath][idx] = item
        } else {
            state[keyPath: keyPath].append(item)
        }
        try writeUnlocked(state)
    }

    private func deleteElement<T: Identifiable>(
        in keyPath: WritableKeyPath<XCastMobileState, [T]>,
        id: T.ID
    ) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        state[keyPath: keyPath].removeAll(where: { $0.id == id })
        try writeUnlocked(state)
    }

    public func search(query: String, limit: Int = 25) throws -> [XCastEntry] {
        guard limit > 0 else { return [] }
        let state = try loadState()
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let pinned = Set(state.homeConfig.pinnedIDs)
        let filtered: [XCastEntry]
        if needle.isEmpty {
            filtered = state.entries
        } else {
            filtered = state.entries.filter { entry in
                entry.title.lowercased().contains(needle)
                    || entry.subtitle.lowercased().contains(needle)
                    || entry.target.lowercased().contains(needle)
            }
        }
        let sorted = filtered.sorted { a, b in
            let ap = pinned.contains(a.id)
            let bp = pinned.contains(b.id)
            if ap != bp { return ap }
            if a.updatedAtUnix != b.updatedAtUnix { return a.updatedAtUnix > b.updatedAtUnix }
            return a.title < b.title
        }
        return Array(sorted.prefix(limit))
    }

    public func validateRemoteMCP(transport: String, name: String, urlString: String, description: String = "") throws -> MobileRemoteMcpConfig {
        let lowerTransport = transport.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if lowerTransport == "stdio" {
            throw XCastMobileValidationError.invalidMCPTransport("stdio MCP servers cannot run on iOS")
        }
        guard ["http", "streamable_http", "sse", "https"].contains(lowerTransport) else {
            throw XCastMobileValidationError.invalidMCPTransport(lowerTransport)
        }
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty, cleanName.count <= 64 else {
            throw XCastMobileValidationError.invalidMCPName
        }
        let cleanURL = urlString.trimmingCharacters(in: .whitespacesAndNewlines)
        guard cleanURL.hasPrefix("https://"),
              cleanURL.count > "https://".count,
              cleanURL.count <= 512,
              URL(string: cleanURL)?.host != nil else {
            throw XCastMobileValidationError.insecureMCPURL
        }
        return MobileRemoteMcpConfig(name: cleanName, url: cleanURL, description: description)
    }

    public func ingestSharePayload(_ payload: SharePayload) throws -> XCastEntry {
        let entry: XCastEntry
        switch payload {
        case let .url(title, url):
            let scheme = url.scheme?.lowercased() ?? ""
            guard scheme == "https" || scheme == "http", url.absoluteString.count <= 2048 else {
                throw XCastMobileValidationError.invalidShareURL
            }
            let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
            entry = XCastEntry(
                id: "quicklink:share:\(UUID().uuidString.lowercased())",
                kind: .quicklink,
                title: cleanTitle.isEmpty ? url.absoluteString : String(cleanTitle.prefix(200)),
                subtitle: "Shared from iOS",
                target: url.absoluteString
            )
        case let .text(title, body), let .markdownNote(title, body):
            let trimmed = body.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, body.utf8.count <= XCastMobileConstants.maxNoteBodyBytes else {
                throw XCastMobileValidationError.invalidNoteBody
            }
            let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
            let derivedTitle = cleanTitle.isEmpty
                ? String(trimmed.split(separator: "\n").first ?? "Shared Note")
                : String(cleanTitle.prefix(200))
            let preview = String(trimmed.split(separator: "\n").first ?? "")
            entry = XCastEntry(
                id: "note:share:\(UUID().uuidString.lowercased())",
                kind: .note,
                title: derivedTitle,
                subtitle: preview,
                target: body
            )
        }
        try upsertEntry(entry)
        _ = try refreshWidgetSnapshot(maxItems: 8)
        return entry
    }

    @discardableResult
    public func ingestShareToAICommand(
        text: String,
        command: MobileAICommandSummary
    ) throws -> MobileAIConversation {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.contains("\0"),
              trimmed.utf8.count <= 32_768 else {
            throw XCastMobileValidationError.invalidAIMessage(
                "Shared text is empty or exceeds the 32 KiB AI limit."
            )
        }
        let rendered = command.renderPrompt(input: trimmed)
        let model = command.model?.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedModel = (model?.isEmpty == false) ? model! : "gpt-4o-mini"
        let created = try createAIConversation(title: command.title, model: resolvedModel)
        return try appendAIMessage(
            conversationID: created.id,
            role: .user,
            content: rendered,
            model: resolvedModel
        )
    }

    public func refreshWidgetSnapshot(maxItems: Int = 8) throws -> MobileWidgetSnapshot {
        let capped = max(1, min(12, maxItems))
        let top = try search(query: "", limit: capped)
        let snapshot = MobileWidgetSnapshot(
            schemaVersion: 1,
            generatedAtUnix: Int64(Date().timeIntervalSince1970),
            items: top.map { MobileWidgetItem(id: $0.id, kind: $0.kind, title: $0.title, subtitle: $0.subtitle) }
        )
        let dir = widgetSnapshotURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let data = try JSONEncoder().encode(snapshot)
        #if os(iOS)
        try data.write(to: widgetSnapshotURL, options: [.atomic, .completeFileProtection])
        #else
        try data.write(to: widgetSnapshotURL, options: [.atomic])
        #endif
        return snapshot
    }

    public func loadWidgetSnapshot() -> MobileWidgetSnapshot? {
        guard let data = try? Data(contentsOf: widgetSnapshotURL) else {
            return nil
        }
        return try? JSONDecoder().decode(MobileWidgetSnapshot.self, from: data)
    }

    public static func mergeVersionedRecord(
        localUpdated: Int64,
        remoteUpdated: Int64,
        localDeleted: Bool,
        remoteDeleted: Bool
    ) -> MergeDecision {
        if remoteDeleted {
            if remoteUpdated > localUpdated || localDeleted {
                return .deleteLocal
            }
            return .keepLocal
        }
        if remoteUpdated > localUpdated || (localDeleted && remoteUpdated >= localUpdated) {
            return .takeRemote
        }
        return .keepLocal
    }

    public static func validateShortcutIntent(_ intent: MobileShortcutIntent) throws {
        switch intent {
        case let .quickSearch(query):
            guard query.count <= 512 else {
                throw XCastMobileValidationError.invalidIntent("QuickSearch query too long")
            }
        case let .newNote(title, body):
            guard title.count <= 200, body.utf8.count <= XCastMobileConstants.maxNoteBodyBytes else {
                throw XCastMobileValidationError.invalidIntent("NewNote payload exceeds limits")
            }
        case let .askAI(prompt):
            guard !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  prompt.utf8.count <= 32_768 else {
                throw XCastMobileValidationError.invalidIntent("AskAI prompt invalid")
            }
        case let .startDictation(style):
            guard ["default", "clean", "email", "note", "code_comment"].contains(style) else {
                throw XCastMobileValidationError.invalidIntent("Unsupported dictation style")
            }
        case let .runQuicklink(id), let .copySnippet(id):
            guard !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, id.count <= 200 else {
                throw XCastMobileValidationError.invalidIntent("Missing target ID")
            }
        }
    }

    public static func validateSharedImportEntry(_ entry: XCastEntry) throws {
        guard entry.kind == .quicklink || entry.kind == .snippet || entry.kind == .note else {
            throw XCastMobileValidationError.invalidSharedEntry(
                "Only Quicklinks, Snippets, and Notes can be imported from team sharing."
            )
        }
        let cleanTitle = entry.title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanTitle.isEmpty,
              cleanTitle.count <= 512,
              !entry.title.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else {
            throw XCastMobileValidationError.invalidSharedEntry("Shared item title is invalid.")
        }
        guard entry.subtitle.count <= 4096, !entry.subtitle.contains("\0") else {
            throw XCastMobileValidationError.invalidSharedEntry("Shared item subtitle is invalid.")
        }
        guard !entry.target.isEmpty, !entry.target.contains("\0") else {
            throw XCastMobileValidationError.invalidSharedEntry("Shared item target is invalid.")
        }
        switch entry.kind {
        case .quicklink:
            guard entry.target.utf8.count <= 65_536,
                  !entry.target.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else {
                throw XCastMobileValidationError.invalidSharedEntry("Shared Quicklink URL is invalid.")
            }
            let lower = entry.target.lowercased()
            if lower.hasPrefix("https://") || lower.hasPrefix("http://") {
                guard let url = URL(string: entry.target),
                      let host = url.host, !host.isEmpty else {
                    throw XCastMobileValidationError.invalidSharedEntry("Shared Quicklink URL has an invalid host.")
                }
            } else if lower.hasPrefix("mailto:") {
                let recipient = String(entry.target.dropFirst("mailto:".count))
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                guard !recipient.isEmpty else {
                    throw XCastMobileValidationError.invalidSharedEntry("Shared mailto Quicklink is missing a recipient.")
                }
            } else {
                throw XCastMobileValidationError.invalidSharedEntry(
                    "Shared Quicklinks must use http://, https://, or mailto:."
                )
            }
        case .snippet:
            guard entry.target.utf8.count <= 65_536 else {
                throw XCastMobileValidationError.invalidSharedEntry("Shared Snippet exceeds 64 KiB limit.")
            }
        case .note:
            guard entry.target.utf8.count <= XCastMobileConstants.maxNoteBodyBytes else {
                throw XCastMobileValidationError.invalidSharedEntry("Shared Note exceeds 1 MiB limit.")
            }
        default:
            throw XCastMobileValidationError.invalidSharedEntry("Unsupported shared entry kind.")
        }
    }

    public func importSharedEntry(_ entry: XCastEntry, snippetKeyword: String? = nil) throws -> XCastEntry {
        try Self.validateSharedImportEntry(entry)
        let prefix: String
        switch entry.kind {
        case .quicklink: prefix = "link"
        case .snippet: prefix = "snippet"
        case .note: prefix = "note"
        default:
            throw XCastMobileValidationError.invalidSharedEntry("Unsupported shared entry kind.")
        }
        let trimmedTitle = entry.title.trimmingCharacters(in: .whitespacesAndNewlines)
        let copySuffix = " (shared copy)"
        let finalTitle = trimmedTitle.hasSuffix(copySuffix)
            ? trimmedTitle
            : String((trimmedTitle + copySuffix).prefix(512))
        var finalSubtitle = entry.subtitle
        if finalSubtitle.isEmpty,
           entry.kind == .snippet,
           let kw = snippetKeyword?.trimmingCharacters(in: .whitespacesAndNewlines),
           !kw.isEmpty,
           kw.count <= 128,
           !kw.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) {
            finalSubtitle = kw
        }
        let imported = XCastEntry(
            id: "\(prefix):shared:\(UUID().uuidString.lowercased())",
            kind: entry.kind,
            title: finalTitle,
            subtitle: finalSubtitle,
            target: entry.target,
            updatedAtUnix: Int64(Date().timeIntervalSince1970)
        )
        try upsertEntry(imported)
        _ = try? refreshWidgetSnapshot(maxItems: 8)
        return imported
    }

    public static func sanitizeAIConversationText(_ raw: String, redactSecrets: [String] = []) -> String {
        var text = raw.replacingOccurrences(of: "\0", with: "")
        for secret in redactSecrets {
            let trimmed = secret.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.count >= 6 {
                text = text.replacingOccurrences(of: trimmed, with: "[REDACTED]")
            }
        }
        let patterns: [(String, String)] = [
            ("(?i)(authorization\\s*:\\s*(?:bearer|basic)\\s+)\\S+", "$1[REDACTED]"),
            ("(?i)(x-api-key\\s*:\\s*)\\S+", "$1[REDACTED]"),
            ("(?i)((?:api[_-]?key|access[_-]?token|secret[_-]?key)\\s*[:=]\\s*[\"']?)[A-Za-z0-9_\\-\\.]{12,}", "$1[REDACTED]"),
            ("\\bBearer\\s+[A-Za-z0-9._\\-+/=]{16,}\\b", "Bearer [REDACTED]"),
            ("\\b(?:sk-(?:proj-|ant-|live-|test-)?[A-Za-z0-9_\\-]{16,}|AIza[0-9A-Za-z\\-_]{20,}|gh[pousr]_[A-Za-z0-9]{20,})\\b", "[REDACTED]"),
        ]
        for (pattern, replacement) in patterns {
            if let regex = try? NSRegularExpression(pattern: pattern) {
                let range = NSRange(text.startIndex..<text.endIndex, in: text)
                text = regex.stringByReplacingMatches(in: text, options: [], range: range, withTemplate: replacement)
            }
        }
        if text.utf8.count > XCastMobileConstants.maxAIMessageBytes {
            var truncated = ""
            var byteCount = 0
            for ch in text {
                let chBytes = ch.utf8.count
                if byteCount + chBytes > XCastMobileConstants.maxAIMessageBytes {
                    break
                }
                truncated.append(ch)
                byteCount += chBytes
            }
            text = truncated
        }
        return text
    }

    private static func sanitizeSingleLineLabel(_ raw: String, fallback: String, maxChars: Int, redactSecrets: [String] = []) -> String {
        let scrubbed = sanitizeAIConversationText(raw, redactSecrets: redactSecrets)
        let collapsed = scrubbed
            .replacingOccurrences(of: "\r", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let filtered = String(collapsed.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) })
        let limited = String(filtered.prefix(maxChars)).trimmingCharacters(in: .whitespacesAndNewlines)
        return limited.isEmpty ? fallback : limited
    }

    private static func enforceMessageBounds(_ messages: [MobileAIMessage]) -> [MobileAIMessage] {
        let maxMessages = XCastMobileConstants.maxMessagesPerAIConversation
        guard messages.count > maxMessages else { return messages }
        if let first = messages.first, first.role == .system, maxMessages > 1 {
            return [first] + Array(messages.dropFirst().suffix(maxMessages - 1))
        }
        return Array(messages.suffix(maxMessages))
    }

    private static func normalizeConversations(_ list: [MobileAIConversation]) -> [MobileAIConversation] {
        let sorted = list.sorted { a, b in
            if a.updatedAtUnix != b.updatedAtUnix { return a.updatedAtUnix > b.updatedAtUnix }
            return a.id < b.id
        }
        return Array(sorted.prefix(XCastMobileConstants.maxAIConversations))
    }

    public func loadAIConversations() throws -> [MobileAIConversation] {
        lock.lock()
        defer { lock.unlock() }
        return try readAIConversationsUnlocked()
    }

    public func createAIConversation(
        title: String = "New Chat",
        model: String = "gpt-4o-mini"
    ) throws -> MobileAIConversation {
        lock.lock()
        defer { lock.unlock() }
        let now = Int64(Date().timeIntervalSince1970)
        var conversations = try readAIConversationsUnlocked()
        let nextTimestamp = max(now, (conversations.map(\.updatedAtUnix).max() ?? 0) + 1)
        let conv = MobileAIConversation(
            id: "conv:\(UUID().uuidString.lowercased())",
            title: Self.sanitizeSingleLineLabel(title, fallback: "New Chat", maxChars: 120),
            model: Self.sanitizeSingleLineLabel(model, fallback: "gpt-4o-mini", maxChars: 128),
            messages: [],
            createdAtUnix: nextTimestamp,
            updatedAtUnix: nextTimestamp
        )
        conversations.insert(conv, at: 0)
        conversations = Self.normalizeConversations(conversations)
        try writeAIConversationsUnlocked(conversations)
        return conv
    }

    @discardableResult
    public func upsertAIConversation(
        _ conversation: MobileAIConversation,
        redactSecrets: [String] = []
    ) throws -> MobileAIConversation {
        lock.lock()
        defer { lock.unlock() }
        let cleanID = conversation.id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanID.isEmpty, cleanID.count <= 128 else {
            throw XCastMobileValidationError.invalidAIMessage("Conversation ID is invalid.")
        }
        let sanitizedMessages: [MobileAIMessage] = conversation.messages.compactMap { msg in
            let scrubbed = Self.sanitizeAIConversationText(msg.content, redactSecrets: redactSecrets)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !scrubbed.isEmpty else { return nil }
            return MobileAIMessage(
                id: msg.id.isEmpty ? UUID().uuidString.lowercased() : msg.id,
                role: msg.role,
                content: scrubbed,
                createdAtUnix: msg.createdAtUnix
            )
        }
        let boundedMessages = Self.enforceMessageBounds(sanitizedMessages)
        let cleanConv = MobileAIConversation(
            id: cleanID,
            title: Self.sanitizeSingleLineLabel(conversation.title, fallback: "New Chat", maxChars: 120, redactSecrets: redactSecrets),
            model: Self.sanitizeSingleLineLabel(conversation.model, fallback: "gpt-4o-mini", maxChars: 128, redactSecrets: redactSecrets),
            messages: boundedMessages,
            createdAtUnix: conversation.createdAtUnix,
            updatedAtUnix: conversation.updatedAtUnix
        )
        var conversations = try readAIConversationsUnlocked()
        conversations.removeAll(where: { $0.id == cleanConv.id })
        conversations.insert(cleanConv, at: 0)
        conversations = Self.normalizeConversations(conversations)
        try writeAIConversationsUnlocked(conversations)
        try syncAIChatSummariesUnlocked(from: conversations)
        return cleanConv
    }

    @discardableResult
    public func appendAIMessage(
        conversationID: String,
        role: MobileAIChatRole,
        content: String,
        model: String? = nil,
        redactSecrets: [String] = []
    ) throws -> MobileAIConversation {
        lock.lock()
        defer { lock.unlock() }
        let cleanID = conversationID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanID.isEmpty, cleanID.count <= 128 else {
            throw XCastMobileValidationError.invalidAIMessage("Conversation ID is invalid.")
        }
        let sanitized = Self.sanitizeAIConversationText(content, redactSecrets: redactSecrets)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !sanitized.isEmpty else {
            throw XCastMobileValidationError.invalidAIMessage("Message content cannot be empty.")
        }
        var conversations = try readAIConversationsUnlocked()
        let now = Int64(Date().timeIntervalSince1970)
        let nextTimestamp = max(now, (conversations.map(\.updatedAtUnix).max() ?? 0) + 1)
        var target: MobileAIConversation
        if let idx = conversations.firstIndex(where: { $0.id == cleanID }) {
            target = conversations.remove(at: idx)
        } else {
            target = MobileAIConversation(
                id: cleanID,
                title: "New Chat",
                model: Self.sanitizeSingleLineLabel(model ?? "gpt-4o-mini", fallback: "gpt-4o-mini", maxChars: 128, redactSecrets: redactSecrets),
                messages: [],
                createdAtUnix: nextTimestamp,
                updatedAtUnix: nextTimestamp
            )
        }
        if let model, !model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            target.model = Self.sanitizeSingleLineLabel(model, fallback: target.model, maxChars: 128, redactSecrets: redactSecrets)
        }
        if role == .user && (target.title == "New Chat" || target.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) {
            target.title = Self.sanitizeSingleLineLabel(sanitized, fallback: "New Chat", maxChars: 64, redactSecrets: redactSecrets)
        }
        target.messages.append(
            MobileAIMessage(
                id: UUID().uuidString.lowercased(),
                role: role,
                content: sanitized,
                createdAtUnix: nextTimestamp
            )
        )
        target.messages = Self.enforceMessageBounds(target.messages)
        target.updatedAtUnix = nextTimestamp
        conversations.insert(target, at: 0)
        conversations = Self.normalizeConversations(conversations)
        try writeAIConversationsUnlocked(conversations)
        try syncAIChatSummariesUnlocked(from: conversations)
        return target
    }

    @discardableResult
    public func clearAIConversation(id: String) throws -> MobileAIConversation? {
        lock.lock()
        defer { lock.unlock() }
        var conversations = try readAIConversationsUnlocked()
        guard let idx = conversations.firstIndex(where: { $0.id == id }) else {
            return nil
        }
        let now = Int64(Date().timeIntervalSince1970)
        conversations[idx].messages = []
        conversations[idx].updatedAtUnix = max(now, (conversations.map(\.updatedAtUnix).max() ?? 0) + 1)
        let updated = conversations[idx]
        conversations = Self.normalizeConversations(conversations)
        try writeAIConversationsUnlocked(conversations)
        try syncAIChatSummariesUnlocked(from: conversations)
        return updated
    }

    public func deleteAIConversation(id: String) throws {
        lock.lock()
        defer { lock.unlock() }
        var conversations = try readAIConversationsUnlocked()
        conversations.removeAll(where: { $0.id == id })
        try writeAIConversationsUnlocked(conversations)
        try syncAIChatSummariesUnlocked(from: conversations)
    }

    public func clearAllAIConversations() throws {
        lock.lock()
        defer { lock.unlock() }
        try writeAIConversationsUnlocked([])
        var state = try readUnlocked()
        state.aiChats = []
        try writeUnlocked(state)
    }

    private func readAIConversationsUnlocked() throws -> [MobileAIConversation] {
        guard FileManager.default.fileExists(atPath: aiConversationsURL.path) else {
            return []
        }
        let attrs = try FileManager.default.attributesOfItem(atPath: aiConversationsURL.path)
        if let size = attrs[.size] as? Int, size > XCastMobileConstants.maxAIConversationsFileBytes {
            throw XCastMobileValidationError.invalidAIMessage("AI conversations file exceeds safety limit.")
        }
        let data = try Data(contentsOf: aiConversationsURL)
        guard data.count <= XCastMobileConstants.maxAIConversationsFileBytes else {
            throw XCastMobileValidationError.invalidAIMessage("AI conversations file exceeds safety limit.")
        }
        let envelope = try JSONDecoder().decode(AIConversationsFileEnvelope.self, from: data)
        guard envelope.version == 1 else {
            throw XCastMobileValidationError.invalidAIMessage("Unsupported AI conversations file version.")
        }
        return Self.normalizeConversations(envelope.conversations)
    }

    private func writeAIConversationsUnlocked(_ conversations: [MobileAIConversation]) throws {
        let envelope = AIConversationsFileEnvelope(
            version: 1,
            conversations: Self.normalizeConversations(conversations)
        )
        let data = try JSONEncoder().encode(envelope)
        try writeProtectedDataUnlocked(data, to: aiConversationsURL)
    }

    private func syncAIChatSummariesUnlocked(from conversations: [MobileAIConversation]) throws {
        var state = try readUnlocked()
        let activeIDs = Set(conversations.map(\.id))
        let existingNonConvSummaries = state.aiChats.filter { !$0.id.hasPrefix("conv:") && !activeIDs.contains($0.id) }
        let convSummaries: [MobileAIChatSummary] = conversations.compactMap { conv in
            guard let last = conv.messages.last else { return nil }
            return MobileAIChatSummary(
                id: conv.id,
                title: conv.title,
                preview: String(last.content.prefix(160)),
                updatedAtUnix: conv.updatedAtUnix
            )
        }
        let merged = (convSummaries + existingNonConvSummaries)
            .sorted { $0.updatedAtUnix > $1.updatedAtUnix }
        state.aiChats = Array(merged.prefix(XCastMobileConstants.maxAIConversations))
        try writeUnlocked(state)
    }

    private func writeProtectedDataUnlocked(_ data: Data, to targetURL: URL) throws {
        let dir = targetURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let tmpURL = dir.appendingPathComponent(".\(targetURL.lastPathComponent).tmp.\(UUID().uuidString)")
        var attrs: [FileAttributeKey: Any] = [
            .posixPermissions: NSNumber(value: Int16(0o600)),
        ]
        #if os(iOS)
        attrs[.protectionKey] = FileProtectionType.complete
        #endif
        guard FileManager.default.createFile(atPath: tmpURL.path, contents: data, attributes: attrs) else {
            throw XCastMobileValidationError.invalidAIMessage("Failed to create protected storage file.")
        }
        #if canImport(Darwin)
        if Darwin.rename(tmpURL.path, targetURL.path) != 0 {
            let err = errno
            try? FileManager.default.removeItem(at: tmpURL)
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(err))
        }
        #else
        if FileManager.default.fileExists(atPath: targetURL.path) {
            try FileManager.default.removeItem(at: targetURL)
        }
        try FileManager.default.moveItem(at: tmpURL, to: targetURL)
        #endif
        try? FileManager.default.setAttributes([.posixPermissions: NSNumber(value: Int16(0o600))], ofItemAtPath: targetURL.path)
    }

    private func readUnlocked() throws -> XCastMobileState {
        guard FileManager.default.fileExists(atPath: storageURL.path) else {
            return XCastMobileState()
        }
        let data = try Data(contentsOf: storageURL)
        return try JSONDecoder().decode(XCastMobileState.self, from: data)
    }

    private func writeUnlocked(_ state: XCastMobileState) throws {
        let dir = storageURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let data = try JSONEncoder().encode(state)
        #if os(iOS)
        try data.write(to: storageURL, options: [.atomic, .completeFileProtection])
        #else
        try data.write(to: storageURL, options: [.atomic])
        #endif
    }
}
