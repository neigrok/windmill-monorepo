import XCTest

@MainActor final class JournalFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // Writing outlives a relaunch, and erasing every word removes the day after the next one; no scale is ever drawn.
  func testWritingPersistsAndErasingItRemovesTheDayAfterRelaunch() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "05-journal-first-open"]
    app.launch()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    let text = "A day to remove."
    app.buttons["write-today"].tap(); app.typeText(text)
    XCTAssertTrue(editor.waitForValue(text))
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.buttons["write-today"].waitForExistence(timeout: 5))
    let scales = NSPredicate(format: "label IN %@ OR label BEGINSWITH %@", ["Mood", "Energy", "How did today feel?"], "Clear ")
    XCTAssertEqual(app.descendants(matching: .any).matching(scales).count, 0)
    app.terminate(); app.launchArguments.append("-restore-board"); app.launch()
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    XCTAssertEqual(editor.value as? String, text)
    app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    app.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: text.count))
    XCTAssertTrue(editor.waitForValue(""))
    app.buttons["done-writing"].tap()
    app.terminate(); app.launch()
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    XCTAssertEqual(editor.value as? String, "")
    XCTAssertFalse(app.buttons["Keep it"].exists)
    XCTAssertEqual(app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", "journal-day-")).count, 0)
  }

  // The room menu leaves with the keyboard and comes back with it, and the foot of the page stands where it stood (J.2).
  func testTheRoomMenuLeavesWhileWritingAndThePageStandsWhereItStood() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history"]
    app.launch()
    let editor = app.textViews["journal-editor"], write = app.buttons["write-today"]
    let rooms = app.buttons["room-menu"]
    XCTAssertTrue(write.waitForHittable(timeout: 20))
    XCTAssertTrue(rooms.isHittable)
    let standing = editor.frame

    write.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertTrue(rooms.waitForNonExistence(timeout: 5), "While writing only Done stands")
    XCTAssertTrue(app.buttons["done-writing"].isHittable)
    if #available(iOS 26, *) { XCTAssertFalse(write.exists, "Write leaves with the first press, its place in the bar kept") }

    app.buttons["done-writing"].tap()
    XCTAssertTrue(rooms.waitForHittable(timeout: 5))
    XCTAssertTrue(write.waitForHittable(timeout: 5))
    let settled = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in abs(editor.frame.maxY - standing.maxY) < 1 }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [settled], timeout: 5), .completed, "\(editor.frame) where \(standing) stood")
  }

  // Empty space writes only while today is on the screen, an earlier page never does, and with words selected the tap lets
  // go of them first (J.11).
  func testATapWritesOnlyWhileTodayIsOnTheScreenAndLetsGoOfSelectedWordsFirst() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history"]
    app.launch()
    let editor = app.textViews["journal-editor"], write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch
    XCTAssertTrue(write.waitForHittable(timeout: 20))
    let yesterday = app.descendants(matching: .any)["journal-day-\(EchoCanvas.day(offset: -1))"]
    let words = yesterday.textViews.firstMatch
    let below = editor.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9))

    words.tap()
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "An earlier page is only read")
    words.doubleTap()
    below.tap()
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "The tap lets go of the selected words")
    below.tap()
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "The next one writes")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))

    let scroll = app.scrollViews["journal-canvas"]
    for _ in 0..<5 { scroll.swipeDown(velocity: .fast) }
    XCTAssertFalse(editor.isHittable)
    scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()
    scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "Reading back, a stray tap writes nothing")
    XCTAssertFalse(editor.isHittable, "nor throws the reader to the end")
  }

  // At the largest text a long page is more than a hundred screens tall. A tap on it writes as on a short one, and a reader of the
  // pages above it stays in place.
  func testATapWritesOnAPageMoreThanAHundredScreensTall() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history-tall",
                           "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
    app.launch()
    let editor = app.textViews["journal-editor"], write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch
    let scroll = app.scrollViews["journal-canvas"], middle = scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    XCTAssertTrue(write.waitForHittable(timeout: 20))

    middle.tap()
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "The page on the screen is today's")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))

    app.descendants(matching: .any)["journal-day-\(EchoCanvas.day(offset: -6))"].tap()
    XCTAssertFalse(editor.isHittable, "An earlier page stands on the screen")
    middle.tap()
    scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5)).tap()
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "Reading back, a stray tap writes nothing")
    XCTAssertFalse(editor.isHittable, "nor throws the reader to the end")
  }

  // An earlier page's date, held, offers Copy and Delete Page alone; Delete Page asks once, naming the day, and the page it
  // removes stays gone after a relaunch (J.8, J.9).
  func testHoldingAnEarlierPagesDateDeletesThePageForGood() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history"]
    app.launch()
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 20))
    let day = EchoCanvas.day(offset: -1)
    let page = app.descendants(matching: .any)["journal-day-\(day)"], date = app.descendants(matching: .any)["journal-date-\(day)"]
    let delete = app.buttons["Delete Page"], final = app.staticTexts["You can’t undo this."]

    date.press(forDuration: 1.2)
    XCTAssertTrue(delete.waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["Copy"].exists)
    XCTAssertFalse(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Share")).first.exists)
    delete.tap()
    XCTAssertTrue(final.waitForExistence(timeout: 5))
    let question = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@ AND label CONTAINS %@", "Delete ", "25")).first
    XCTAssertTrue(question.exists, "The question names the day")
    app.cancelConfirmation()
    XCTAssertTrue(final.waitForNonExistence(timeout: 5))
    XCTAssertTrue(page.exists, "Called off, the page stays")

    date.press(forDuration: 1.2)
    XCTAssertTrue(delete.waitForHittable(timeout: 5)); delete.tap()
    XCTAssertTrue(final.waitForExistence(timeout: 5))
    delete.tap()
    XCTAssertTrue(page.waitForNonExistence(timeout: 5))
    app.terminate(); app.launchArguments.append("-restore-board"); app.launch()
    XCTAssertTrue(app.descendants(matching: .any)["journal-day-\(EchoCanvas.day(offset: -2))"].waitForExistence(timeout: 20))
    XCTAssertFalse(page.exists, "The page stays gone")
  }

  // Echoes unasked: the journal asks, blocking, a swipe down keeps it; Leave off opens the journal, and a relaunch does not ask.
  func testTheJournalAsksAboutEchoesOnceAndLeaveOffOpensIt() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "05-journal-first-open", "-ai-services-unasked", "echoes"]
    app.launch()
    let title = app.staticTexts["ai-consent-title"]
    let refuse = app.buttons["ai-consent-refuse"]
    XCTAssertTrue(title.waitForExistence(timeout: 30))
    XCTAssertEqual(title.label, "Turn on echoes?")
    XCTAssertEqual(refuse.label, "Leave off")
    XCTAssertTrue(app.buttons["ai-consent-turn-on"].exists && app.descendants(matching: .any)["ai-services-privacy"].exists)

    title.swipeDown(velocity: .fast)
    XCTAssertTrue(title.waitForExistence(timeout: 5))
    refuse.tap()
    XCTAssertTrue(title.waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.buttons["write-today"].waitForExistence(timeout: 10))

    app.terminate(); app.launchArguments.append("-restore-board"); app.launch()
    XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.buttons["write-today"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.staticTexts["ai-consent-title"].waitForExistence(timeout: 5))
  }

  // A page written signed out is kept by an email sign-in, backed up, signed out, and comes back with the same account.
  func testAnonymousKeepEmailBackupAndSignOutReturn() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "02a-where-to-start-signed-out"]
    app.launch()
    app.buttons["open-journal"].tap()
    let editor = app.textViews["journal-editor"]
    let page = "A page for tomorrow.\nAnother evening worth remembering."
    XCTAssertTrue(editor.waitForExistence(timeout: 10)); editor.tap(); editor.typeText(page)
    app.buttons["done-writing"].tap()
    // The page glides to its foot as the writing ends, and a tap on the moving button would fall beside it.
    let keep = app.buttons["Keep it"]
    var stood = CGRect.null
    XCTAssertTrue(keep.wait(timeout: 10) {
      guard let frame = try? keep.snapshot().frame else { return false }
      defer { stood = frame }
      return frame == stood
    })
    keep.tap()
    app.buttons["email-sign-in"].tap()
    let email = app.textFields["email-address"]
    XCTAssertTrue(email.waitForExistence(timeout: 5)); email.tap(); email.typeText("flow@example.com")
    XCTAssertTrue(email.waitForValue("flow@example.com"))
    app.buttons["Send code"].tap()
    let code = app.textFields["email-code"]
    XCTAssertTrue(code.waitForExistence(timeout: 5)); code.tap(); code.typeText("482913")
    app.openYou()
    XCTAssertTrue(app.staticTexts["Sam"].waitForExistence(timeout: 5), "You names the account, never You")
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 15))
    app.openAccount()
    app.buttons["sign-out"].tap()
    let signOut = app.alerts["Sign out?"]
    XCTAssertTrue(signOut.waitForExistence(timeout: 10))
    XCTAssertTrue(signOut.staticTexts["Your pages and log stay in your account and leave this phone."].exists)
    XCTAssertTrue(app.navigationBars["Account"].exists && !app.navigationBars["Sign out"].exists, "Sign out asks once, over Account")
    signOut.buttons["Cancel"].tap()
    app.buttons["sign-out"].tap()
    XCTAssertTrue(signOut.waitForExistence(timeout: 10))
    signOut.buttons["Sign out"].tap()
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 10))
    app.buttons["Sign in"].tap(); app.buttons["email-sign-in"].tap()
    XCTAssertTrue(email.waitForExistence(timeout: 5))
    XCTAssertEqual(email.value as? String, "Email address", "A finished sign-out leaves the address blank, its prompt alone")
    email.tap(); email.typeText("flow@example.com")
    XCTAssertTrue(email.waitForValue("flow@example.com"))
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 5)); code.tap(); code.typeText("482913")
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue(page, timeout: 15))
  }
}
