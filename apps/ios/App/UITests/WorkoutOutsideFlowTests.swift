import XCTest

@MainActor final class WorkoutOutsideFlowTests: XCTestCase {
  // Shortcuts lists Windmill's two App Shortcuts, so the intents are registered with the system.
  func testShortcutsListLogSetAndStartWorkoutWithNothingToSet() {
    continueAfterFailure = false
    let app = XCUIApplication()
    app.launchArguments = ["-model-server"]
    app.launch()
    XCUIDevice.shared.press(.home)
    let shortcuts = AppleShortcuts()
    XCTAssertEqual(shortcuts.openWindmill(), ["Log set", "Start workout"])
    shortcuts.app.terminate()
  }
}
