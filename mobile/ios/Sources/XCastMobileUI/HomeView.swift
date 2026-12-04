#if canImport(SwiftUI)
import SwiftUI
import XCastMobileCore

@MainActor
public final class XCastMobileHomeViewModel: ObservableObject {
    @Published public var query: String = ""
    @Published public var entries: [XCastEntry] = []
    @Published public var homeConfig: MobileHomeConfig = MobileHomeConfig()
    @Published public var remoteMCPs: [MobileRemoteMcpConfig] = []
    @Published public var aiChats: [MobileAIChatSummary] = []
    @Published public var aiAgents: [MobileAIAgentSummary] = []
    @Published public var aiProjects: [MobileAIProjectSummary] = []
    @Published public var aiCommands: [MobileAICommandSummary] = []
    @Published public var discoveredMCPTools: [MobileMCPTool] = []
    @Published public var aiToolsStatus: String = "Account-free BYOK AI & HTTPS Remote MCP"
    @Published public var selectedEntryID: String?
    @Published public var statusMessage: String = "Local data works without an account"

    public let capabilities = MobileCapabilityReport()
    public let syncClient: XCastSyncClient
    private let aiClient = XCastMobileAIClient()
    private let mcpClient = XCastRemoteMCPClient()
    private let store: XCastMobileStore
    private var activeHandoffStatus: String?
    private var preserveHandoffOnEmptyQuery = false

    public init(store: XCastMobileStore) {
        self.store = store
        self.syncClient = XCastSyncClient(store: store, baseDirectory: store.baseDirectory)
        reload()
    }

    public func reload(clearHandoffStatus: Bool = false) {
        if clearHandoffStatus {
            activeHandoffStatus = nil
        }
        do {
            let state = try store.loadState()
            homeConfig = state.homeConfig
            remoteMCPs = state.remoteMCPs
            aiChats = state.aiChats
            aiAgents = state.aiAgents
            aiProjects = state.aiProjects
            aiCommands = state.aiCommands
            entries = try store.search(query: query, limit: 50)
            statusMessage = activeHandoffStatus ?? "Offline ready · Local account-free mode"
        } catch {
            statusMessage = "Failed to load local store: \(error.localizedDescription)"
        }
    }

    public func sendBYOKChat(
        endpointURL: String,
        apiKey: String?,
        model: String,
        prompt: String
    ) async {
        do {
            let reply = try await aiClient.sendBYOKChat(
                endpointURL: endpointURL,
                apiKey: apiKey,
                model: model,
                prompt: prompt
            )
            let summary = MobileAIChatSummary(
                id: "chat:\(UUID().uuidString.lowercased())",
                title: String(prompt.prefix(64)),
                preview: String(reply.prefix(160)),
                updatedAtUnix: Int64(Date().timeIntervalSince1970)
            )
            try store.appendAIChatSummary(summary)
            aiToolsStatus = reply
            reload()
        } catch {
            aiToolsStatus = error.localizedDescription
        }
    }

    public func addAndProbeRemoteMCP(
        name: String,
        urlString: String,
        bearerToken: String?
    ) async {
        do {
            let cfg = try store.validateRemoteMCP(
                transport: "streamable_http",
                name: name,
                urlString: urlString
            )
            try store.upsertRemoteMCP(cfg)
            let tools = try await mcpClient.listTools(
                serverURL: cfg.url,
                bearerToken: bearerToken
            )
            discoveredMCPTools = tools
            aiToolsStatus = "Connected to \(cfg.name): \(tools.count) tool(s)"
            reload()
        } catch {
            aiToolsStatus = error.localizedDescription
        }
    }

    @discardableResult
    public func handleHandoffURL(_ url: URL) -> Bool {
        guard let request = try? KeyboardTextEngine.parseHandoffURL(url) else {
            return false
        }
        activeHandoffStatus = "Handoff: \(request.action.rawValue)"
        if !query.isEmpty && request.text.isEmpty {
            preserveHandoffOnEmptyQuery = true
        }
        query = request.text
        reload()
        return true
    }

