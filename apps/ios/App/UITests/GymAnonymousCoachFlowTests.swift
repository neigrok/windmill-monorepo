import XCTest

@MainActor final class GymAnonymousCoachFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func capture(_ app: XCUIApplication, _ name: String) throws {
    guard let path = ProcessInfo.processInfo.environment["WM_ANONYMOUS_COACH_SHOTS"] else { return }
    let directory = URL(fileURLWithPath: path)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    try app.screenshot().pngRepresentation.write(to: directory.appending(path: name + ".png"))
  }

  func reveal(_ element: XCUIElement, in app: XCUIApplication) {
    let scroll = app.coachTranscript
    for _ in 0..<16 {
      let frame = element.frame
      let top = app.buttons["room-menu"].frame.maxY + 8
      let bottom = app.descendants(matching: .any)["coach-question"].frame.minY - 16
      if element.exists, element.isHittable, frame.minY >= top, frame.maxY <= bottom { return }
      let start = scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55))
      let end = scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: element.exists && frame.height > 0 && frame.minY < top ? 0.75 : 0.35))
      start.press(forDuration: 0.05, thenDragTo: end)
    }
    XCTFail("The Coach control did not become visible above the composer.")
  }

  func launch(_ server: String?) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-server", server ?? "https://gym.invalid",
      "-onboarding-appearance", "light", "-AppleLocale", "en_US", "-AppleLanguages", "(en)"]
    if server != nil { app.launchArguments += ["-telemetry"] + (ProcessInfo.processInfo.environment["WM_GYM_E2E_SENTRY"].map { ["-sentry-dsn", $0] } ?? []) }
    else { app.launchArguments += ["-model-server", "-coach-fixture", "-coach-board", "after-sign-in"] }
    app.launch()
    XCTAssertTrue(app.staticTexts["coach-greeting"].waitForExistence(timeout: 25))
    return app
  }

  // The email steps, from the sheet that holds their door; the model server and the local stack take the one code.
  func signIn(_ address: String, _ app: XCUIApplication) {
    XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 10)); app.buttons["email-sign-in"].tap()
    let field = app.textFields["email-address"]
    XCTAssertTrue(field.waitForExistence(timeout: 5)); field.typeText(address)
    app.buttons["Send code"].tap()
    let code = app.textFields["email-code"]
    XCTAssertTrue(code.waitForExistence(timeout: 10)); code.typeText("482913")
    XCTAssertTrue(code.waitForNonExistence(timeout: 15))
  }

  // Full body B as Routines holds it, with the pulldowns Coach put in and no chin-ups. Its sheet closes again: its Start lies
  // over the tabs.
  func assertTheSwapStands(_ app: XCUIApplication, capturedAs name: String) throws {
    app.tabBars.buttons["Routines"].tap()
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Full body B")).firstMatch
    XCTAssertTrue(routine.waitForHittable(timeout: 20)); routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10))
    let movement = { (name: String) in app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", name)).firstMatch }
    XCTAssertTrue(movement("Lat Pulldown").waitForExistence(timeout: 20))
    XCTAssertFalse(movement("Chin Up").exists)
    try capture(app, name)
    app.buttons["routine-close"].tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForNonExistence(timeout: 5))
  }

  // Signed out, Coach greets, creates routines from one question and proposes a change to one from the next, which applies on
  // this phone at once and asks for no account. Keep your routines signs in, the account takes the change, and the same
  // conversation goes on. With WM_ANONYMOUS_COACH_SERVER it runs against that backend, and a second phone signed in to the
  // account finds the routine changed.
  func testSignedOutCoachCreatesRoutinesKeepsAndContinuesSignedIn() throws {
    let server = ProcessInfo.processInfo.environment["WM_ANONYMOUS_COACH_SERVER"]
    let address = "after-sign-in-" + UUID().uuidString.prefix(8).lowercased() + "@example.com"
    let app = launch(server)
    XCTAssertTrue(app.buttons["coach-history"].exists)
    let capabilities = app.descendants(matching: .any)["coach-capabilities"]
    XCTAssertTrue(capabilities.label.contains("Notes — ") && capabilities.label.contains("Changes — "))
    try capture(app, "anonymous-greeting")

    let question = app.descendants(matching: .any)["coach-question"]
    question.tap(); question.typeText("Build a short full body routine for three days each week")
    let keyboard = app.keyboards.firstMatch, tab = app.tabBars.buttons["Coach"]
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: false, timeout: 5))
    app.putCoachKeyboardAway()
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: true, timeout: 5))
    XCTAssertEqual(question.value as? String, "Build a short full body routine for three days each week")
    app.buttons["coach-send"].tap()
    let created = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "coach-created-")).firstMatch
    XCTAssertTrue(created.waitForExistence(timeout: 60))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 30))
    let receipt = app.descendants(matching: .any)["coach-read"].firstMatch
    XCTAssertTrue(receipt.waitForExistence(timeout: 10))
    reveal(receipt, in: app); try capture(app, "anonymous-transcript")
    reveal(created, in: app); try capture(app, "anonymous-created")

    question.tap(); question.typeText("Swap chin-ups for pulldowns")
    app.buttons["coach-send"].tap()
    let proposal = app.descendants(matching: .any)["coach-proposal-header"]
    XCTAssertTrue(proposal.waitForExistence(timeout: 60))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 30))
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
    XCTAssertFalse(app.buttons["coach-sign-in"].exists, "The change asks for no account")
    let apply = app.buttons["coach-apply-proposal"]
    reveal(apply, in: app); apply.tap()
    XCTAssertTrue(proposal.waitForValue("Applied", timeout: 5), "Signed out, Apply waits on nothing")
    try capture(app, "anonymous-applied")
    try assertTheSwapStands(app, capturedAs: "anonymous-routine")

    // The Coach tab opens on a fresh chat, so the conversation is taken up again from History.
    app.tabBars.buttons["Coach"].tap()
    app.buttons["coach-history"].tap()
    let past = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Build a short full body routine")).firstMatch
    XCTAssertTrue(past.waitForHittable(timeout: 10))
    try capture(app, "anonymous-history")
    past.tap()
    XCTAssertTrue(app.navigationBars["History"].waitForNonExistence(timeout: 10))

    let keep = app.buttons["coach-keep-routines"]
    app.scrollBack(to: keep, in: app.coachTranscript)
    reveal(keep, in: app)
    keep.tap()
    XCTAssertTrue(app.staticTexts["Keep your routines"].waitForExistence(timeout: 10))
    signIn(address, app)
    XCTAssertTrue(question.waitForExistence(timeout: 15))
    XCTAssertTrue(proposal.waitForExistence(timeout: 15), "The adopted conversation stays")
    XCTAssertTrue(keep.waitForNonExistence(timeout: 15), "The account keeps the routines")
    question.tap(); question.typeText("How heavy should I start squats?")
    app.buttons["coach-send"].tap()
    let answer = server == nil ? "Choose a weight you can lift 8 times" : "Start with the empty bar"
    XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", answer)).firstMatch.waitForExistence(timeout: 60),
                  "The conversation goes on signed in")
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 30))
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
    app.scrollBack(to: proposal, in: app.coachTranscript)
    XCTAssertTrue(proposal.waitForValue("Applied", timeout: 30), "The account took the change")
    try capture(app, "anonymous-after-sign-in")
    try assertTheSwapStands(app, capturedAs: "anonymous-routine-in-the-account")

    guard server != nil else { return }
    let second = launch(server)
    second.openYou()
    signIn(address, second)
    if second.buttons["Close"].waitForExistence(timeout: 5) { second.buttons["Close"].tap() }
    try assertTheSwapStands(second, capturedAs: "anonymous-routine-on-a-second-phone")
  }

  func testSignedOutFreshChatKeepsDraftInLocalHistory() {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-model-server", "-server", "https://gym.invalid",
                           "-onboarding-appearance", "light", "-AppleLocale", "en_US", "-AppleLanguages", "(en)"]
    app.launch()
    let question = app.descendants(matching: .any)["coach-question"]
    XCTAssertTrue(question.waitForExistence(timeout: 25))
    question.tap(); question.typeText("A program for my next trip")
    app.putCoachKeyboardAway()
    XCTAssertTrue(app.tabBars.buttons["Routines"].wait(for: \.isHittable, toEqual: true, timeout: 5))
    app.tabBars.buttons["Routines"].tap()
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.buttons["coach-send"].wait(for: \.isEnabled, toEqual: false, timeout: 5))
    XCTAssertNotEqual(question.value as? String, "A program for my next trip")
    app.buttons["coach-history"].tap()
    let draft = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "A program for my next trip")).firstMatch
    XCTAssertTrue(draft.waitForExistence(timeout: 5))
    XCTAssertTrue(draft.label.contains("Draft"))
    draft.tap()
    XCTAssertEqual(question.value as? String, "A program for my next trip")
    XCTAssertTrue(app.buttons["coach-send"].isEnabled)
  }
}
