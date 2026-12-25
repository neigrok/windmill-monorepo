import XCTest

// The build that ships, optimised and without a fixture in it, over an account that holds a year of work
// (tools/release-e2e): it signs in from a fresh install, opens again after an end, signs out and signs in again, and each
// time takes a line on today's page and shows the three rooms and a roadmap's Graph.
@MainActor final class ReleaseFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func testAGrownAccountSignsInOpensAgainSignsOutAndSignsInAgain() throws {
    let told = try stackVariables("WM_RELEASE_SERVER", "WM_RELEASE_EMAIL", "WM_RELEASE_CODE", from: "tools/release-e2e/drive_stack.py")
    let app = XCUIApplication()
    app.launchArguments = ["-server", told[0]]
    app.launch()
    if app.buttons["onboarding-exit"].waitForHittable(timeout: 60) { app.buttons["onboarding-exit"].tap() }
    signIn(app, email: told[1], code: told[2])
    visitEveryRoom(app, writing: "Written after the sign-in. ")

    app.terminate()
    app.launch()
    visitEveryRoom(app, writing: "Written after the end. ")
    app.buttons["sign-out"].tap()
    app.alerts["Sign out?"].buttons["Sign out"].tap()

    signIn(app, email: told[1], code: told[2])
    visitEveryRoom(app, writing: "Written after the second sign-in. ")
  }

  private func signIn(_ app: XCUIApplication, email address: String, code typed: String) {
    let email = app.textFields["email-address"], code = app.textFields["email-code"]
    XCTAssertTrue(app.buttons["Sign in"].waitForHittable(timeout: 30))
    app.buttons["Sign in"].tap()
    XCTAssertTrue(app.buttons["email-sign-in"].waitForHittable(timeout: 10))
    app.buttons["email-sign-in"].tap()
    XCTAssertTrue(email.waitForExistence(timeout: 10))
    email.tap()
    email.typeText(address)
    XCTAssertTrue(email.waitForValue(address))
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 30))
    code.tap()
    code.typeText(typed)
  }

  // A line written in Journal, Gym, and Roadmap with its Graph; then Account, once the account holds all of it.
  private func visitEveryRoom(_ app: XCUIApplication, writing line: String) {
    XCTAssertTrue(app.buttons["room-menu"].waitForHittable(timeout: 90), "a room stands")
    open("Journal", in: app)
    // Asked of an account once, over the page.
    if app.buttons["ai-consent-refuse"].waitForHittable(timeout: 15) { app.buttons["ai-consent-refuse"].tap() }
    write(line, in: app)

    open("Gym", in: app)
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForHittable(timeout: 30), "Gym stands")

    open("Roadmap", in: app)
    XCTAssertTrue(app.roadmapView("Graph").waitForHittable(timeout: 60), "the Board stands")
    app.roadmapView("Graph").tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-graph"].waitForExistence(timeout: 30), "the Graph stands")
    app.roadmapView("Board").tap()
    XCTAssertTrue(app.roadmapView("Graph").waitForHittable(timeout: 30), "the Board stands again")

    app.openYou()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 120), "the account holds everything")
    app.openAccount()
    XCTAssertTrue(app.buttons["sign-out"].waitForHittable(timeout: 10))
  }

  private func open(_ room: String, in app: XCUIApplication) {
    let menu = app.buttons["room-menu"]
    if menu.label == room { return }
    menu.tap()
    XCTAssertTrue(app.roomItem(room).waitForHittable(timeout: 30), room)
    app.roomItem(room).tap()
    XCTAssertTrue(menu.waitForLabel(room, timeout: 30), room)
  }

  // A tap into today's page itself, where the keyboard's coming once stopped the app.
  private func write(_ line: String, in app: XCUIApplication) {
    let page = app.textViews["journal-editor"]
    XCTAssertTrue(page.waitForHittable(timeout: 60), "today's page stands")
    page.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 30), "the keyboard comes")
    app.typeText(line)
    XCTAssertTrue(page.wait(timeout: 30) { page.words.contains(line) }, "the page takes the line")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 30), "the keyboard goes")
  }
}
