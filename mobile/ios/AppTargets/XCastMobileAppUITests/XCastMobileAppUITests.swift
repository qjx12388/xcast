import XCTest

@MainActor
final class XCastMobileAppUITests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func testHomeViewRefreshAndHandoffDeepLink() throws {
        let app = XCUIApplication()
        app.launch()

        XCTAssertTrue(app.navigationBars["XCast"].waitForExistence(timeout: 10))
        let status = app.staticTexts["xcast.statusMessage"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertEqual(status.label, "Offline ready · Local account-free mode")

        let refreshButton = app.buttons["Refresh local index"]
        if refreshButton.waitForExistence(timeout: 3) {
            refreshButton.tap()
            XCTAssertEqual(status.label, "Offline ready · Local account-free mode")
        }

        let handoffURL = try XCTUnwrap(URL(string: "xcast://handoff?action=ai_rewrite&text=Polish%20offline%20note"))
        app.open(handoffURL)

        let handoffStatus = app.staticTexts["xcast.statusMessage"]
        let predicate = NSPredicate(format: "label == %@", "Handoff: ai_rewrite")
        expectation(for: predicate, evaluatedWith: handoffStatus)
        waitForExpectations(timeout: 10)
    }

    func testOfflineLocalModeSearchPinAndSheetNavigation() throws {
        let app = XCUIApplication()
        app.launchArguments = ["--uitesting-seed"]
        app.launch()

        // 1. Offline local mode home screen
        XCTAssertTrue(app.navigationBars["XCast"].waitForExistence(timeout: 10))
        let status = app.staticTexts["xcast.statusMessage"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertEqual(status.label, "Offline ready · Local account-free mode")

        // 2. Open Cloud & Sync sheet via xcast.cloudSyncButton and dismiss cleanly
        let cloudSyncButton = app.buttons["xcast.cloudSyncButton"]
        XCTAssertTrue(cloudSyncButton.waitForExistence(timeout: 5))
        cloudSyncButton.tap()
        XCTAssertTrue(app.navigationBars["Cloud Sync"].waitForExistence(timeout: 8))
        XCTAssertTrue(app.staticTexts["xcast.cloudSyncStatus"].waitForExistence(timeout: 5))
        let cloudSyncDone = app.buttons["xcast.cloudSyncDoneButton"]
        XCTAssertTrue(cloudSyncDone.waitForExistence(timeout: 5))
        cloudSyncDone.tap()
        XCTAssertTrue(app.navigationBars["XCast"].waitForExistence(timeout: 8))

        // 3. Open AI & MCP Tools sheet via xcast.aiToolsButton, create/clear/delete local chat, and dismiss
        let aiToolsButton = app.buttons["xcast.aiToolsButton"]
        XCTAssertTrue(aiToolsButton.waitForExistence(timeout: 5))
        aiToolsButton.tap()
        XCTAssertTrue(app.navigationBars["AI & Remote MCP"].waitForExistence(timeout: 8))
        XCTAssertTrue(app.staticTexts["xcast.aiCredentialFreeNotice"].waitForExistence(timeout: 5))

        let newConvButton = app.buttons["xcast.aiNewConversationButton"]
        XCTAssertTrue(newConvButton.waitForExistence(timeout: 5))
        newConvButton.tap()

        let clearConvButton = app.buttons["xcast.aiClearConversationButton"]
        XCTAssertTrue(clearConvButton.waitForExistence(timeout: 5))
        clearConvButton.tap()

        let deleteConvButton = app.buttons["xcast.aiDeleteConversationButton"]
        XCTAssertTrue(deleteConvButton.waitForExistence(timeout: 5))
        deleteConvButton.tap()

        let aiDone = app.buttons["xcast.aiToolsDoneButton"]
        XCTAssertTrue(aiDone.waitForExistence(timeout: 5))
        aiDone.tap()
        XCTAssertTrue(app.navigationBars["XCast"].waitForExistence(timeout: 8))

        // 4. Verify seeded entries & offline search filtering
        let standupEntry = app.buttons["xcast.entry.snippet:standup"]
        let docsEntry = app.buttons["xcast.entry.link:docs"]
        XCTAssertTrue(standupEntry.waitForExistence(timeout: 8))
        XCTAssertTrue(docsEntry.waitForExistence(timeout: 5))

        var searchField = app.searchFields.firstMatch
        if !searchField.waitForExistence(timeout: 3) {
            app.swipeDown()
            searchField = app.searchFields.firstMatch
        }
        XCTAssertTrue(searchField.waitForExistence(timeout: 5))
        searchField.tap()
        searchField.typeText("Standup")

        XCTAssertTrue(standupEntry.waitForExistence(timeout: 5))
        let docsGone = NSPredicate(format: "exists == false")
        expectation(for: docsGone, evaluatedWith: docsEntry)
        waitForExpectations(timeout: 5)

        let cancelSearch = app.buttons["Cancel"]
        if cancelSearch.waitForExistence(timeout: 3) {
            cancelSearch.tap()
        } else if searchField.buttons["Clear text"].exists {
            searchField.buttons["Clear text"].tap()
        }
        XCTAssertTrue(docsEntry.waitForExistence(timeout: 5))

        // 5. Navigate to entry detail, toggle Pin -> Unpin, and return to list
        standupEntry.tap()
        let pinButton = app.buttons["xcast.pinButton"]
        XCTAssertTrue(pinButton.waitForExistence(timeout: 8))
        XCTAssertEqual(pinButton.label, "Pin")
        pinButton.tap()

        let unpinPredicate = NSPredicate(format: "label == %@", "Unpin")
        expectation(for: unpinPredicate, evaluatedWith: pinButton)
        waitForExpectations(timeout: 5)

        let backButton = app.navigationBars.buttons.element(boundBy: 0)
        XCTAssertTrue(backButton.waitForExistence(timeout: 5))
        backButton.tap()
        XCTAssertTrue(status.waitForExistence(timeout: 8))
        XCTAssertEqual(status.label, "Offline ready · Local account-free mode")
        XCTAssertTrue(standupEntry.waitForExistence(timeout: 5))
        let checklistEntry = app.buttons["xcast.entry.note:offline-checklist"]
        XCTAssertTrue(checklistEntry.waitForExistence(timeout: 5))
        XCTAssertTrue(standupEntry.images["Pinned"].exists)
        XCTAssertLessThan(standupEntry.frame.minY, checklistEntry.frame.minY)
    }
}
