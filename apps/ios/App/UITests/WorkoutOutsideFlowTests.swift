import XCTest

@MainActor final class WorkoutOutsideFlowTests: XCTestCase {
  // Shortcuts lists Windmill's two App Shortcuts, so the intents are registered with the system. Its first launch shows
  // What's New over All Shortcuts; Windmill stands under Apps in the Library that All Shortcuts goes back to.
  func testShortcutsListLogSetAndStartWorkoutWithNothingToSet() {
    continueAfterFailure = false
    XCUIApplication().launch()
    XCUIDevice.shared.press(.home)
    let shortcuts = XCUIApplication(bundleIdentifier: "com.apple.shortcuts")
    shortcuts.launch()
    let whatsNew = shortcuts.buttons["Continue"], back = shortcuts.navigationBars.buttons["BackButton"]
    let windmill = shortcuts.buttons["Windmill"]
    let opened = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in whatsNew.exists || back.exists || windmill.exists }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [opened], timeout: 15), .completed, "Shortcuts opens")
    if whatsNew.exists { whatsNew.tap() }
    if !windmill.exists, back.waitForExistence(timeout: 10) { back.tap() }
    XCTAssertTrue(windmill.waitForExistence(timeout: 10)); windmill.tap()
    let tiles = shortcuts.cells.containing(.staticText, identifier: "Log set").firstMatch
    XCTAssertTrue(tiles.waitForExistence(timeout: 10))
    XCTAssertEqual(tiles.staticTexts.allElementsBoundByIndex.map(\.label), ["Log set", "Start workout"])
    XCTAssertEqual(tiles.buttons.allElementsBoundByIndex.map(\.identifier), ["plus", "dumbbell.fill"])
    shortcuts.terminate()
  }
}