    func handleQueryChanged(to newValue: String) {
        if newValue.isEmpty && preserveHandoffOnEmptyQuery {
            preserveHandoffOnEmptyQuery = false
            reload()
            return
        }
        preserveHandoffOnEmptyQuery = false
        reload(clearHandoffStatus: newValue.isEmpty)
    }

    public func togglePin(entryID: String) {
        var config = homeConfig
        if let idx = config.pinnedIDs.firstIndex(of: entryID) {
            config.pinnedIDs.remove(at: idx)
        } else {
            config.pinnedIDs.append(entryID)
        }
        try? store.updateHomeConfig(config)
        reload()
    }
}

public struct XCastMobileHomeView: View {
    @ObservedObject private var viewModel: XCastMobileHomeViewModel
    @State private var columnVisibility: NavigationSplitViewVisibility = .all
    @State private var showingCloudSync = false
    @State private var showingAITools = false
    @StateObject private var cloudSyncViewModel: CloudSyncSettingsViewModel

    public init(viewModel: XCastMobileHomeViewModel) {
        self.viewModel = viewModel
        self._cloudSyncViewModel = StateObject(
            wrappedValue: CloudSyncSettingsViewModel(
                client: viewModel.syncClient,
                onSynced: {
                    viewModel.reload()
                }
            )
        )
    }

    public var body: some View {
        Group {
            if viewModel.homeConfig.ipadSplitView {
                NavigationSplitView(columnVisibility: $columnVisibility) {
                    sidebarContent
                } detail: {
                    detailContent
                }
            } else {
                NavigationStack {
                    sidebarContent
                }
            }
        }
        .sheet(isPresented: $showingCloudSync) {
            CloudSyncSettingsView(viewModel: cloudSyncViewModel)
        }
        .sheet(isPresented: $showingAITools) {
            MobileAIToolsView(viewModel: viewModel)
        }
    }

