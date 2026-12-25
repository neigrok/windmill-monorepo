import XCTest

// The probe's own, never merged: the walk of `GymIntegrationFlowTests` that adds a movement with the routine's name still
// being typed, on the board of a launch with no server beside it.
@MainActor final class ProbeAddMovementTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func testAMovementIsAddedWithTheNameStillBeingTyped() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    app.chooseFromWorkoutTitle("Hide Workout")
    let routines = app.tabBars.buttons["Routines"]
    XCTAssertTrue(routines.waitForHittable(timeout: 10)); routines.tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForHittable(timeout: 10)); app.buttons["new-routine"].tap()

    let name = app.textFields["routine-name"], addMovement = app.buttons["add-movement"], keyboard = app.keyboards.firstMatch
    XCTAssertTrue(name.waitForExistence(timeout: 5)); name.tap(); name.typeText("Big")
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5)); addMovement.tap()
    let cancel = app.navigationBars["Add movement"].buttons["Cancel"]
    XCTAssertTrue(cancel.waitForHittable(timeout: 10)); cancel.tap()
    XCTAssertTrue(addMovement.waitForHittable(timeout: 5))
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "Cancel leaves the keyboard away")

    name.tap(); name.typeText(" day")
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5)); addMovement.tap()
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForHittable(timeout: 10)); app.buttons["gym-movement-bench-press"].tap()
    XCTAssertTrue(app.buttons["gym-movement-editor-commit"].waitForHittable(timeout: 5)); app.buttons["gym-movement-editor-commit"].tap()
    XCTAssertTrue(app.buttons["builder-movement-bench-press"].waitForHittable(timeout: 10))
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "A movement chosen leaves the keyboard away")
    XCTAssertEqual(name.value as? String, "Big day")
  }
}
