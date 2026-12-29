import XCTest

// For the trial alone, never merged: the flings that end the nightly test, forty of them at the log's end. It says after each whether
// the bar stands open, and judges nothing.
extension GymNightlyFlowTests {
  func testTrialFortyFlingsAtTheLogsEnd() {
    let app = launchLog()
    _ = hideAWorkout(app)
    let expanded = app.tabBars.buttons["Routines"], footer = app.staticTexts["gym-log-end"]
    XCTAssertTrue(sessionRow(app).waitForExistence(timeout: 20))
    for _ in 0..<40 where !(footer.exists && footer.isHittable) { app.swipeUp(velocity: .fast) }

    var bars = ""
    for _ in 0..<40 {
      app.swipeUp(velocity: .fast)
      bars += expanded.isHittable ? "O" : "f"
    }
    print("BARS \(bars)")
  }
}
