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

    func testCloudSyncSettingsViewModelTOTPAndTeamSharingFlows() async throws {
        actor AppMockTransport: XCastHTTPTransport {
            let teamID = "22222222-2222-4222-8222-222222222222"
            let pubID = "11111111-1111-4111-8111-111111111111"
            let itemID = "44444444-4444-4444-8444-444444444444"
            let inviteID = "77777777-7777-4777-8777-777777777777"

            func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
                let url = request.url!
                let method = request.httpMethod ?? "GET"
                let path = url.path

                func reply(_ status: Int, _ json: Any? = nil) -> (Data, HTTPURLResponse) {
                    let data = json.flatMap { try? JSONSerialization.data(withJSONObject: $0) } ?? Data()
                    return (data, HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: nil)!)
                }

                if method == "POST", path == "/v1/login" { return reply(200, ["token": "tok-app-1"]) }
                if method == "GET", path == "/v1/enterprise/policy" { return reply(200, ["managed": false]) }
                if method == "GET", path == "/v1/account" { return reply(200, ["id": pubID, "email": "ios@acme.example"]) }
                if method == "GET", path == "/v1/sync-encryption" { return reply(200, [:]) }
                if method == "DELETE", path == "/v1/tokens/current" { return reply(204, nil) }
                if method == "POST", path == "/v1/account/2fa/setup" {
                    return reply(200, [
                        "secret": "JBSWY3DPEHPK3PXP",
                        "otpauth_url": "otpauth://totp/XCast:ios@acme.example?secret=JBSWY3DPEHPK3PXP&issuer=XCast",
                        "recovery_codes": ["aabbcc112233", "ddeeff445566"],
                    ])
                }
                if method == "POST", path == "/v1/account/2fa/confirm" { return reply(200, ["enabled": true]) }
                if method == "DELETE", path == "/v1/account/2fa" { return reply(204, nil) }
                if method == "GET", path == "/v1/teams" {
                    return reply(200, [["id": teamID, "name": "Mobile Team", "role": "owner"]])
                }
                if method == "GET", path == "/v2/teams/\(teamID)/shared" {
                    return reply(200, [[
                        "id": itemID,
                        "publisher_id": pubID,
                        "document": [
                            "version": 2,
                            "entry": [
                                "id": itemID,
                                "kind": "quicklink",
                                "title": "Team Status",
                                "subtitle": "Dashboard",
                                "target": "https://status.acme.example",
                            ],
                            "metadata": [:],
                        ],
                    ]])
                }
                if method == "GET", path == "/v1/teams/\(teamID)/invitations" {
                    return reply(200, [[
                        "id": inviteID,
                        "team_id": teamID,
                        "email": "newbie@acme.example",
                        "role": "member",
                        "expires_at": "2026-12-12T00:00:00Z",
                        "created_at": "2026-12-04T00:00:00Z",
                    ]])
                }
                if method == "POST", path == "/v1/invitations/accept" {
                    return reply(200, ["team_id": teamID, "role": "member"])
                }
                return reply(404, ["error": "not found"])
            }
        }

        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }
        let transport = AppMockTransport()
        let client = XCastSyncClient(store: store, baseDirectory: dir, secrets: InMemorySecretStore(), transport: transport)
        var syncedCallbacks = 0
        let vm = CloudSyncSettingsViewModel(client: client, onSynced: { syncedCallbacks += 1 })

        vm.serverURLInput = "https://sync.acme.example"
        vm.emailInput = "ios@acme.example"
        vm.passwordInput = "secret"
        await vm.loginWithPassword()
        XCTAssertTrue(vm.isSignedIn)

        // TOTP setup -> confirm -> hide -> disable (strictly in memory)
        await vm.setupTOTP()
        XCTAssertEqual(vm.totpSetupInfo?.secret, "JBSWY3DPEHPK3PXP")
        XCTAssertEqual(vm.totpSetupInfo?.recoveryCodes.count, 2)
        vm.totpConfirmCodeInput = "123456"
        await vm.confirmTOTP()
        XCTAssertTrue(vm.totpEnabled)
        vm.clearTOTPSetupSecrets()
        XCTAssertNil(vm.totpSetupInfo)
        vm.totpDisableCodeInput = "aabbcc112233"
        await vm.disableTOTP()
        XCTAssertFalse(vm.totpEnabled)

        // Confirm zero TOTP material persisted on disk
        let files = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        for fileURL in files {
            let content = (try? String(contentsOf: fileURL, encoding: .utf8)) ?? ""
            XCTAssertFalse(content.contains("JBSWY3DPEHPK3PXP"))
            XCTAssertFalse(content.contains("aabbcc112233"))
        }

        // Team sharing browse, invite accept, and import into local offline store
        await vm.loadTeams()
        XCTAssertEqual(vm.teams.count, 1)
        await vm.selectTeam(id: transport.teamID)
        XCTAssertEqual(vm.teamSharedItems.count, 1)
        XCTAssertEqual(vm.teamInvitations.count, 1)

        await vm.importSharedItem(vm.teamSharedItems[0])
        XCTAssertEqual(syncedCallbacks, 1)

        vm.invitationTokenInput = String(repeating: "f0", count: 32)
        await vm.acceptTeamInvitation()
        XCTAssertTrue(vm.invitationTokenInput.isEmpty)

        let settingsHost = UIHostingController(rootView: CloudSyncSettingsView(viewModel: vm))
        XCTAssertNotNil(settingsHost.view)
        let sharingHost = UIHostingController(rootView: TeamSharingView(viewModel: vm))
        XCTAssertNotNil(sharingHost.view)

        // Logout clears session and sensitive state while keeping imported shared items offline
        await vm.logout()
        XCTAssertFalse(vm.isSignedIn)
        XCTAssertTrue(vm.teams.isEmpty)
        XCTAssertTrue(vm.teamSharedItems.isEmpty)
        let offline = try store.search(query: "Team Status", limit: 10)
        XCTAssertEqual(offline.count, 1)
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

    func testInlineCalculatorNotesChecklistAndAICommandPresetsInHomeViewModel() throws {
        let (dir, store) = try makeTempStore()
        defer { try? FileManager.default.removeItem(at: dir) }

        let viewModel = XCastMobileHomeViewModel(store: store)
        viewModel.query = "100 + 25%"
        viewModel.reload()
        XCTAssertEqual(viewModel.calculatorResult?.result, "125")
        XCTAssertEqual(viewModel.calculatorResult?.category, "Math")

        viewModel.query = "Standup"
        viewModel.reload()
        XCTAssertNil(viewModel.calculatorResult)

        viewModel.query = ""
        let createdNote = try XCTUnwrap(viewModel.createNote(
            title: "Release Check",
            body: "- [ ] Step 1\n- [ ] Step 2"
        ))
        viewModel.toggleNoteChecklist(noteID: createdNote.id, lineIndex: 0)
        let afterToggle = try XCTUnwrap(viewModel.entries.first(where: { $0.id == createdNote.id }))
        XCTAssertEqual(afterToggle.target, "- [x] Step 1\n- [ ] Step 2")

        let afterSave = try XCTUnwrap(viewModel.updateNoteBody(id: createdNote.id, body: "- [x] Step 1\n- [x] Step 2"))
        XCTAssertEqual(XCastMobileMarkdown.stats(for: afterSave.target).checklistDone, 2)

        XCTAssertGreaterThanOrEqual(viewModel.availableAICommands.count, 6)
        let custom = try XCTUnwrap(viewModel.saveAICommand(title: "Custom", prompt: "Polish:\n{selection}"))
        XCTAssertTrue(viewModel.availableAICommands.contains(where: { $0.id == custom.id }))
        viewModel.deleteAICommand(id: custom.id)
        XCTAssertFalse(viewModel.aiCommands.contains(where: { $0.id == custom.id }))

        let aiURL = try XCTUnwrap(URL(string: "xcast://handoff?action=ai_rewrite&text=Check%20this"))
        XCTAssertTrue(viewModel.handleHandoffURL(aiURL))
        XCTAssertEqual(viewModel.pendingAIPrompt, "Check this")

        let homeHost = UIHostingController(rootView: XCastMobileHomeView(viewModel: viewModel))
        XCTAssertNotNil(homeHost.view)
        let shareHost = UIHostingController(rootView: XCastShareExtensionView(items: [], store: store, onComplete: {}))
        XCTAssertNotNil(shareHost.view)
    }
}