    private var sidebarContent: some View {
        List(selection: $viewModel.selectedEntryID) {
            Section {
                Text(viewModel.statusMessage)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel(viewModel.statusMessage)
                    .accessibilityIdentifier("xcast.statusMessage")
                Text("Desktop AI Extensions & local stdio MCP do not run on iOS; use HTTPS remote MCP and optional E2EE Cloud Sync.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } header: {
                Text("XCast Mobile (iOS \(viewModel.capabilities.minIOSVersion)+)")
            }

            if !viewModel.entries.isEmpty {
                Section("Notes, Snippets & Quicklinks") {
                    ForEach(viewModel.entries) { entry in
                        NavigationLink(value: entry.id) {
                            VStack(alignment: .leading, spacing: 2) {
                                HStack {
                                    Text(entry.title).font(.headline)
                                    if viewModel.homeConfig.pinnedIDs.contains(entry.id) {
                                        Image(systemName: "pin.fill")
                                            .font(.caption2)
                                            .accessibilityLabel("Pinned")
                                    }
                                }
                                if !entry.subtitle.isEmpty {
                                    Text(entry.subtitle)
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                        }
                        .accessibilityLabel("\(entry.title), \(entry.kind.rawValue)")
                        .accessibilityHint("Double tap to inspect or copy")
                    }
                }
            }

            if !viewModel.aiChats.isEmpty || !viewModel.aiAgents.isEmpty || !viewModel.aiProjects.isEmpty || !viewModel.aiCommands.isEmpty {
                Section("AI Chats, Commands, Agents & Projects") {
                    ForEach(viewModel.aiChats) { chat in
                        VStack(alignment: .leading) {
                            Text(chat.title).font(.subheadline)
                            Text(chat.preview).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    ForEach(viewModel.aiCommands) { cmd in
                        VStack(alignment: .leading) {
                            Text("Command: \(cmd.title)").font(.subheadline)
                            Text(cmd.prompt).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    ForEach(viewModel.aiAgents) { agent in
                        Text("Agent: \(agent.name)").font(.subheadline)
                    }
                    ForEach(viewModel.aiProjects) { project in
                        Text("Project: \(project.name)").font(.subheadline)
                    }
                }
            }

            if !viewModel.remoteMCPs.isEmpty {
                Section("Remote HTTPS MCP") {
                    ForEach(viewModel.remoteMCPs) { mcp in
                        VStack(alignment: .leading) {
                            Text(mcp.name).font(.subheadline)
                            Text(mcp.url).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .searchable(text: $viewModel.query, prompt: "Search Notes, Snippets, Quicklinks & AI")
        .onChange(of: viewModel.query) { _, newValue in
            viewModel.handleQueryChanged(to: newValue)
        }
        .navigationTitle("XCast")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            ToolbarItem(placement: .automatic) {
                Button {
                    showingAITools = true
                } label: {
                    Image(systemName: "sparkles")
                }
                .accessibilityLabel("AI & Remote MCP")
                .accessibilityIdentifier("xcast.aiToolsButton")
            }
            ToolbarItem(placement: .automatic) {
                Button {
                    showingCloudSync = true
                } label: {
                    Image(systemName: "icloud")
                }
                .accessibilityLabel("Cloud Sync")
                .accessibilityIdentifier("xcast.cloudSyncButton")
            }
            ToolbarItem(placement: .primaryAction) {
                Button {
                    viewModel.reload(clearHandoffStatus: true)
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .keyboardShortcut("r", modifiers: .command)
                .accessibilityLabel("Refresh local index")
            }
        }
    }

    private var detailContent: some View {
        Group {
            if let id = viewModel.selectedEntryID,
               let entry = viewModel.entries.first(where: { $0.id == id }) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text(entry.title).font(.title2).bold()
                            Spacer()
                            Button(viewModel.homeConfig.pinnedIDs.contains(id) ? "Unpin" : "Pin") {
                                viewModel.togglePin(entryID: id)
                            }
                            .keyboardShortcut("p", modifiers: [.command, .shift])
                        }
                        Text(entry.target).textSelection(.enabled)
                    }
                    .padding()
                }
            } else {
                ContentUnavailableView(
                    "Select an Item",
                    systemImage: "sparkles.rectangle.stack",
                    description: Text("Use ⌘F to search offline or configure E2EE Cloud Sync & HTTPS MCP in Settings.")
                )
            }
        }
    }
}

private struct MobileAIToolsView: View {
    @ObservedObject var viewModel: XCastMobileHomeViewModel
    @Environment(\.dismiss) private var dismiss
    @State private var endpointURL = "https://api.openai.com"
    @State private var apiKey = ""
    @State private var model = "gpt-4o-mini"
    @State private var prompt = ""
    @State private var mcpName = ""
    @State private var mcpURL = ""
    @State private var mcpToken = ""
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Status") {
                    Text(viewModel.aiToolsStatus)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }

                Section("BYOK AI Chat (Account-Free)") {
                    TextField("https://api.openai.com", text: $endpointURL)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        #endif
                    SecureField("API Key (optional for local gateway)", text: $apiKey)
                    TextField("Model", text: $model)
                        .autocorrectionDisabled()
                    TextField("Prompt", text: $prompt, axis: .vertical)
                    Button("Send AI Prompt") {
                        busy = true
                        Task {
                            await viewModel.sendBYOKChat(
                                endpointURL: endpointURL,
                                apiKey: apiKey.isEmpty ? nil : apiKey,
                                model: model,
                                prompt: prompt
                            )
                            busy = false
                        }
                    }
                    .disabled(busy)
                }

                Section("Remote HTTPS MCP Server") {
                    TextField("Server Name", text: $mcpName)
                    TextField("https://mcp.example/sse", text: $mcpURL)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        #endif
                    SecureField("Bearer Token (optional)", text: $mcpToken)
                    Button("Save & List Tools") {
                        busy = true
                        Task {
                            await viewModel.addAndProbeRemoteMCP(
                                name: mcpName,
                                urlString: mcpURL,
                                bearerToken: mcpToken.isEmpty ? nil : mcpToken
                            )
                            busy = false
                        }
                    }
                    .disabled(busy)

                    ForEach(viewModel.discoveredMCPTools) { tool in
                        VStack(alignment: .leading) {
                            Text(tool.name).font(.subheadline)
                            if !tool.description.isEmpty {
                                Text(tool.description).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            .navigationTitle("AI & Remote MCP")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
#endif
