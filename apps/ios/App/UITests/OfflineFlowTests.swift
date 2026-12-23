import XCTest

@MainActor final class OfflineFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // The worst network: TCP to the server hangs, signed in, through a cold launch, a resume and a relaunch.
  func testBlackHoleAPISignedInColdLaunchAndResume() { exercise(mode: "black-hole", signedIn: true) }
  // A resume while hello is still in flight, signed out.
  func testStalledNetworkSignedOutResumeDuringHello() { exercise(mode: "stalled", signedIn: false, resumeDuringLaunch: true) }

  // A seed launch on the model server keeps a page, and the account when signed in; the HTTP launch then meets the network.
  func exercise(mode: String, signedIn: Bool, resumeDuringLaunch: Bool = false) {
    let state = signedIn ? "signed-in" : "signed-out"
    let scenario = "offline-\(mode)-\(state)"
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-scenario", scenario, "-offline-fixture", "seed-\(state)"]
    app.launch()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10), "The seed must persist its page and account before the HTTP launch.")
    let seed = "Saved on this phone."
    XCTAssertEqual(editor.value as? String, seed)
    // The seeded phone has used its keyboard, so first-ever simulator keyboard initialization belongs to setup. The one key
    // it types stays on the page as the space the cold launch's words follow; no second key is sent to take it back.
    ready(app.buttons["write-today"])
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
    app.typeText(" ")
    XCTAssertTrue(editor.waitForValue(seed + " ", timeout: 30), "The seed keyboard must finish its first input.")
    app.buttons["done-writing"].tap()
    app.terminate()
    let server = mode == "black-hole" ? "https://192.0.2.1" : "http://127.0.0.1:9"
    app.launchArguments = ["-scenario", scenario, "-restore-board", "-server", server, "-offline-fixture", mode]
    app.launch()
    if resumeDuringLaunch {
      leaveForeground(app)
      app.activate()
    }
    useLocalRooms(app, suffix: "Cold.", signedIn: signedIn, restoringWorkout: false)
    leaveForeground(app)
    app.activate()
    useLocalRooms(app, suffix: " Resume.", signedIn: signedIn, restoringWorkout: true)

    app.terminate()
    app.launch()
    ready(app.buttons["room-menu"])
    XCTAssertEqual(app.textViews["journal-editor"].value as? String, "Saved on this phone. Cold. Resume.")
  }

  // Home hands the app to SpringBoard, which may keep it running or suspend it; either way it has left the foreground.
  // SpringBoard can let a press go while the app is still launching, so an unanswered press is pressed once more.
  func leaveForeground(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    for _ in 0..<2 {
      XCUIDevice.shared.press(.home)
      let backgrounded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
        app.state == .runningBackground || app.state == .runningBackgroundSuspended
      }, object: nil)
      if XCTWaiter.wait(for: [backgrounded], timeout: 10) == .completed { return }
    }
    XCTFail("The app must leave the foreground before it resumes.", file: file, line: line)
  }

  func useLocalRooms(_ app: XCUIApplication, suffix: String, signedIn: Bool, restoringWorkout: Bool) {
    ready(app.buttons["room-menu"])
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 3))
    let previous = editor.value as? String ?? ""
    ready(app.buttons["write-today"])
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3))
    // Each key is sent once the editor shows the one before: a loaded runner's keyboard has dropped the tail of words typed
    // at once.
    var written = previous
    for key in suffix.map(String.init) {
      app.typeText(key)
      written += key
      XCTAssertTrue(editor.waitForValue(written, timeout: 5), "The editor must show what was typed: \(editor.value ?? "nothing")")
    }
    app.buttons["done-writing"].tap()

    switchRoom("Gym", in: app)
    if restoringWorkout {
      // iOS 26 brings the hidden workout back from the tab bar's accessory on any tab; iOS 18 from the Hidden row at the
      // head of The log.
      if #unavailable(iOS 26.0) {
        ready(app.tabBars.buttons["The log"])
        app.tabBars.buttons["The log"].tap()
      }
      ready(app.buttons["gym-hidden-workout"])
      app.buttons["gym-hidden-workout"].tap()
    } else {
      ready(app.tabBars.buttons["Routines"])
      app.tabBars.buttons["Routines"].tap()
      ready(app.buttons["new-routine"]); app.buttons["new-routine"].tap()
      let name = app.textFields["routine-name"]
      ready(name); name.tap(); name.typeText("Offline routine\n")
      app.buttons["add-movement"].tap()
      ready(app.buttons["gym-movement-bench-press"]); app.buttons["gym-movement-bench-press"].tap()
      let movementName = app.textFields["gym-movement-name"]
      ready(movementName); XCTAssertEqual(movementName.value as? String, "Bench Press")
      XCTAssertTrue(app.buttons["gym-target-sets-Increment"].exists)
      let add = app.buttons["gym-movement-editor-commit"]
      ready(add); XCTAssertEqual(add.label, "Add"); add.tap()
      ready(app.buttons["builder-movement-bench-press"])
      ready(app.buttons["save-routine"]); app.buttons["save-routine"].tap()
      ready(app.buttons["routine-start"]); app.buttons["routine-start"].tap()
    }
    ready(app.buttons["workout-log"])
    ready(app.buttons["workout-assembly"])
    XCTAssertTrue(app.tap({ app.buttons["workout-assembly"].tap() }, until: { app.buttons["workout-hide"].waitForExistence(timeout: 3) }),
                  "Local controls must be usable without waiting for any network request.")
    ready(app.buttons["workout-hide"])
    app.buttons["workout-hide"].tap()
    ready(app.tabBars.buttons["Coach"])
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-coach"].waitForExistence(timeout: 3))
    ready(app.buttons["room-menu"])
    let notes = app.navigationBars["Notes"]
    ready(app.buttons["coach-notes"])
    XCTAssertTrue(app.tap({ app.buttons["coach-notes"].tap() }, until: { notes.waitForExistence(timeout: 3) }))
    XCTAssertTrue(app.buttons["coach-add-note"].exists, "Notes opens signed in or out")
    notes.buttons.element(boundBy: 0).tap()
    ready(app.buttons["room-menu"])
    app.openYou()
    if signedIn {
      XCTAssertTrue(app.buttons["you-account"].waitForExistence(timeout: 3), "The saved account must survive an unavailable server.")
    } else {
      XCTAssertTrue(app.staticTexts["Only on this phone"].waitForExistence(timeout: 3))
    }
    let tools = app.navigationBars["Connected tools"]
    XCTAssertTrue(app.tap({ app.buttons["settings-connected-tools"].tap() }, until: { tools.waitForExistence(timeout: 3) }))
    tools.buttons.element(boundBy: 0).tap()
    app.closeYou()
    switchRoom("Journal", in: app)
    XCTAssertEqual(editor.value as? String, previous + suffix)
  }

  func switchRoom(_ room: String, in app: XCUIApplication) {
    let menu = app.buttons["room-menu"]
    ready(menu)
    menu.tap()
    let item = app.roomItem(room)
    ready(item)
    item.tap()
    XCTAssertTrue(menu.wait(for: \.label, toEqual: room, timeout: 3))
  }

  func ready(_ element: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
    if element.isReadyForTap { return }
    XCTAssertTrue(element.waitForHittable(timeout: 3), "Local controls must be usable without waiting for any network request.",
                  file: file, line: line)
  }
}
