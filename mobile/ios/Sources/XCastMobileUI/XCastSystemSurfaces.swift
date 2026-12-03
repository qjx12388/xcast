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
#endif
