#if canImport(SwiftUI)
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif
import XCastMobileCore

@MainActor
public final class XCastMobileHomeViewModel: ObservableObject {
    @Published public var query: String = ""
    @Published public var entries: [XCastEntry] = []
    @Published public var calculatorResult: MobileCalculationResult?
    @Published public var homeConfig: MobileHomeConfig = MobileHomeConfig()
    @Published public var remoteMCPs: [MobileRemoteMcpConfig] = []
    @Published public var aiChats: [MobileAIChatSummary] = []
    @Published public var aiConversations: [MobileAIConversation] = []
    @Published public var selectedAIConversationID: String?
    @Published public var aiAgents: [MobileAIAgentSummary] = []
    @Published public var aiProjects: [MobileAIProjectSummary] = []
    @Published public var aiCommands: [MobileAICommandSummary] = []
    @Published public var discoveredMCPTools: [MobileMCPTool] = []
    @Published public var aiToolsStatus: String = "Account-free BYOK AI & HTTPS Remote MCP"
    @Published public var pendingAIPrompt: String = ""
    @Published public var selectedEntryID: String?
    @Published public var statusMessage: String = "Local data works without an account"

    public var availableAICommands: [MobileAICommandSummary] {
        var seen = Set<String>()
        var combined: [MobileAICommandSummary] = []
        for cmd in aiCommands + MobileAICommandSummary.builtInPresets {
            if seen.insert(cmd.id).inserted {
                combined.append(cmd)
            }
        }
        return combined
    }

    public let capabilities = MobileCapabilityReport()
    public let syncClient: XCastSyncClient
    private let aiClient: XCastMobileAIClient
    private let mcpClient: XCastRemoteMCPClient
    private let store: XCastMobileStore
    private var activeHandoffStatus: String?
    private var preserveHandoffOnEmptyQuery = false

    public var selectedAIConversation: MobileAIConversation? {
        guard let id = selectedAIConversationID else { return nil }
        return aiConversations.first(where: { $0.id == id })
    }

