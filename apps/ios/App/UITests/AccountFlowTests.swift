import XCTest

// The phone's one account over its three rooms, each with a store and a service of its own (engine.md §7.10 One account
// change over the iPhone's stores), against the services the launch plays inside the app: what was made signed out stands in
// every room after a sign-in set aside and given up, joins the account by Add, and comes back whole after a sign-out. And what
// was typed outlives the app ended just as it left the front.
@MainActor final class AccountFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func testTheThreeRoomsKeepTheirWorkOnCancelJoinItOnAddAndBringItBackAfterASignOut() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "three-rooms"]
    app.launch()
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 60))
    app.buttons["write-today"].tap()
    app.typeText("A page on this phone.")
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue("A page on this phone."))
    app.buttons["done-writing"].tap()

    // Too long to be asked for by its name, which XCTest bounds at 128 characters.
    let question = app.alerts["Add to your account?"], everything = question.staticTexts.matching(NSPredicate(format: "label == %@",
      "This phone has 1 routine, 1 journal page and 1 roadmap from before you signed in. "
        + "Your account already has training, journal pages and roadmaps. Add them, or discard them from this phone.")).first
    app.openYou()
    signIn(app)
    XCTAssertTrue(question.waitForExistence(timeout: 60))
    XCTAssertTrue(everything.exists)
    question.buttons["Cancel sign-in"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 15))
    assertRooms(app, holdTheAccounts: false)

    // The question's Cancel sets the sign-in aside, to be finished in You; the Cancel there gives it up.
    app.openYou()
    XCTAssertTrue(app.buttons["auth-cancel"].waitForHittable(timeout: 10))
    app.buttons["auth-cancel"].tap()
    signIn(app)
    XCTAssertTrue(question.waitForExistence(timeout: 60))
    XCTAssertTrue(everything.exists, "The question after a Cancel names the same work")
    question.buttons["Add"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 30))
    assertRooms(app, holdTheAccounts: true)

    app.openYou()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 30))
    app.openAccount()
    app.buttons["sign-out"].tap()
    let signOut = app.alerts["Sign out?"]
    XCTAssertTrue(signOut.waitForExistence(timeout: 10))
    signOut.buttons["Sign out"].tap()
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 30))

    app.buttons["Sign in"].tap()
    signIn(app)
    assertRooms(app, holdTheAccounts: true)
  }

  // Nothing on the phone asks before the app goes, so the words typed last are kept as it leaves, and the app ended there
  // opens on them again: today's page, and a step's description.
  func testWhatWasTypedLastOutlivesTheAppEndedJustAsItLeft() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "three-rooms"]
    app.launch()
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 60))
    app.buttons["write-today"].tap()
    app.typeText("Typed as the phone rang")
    leaveAndEnd(app)
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue("Typed as the phone rang", timeout: 30))

    open("Roadmap", in: app)
    XCTAssertTrue(app.roadmapStep("Choose a sailing course").waitForHittable(timeout: 30))
    app.roadmapStep("Choose a sailing course").tap()
    XCTAssertTrue(app.roadmapStepPage("Choose a sailing course"))
    app.stepField("roadmap-step-description").tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    app.typeText(" Ask about Saturdays.")
    leaveAndEnd(app)
    let words = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "Ask about Saturdays.", "Ask about Saturdays."))
    if !words.first.waitForExistence(timeout: 10) {
      XCTAssertTrue(app.roadmapStep("Choose a sailing course").waitForHittable(timeout: 30))
      app.roadmapStep("Choose a sailing course").tap()
    }
    XCTAssertTrue(words.first.waitForExistence(timeout: 10))
  }

  // The app sent to the Home screen and ended at once, then opened again over what it kept.
  private func leaveAndEnd(_ app: XCUIApplication) {
    XCUIDevice.shared.press(.home)
    app.terminate()
    if !app.launchArguments.contains("-restore-board") { app.launchArguments.append("-restore-board") }
    app.launch()
  }

  private func signIn(_ app: XCUIApplication) {
    let email = app.textFields["email-address"], code = app.textFields["email-code"]
    XCTAssertTrue(app.buttons["email-sign-in"].waitForHittable(timeout: 10))
    app.buttons["email-sign-in"].tap()
    XCTAssertTrue(email.waitForExistence(timeout: 5))
    email.tap()
    // A sign-in given up leaves its address in the field.
    if email.value as? String != "sam@example.com" { email.typeText("sam@example.com") }
    XCTAssertTrue(email.waitForValue("sam@example.com"))
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 10))
    code.tap()
    code.typeText("482913")
  }

  // Each room as it lists what this phone made, and what the account held before only once it has joined.
  private func assertRooms(_ app: XCUIApplication, holdTheAccounts joined: Bool) {
    open("Journal", in: app)
    XCTAssertTrue(app.textViews["journal-editor"].waitForValue("A page on this phone.", timeout: 30))
    let yesterday = app.descendants(matching: .any)["journal-day-\(EchoCanvas.day(offset: -1))"]
    XCTAssertEqual(joined ? yesterday.waitForExistence(timeout: 30) : yesterday.exists, joined, "The account's page")

    open("Gym", in: app)
    app.tabBars.buttons["Routines"].tap()
    let accounts = row("Push A", in: app)
    XCTAssertTrue(row("Legs", in: app).waitForExistence(timeout: 30))
    XCTAssertEqual(joined ? accounts.waitForExistence(timeout: 30) : accounts.exists, joined, "The account's routine")

    open("Roadmap", in: app)
    let theirs = row("Learn to cook", in: app), sail = row("Learn to sail", in: app)
    XCTAssertTrue(theirs.waitForExistence(timeout: 30) || sail.exists)
    app.openRoadmapMenu(theirs.exists ? "Learn to cook" : "Learn to sail")
    app.buttons["All Roadmaps…"].tap()
    let listed = { (name: String) in
      app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-listed", name)).first
    }
    XCTAssertTrue(listed("Learn to cook").waitForExistence(timeout: 30))
    XCTAssertEqual(joined ? listed("Learn to sail").waitForExistence(timeout: 30) : listed("Learn to sail").exists, joined, "The account's roadmap")
    app.navigationBars["All Roadmaps"].buttons.firstMatch.tap()
  }

  private func row(_ name: String, in app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", name)).first
  }

  private func open(_ room: String, in app: XCUIApplication) {
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 30))
    if menu.label == room { return }
    menu.tap()
    XCTAssertTrue(app.roomItem(room).waitForHittable(timeout: 10))
    app.roomItem(room).tap()
    XCTAssertTrue(menu.wait(for: \.label, toEqual: room, timeout: 10))
  }
}
