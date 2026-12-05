#if os(iOS) && canImport(AppIntents) && canImport(WidgetKit) && canImport(SwiftUI) && canImport(UniformTypeIdentifiers)
import AppIntents
import Foundation
import SwiftUI
import UniformTypeIdentifiers
import WidgetKit
import XCastMobileCore

// ---------------------------------------------------------------------------
// App Intents, Shortcuts & iPhone Action Button (MOB-03)
// ---------------------------------------------------------------------------

public struct XCastQuickSearchIntent: AppIntent {
    public static let title: LocalizedStringResource = "Quick Search XCast"
    public static let openAppWhenRun: Bool = true

    @Parameter(title: "Search Query")
    public var query: String?

    public init() {}

    public func perform() async throws -> some IntentResult & ProvidesDialog {
        let q = (query ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        try XCastMobileStore.validateShortcutIntent(.quickSearch(query: q))
        return .result(dialog: "Ready to search XCast for \"\(q)\"")
    }
}

public struct XCastNewNoteIntent: AppIntent {
    public static let title: LocalizedStringResource = "Create XCast Note"
    public static let openAppWhenRun: Bool = false

    @Parameter(title: "Title")
    public var noteTitle: String

    @Parameter(title: "Body")
    public var body: String

    public init() {}

    public func perform() async throws -> some IntentResult & ProvidesDialog {
        try XCastMobileStore.validateShortcutIntent(.newNote(title: noteTitle, body: body))
        if let store = XCastMobileStore.appGroupStore() {
            let entry = XCastEntry(
                id: "note:shortcut:\(UUID().uuidString.lowercased())",
                kind: .note,
                title: noteTitle.isEmpty ? "Shortcut Note" : noteTitle,
                subtitle: String(body.split(separator: "\n").first ?? ""),
                target: body
            )
            try store.upsertEntry(entry)
            _ = try? store.refreshWidgetSnapshot(maxItems: 8)
            WidgetCenter.shared.reloadAllTimelines()
        }
        return .result(dialog: "Saved Note offline in XCast")
    }
}

public struct XCastAskAIIntent: AppIntent {
    public static let title: LocalizedStringResource = "Ask XCast AI"
    public static let openAppWhenRun: Bool = true

    @Parameter(title: "Prompt")
    public var prompt: String

    public init() {}

    public func perform() async throws -> some IntentResult & ProvidesDialog {
        try XCastMobileStore.validateShortcutIntent(.askAI(prompt: prompt))
        return .result(dialog: "Opening XCast AI prompt")
    }
}

public struct XCastStartDictationIntent: AppIntent {
    public static let title: LocalizedStringResource = "Start XCast Dictation"
    public static let openAppWhenRun: Bool = true

    @Parameter(title: "Style", default: "default")
    public var style: String

    public init() {}

    public func perform() async throws -> some IntentResult & ProvidesDialog {
        try XCastMobileStore.validateShortcutIntent(.startDictation(style: style))
        return .result(dialog: "Opening XCast Dictation (\(style))")
    }
}

public struct XCastActionButtonIntent: AppIntent {
    public static let title: LocalizedStringResource = "Trigger XCast Action Button"
    public static let openAppWhenRun: Bool = true

    public init() {}

    public func perform() async throws -> some IntentResult & ProvidesDialog {
        .result(dialog: "Opened XCast Quick Search from Action Button")
    }
}

public struct XCastAppShortcuts: AppShortcutsProvider {
    public static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: XCastQuickSearchIntent(),
            phrases: ["Search in \(.applicationName)", "Open \(.applicationName)"],
            shortTitle: "Quick Search",
            systemImageName: "magnifyingglass"
        )
        AppShortcut(
            intent: XCastStartDictationIntent(),
            phrases: ["Dictate with \(.applicationName)"],
            shortTitle: "Dictate",
            systemImageName: "mic.fill"
        )
    }
}

// ---------------------------------------------------------------------------
// Home / Lock Screen Widget & iOS 18 Control Center Control (MOB-03)
// ---------------------------------------------------------------------------

public struct XCastWidgetTimelineEntry: TimelineEntry {
    public let date: Date
    public let snapshot: MobileWidgetSnapshot
}

public struct XCastHomeWidgetProvider: TimelineProvider {
    public init() {}

    public func placeholder(in context: Context) -> XCastWidgetTimelineEntry {
        XCastWidgetTimelineEntry(
            date: Date(),
            snapshot: MobileWidgetSnapshot(
                generatedAtUnix: Int64(Date().timeIntervalSince1970),
                items: [
                    MobileWidgetItem(id: "placeholder", kind: .note, title: "XCast Notes", subtitle: "Offline ready")
                ]
            )
        )
    }