    public init(
        store: XCastMobileStore,
        aiClient: XCastMobileAIClient = XCastMobileAIClient(),
        mcpClient: XCastRemoteMCPClient = XCastRemoteMCPClient()
    ) {
        self.store = store
        self.aiClient = aiClient
        self.mcpClient = mcpClient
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
            aiConversations = try store.loadAIConversations()
            if let current = selectedAIConversationID,
               !aiConversations.contains(where: { $0.id == current }) {
                selectedAIConversationID = aiConversations.first?.id
            } else if selectedAIConversationID == nil {
                selectedAIConversationID = aiConversations.first?.id
            }
            aiAgents = state.aiAgents
            aiProjects = state.aiProjects
            aiCommands = state.aiCommands
            calculatorResult = XCastMobileCalculator.evaluate(query)
            entries = try store.search(query: query, limit: 50)
            statusMessage = activeHandoffStatus ?? "Offline ready · Local account-free mode"
        } catch {
            statusMessage = "Failed to load local store: \(error.localizedDescription)"
        }
    }

    @discardableResult
    public func createAIConversation(title: String = "New Chat", model: String = "gpt-4o-mini") -> MobileAIConversation? {
        do {
            let created = try store.createAIConversation(title: title, model: model)
            selectedAIConversationID = created.id
            aiToolsStatus = "Started local conversation '\(created.title)' (account-free)."
            reload()
            return created
        } catch {
            aiToolsStatus = error.localizedDescription
            return nil
        }
    }

    public func selectAIConversation(id: String?) {
        selectedAIConversationID = id
        if let conv = selectedAIConversation {
            aiToolsStatus = "Selected '\(conv.title)' (\(conv.messages.count) message(s))."
        }
    }

    public func clearSelectedAIConversation() {
        guard let id = selectedAIConversationID else { return }
        clearAIConversation(id: id)
    }

    public func clearAIConversation(id: String) {
        do {
            _ = try store.clearAIConversation(id: id)
            aiToolsStatus = "Cleared conversation messages."
            reload()
        } catch {
            aiToolsStatus = error.localizedDescription
        }
    }

    public func deleteAIConversation(id: String) {
        do {
            try store.deleteAIConversation(id: id)
            if selectedAIConversationID == id {
                selectedAIConversationID = nil
            }
            aiToolsStatus = "Deleted local conversation."
            reload()
        } catch {
            aiToolsStatus = error.localizedDescription
        }
    }

    public func sendBYOKChat(
        endpointURL: String,
        apiKey: String?,
        model: String,
        prompt: String
    ) async {
        do {
            let cleanPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !cleanPrompt.isEmpty else {
                aiToolsStatus = "Prompt is required."
                return
            }
            let activeConversation: MobileAIConversation
            if let existing = selectedAIConversation {
                activeConversation = existing
            } else {
                activeConversation = try store.createAIConversation(title: "New Chat", model: model)
                selectedAIConversationID = activeConversation.id
            }
            let priorHistory = activeConversation.messages
            let reply = try await aiClient.sendBYOKChat(
                endpointURL: endpointURL,
                apiKey: apiKey,
                model: model,
                prompt: cleanPrompt,
                history: priorHistory
            )
            let secretsToRedact = apiKey.map { [$0] } ?? []
            _ = try store.appendAIMessage(
                conversationID: activeConversation.id,
                role: .user,
                content: cleanPrompt,
                model: model,
                redactSecrets: secretsToRedact
            )
            let updated = try store.appendAIMessage(
                conversationID: activeConversation.id,
                role: .assistant,
                content: reply,
                model: model,
                redactSecrets: secretsToRedact
            )
            selectedAIConversationID = updated.id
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
        if request.action == .aiRewrite,
           !request.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            pendingAIPrompt = request.text
        }
        if !query.isEmpty && request.text.isEmpty {
            preserveHandoffOnEmptyQuery = true
        }
        query = request.text
        reload()
        return true
    }

    @discardableResult
    public func saveAICommand(
        title: String,
        prompt: String,
        model: String? = nil
    ) -> MobileAICommandSummary? {
        let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanTitle.isEmpty, cleanTitle.count <= 120,
              !cleanPrompt.isEmpty, cleanPrompt.utf8.count <= 16_384 else {
            aiToolsStatus = "AI command title and prompt are required."
            return nil
        }
        let cleanModel = model?.trimmingCharacters(in: .whitespacesAndNewlines)
        let cmd = MobileAICommandSummary(
            id: "cmd:local:\(UUID().uuidString.lowercased())",
            title: cleanTitle,
            prompt: cleanPrompt,
            model: cleanModel?.isEmpty == false ? cleanModel : nil
        )
        do {
            try store.upsertAICommand(cmd)
            aiToolsStatus = "Saved AI command '\(cmd.title)'."
            reload()
            return cmd
        } catch {
            aiToolsStatus = error.localizedDescription
            return nil
        }
    }

    public func deleteAICommand(id: String) {
        do {
            try store.deleteAICommand(id: id)
            aiToolsStatus = "Deleted AI command."
            reload()
        } catch {
            aiToolsStatus = error.localizedDescription
        }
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

    @discardableResult
    public func createNote(title: String, body: String) -> XCastEntry? {
        do {
            let entry = try store.createNote(title: title, body: body)
            selectedEntryID = entry.id
            activeHandoffStatus = nil
            reload()
            statusMessage = "Saved note '\(entry.title)' offline"
            return entry
        } catch {
            statusMessage = error.localizedDescription
            return nil
        }
    }

    @discardableResult
    public func updateNoteBody(id: String, body: String) -> XCastEntry? {
        do {
            let entry = try store.updateNoteBody(id: id, body: body)
            activeHandoffStatus = nil
            reload()
            statusMessage = "Updated note '\(entry.title)'"
            return entry
        } catch {
            statusMessage = error.localizedDescription
            return nil
        }
    }

    public func toggleNoteChecklist(noteID: String, lineIndex: Int) {
        _ = try? store.toggleNoteChecklist(noteID: noteID, lineIndex: lineIndex)
        reload()
    }
}

