import Foundation

public enum XCastMobileConstants {
    public static let minIOSVersion = "18.0"
    public static let appGroupID = "group.com.xcast.shared"
    public static let handoffScheme = "xcast"
    public static let maxNoteBodyBytes = 1024 * 1024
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

public enum XCastMobileValidationError: Error, Sendable, Equatable {
    case invalidMCPTransport(String)
    case invalidMCPName
    case insecureMCPURL
    case invalidShareURL
    case invalidNoteBody
    case invalidIntent(String)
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

    public init(
        entries: [XCastEntry] = [],
        homeConfig: MobileHomeConfig = MobileHomeConfig(),
        remoteMCPs: [MobileRemoteMcpConfig] = [],
        aiChats: [MobileAIChatSummary] = [],
        aiAgents: [MobileAIAgentSummary] = [],
        aiProjects: [MobileAIProjectSummary] = []
    ) {
        self.entries = entries
        self.homeConfig = homeConfig
        self.remoteMCPs = remoteMCPs
        self.aiChats = aiChats
        self.aiAgents = aiAgents
        self.aiProjects = aiProjects
    }
}

public final class XCastMobileStore: @unchecked Sendable {
    private let lock = NSLock()
    private let storageURL: URL
    private let widgetSnapshotURL: URL

    public init(baseDirectory: URL) {
        self.storageURL = baseDirectory.appendingPathComponent("xcast-mobile-store.json")
        self.widgetSnapshotURL = baseDirectory.appendingPathComponent("xcast-widget-snapshot.json")
    }

    public var baseDirectory: URL {
        storageURL.deletingLastPathComponent()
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

    public func updateHomeConfig(_ config: MobileHomeConfig) throws {
        lock.lock()
        defer { lock.unlock() }
        var state = try readUnlocked()
        state.homeConfig = config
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
