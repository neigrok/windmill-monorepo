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

  // Echoes unasked (ai-consent.md): the journal asks first, blocking, and a swipe down does not put the ask away; Leave off
  // opens the journal, and a launch after does not ask again.
  func testTheJournalAsksAboutEchoesOnceAndLeaveOffOpensIt() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "05-journal-first-open", "-ai-services-unasked", "echoes"]
    app.launch()
    let title = app.staticTexts["ai-consent-title"]
    let refuse = app.buttons["ai-consent-refuse"]
    XCTAssertTrue(title.waitForExistence(timeout: 30))
    XCTAssertEqual(title.label, "Turn on echoes?")
    XCTAssertEqual(refuse.label, "Leave off")
    XCTAssertTrue(app.buttons["ai-consent-turn-on"].exists && app.links["ai-services-privacy"].exists)

    title.swipeDown(velocity: .fast)
    XCTAssertTrue(title.waitForExistence(timeout: 5))
    refuse.tap()
    XCTAssertTrue(title.waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.buttons["write-today"].waitForExistence(timeout: 10))

    app.terminate(); app.launchArguments.append("-restore-board"); app.launch()
    XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.buttons["write-today"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.staticTexts["ai-consent-title"].exists)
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
    app.buttons["Keep it"].tap()
    app.buttons["email-sign-in"].tap()
    let email = app.textFields["email-address"]
    XCTAssertTrue(email.waitForExistence(timeout: 5)); email.tap(); email.typeText("flow@example.com")
    XCTAssertTrue(email.waitForValue("flow@example.com"))
    app.buttons["Send code"].tap()
    let code = app.textFields["email-code"]
    XCTAssertTrue(code.waitForExistence(timeout: 5)); code.tap(); code.typeText("482913")
    XCTAssertTrue(app.buttons["you"].waitForHittable(timeout: 10))
    app.buttons["you"].tap()
    XCTAssertTrue(app.staticTexts["Sam"].waitForExistence(timeout: 5), "You names the account, never You")
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 15))
    app.buttons["sign-out"].tap()
    let signOut = app.alerts["Sign out?"]
    XCTAssertTrue(signOut.waitForExistence(timeout: 10))
    XCTAssertTrue(signOut.staticTexts["Your pages and log stay in your account and leave this phone."].exists)
    XCTAssertTrue(app.navigationBars["You"].exists && !app.navigationBars["Sign out"].exists, "Sign out asks once, over You")
    signOut.buttons["Cancel"].tap()
    XCTAssertTrue(app.buttons["sign-out"].waitForExistence(timeout: 5))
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
