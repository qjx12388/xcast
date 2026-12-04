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
    @Published public var selectedEntryID: String?
    @Published public var statusMessage: String = "Local data works without an account"

    public let capabilities = MobileCapabilityReport()
    public let syncClient: XCastSyncClient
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
            entries = try store.search(query: query, limit: 50)
            statusMessage = activeHandoffStatus ?? "Offline ready · Local account-free mode"
        } catch {
            statusMessage = "Failed to load local store: \(error.localizedDescription)"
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

            if !viewModel.aiChats.isEmpty || !viewModel.aiAgents.isEmpty || !viewModel.aiProjects.isEmpty {
                Section("AI Chats, Agents & Projects") {
                    ForEach(viewModel.aiChats) { chat in
                        VStack(alignment: .leading) {
                            Text(chat.title).font(.subheadline)
                            Text(chat.preview).font(.caption).foregroundStyle(.secondary)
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
#endif