    public func getSnapshot(in context: Context, completion: @escaping @Sendable (XCastWidgetTimelineEntry) -> Void) {
        let snap = XCastMobileStore.appGroupStore()?.loadWidgetSnapshot()
            ?? MobileWidgetSnapshot(generatedAtUnix: 0, items: [])
        completion(XCastWidgetTimelineEntry(date: Date(), snapshot: snap))
    }

    public func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<XCastWidgetTimelineEntry>) -> Void) {
        let snap = XCastMobileStore.appGroupStore()?.loadWidgetSnapshot()
            ?? MobileWidgetSnapshot(generatedAtUnix: 0, items: [])
        let next = Date().addingTimeInterval(15 * 60)
        completion(Timeline(entries: [XCastWidgetTimelineEntry(date: Date(), snapshot: snap)], policy: .after(next)))
    }
}

public struct XCastHomeWidget: Widget {
    public let kind: String = "com.xcast.mobile.widget"

    public init() {}

    public var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: XCastHomeWidgetProvider()) { entry in
            VStack(alignment: .leading, spacing: 4) {
                Text("XCast")
                    .font(.caption.bold())
                    .foregroundStyle(.secondary)
                if entry.snapshot.items.isEmpty {
                    Text("Add Notes or Quicklinks offline")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(entry.snapshot.items.prefix(3)) { item in
                        Text(item.title)
                            .font(.caption)
                            .lineLimit(1)
                    }
                }
            }
            .padding()
            .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("XCast Quick Access")
        .description("Access pinned Notes, Snippets, and Quicklinks offline.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular])
    }
}

public struct XCastQuickSearchControl: ControlWidget {
    public init() {}

    public var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.xcast.mobile.control.search") {
            ControlWidgetButton(action: XCastQuickSearchIntent()) {
                Label("Search XCast", systemImage: "magnifyingglass")
            }
        }
        .displayName("XCast Quick Search")
        .description("Launch XCast search or Action button workflow.")
    }
}

// ---------------------------------------------------------------------------
// Share Extension Local Ingestion (MOB-03)
// ---------------------------------------------------------------------------

public enum XCastShareExtensionProcessor {
    @MainActor
    public static func extractFirstPayload(from items: [NSExtensionItem]) async -> SharePayload? {
        for item in items {
            let attachments = item.attachments ?? []
            for provider in attachments {
                if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
                   let url = try? await loadItemURL(provider: provider) {
                    let title = item.attributedTitle?.string ?? item.attributedContentText?.string ?? ""
                    return .url(title: title, url: url)
                }
                if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                   let text = try? await loadItemText(provider: provider) {
                    let title = item.attributedTitle?.string ?? ""
                    return .text(title: title, body: text)
                }
            }
        }
        return nil
    }

    @MainActor
    public static func ingestExtensionItems(_ items: [NSExtensionItem], store: XCastMobileStore) async -> Int {
        var savedCount = 0
        for item in items {
            let attachments = item.attachments ?? []
            for provider in attachments {
                if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
                   let url = try? await loadItemURL(provider: provider) {
                    let title = item.attributedTitle?.string ?? item.attributedContentText?.string ?? ""
                    if (try? store.ingestSharePayload(.url(title: title, url: url))) != nil {
                        savedCount += 1
                    }
                } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                          let text = try? await loadItemText(provider: provider) {
                    let title = item.attributedTitle?.string ?? ""
                    if (try? store.ingestSharePayload(.text(title: title, body: text))) != nil {
                        savedCount += 1
                    }
                }
            }
        }
        return savedCount
    }

    @MainActor
    private static func loadItemURL(provider: NSItemProvider) async throws -> URL? {
        try await withCheckedThrowingContinuation { continuation in
            nonisolated(unsafe) let providerBox = provider
            providerBox.loadItem(forTypeIdentifier: UTType.url.identifier, options: nil) { result, error in
                if let error {
                    continuation.resume(throwing: error)
                } else {
                    continuation.resume(returning: result as? URL)
                }
            }
        }
    }

    @MainActor
    private static func loadItemText(provider: NSItemProvider) async throws -> String? {
        try await withCheckedThrowingContinuation { continuation in
            nonisolated(unsafe) let providerBox = provider
            providerBox.loadItem(forTypeIdentifier: UTType.plainText.identifier, options: nil) { result, error in
                if let error {
                    continuation.resume(throwing: error)
                } else {
                    continuation.resume(returning: result as? String)
                }
            }
        }
    }
}

