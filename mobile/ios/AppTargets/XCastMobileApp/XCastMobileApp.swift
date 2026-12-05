import SwiftUI
import XCastMobileCore
import XCastMobileUI

@main
@MainActor
struct XCastMobileApp: App {
    @StateObject private var viewModel: XCastMobileHomeViewModel

    init() {
        let store: XCastMobileStore
        if ProcessInfo.processInfo.arguments.contains("--uitesting-seed") {
            let dir = FileManager.default.temporaryDirectory
                .appendingPathComponent("xcast-uitest-\(UUID().uuidString)", isDirectory: true)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let seeded = XCastMobileStore(baseDirectory: dir)
            try? seeded.upsertEntry(XCastEntry(
                id: "note:offline-checklist",
                kind: .note,
                title: "Offline Checklist",
                subtitle: "Account-free local note",
                target: "- [ ] Pack charger\n- [x] Verify offline mode"
            ))
            try? seeded.upsertEntry(XCastEntry(
                id: "snippet:standup",
                kind: .snippet,
                title: "Daily Standup",
                subtitle: ";standup",
                target: "Yesterday / Today / Blockers"
            ))
            try? seeded.upsertEntry(XCastEntry(
                id: "link:docs",
                kind: .quicklink,
                title: "XCast Docs",
                subtitle: "Reference guide",
                target: "https://docs.xcast.example"
            ))
            store = seeded
        } else {
            store = XCastMobileStore.appGroupStore()
                ?? XCastMobileStore(
                    baseDirectory: FileManager.default
                        .urls(for: .applicationSupportDirectory, in: .userDomainMask)
                        .first!
                        .appendingPathComponent("XCast", isDirectory: true)
                )
        }
        _viewModel = StateObject(wrappedValue: XCastMobileHomeViewModel(store: store))
    }

    var body: some Scene {
        WindowGroup {
            XCastMobileHomeView(viewModel: viewModel)
                .onOpenURL { url in
                    _ = viewModel.handleHandoffURL(url)
                }
        }
    }
}
