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
}