public enum ShareActionMode: String, Sendable, CaseIterable, Identifiable {
    case quicklink = "Save as Quicklink"
    case note = "Save as Note"
    case aiCommand = "Prepare AI Command"

    public var id: String { rawValue }
}

@MainActor
public struct XCastShareExtensionView: View {
    private let items: [NSExtensionItem]
    private let store: XCastMobileStore
    private let onComplete: () -> Void

    @State private var loaded = false
    @State private var sharedURL: URL?
    @State private var draftTitle = ""
    @State private var draftBody = ""
    @State private var mode: ShareActionMode = .note
    @State private var presets: [MobileAICommandSummary] = MobileAICommandSummary.builtInPresets
    @State private var selectedPresetID: String = MobileAICommandSummary.builtInPresets.first?.id ?? ""
    @State private var errorMessage: String?

    public init(
        items: [NSExtensionItem],
        store: XCastMobileStore,
        onComplete: @escaping () -> Void
    ) {
        self.items = items
        self.store = store
        self.onComplete = onComplete
    }

    private var availableModes: [ShareActionMode] {
        sharedURL != nil ? [.quicklink, .note, .aiCommand] : [.note, .aiCommand]
    }

    public var body: some View {
        NavigationStack {
            Form {
                if !loaded {
                    ProgressView("Loading shared content…")
                } else {
                    Section("Action") {
                        Picker("Action", selection: $mode) {
                            ForEach(availableModes) { item in
                                Text(item.rawValue).tag(item)
                            }
                        }
                        .pickerStyle(.segmented)
                        .accessibilityIdentifier("xcast.shareModePicker")
                    }

                    if mode == .aiCommand {
                        Section("AI Command Preset") {
                            Picker("Preset", selection: $selectedPresetID) {
                                ForEach(presets) { preset in
                                    Text(preset.title).tag(preset.id)
                                }
                            }
                            .accessibilityIdentifier("xcast.sharePresetPicker")
                        }
                    }

                    Section("Content") {
                        if mode != .aiCommand {
                            TextField("Title", text: $draftTitle)
                                .accessibilityIdentifier("xcast.shareTitleField")
                        }
                        TextField("Content", text: $draftBody, axis: .vertical)
                            .lineLimit(3...10)
                            .accessibilityIdentifier("xcast.shareBodyField")
                    }

                    if let errorMessage {
                        Section {
                            Text(errorMessage)
                                .font(.caption)
                                .foregroundStyle(.red)
                        }
                    }
                }
            }
            .navigationTitle("Save to XCast")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { onComplete() }
                        .accessibilityIdentifier("xcast.shareCancelButton")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { saveAndComplete() }
                        .disabled(!loaded)
                        .accessibilityIdentifier("xcast.shareSaveButton")
                }
            }
            .task {
                await loadInitialContent()
            }
        }
    }

    private func loadInitialContent() async {
        let stateCommands = (try? store.loadState().aiCommands) ?? []
        var seen = Set<String>()
        presets = (stateCommands + MobileAICommandSummary.builtInPresets).filter {
            seen.insert($0.id).inserted
        }
        if let first = presets.first {
            selectedPresetID = first.id
        }

        if let payload = await XCastShareExtensionProcessor.extractFirstPayload(from: items) {
            switch payload {
            case let .url(title, url):
                sharedURL = url
                draftTitle = title.isEmpty ? (url.host ?? url.absoluteString) : title
                draftBody = url.absoluteString
                mode = .quicklink
            case let .text(title, body), let .markdownNote(title, body):
                sharedURL = nil
                draftTitle = title
                draftBody = body
                mode = .note
            }
        }
        loaded = true
    }

    private func saveAndComplete() {
        do {
            switch mode {
            case .quicklink:
                guard let url = URL(string: draftBody.trimmingCharacters(in: .whitespacesAndNewlines)) ?? sharedURL else {
                    errorMessage = "Enter a valid HTTP or HTTPS URL."
                    return
                }
                _ = try store.ingestSharePayload(.url(title: draftTitle, url: url))
            case .note:
                _ = try store.ingestSharePayload(.markdownNote(title: draftTitle, markdown: draftBody))
            case .aiCommand:
                guard let preset = presets.first(where: { $0.id == selectedPresetID })
                    ?? MobileAICommandSummary.builtInPresets.first else {
                    errorMessage = "Select an AI command preset."
                    return
                }
                _ = try store.ingestShareToAICommand(text: draftBody, command: preset)
            }
            onComplete()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
