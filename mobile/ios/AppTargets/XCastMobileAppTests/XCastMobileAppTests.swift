import Foundation
import SwiftUI
import UIKit
import XCTest
import XCastMobileCore
import XCastMobileUI

@MainActor
final class XCastMobileAppTests: XCTestCase {
    private func makeTempStore() throws -> (URL, XCastMobileStore) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("xcast-app-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return (dir, XCastMobileStore(baseDirectory: dir))
    }

    func testHostAppRegistersHandoffSchemeAndEmbedsAllExtensions() throws {
        let urlTypes = Bundle.main.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]] ?? []
        let schemes = urlTypes.flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] }
        XCTAssertTrue(schemes.contains("xcast"))

        let plugInsURL = try XCTUnwrap(Bundle.main.builtInPlugInsURL)
        for expected in [
            "XCastKeyboardExtension.appex",
            "XCastShareExtension.appex",
            "XCastWidgetsExtension.appex",
        ] {
            XCTAssertTrue(
                FileManager.default.fileExists(atPath: plugInsURL.appendingPathComponent(expected).path),
                "Missing embedded extension \(expected)"
            )
        }
    }

    func testOfflineNoteSnippetQuicklinkCreationSearchPinAndHostingViewLoad() throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        let note = try store.ingestSharePayload(.markdownNote(title: "Field Note", markdown: "Offline checklist"))
        try store.upsertEntry(XCastEntry(
            id: "snippet:standup",
            kind: .snippet,
            title: "Daily Standup",
            subtitle: ";standup",
            target: "Yesterday / Today"
        ))
        _ = try store.ingestSharePayload(.url(title: "Local Docs", url: URL(string: "https://docs.example")!))

        let viewModel = XCastMobileHomeViewModel(store: store)
        XCTAssertEqual(viewModel.statusMessage, "Offline ready · Local account-free mode")
        XCTAssertEqual(viewModel.entries.count, 3)

        viewModel.togglePin(entryID: note.id)
        XCTAssertEqual(viewModel.entries.first?.id, note.id)

        viewModel.query = "standup"
        viewModel.reload()
        XCTAssertEqual(viewModel.entries.map(\.id), ["snippet:standup"])

        let snap = try store.refreshWidgetSnapshot(maxItems: 4)
        XCTAssertEqual(snap.items.first?.id, note.id)

        let hostVC = UIHostingController(rootView: XCastMobileHomeView(viewModel: viewModel))
        XCTAssertNotNil(hostVC.view)
    }

    func testHandoffURLUpdatesStatusPreservedAcrossReloadAndRejectsInvalidSchemes() throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        let viewModel = XCastMobileHomeViewModel(store: store)
        let validURL = try XCTUnwrap(URL(string: "xcast://handoff?action=ai_rewrite&text=Polish%20note"))
        XCTAssertTrue(viewModel.handleHandoffURL(validURL))
        XCTAssertEqual(viewModel.query, "Polish note")
        XCTAssertEqual(viewModel.statusMessage, "Handoff: ai_rewrite")

        // Subsequent search reload while query stays non-empty must preserve handoff status.
        viewModel.reload()
        XCTAssertEqual(viewModel.statusMessage, "Handoff: ai_rewrite")

        // Explicit refresh resets handoff status back to account-free offline status.
        viewModel.reload(clearHandoffStatus: true)
        XCTAssertEqual(viewModel.statusMessage, "Offline ready · Local account-free mode")

        let invalidURL = try XCTUnwrap(URL(string: "xcast://handoff?action=dictation&text=bad&return_scheme=javascript"))
        XCTAssertFalse(viewModel.handleHandoffURL(invalidURL))
        XCTAssertEqual(viewModel.query, "Polish note")
        XCTAssertEqual(viewModel.statusMessage, "Offline ready · Local account-free mode")
    }
}
