import XCTest

// Talk in the journal room, driven through the played service a `journal-talk-<script>` board gives the room's driver
// (docs/design/ios/journal-talk.md): a press through to words on the page and Stop, the bar after a take, a refusal in the
// band, the sign-in door from Talk, the editor held during a take and typing after it, leaving the app or the room during a
// take, and the largest text. Today's page reads the design's fixture; the take's words are its made-up ones, and a failure
// names a page's length, never its words.
@MainActor final class JournalTalkFlowTests: XCTestCase {
  static let today = "Short walk, then an early night. The rain had stopped by six and I finally finished the book."
  static let settled = today + "\n\nWalked the long way round the park. The light was low and gold,"
  static let taken = settled + " and for once I didn't reach for my phone."

  override func setUp() { continueAfterFailure = false }

  func launch(_ script: String, arguments: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-talk-" + script] + arguments
    app.launch()
    XCTAssertTrue(app.buttons["talk"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.today, timeout: 10))
    return app
  }

  func band(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["talk-band"] }

  // A take pressed and listened to until its first two turns stand settled on the page, the third still arriving.
  func listening(_ app: XCUIApplication) {
    app.buttons["talk"].tap()
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.talkLine.waitForExistence(timeout: 5))
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15),
                  "The page holds \((app.textViews["journal-editor"].value as? String)?.count ?? 0) characters")
  }

  // A take the person stopped, over: its line has left the bar, Talk is there to press again, and nothing offers to take the
  // words back.
  func ended(_ app: XCUIApplication) {
    XCTAssertTrue(app.talkLine.waitForNonExistence(timeout: 20))
    XCTAssertTrue(app.buttons["talk"].waitForHittable(timeout: 5))
    XCTAssertFalse(app.buttons["talk-undo"].exists || app.buttons["Undo"].exists, "A take ends with no Undo")
  }

  // The `finishing` board holds the take's end twelve seconds, so the screen is read while the take ends and not after.
  // The room menu is away from the press until the take has ended, and the foot of the page stands still as it returns (J.3,
  // J.4). The Talk line is a capsule in the bar's row, opening from its leading edge up to Stop, and its state is
  // VoiceOver's label, never drawn (R-19).
  func testAPressWritesTheWordsOnTodaysPageAndStopKeepsThemForTypingAfter() {
    let app = launch("finishing")
    let editor = app.textViews["journal-editor"], line = app.talkLine
    listening(app)
    XCTAssertEqual(line.label, "Listening")
    XCTAssertFalse(app.buttons["room-menu"].exists, "During a take only its line and Stop stand")
    let stop = app.buttons["talk-stop"].frame
    XCTAssertTrue(abs(line.frame.midY - stop.midY) < 4 && line.frame.maxX <= stop.minX && line.frame.width > 2 * stop.width,
                  "The Talk line stands in the bar's row before Stop: \(line.frame) beside \(stop)")
    XCTAssertFalse(app.buttons["write-today"].exists, "The capsule holds Stop alone while the page takes no typing")
    XCTAssertEqual(app.buttons["talk-stop"].label, "Stop")
    editor.tap()
    XCTAssertFalse(app.keyboards.firstMatch.exists, "A tap on the page opens no keyboard during a take")

    app.buttons["talk-stop"].tap()
    XCTAssertTrue(line.waitForLabel("Finishing…", timeout: 5), line.label)
    XCTAssertLessThanOrEqual(line.frame.maxX, app.buttons["talk"].frame.minX, "The Talk line stays in the bar's row before Talk and Write")
    XCTAssertTrue(app.buttons["write-today"].exists && !app.buttons["write-today"].isEnabled, "Talk and Write wait, disabled, while the take ends")
    XCTAssertTrue(editor.value as? String == Self.settled, "VoiceOver reads the settled words alone while the last turn settles")
    let foot = editor.frame.maxY
    ended(app)
    XCTAssertFalse(band(app).exists, "The lit passage says what was added; no sentence stands")
    XCTAssertTrue(editor.waitForValue(Self.taken))
    XCTAssertTrue(app.buttons["room-menu"].waitForHittable(timeout: 5), "The room menu comes back")
    XCTAssertEqual(editor.frame.maxY, foot, accuracy: 1, "The foot of the page stands still as the room menu returns")

    XCTAssertTrue(app.buttons["write-today"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    app.typeText(" Home by six.")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(editor.waitForValue(Self.taken + " Home by six."))
    app.terminate()
    app.launchArguments = ["-model-server", "-board", "journal-talk-finishing", "-restore-board"]
    app.launch()
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.taken + " Home by six.", timeout: 30), "The typed words and the take's are saved together")
  }

  // A hold slid up past the lock runs hands-free once the finger lifts, Stop in Talk's place (D-6). The same hold slid short of the
  // lock ends with its lift, so what ran on was the lock and no tap. Once a take has ended, the next touch of Talk is a press of its
  // own, no finger of an earlier one left holding it.
  func testAHoldLockedRunsUntilStopAndTheNextTouchPresses() {
    let app = launch("words")
    let talk = app.buttons["talk"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    talk.press(forDuration: 0.8, thenDragTo: talk.withOffset(CGVector(dx: 0, dy: -120)))
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 10), "The locked take runs on once the finger lifts")
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15),
                  "The page holds \((app.textViews["journal-editor"].value as? String)?.count ?? 0) characters")
    app.buttons["talk-stop"].tap()
    ended(app)

    talk.press(forDuration: 0.8, thenDragTo: talk.withOffset(CGVector(dx: 0, dy: -30)))
    XCTAssertFalse(app.buttons["talk-stop"].waitForExistence(timeout: 2), "Short of the lock the take ends as the finger lifts")
    ended(app)
    app.buttons["talk"].tap()
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 10), "One tap presses Talk again")
  }

  // A hold goes on under the finger and ends as it lifts (D-6): no Stop is left standing, the Talk line leaves by itself, and the page
  // holds the take's words and is there to write on.
  func testAHoldOnTalkKeepsItsWordsAndTheAppAnswers() {
    let app = launch("words")
    app.buttons["talk"].press(forDuration: 8)
    XCTAssertFalse(app.buttons["talk-stop"].exists,
                   "Once the finger has lifted Stop still stands, and the Talk line says \(app.talkLine.exists ? app.talkLine.label : "nothing")")
    ended(app)
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.taken))

    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 5))
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
  }

  // The app ended while a take listens: launched again, the page holds the words saved as they arrived, and once the
  // session's result is read its part is replaced by the settled words; no take runs and nothing is recorded.
  func testATakeTheAppWasEndedDuringIsRecoveredWhenItIsLaunchedAgain() {
    let app = launch("words")
    listening(app)
    app.terminate()
    app.launchArguments = ["-model-server", "-board", "journal-talk-words", "-restore-board"]
    app.launch()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 30))
    XCTAssertTrue(editor.waitForValue(Self.settled, timeout: 30),
                  "The page holds \((editor.value as? String)?.count ?? 0) characters after the relaunch")
    XCTAssertTrue(editor.waitForValue(Self.taken, timeout: 45),
                  "The page holds \((editor.value as? String)?.count ?? 0) characters once the take is recovered")
    XCTAssertFalse(app.buttons["talk-stop"].exists, "No take runs after the relaunch")
    XCTAssertFalse(app.talkLine.exists)
    XCTAssertFalse(band(app).exists, "A recovery says nothing")
  }

  // What a take added stays on the page through a scroll and the tap that puts its light out, and neither brings an Undo
  // (J.4).
  func testATakesWordsStayThroughAScrollAndATapOnThePage() {
    let app = launch("words")
    let editor = app.textViews["journal-editor"], canvas = app.scrollViews["journal-canvas"]
    listening(app)
    app.buttons["talk-stop"].tap()
    ended(app)
    XCTAssertTrue(editor.waitForValue(Self.taken))

    canvas.swipeDown(velocity: .slow)
    editor.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "The tap reached the page")
    XCTAssertTrue(editor.waitForValue(Self.taken), "The page holds \((editor.value as? String)?.count ?? 0) characters")
    XCTAssertFalse(app.buttons["talk-undo"].exists || app.buttons["Undo"].exists, "Nothing offers to take the words back")
  }

  func testARefusalAtThePressIsOneSentenceInTheBandAndTypingGoesOn() {
    let app = launch("offline")
    app.buttons["talk"].tap()
    XCTAssertTrue(band(app).waitForExistence(timeout: 10))
    XCTAssertTrue(band(app).staticTexts["Talk needs a connection. Typing works offline."].exists)
    XCTAssertEqual(app.buttons["talk-band-action"].label, "Dismiss")
    XCTAssertFalse(app.buttons["talk-stop"].exists || app.talkLine.exists, "The microphone never opened")
    app.buttons["talk-band-action"].tap()
    XCTAssertTrue(band(app).waitForNonExistence(timeout: 5))
    app.buttons["talk"].tap()
    XCTAssertTrue(band(app).waitForExistence(timeout: 10), "Each press says its own answer")
    XCTAssertTrue(app.buttons["write-today"].isEnabled)
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
  }

  func testTalkSignedOutOpensTheSignInDoorAndGoesOnToTheChecksAfterSignIn() {
    let app = launch("signed-out")
    app.buttons["talk"].tap()
    XCTAssertTrue(app.staticTexts["Talk is part of Windmill One."].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Sign in to use it on an account that has it."].exists)
    XCTAssertFalse(band(app).exists, "Signed out, the press opens the door and the room says nothing")
    app.buttons["email-sign-in"].tap()
    let address = app.textFields["email-address"]
    XCTAssertTrue(address.waitForExistence(timeout: 5)); address.tap(); address.typeText("talk-door@example.com")
    app.buttons["Send code"].tap()
    let code = app.textFields["email-code"]
    XCTAssertTrue(code.waitForExistence(timeout: 10)); code.tap(); code.typeText("482913")
    if app.alerts.buttons["Add"].waitForExistence(timeout: 10) { app.alerts.buttons["Add"].tap() }
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 20), "After sign-in Talk goes on to the checks and opens the take")
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
  }

  func testLeavingTheAppEndsTheTakeWithItsWordsAndSaysSoOnReturn() {
    let app = launch("words")
    listening(app)
    XCUIDevice.shared.press(.home)
    XCTAssertTrue(app.wait(for: .runningBackgroundSuspended, timeout: 15) || app.wait(for: .runningBackground, timeout: 5))
    app.activate()
    XCTAssertTrue(band(app).waitForExistence(timeout: 20))
    XCTAssertTrue(band(app).staticTexts["Talk stopped when you left Windmill."].exists)
    XCTAssertEqual(app.buttons["talk-band-action"].label, "Dismiss")
    XCTAssertFalse(app.buttons["talk-stop"].exists)
    let value = app.textViews["journal-editor"].value as? String ?? ""
    XCTAssertTrue(value.hasPrefix(Self.settled), "The take keeps the words it had")

    app.buttons["talk-band-action"].tap()
    XCTAssertTrue(band(app).waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(value), "and the dismiss leaves them on the page")
  }

  // Another room in front during a take, here by a workout's link, ends it as Stop does: the microphone is not left open
  // with no Stop on screen, its words stay, and on return no band stands (R-15).
  func testAnotherRoomDuringATakeEndsItWithItsWordsAndNoBandOnReturn() {
    let app = launch("words")
    listening(app)
    XCUIDevice.shared.system.open(URL(string: "windmill://workout")!)
    let open = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Open"]
    if open.waitForExistence(timeout: 5) { open.tap() }
    XCTAssertTrue(app.textViews["journal-editor"].waitForNonExistence(timeout: 10))
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 10)); menu.tap()
    let journal = app.roomItem("Journal")
    XCTAssertTrue(journal.waitForHittable(timeout: 10)); journal.tap()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["talk"].waitForExistence(timeout: 10), "Talk stands at rest: the take ended when the room was left")
    XCTAssertFalse(app.buttons["talk-stop"].exists || app.talkLine.exists)
    XCTAssertTrue(editor.waitForValue(Self.taken, timeout: 20), "The page holds \((editor.value as? String)?.count ?? 0) characters")
    XCTAssertFalse(band(app).exists, "Leaving the room takes Talk's answer with it")
    XCTAssertTrue(app.buttons["write-today"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
  }

  // The longest control and the longest sentence, in the languages that run longest.
  func testAtTheLargestTextTheBandKeepsItsControlOverTheBar() {
    for (script, language) in [("microphone-off", "de"), ("limit", "ru")] {
      let app = launch(script, arguments: ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL", "-AppleLanguages", "(\(language))"])
      app.buttons["talk"].tap()
      XCTAssertTrue(band(app).waitForExistence(timeout: 45))
      let control = app.buttons["talk-band-action"], card = band(app)
      XCTAssertTrue(control.waitForHittable(timeout: 10))

      XCTAssertTrue(control.frame.minY >= card.frame.minY && control.frame.maxY <= app.buttons["talk"].frame.minY,
                    "\(script): the control stands at \(control.frame) in the band at \(card.frame) over the bar from \(app.buttons["talk"].frame.minY)")
      XCTAssertGreaterThanOrEqual(control.frame.height, 44)
      XCTAssertGreaterThanOrEqual(card.staticTexts.firstMatch.frame.height, 150, "\(script): three lines of the sentence stand over the control")
    }
  }

  // A finger beside Talk's glyph presses Talk as one on it does, and Write keeps the whole of its own place beside it. From iOS 26 on the
  // glyph stands in the middle of its place; below, at the trailing edge, where Write begins.
  func testAFingerBesideTalksGlyphPressesTalkAndWriteKeepsItsPlace() {
    let app = launch("offline")
    let talk = app.buttons["talk"].frame, write = app.buttons["write-today"].frame
    let glyph = if #available(iOS 26, *) { CGPoint(x: talk.midX, y: talk.midY) } else { CGPoint(x: talk.maxX - 9, y: talk.midY) }
    func tap(_ x: CGFloat, _ y: CGFloat) { app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y)).tap() }

    let beside = [("left of", -18.0, 0.0), ("above", 0, -18), ("below", 0, 18)]
    let missed = beside.filter { _, x, y in
      tap(glyph.x + x, glyph.y + y)
      guard band(app).waitForExistence(timeout: 5) else { return true }
      app.buttons["talk-band-action"].tap()
      XCTAssertTrue(band(app).waitForNonExistence(timeout: 5))
      return false
    }
    XCTAssertEqual(missed.map(\.0), [], "A finger 18 points from the glyph's middle presses nothing")

    tap(write.minX + 2, write.midY)
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "A finger at Write's leading edge writes")
    XCTAssertFalse(band(app).exists)
  }

  // The frames are held below iOS 26 only: from there on the system reports every key of the bar 38 points high, Write too, so a frame
  // tells nothing of touch there.
  func testAtTheLargestTextTalkAndStopKeepRoomForAFinger() {
    let app = launch("words", arguments: ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"])
    let talk = app.buttons["talk"].frame
    if #unavailable(iOS 26) { XCTAssertTrue(talk.width >= 44 && talk.height >= 44, "Talk is \(talk.width) by \(talk.height) points") }

    app.buttons["talk"].tap()
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 10))
    let stop = app.buttons["talk-stop"].frame
    if #unavailable(iOS 26) { XCTAssertTrue(stop.width >= 44 && stop.height >= 44, "Stop is \(stop.width) by \(stop.height) points") }

    app.buttons["talk-stop"].tap()
    ended(app)
  }
}