public struct XCastMobileHomeView: View {
    @ObservedObject private var viewModel: XCastMobileHomeViewModel
    @State private var columnVisibility: NavigationSplitViewVisibility = .all
    @State private var showingCloudSync = false
    @State private var showingAITools = false
    @State private var showingNewNote = false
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
        .sheet(isPresented: $showingNewNote) {
            MobileNewNoteSheet(viewModel: viewModel)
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

            if let calc = viewModel.calculatorResult {
                Section("Calculator (\(calc.category))") {
                    HStack {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(calc.expression)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text(calc.result)
                                .font(.title3.bold())
                                .textSelection(.enabled)
                                .accessibilityIdentifier("xcast.calculatorResult")
                        }
                        Spacer()
                        Button("Copy") {
                            #if os(iOS)
                            UIPasteboard.general.string = calc.result
                            #endif
                            viewModel.statusMessage = "Copied \(calc.result)"
                        }
                        .buttonStyle(.bordered)
                        .accessibilityIdentifier("xcast.calculatorCopyButton")
                    }
                }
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
                        .accessibilityIdentifier("xcast.entry.\(entry.id)")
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
                        Button {
                            viewModel.pendingAIPrompt = cmd.prompt
                            showingAITools = true
                        } label: {
                            VStack(alignment: .leading) {
                                Text("Command: \(cmd.title)").font(.subheadline)
                                Text(cmd.prompt).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        .buttonStyle(.plain)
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
                    showingNewNote = true
                } label: {
                    Image(systemName: "square.and.pencil")
                }
                .accessibilityLabel("New Note")
                .accessibilityIdentifier("xcast.newNoteButton")
            }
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
                            Text(entry.title)
                                .font(.title2)
                                .bold()
                                .accessibilityIdentifier("xcast.detailTitle")
                            Spacer()
                            Button(viewModel.homeConfig.pinnedIDs.contains(id) ? "Unpin" : "Pin") {
                                viewModel.togglePin(entryID: id)
                            }
                            .keyboardShortcut("p", modifiers: [.command, .shift])
                            .accessibilityIdentifier("xcast.pinButton")
                        }
                        if entry.kind == .note {
                            MobileNoteDetailView(entry: entry, viewModel: viewModel)
                        } else {
                            Text(entry.target).textSelection(.enabled)
                        }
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

private enum NoteDetailMode: String, CaseIterable {
    case preview = "Preview"
    case edit = "Edit"
}

private struct MobileNoteDetailView: View {
    let entry: XCastEntry
    @ObservedObject var viewModel: XCastMobileHomeViewModel
    @State private var mode: NoteDetailMode = .preview
    @State private var draftBody: String

    init(entry: XCastEntry, viewModel: XCastMobileHomeViewModel) {
        self.entry = entry
        self.viewModel = viewModel
        self._draftBody = State(initialValue: entry.target)
    }

