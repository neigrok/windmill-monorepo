import XCTest

final class ShellCaptures: DesignCapture {
  // Where to start?: the three windows, and at AX3 the rows that take their place.
  func welcome(_ look: Look) {
    let app = launch("shell-anonymous", look)
    XCTAssertTrue(app.staticTexts["Where to start?"].waitForExistence(timeout: 15))
    capture("shell-welcome-signed-out", look, app, settle: 1.5)
  }
  func testWelcome() { for look in Look.both { welcome(look) } }
  func testWelcomeAtAX3() { for look in Look.bothAtAX3 { welcome(look) } }

  // Every page at rest, whole, in any language: each Next lands on a page the control has not named before. Run on a 375 pt
  // phone for the -375 set.
  func onboarding(_ look: Look) {
    let app = launch("onboarding-fresh", look)
    var named: Set<String> = []
    for page in 1...4 {
      XCTAssertTrue(app.staticTexts["onboarding-title"].waitForExistence(timeout: 10))
      XCTAssertTrue(named.insert(app.pageIndicators["onboarding-page-control"].label).inserted)
      capture("shell-onboarding-\(page)", look, app, settle: 1.6)
      app.buttons["onboarding-next"].tap()
    }
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 10))
  }
  func testOnboarding() { for look in Look.both { onboarding(look) } }
  func testOnboardingAtAX3() { for look in Look.bothAtAX3 { onboarding(look) } }

  // 02b–02c: the returning account's arrival lands four pulls and holds, so its counts stand still for the capture.
  func testReturning() {
    for look in Look.both {
      let app = launch("02-returning-held", look)
      let signIn = app.buttons["Sign in"]
      XCTAssertTrue(signIn.waitForExistence(timeout: 60)); signIn.tap()
      XCTAssertTrue(app.staticTexts["Pick up where you left off"].waitForExistence(timeout: 5))
      capture("02b-pick-up-where-you-left-off", look, app)
      app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["restore-head"].waitForExistence(timeout: 30))
      XCTAssertTrue(app.descendants(matching: .any)["restore-gym"].exists)
      capture("02c-bringing-it-back", look, app, settle: 5)
      app.terminate()
    }
  }

  // S.3–S.7: You signed out with workouts on the phone, paused, the step that signs in again, and Account behind the name. S.17
  // is S.3 in Dark. You with Windmill One's row, S.1, S.2 and S.13–S.16, is `PlanCaptures`'.
  func launchYou(_ fixture: String, _ look: Look, arguments: [String] = []) -> XCUIApplication {
    let app = launch(fixture, look, arguments: arguments)
    app.openYou()
    return app
  }
  func testYou() {
    captureBoard("S.3-you-signed-out", in: Look.both + Look.bothAtAX5) { look in
      let app = launch("shell-anonymous", look, arguments: ["-gym-log-fixture"])
      openGymFromWelcome(app, opensOn: .coach)
      open(.log, app)
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch.waitForExistence(timeout: 20))
      app.openYou()
      XCTAssertTrue(app.staticTexts["Only on this phone"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("S.7-account-email-only") { look in
      let app = launch("24a", look, arguments: ["-apple-fixture", "linking"])
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 10))
      return app
    }
  }
  func testYouPaused() {
    captureBoard("S.4-you-paused") { look in
      let app = launchYou("auth-paused", look)
      XCTAssertTrue(app.buttons["sign-in-again"].waitForExistence(timeout: 30))
      return app
    }
    captureBoard("S.5-sign-in-again") { look in
      let app = launchYou("auth-paused", look)
      XCTAssertTrue(app.buttons["sign-in-again"].waitForHittable(timeout: 30)); app.buttons["sign-in-again"].tap()
      XCTAssertTrue(app.buttons["email-sign-in"].waitForHittable(timeout: 10))
      return app
    }
  }

  // S.11, S.12: the room menu, You last in it, at rest and while syncing is paused.
  func testRoomMenu() {
    for look in Look.both {
      let app = launch("shell-last-room", look)
      roomMenuOpen("S.11-room-menu", look, app, current: "Journal")
      app.terminate()

      let paused = launch("update-required", look)
      let alert = paused.alerts["Update required"]
      XCTAssertTrue(alert.waitForExistence(timeout: 20))
      alert.buttons["Keep working on this phone"].tap()
      XCTAssertTrue(alert.waitForNonExistence(timeout: 5))
      roomMenuOpen("S.12-room-menu-paused", look, paused, current: "Journal")
      paused.terminate()
    }
  }

  // 27a–27g: Delete account from Account, against the fake server; `-delete-fixture` holds the request or refuses it offline.
  func openDeletion(_ board: String, _ look: Look, _ fixture: String? = nil) -> XCUIApplication {
    let app = launch(board, look, arguments: ["-apple-fixture", "linking"] + (fixture.map { ["-delete-fixture", $0] } ?? []))
    app.openAccount()
    app.buttons["delete-account"].tap()
    XCTAssertTrue(app.textFields["delete-account-email"].waitForExistence(timeout: 10))
    return app
  }
  func type(_ app: XCUIApplication) {
    let field = app.textFields["delete-account-email"]
    field.tap(); field.typeText("sam@example.com")
    XCTAssertTrue(app.buttons["delete-account-confirm"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
  }
  func testDeleteAccount() {
    captureBoard("27a-delete-your-account") { look in openDeletion("24b", look) }
    captureBoard("27b-email-typed") { look in let app = openDeletion("24b", look); type(app); return app }
    captureBoard("27f-delete-with-unsent-changes") { look in
      let app = openDeletion("16e", look)
      XCTAssertTrue(app.staticTexts["3 changes on this phone haven’t been confirmed by your account. They are deleted too."].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("27g-email-typed-with-unsent-changes") { look in let app = openDeletion("16e", look); type(app); return app }
    captureBoard("27c-deleting") { look in
      let app = openDeletion("24b", look, "held"); type(app)
      app.buttons["delete-account-confirm"].tap()
      XCTAssertTrue(app.buttons["Deleting…"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("27d-account-deleted") { look in
      let app = openDeletion("24b", look); type(app)
      app.buttons["delete-account-confirm"].tap()
      XCTAssertTrue(app.staticTexts["Your account is deleted"].waitForExistence(timeout: 20))
      return app
    }
    captureBoard("27e-could-not-delete") { look in
      let app = openDeletion("24b", look, "offline"); type(app)
      app.buttons["delete-account-confirm"].tap()
      XCTAssertTrue(app.staticTexts["Couldn’t delete your account. Check your connection and try again."].waitForExistence(timeout: 20))
      return app
    }
  }

  // S.7, 24c, 24d: Account holding both ways to sign in, Remove Apple? and Apple ID already in use over it.
  func testHowYouSignIn() {
    captureBoard("S.7-account") { look in
      let app = launch("24b", look, arguments: ["-apple-fixture", "linking"])
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-method"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("24c-remove-apple") { look in
      let app = launch("24b", look, arguments: ["-apple-fixture", "linking"])
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-method"].waitForHittable(timeout: 10)); app.buttons["apple-method"].tap()
      XCTAssertTrue(app.buttons["Remove Apple"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("24d-apple-id-already-in-use") { look in
      let app = launch("24a", look, arguments: ["-apple-fixture", "taken"])
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 30)); app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.alerts["Apple ID already in use"].waitForExistence(timeout: 10))
      return app
    }
  }

  func testGymKeepAndSignIn() {
    for look in Look.both {
      let app = launch("keep-gym", look)
      XCTAssertTrue(app.staticTexts["Keep your log"].waitForExistence(timeout: 15))
      capture("gym-keep-sheet", look, app)
      app.buttons["email-sign-in"].tap()
      let email = app.textFields["email-address"]
      XCTAssertTrue(email.waitForExistence(timeout: 5))
      capture("gym-sign-in-email-address", look, app)
      email.typeText("you@example.com"); app.buttons["Send code"].tap()
      XCTAssertTrue(app.buttons["link-sign-in"].waitForExistence(timeout: 10))
      capture("shell-sign-in-code", look, app)
      app.buttons["link-sign-in"].tap()
      XCTAssertTrue(app.textFields["sign-in-link"].waitForExistence(timeout: 5))
      capture("shell-sign-in-link", look, app)
    }
  }

  // 22: the quick actions over Windmill's icon on the Home Screen, after a workout of Lower A.
  func testQuickActions() {
    let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    for look in Look.both {
      XCUIDevice.shared.appearance = look.appearance == .dark ? .dark : .light
      let app = launch("workout-planned", look)
      XCTAssertTrue(app.buttons["workout-finish"].waitForExistence(timeout: 10)); app.buttons["workout-finish"].tap()
      XCTAssertTrue(app.buttons["Done"].waitForExistence(timeout: 10)); app.buttons["Done"].tap()
      XCUIDevice.shared.press(.home)
      let icon = springboard.icons["Windmill"]
      XCTAssertTrue(icon.waitForExistence(timeout: 10)); icon.press(forDuration: 1.5)
      XCTAssertTrue(springboard.buttons["Start Lower A"].waitForExistence(timeout: 5))
      capture("22-quick-actions", look, springboard)
      XCUIDevice.shared.press(.home)
      app.terminate()
    }
    XCUIDevice.shared.appearance = .light
  }

  func testUpdateRequired() {
    for look in Look.both {
      let app = launch("update-required", look)
      let alert = app.alerts["Update required"]
      XCTAssertTrue(alert.waitForExistence(timeout: 20))
      capture("shell-update-required-alert", look, app)
      alert.buttons["Keep working on this phone"].tap()
      XCTAssertTrue(alert.waitForNonExistence(timeout: 5))
      app.openYou()
      XCTAssertTrue(app.staticTexts["Syncing paused"].waitForExistence(timeout: 5))
      capture("S.6-you-update-required", look, app)
      app.buttons["get-update"].tap()
      XCTAssertTrue(app.staticTexts["Couldn't open the update. Try again."].waitForExistence(timeout: 5))
      capture("shell-you-update-transient", look, app)
    }
  }

  func testUpdateAtSignIn() {
    for look in Look.both {
      let app = launch("update-sign-in", look)
      XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 20)); app.buttons["email-sign-in"].tap()
      let email = app.textFields["email-address"]
      XCTAssertTrue(email.waitForExistence(timeout: 5)); email.typeText("update@example.com")
      app.buttons["Send code"].tap()
      let code = app.textFields["email-code"]
      XCTAssertTrue(code.waitForExistence(timeout: 5)); code.typeText("482913")
      let alert = app.alerts["Update required"]
      XCTAssertTrue(alert.waitForExistence(timeout: 15))
      capture("shell-update-required-alert-signed-out", look, app)
      alert.buttons["Keep working on this phone"].tap()
      XCTAssertTrue(app.staticTexts["Finish signing in"].waitForExistence(timeout: 5))
      capture("shell-you-sign-in-pending-update", look, app)
    }
  }

  func testAppleLinkingSheets() {
    for look in Look.both {
      let app = launch("23-start", look, arguments: ["-apple-fixture", "linking"])
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 20))
      capture("shell-keep-sheet-apple-door", look, app)
      app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.staticTexts["Already on Windmill?"].waitForExistence(timeout: 5))
      capture("shell-apple-already-on-windmill", look, app)
      app.buttons["Use my account"].tap()
      XCTAssertTrue(app.staticTexts["Your Windmill email"].waitForExistence(timeout: 5))
      let field = app.textFields["email-address"]
      field.tap(); field.typeText("sam@example.com")
      capture("23b-your-windmill-email", look, app)
      app.buttons["Send code"].tap()
      XCTAssertTrue(app.textFields["email-code"].waitForExistence(timeout: 5))
      app.textFields["email-code"].tap(); app.textFields["email-code"].typeText("482913")
      XCTAssertTrue(app.staticTexts["Apple added"].waitForExistence(timeout: 5))
      capture("shell-apple-added-receipt", look, app, settle: 0.3)
      let adoption = app.alerts["Add to your account?"]
      XCTAssertTrue(adoption.waitForExistence(timeout: 10))
      capture("shell-adoption-alert", look, app)
      adoption.buttons["Discard"].tap()
      let discard = app.alerts["Discard 1 journal page?"]
      XCTAssertTrue(discard.waitForExistence(timeout: 5))
      capture("shell-discard-adoption-alert", look, app)
      discard.buttons["Cancel"].tap()
      XCTAssertTrue(adoption.waitForExistence(timeout: 5))
      adoption.buttons["Add"].tap()
      app.openYou()
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-method"].waitForHittable(timeout: 10)); app.buttons["apple-method"].tap()
      XCTAssertTrue(app.buttons["Remove Apple"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.staticTexts["You'll sign in with sam@example.com instead. Apple won't open this account."].exists)
      capture("shell-remove-apple-confirmation", look, app)
    }
  }

  // The sign-in question over Apple added, in each board's words, and its discard confirmation (23d–23j).
  func testAdoptionQuestions() {
    let boards = [
      ("23d", "23f", 3, 0, "This phone has 3 workouts from before you signed in. Your account already has training. Add them, or discard them from this phone.", "Discard 3 workouts?"),
      ("23g", "23h", 0, 3, "This phone has 3 journal pages from before you signed in. Your account already has journal pages. Add them, or discard them from this phone.", "Discard 3 journal pages?"),
      ("23i", "23j", 2, 3, "This phone has 2 workouts and 3 journal pages from before you signed in. Your account already has training and journal pages. Add them, or discard them from this phone.", "Discard 2 workouts and 3 journal pages?"),
    ]
    for (question, confirmation, workouts, pages, message, discardTitle) in boards {
      for look in Look.both {
        let app = launch("23d", look, arguments: ["-apple-fixture", "linking", "-adoption-workouts", "\(workouts)", "-adoption-pages", "\(pages)"])
        let adoption = app.alerts["Add to your account?"]
        XCTAssertTrue(adoption.waitForExistence(timeout: 30))
        XCTAssertTrue(adoption.staticTexts.matching(NSPredicate(format: "label == %@", message)).firstMatch.exists)
        capture("\(question)-add-to-your-account", look, app)
        adoption.buttons["Discard"].tap()
        let discard = app.alerts[discardTitle]
        XCTAssertTrue(discard.waitForExistence(timeout: 5))
        XCTAssertTrue(discard.staticTexts["They are deleted from this phone. You can’t undo this."].exists)
        capture("\(confirmation)-discard", look, app)
        app.terminate()
      }
    }
  }

  func testSignOutQuestions() {
    for (board, fixture, message) in [("16c-sign-out", "24b", "Your pages and log stay in your account and leave this phone."),
      ("16e-sign-out-unconfirmed", "16e", "3 changes haven’t been confirmed by your account yet. Keep them on this phone until you sign in again, or discard them from this phone.")] {
      captureBoard(board) { look in
        let app = launch(fixture, look, arguments: ["-apple-fixture", "linking"])
        app.openAccount()
        app.buttons["sign-out"].tap()
        let alert = app.alerts["Sign out?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 15))
        XCTAssertTrue(alert.staticTexts.matching(NSPredicate(format: "label == %@", message)).firstMatch.exists)
        return app
      }
    }
  }

  func testAppleRecoveryScreens() {
    for look in Look.both {
      var app = launch("23-start", look, arguments: ["-apple-fixture", "linking"])
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 20)); app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.buttons["Use my account"].waitForExistence(timeout: 5)); app.buttons["Use my account"].tap()
      let email = app.textFields["email-address"]
      XCTAssertTrue(email.waitForExistence(timeout: 5)); email.tap(); email.typeText("sam@icloud.com")
      app.buttons["Send code"].tap()
      let code = app.textFields["email-code"]
      XCTAssertTrue(code.waitForExistence(timeout: 5)); code.tap(); code.typeText("482913")
      XCTAssertTrue(app.staticTexts["No account at this email"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.buttons["Try another email"].exists)
      capture("shell-apple-no-account", look, app)

      app = launch("23-start", look, arguments: ["-apple-fixture", "expired"])
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 20)); app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.staticTexts["Continue with Apple again"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.buttons["apple-sign-in"].exists && app.buttons["email-sign-in"].exists)
      capture("shell-apple-expired", look, app)

      app = launch("23-start", look, arguments: ["-apple-fixture", "hello-failure"])
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 20)); app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.buttons["Create account"].waitForExistence(timeout: 5)); app.buttons["Create account"].tap()
      XCTAssertTrue(app.buttons["auth-retry"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.staticTexts["Finish signing in"].exists)
      capture("shell-authenticated-sign-in-pending", look, app)

      app = launch("24a", look, arguments: ["-apple-fixture", "taken"])
      app.openAccount()
      XCTAssertTrue(app.buttons["apple-sign-in"].waitForExistence(timeout: 20)); app.buttons["apple-sign-in"].tap()
      XCTAssertTrue(app.alerts["Apple ID already in use"].waitForExistence(timeout: 5))
      capture("shell-apple-identity-in-use-alert", look, app)
    }
  }
}
