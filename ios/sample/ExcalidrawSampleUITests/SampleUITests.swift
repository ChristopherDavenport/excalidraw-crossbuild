import XCTest

/// Uses the sample app as a person does, with real touches and the on-screen
/// keyboard. Each step's screenshot is attached to the result, and written to
/// `SCREENSHOT_DIR` if that is set (`TEST_RUNNER_SCREENSHOT_DIR` for
/// `xcodebuild`).
final class SampleUITests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
    }

    func testDrawTypeSaveAndReopen() throws {
        app.launchArguments = ["-fresh"]
        app.launch()
        expectStatus("18 elements")
        try screenshot("1-opened")

        // the free part of the drawing is right of its center
        app.buttons["Rect"].tap()
        at(45, 60).press(forDuration: 0.05, thenDragTo: at(130, 120))
        expectStatus("19 elements (unsaved)")
        try screenshot("2-rectangle")
        app.buttons["Undo"].tap()
        expectStatus("18 elements (unsaved)")
        app.buttons["Redo"].tap()
        expectStatus("19 elements (unsaved)")

        app.buttons["Text"].tap()
        at(20, -50).tap()
        let field = app.textViews.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "a tap with the text tool opens the text box")
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "the text box has the focus")
        field.typeText("Typed on iOS")
        XCTAssertEqual("Typed on iOS", field.value as? String)
        try screenshot("3-typing")
        app.buttons["Save"].tap()
        expectStatus("20 elements (saved)")
        XCTAssertFalse(field.exists, "a toolbar button commits the text")
        try screenshot("4-saved")

        app.buttons["Select"].tap()
        at(45, 90).tap() // the rectangle's left side
        app.buttons["Delete"].tap()
        expectStatus("19 elements (unsaved)")

        canvas.pinch(withScale: 2, velocity: 2)
        expectStatus("19 elements (unsaved)") // it zooms, and edits nothing
        try screenshot("5-zoomed")

        app.terminate()
        app.launchArguments = []
        app.launch()
        expectStatus("20 elements")
        try screenshot("6-reopened")
    }

    private var canvas: XCUIElement { app.otherElements["canvas"] }

    /// A point of the canvas, in points from its center.
    private func at(_ dx: CGFloat, _ dy: CGFloat) -> XCUICoordinate {
        canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).withOffset(CGVector(dx: dx, dy: dy))
    }

    private func expectStatus(_ text: String, line: UInt = #line) {
        let status = app.staticTexts["status"]
        let shown = expectation(for: NSPredicate(format: "label == %@", text), evaluatedWith: status)
        if XCTWaiter().wait(for: [shown], timeout: 20) != .completed {
            try? screenshot("failed")
            XCTFail("expected \"\(text)\", got \"\(status.exists ? status.label : "no status")\"", line: line)
        }
    }

    private func screenshot(_ name: String) throws {
        let shot = XCUIScreen.main.screenshot()
        let attachment = XCTAttachment(screenshot: shot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        if let dir = ProcessInfo.processInfo.environment["SCREENSHOT_DIR"] {
            try shot.pngRepresentation.write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(name).png"))
        }
    }
}