    var body: some View {
        let stats = XCastMobileMarkdown.stats(for: entry.target)
        let checklist = XCastMobileMarkdown.parseChecklist(entry.target)

        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Text("\(stats.words) words · \(stats.characters) chars")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if stats.checklistTotal > 0 {
                    Text("· \(stats.checklistDone)/\(stats.checklistTotal) done")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            Picker("Note Mode", selection: $mode) {
                ForEach(NoteDetailMode.allCases, id: \.self) { m in
                    Text(m.rawValue).tag(m)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("xcast.noteModePicker")

            if mode == .preview {
                if !checklist.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(checklist) { item in
                            Button {
                                viewModel.toggleNoteChecklist(noteID: entry.id, lineIndex: item.lineIndex)
                            } label: {
                                HStack(alignment: .top, spacing: 8) {
                                    Image(systemName: item.checked ? "checkmark.square.fill" : "square")
                                        .foregroundStyle(item.checked ? Color.accentColor : .secondary)
                                    Text(item.text)
                                        .strikethrough(item.checked)
                                        .foregroundStyle(item.checked ? .secondary : .primary)
                                        .multilineTextAlignment(.leading)
                                }
                            }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("xcast.noteChecklist.\(item.lineIndex)")
                        }
                    }
                    .padding(.vertical, 4)
                    Divider()
                }
                renderedMarkdownText(entry.target)
                    .textSelection(.enabled)
            } else {
                HStack(spacing: 8) {
                    Button {
                        draftBody = XCastMobileMarkdown.insertHighlight(in: draftBody)
                    } label: {
                        Label("Highlight", systemImage: "highlighter")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("xcast.noteInsertHighlightButton")
                    Spacer()
                }
                TextEditor(text: $draftBody)
                    .frame(minHeight: 180)
                    .padding(6)
                    .overlay(
                        RoundedRectangle(cornerRadius: 8)
                            .stroke(Color.secondary.opacity(0.3))
                    )
                Button("Save Note") {
                    if let updated = viewModel.updateNoteBody(id: entry.id, body: draftBody) {
                        draftBody = updated.target
                        mode = .preview
                    }
                }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("xcast.noteSaveButton")
            }
        }
        .onChange(of: entry.id) { _, _ in
            draftBody = entry.target
        }
        .onChange(of: entry.target) { _, newValue in
            draftBody = newValue
        }
    }

    @ViewBuilder
    private func renderedMarkdownText(_ markdown: String) -> some View {
        Text(Self.attributedMarkdownWithHighlights(markdown))
    }

    private static func attributedMarkdownWithHighlights(_ markdown: String) -> AttributedString {
        let lines = markdown.components(separatedBy: "\n")
        var combined = AttributedString()
        var activeFence: (char: Character, length: Int)?

        for (index, rawLine) in lines.enumerated() {
            if index > 0 {
                combined.append(AttributedString("\n"))
            }
            let trimmed = rawLine.trimmingCharacters(in: .whitespaces)
            if let fence = activeFence {
                let run = trimmed.prefix(while: { $0 == fence.char }).count
                if run >= fence.length && trimmed.dropFirst(run).trimmingCharacters(in: .whitespaces).isEmpty {
                    activeFence = nil
                }
                combined.append(inlineAttributedSegment(rawLine, highlighted: false))
                continue
            }
            if let openFence = detectFenceOpen(trimmed) {
                activeFence = openFence
                combined.append(inlineAttributedSegment(rawLine, highlighted: false))
                continue
            }
            for segment in XCastMobileMarkdown.splitInlineHighlights(rawLine) {
                switch segment {
                case let .plain(text):
                    combined.append(inlineAttributedSegment(text, highlighted: false))
                case let .highlighted(text):
                    combined.append(inlineAttributedSegment(text, highlighted: true))
                }
            }
        }
        return combined
    }

    private static func detectFenceOpen(_ trimmed: String) -> (char: Character, length: Int)? {
        guard let first = trimmed.first, first == "`" || first == "~" else { return nil }
        let run = trimmed.prefix(while: { $0 == first }).count
        guard run >= 3 else { return nil }
        if first == "`" && trimmed.dropFirst(run).contains("`") {
            return nil
        }
        return (first, run)
    }

    private static func inlineAttributedSegment(_ text: String, highlighted: Bool) -> AttributedString {
        var attr = (try? AttributedString(
            markdown: text,
            options: AttributedString.MarkdownParsingOptions(
                interpretedSyntax: .inlineOnlyPreservingWhitespace
            )
        )) ?? AttributedString(text)
        if highlighted {
            attr.backgroundColor = Color.accentColor.opacity(0.24)
        }
        return attr
    }
}

private struct MobileNewNoteSheet: View {
    @ObservedObject var viewModel: XCastMobileHomeViewModel
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var bodyText = ""
    @State private var errorText: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Title") {
                    TextField("Note Title", text: $title)
                        .accessibilityIdentifier("xcast.newNoteTitleField")
                }
                Section("Markdown & Checklists") {
                    TextField("- [ ] First task", text: $bodyText, axis: .vertical)
                        .lineLimit(5...12)
                        .accessibilityIdentifier("xcast.newNoteBodyField")
                    Button {
                        bodyText = XCastMobileMarkdown.insertHighlight(in: bodyText)
                    } label: {
                        Label("Insert ==Highlight==", systemImage: "highlighter")
                    }
                    .accessibilityIdentifier("xcast.newNoteInsertHighlightButton")
                }
                if let errorText {
                    Section {
                        Text(errorText)
                            .font(.caption)
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle("New Note")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !cleanTitle.isEmpty else {
                            errorText = "Title is required."
                            return
                        }
                        if viewModel.createNote(title: cleanTitle, body: bodyText) != nil {
                            dismiss()
                        } else {
                            errorText = viewModel.statusMessage
                        }
                    }
                    .accessibilityIdentifier("xcast.newNoteSaveButton")
                }
            }
        }
    }
}

public struct MobileAIToolsView: View {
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

