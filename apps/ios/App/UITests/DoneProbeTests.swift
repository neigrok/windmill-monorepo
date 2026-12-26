import XCTest

// Throwaway, never merged: AccountFlowTests' first steps up to *Done* in the journal, taken as that test takes them, and what stands on
// the screen when the press has done nothing.
@MainActor final class DoneProbeTests: XCTestCase {
  func testDoneLeavesThePage() {
    continueAfterFailure = true
    executionTimeAllowance = 1_800
    let asked = Dictionary(uniqueKeysWithValues: (ProcessInfo.processInfo.environment["WM_PROBE"] ?? "").split(separator: " ")
      .map { $0.split(separator: "=").map(String.init) }.filter { $0.count == 2 }.map { ($0[0], $0[1]) })
    let side = asked["side"] ?? "side", plain = Int(asked["plain"] ?? "") ?? 3, looked = Int(asked["looked"] ?? "") ?? 3
    for launch in 1...(plain + looked) {
      let app = XCUIApplication(), name = "\(side)-\(launch)\(launch > plain ? "-looked" : "")"
      app.launchArguments = ["-model-server", "-board", "three-rooms"]
      app.launch()
      guard app.buttons["write-today"].waitForHittable(timeout: 60) else { print("DONE \(name) NOT REACHED"); app.terminate(); continue }
      app.buttons["write-today"].tap()
      app.typeText("A page on this phone.")
      let typed = app.textViews["journal-editor"].waitForValue("A page on this phone.")
      if launch > plain { look(app, name, "before") }

      app.buttons["done-writing"].tap()
      rest(1.5)
      print("DONE \(name) typed \(typed) press \(left(app) ? "LEFT the page" : "DID NOTHING")")
      if !left(app) {
        look(app, name, "after-the-press")
        let frame = app.buttons["done-writing"].frame
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY)).tap()
        rest(1.5)
        print("DONE \(name) tap at \(frame.midX) \(frame.midY) \(left(app) ? "LEFT the page" : "DID NOTHING")")
      }
      if !left(app) {
        look(app, name, "after-the-place")
        let lesson = app.buttons["Continue"]
        print("DONE \(name) lesson \(lesson.exists)")
        if lesson.exists { lesson.tap(); rest(1.5) }
        app.buttons["done-writing"].tap()
        rest(1.5)
        print("DONE \(name) press after the lesson \(left(app) ? "LEFT the page" : "DID NOTHING")")
      }
      app.terminate()
    }
    print("DONE END \(side)")
  }

  func left(_ app: XCUIApplication) -> Bool { app.buttons["room-menu"].exists && app.buttons["room-menu"].isReadyForTap && !app.buttons["done-writing"].exists }

  func look(_ app: XCUIApplication, _ name: String, _ moment: String) {
    try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/done-\(name)-\(moment).png"))
    let done = app.buttons["done-writing"], frame = done.exists ? done.frame : .zero
    let middle = CGPoint(x: frame.midX, y: frame.midY)
    print("LOOK \(name) \(moment) done \(done.exists) \(frame) hittable \(done.exists && done.isHittable) keyboards \(app.keyboards.count) \(app.keyboards.firstMatch.exists ? "\(app.keyboards.firstMatch.frame)" : "none")")
    for element in app.descendants(matching: .any).allElementsBoundByIndex where element.frame.contains(middle) {
      print("OVER \(name) \(moment) type \(element.elementType.rawValue) id \(element.identifier) label \(element.label.prefix(80)) frame \(element.frame)")
    }
    print("TREE \(name) \(moment)\n\(app.debugDescription.prefix(20_000))\nTREE END")
  }

  func rest(_ seconds: Double) { let quiet = XCTestExpectation(); quiet.isInverted = true; _ = XCTWaiter.wait(for: [quiet], timeout: seconds) }
}
