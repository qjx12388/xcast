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

    func testHomeViewModelPersistentMultiTurnLocalAIConversations() async throws {
        actor MultiTurnAIMockTransport: XCastHTTPTransport {
            var requestMessageCounts: [Int] = []
            func getRequestMessageCounts() -> [Int] { requestMessageCounts }

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let obj = (try? JSONSerialization.jsonObject(with: request.httpBody ?? Data()) as? [String: Any]) ?? [:]
                let msgs = (obj["messages"] as? [[String: String]]) ?? []
                requestMessageCounts.append(msgs.count)
                let replyText = "Reply #\(requestMessageCounts.count)"
                let data = try JSONSerialization.data(withJSONObject: [
                    "choices": [["message": ["content": replyText]]],
                ])
                return (data, HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil)!)
            }
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = MultiTurnAIMockTransport()
        let aiClient = XCastMobileAIClient(transport: transport)
        let vm = XCastMobileHomeViewModel(store: store, aiClient: aiClient)

        let created = try XCTUnwrap(vm.createAIConversation(title: "New Chat", model: "gpt-4o-mini"))
        XCTAssertEqual(vm.selectedAIConversationID, created.id)

        let secretKey = "sk-test-secret-key-9999888877776666"
        await vm.sendBYOKChat(
            endpointURL: "https://ai.acme.example",
            apiKey: secretKey,
            model: "gpt-4o-mini",
            prompt: "First turn with \(secretKey)"
        )
        await vm.sendBYOKChat(
            endpointURL: "https://ai.acme.example",
            apiKey: secretKey,
            model: "gpt-4o-mini",
            prompt: "Second follow-up turn"
        )

        let counts = await transport.getRequestMessageCounts()
        XCTAssertEqual(counts, [1, 3])
        XCTAssertEqual(vm.selectedAIConversation?.messages.count, 4)

        // Verify credential-free disk storage and 0600 permissions
        let raw = try String(contentsOf: store.aiConversationsFileURL, encoding: .utf8)
        XCTAssertFalse(raw.contains(secretKey))
        let attrs = try FileManager.default.attributesOfItem(atPath: store.aiConversationsFileURL.path)
        XCTAssertEqual(((attrs[.posixPermissions] as? Int) ?? 0) & 0o777, 0o600)

        // Reload in a brand-new ViewModel without any cloud account
        let reloadedVM = XCastMobileHomeViewModel(store: store, aiClient: aiClient)
        XCTAssertEqual(reloadedVM.aiConversations.count, 1)
        XCTAssertEqual(reloadedVM.selectedAIConversation?.messages.count, 4)

        let aiToolsHost = UIHostingController(rootView: MobileAIToolsView(viewModel: reloadedVM))
        XCTAssertNotNil(aiToolsHost.view)

        reloadedVM.clearSelectedAIConversation()
        XCTAssertEqual(reloadedVM.selectedAIConversation?.messages.count, 0)
        reloadedVM.deleteAIConversation(id: created.id)
        XCTAssertTrue(reloadedVM.aiConversations.isEmpty)
    }
}