    public init(viewModel: XCastMobileHomeViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        NavigationStack {
            Form {
                Section("Status") {
                    Text(viewModel.aiToolsStatus)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("xcast.aiToolsStatus")
                    Text("Local chat history is stored on-device (0600, max 50 chats × 100 messages). API keys and auth headers are never persisted.")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("xcast.aiCredentialFreeNotice")
                }

                Section("Local AI Conversations (Account-Free)") {
                    Button("New Conversation") {
                        _ = viewModel.createAIConversation(title: "New Chat", model: model)
                    }
                    .disabled(busy)
                    .accessibilityIdentifier("xcast.aiNewConversationButton")

                    if viewModel.aiConversations.isEmpty {
                        Text("No saved local conversations yet.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .accessibilityIdentifier("xcast.aiConversationsEmpty")
                    } else {
                        ForEach(viewModel.aiConversations) { conv in
                            Button {
                                viewModel.selectAIConversation(id: conv.id)
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(conv.title)
                                            .font(.subheadline)
                                            .lineLimit(1)
                                        Text("\(conv.model) · \(conv.messages.count) message(s)")
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    if viewModel.selectedAIConversationID == conv.id {
                                        Image(systemName: "checkmark")
                                            .foregroundStyle(.tint)
                                    }
                                }
                            }
                            .accessibilityIdentifier("xcast.aiConversationRow.\(conv.id)")
                        }
                    }

                    if let active = viewModel.selectedAIConversation {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Active Chat: \(active.title)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            if active.messages.isEmpty {
                                Text("Send a prompt below to begin this multi-turn session.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            } else {
                                ForEach(active.messages) { msg in
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(msg.role.rawValue.capitalized)
                                            .font(.caption2)
                                            .bold()
                                            .foregroundStyle(msg.role == .user ? .primary : .secondary)
                                        Text(msg.content)
                                            .font(.caption)
                                            .textSelection(.enabled)
                                    }
                                }
                            }
                        }
                        .accessibilityIdentifier("xcast.aiTranscript")

                        Button("Clear Messages") {
                            viewModel.clearAIConversation(id: active.id)
                        }
                        .disabled(busy)
                        .accessibilityIdentifier("xcast.aiClearConversationButton")

                        Button("Delete Conversation", role: .destructive) {
                            viewModel.deleteAIConversation(id: active.id)
                        }
                        .disabled(busy)
                        .accessibilityIdentifier("xcast.aiDeleteConversationButton")
                    }
                }

                Section("AI Command Presets") {
                    ForEach(viewModel.availableAICommands) { cmd in
                        Button {
                            prompt = cmd.renderPrompt(input: prompt)
                            if let cmdModel = cmd.model, !cmdModel.isEmpty {
                                model = cmdModel
                            }
                            viewModel.aiToolsStatus = "Loaded preset '\(cmd.title)'."
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(cmd.title)
                                    .font(.subheadline)
                                    .foregroundStyle(.primary)
                                Text(cmd.prompt)
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(2)
                            }
                        }
                        .accessibilityIdentifier("xcast.aiPreset.\(cmd.id)")
                    }
                }
                .accessibilityIdentifier("xcast.aiCommandsSection")

                Section("BYOK AI Chat (Account-Free)") {
                    TextField("https://api.openai.com", text: $endpointURL)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        #endif
                        .accessibilityIdentifier("xcast.aiEndpointField")
                    SecureField("API Key (memory only, never saved)", text: $apiKey)
                        .accessibilityIdentifier("xcast.aiApiKeyField")
                    TextField("Model", text: $model)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("xcast.aiModelField")
                    TextField("Prompt", text: $prompt, axis: .vertical)
                        .accessibilityIdentifier("xcast.aiPromptField")
                    Button("Send AI Prompt") {
                        busy = true
                        let pendingPrompt = prompt
                        let previousCount = viewModel.selectedAIConversation?.messages.count ?? 0
                        Task {
                            await viewModel.sendBYOKChat(
                                endpointURL: endpointURL,
                                apiKey: apiKey.isEmpty ? nil : apiKey,
                                model: model,
                                prompt: pendingPrompt
                            )
                            if (viewModel.selectedAIConversation?.messages.count ?? 0) > previousCount {
                                prompt = ""
                            }
                            busy = false
                        }
                    }
                    .disabled(busy)
                    .accessibilityIdentifier("xcast.aiSendPromptButton")
                }

                Section("Remote HTTPS MCP Server") {
                    TextField("Server Name", text: $mcpName)
                        .accessibilityIdentifier("xcast.mcpNameField")
                    TextField("https://mcp.example/sse", text: $mcpURL)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        #endif
                        .accessibilityIdentifier("xcast.mcpURLField")
                    SecureField("Bearer Token (optional)", text: $mcpToken)
                        .accessibilityIdentifier("xcast.mcpTokenField")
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
                    .accessibilityIdentifier("xcast.mcpSaveAndListButton")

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
            .onAppear {
                if prompt.isEmpty && !viewModel.pendingAIPrompt.isEmpty {
                    prompt = viewModel.pendingAIPrompt
                    viewModel.pendingAIPrompt = ""
                }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("xcast.aiToolsDoneButton")
                }
            }
        }
    }
}
#endif
