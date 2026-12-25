import XCTest

// Gym Coach against a local stack (tools/coach-e2e/gym_stack.py): the backend signing passes and serving the gym
// through the sync engine and its Share door, the AI service, a provider the stack plays and one origin in front.
// Signed in to the stack's account, each turn runs on the phone on the Coach engine, every model round a call to the AI
// service: a question answered, a routine its call writes on the phone, a change proposed to it and applied, a question
// asked during a workout of that routine, the workout shared through the Share door, a picture, Stop, a round whose
// stream the origin cuts and the phone reads again, an app ended in its last round that reads the answer back when it
// opens again, an app ended as a question is typed that opens with it and its photo in the field, and a month's allowance
// used up that gives the question back. The tests run in order of their names, the allowance last, on one account, each in a
// conversation of its own.
@MainActor final class GymCoachIntegrationFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // The phone signed in to the stack's account, on a new chat, since the account keeps the conversation the test before
  // left on screen, reporting to the stack's Sentry; `again` opens the same phone after it was ended.
  func launch(_ arguments: [String] = [], again: Bool = false) throws -> XCUIApplication {
    let told = try stackVariables("WM_COACH_E2E_SERVER", "WM_COACH_E2E_SESSION", "WM_COACH_E2E_SENTRY", from: "tools/coach-e2e/gym_stack.py")
    let server = told[0], session = told[1], sentry = told[2]
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e-coach", "-server", server, "-telemetry", "-sentry-dsn", sentry, "-code-file", session,
                           "-AppleLocale", "en_US", "-AppleLanguages", "(en)"] + arguments + (again ? ["-restore-board"] : [])
    app.launch()
    let coach = app.tabBars.buttons["Coach"]
    XCTAssertTrue(coach.waitForExistence(timeout: 30)); coach.tap()
    if !again {
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.waitForHittable(timeout: 30)); history.tap()
      let fresh = app.buttons["coach-new-chat"]
      XCTAssertTrue(fresh.waitForExistence(timeout: 10) && fresh.wait(for: \.isEnabled, toEqual: true, timeout: 30)); fresh.tap()
    }
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 30))
    return app
  }

  func ask(_ question: String, _ app: XCUIApplication) {
    let field = app.descendants(matching: .any)["coach-question"]
    XCTAssertTrue(field.waitForHittable(timeout: 30)); field.tap(); field.typeText(question)
    let send = app.buttons["coach-send"]
    XCTAssertTrue(send.waitForHittable(timeout: 10)); send.tap()
  }

  func said(_ words: String, _ app: XCUIApplication) -> XCUIElement {
    app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", words)).first
  }

  func answered(_ app: XCUIApplication) {
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 30), "the turn ends")
  }

  func testAQuestionIsAnsweredAndItsCallsWriteOnThePhone() throws {
    let app = try launch()
    ask("How heavy should I squat?", app)
    XCTAssertTrue(said("Start with the empty bar", app).waitForExistence(timeout: 60), "the AI service's round answers the question")
    answered(app)

    ask("Make me a push day", app)
    XCTAssertTrue(said("Push day is in your routines.", app).waitForExistence(timeout: 60), "create_routine ran on the phone, and its result went back")
    answered(app)

    ask("Make Push day heavier", app)
    let proposal = app.descendants(matching: .any)["coach-proposal-header"]
    XCTAssertTrue(proposal.waitForExistence(timeout: 60), "the proposal its call placed")
    answered(app)
    let apply = app.buttons["coach-apply-proposal"]
    XCTAssertTrue(apply.waitForHittable(timeout: 10)); apply.tap()
    XCTAssertTrue(proposal.waitForValue("Applied", timeout: 30))

    // Coach is not offered a workout's writes, so the lifter trains the routine; the Share door answers for a workout the
    // server holds, so the workout is shared once it has synced.
    app.tabBars.buttons["Routines"].tap()
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Push day")).first
    XCTAssertTrue(routine.waitForExistence(timeout: 10)); routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10)); app.buttons["routine-start"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10)); app.buttons["workout-log"].tap()
    XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).first.waitForExistence(timeout: 10))

    // Coach over the workout answers as the tab does, its title the set that waits, and Back finds the rack with the load that was
    // being typed as Coach opened.
    app.typeLoad("62.5")
    let coach = app.buttons["workout-coach"]
    XCTAssertTrue(coach.waitForHittable(timeout: 10)); coach.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-waiting-set"].waitForExistence(timeout: 10))
    ask("How heavy should I squat?", app)
    XCTAssertTrue(said("Start with the empty bar", app).waitForExistence(timeout: 60), "a turn asked during the workout is answered")
    answered(app)
    app.leaveWorkoutCoach()
    XCTAssertTrue(app.textFields["workout-load"].waitForValue("62.5"))

    XCTAssertTrue(app.buttons["workout-finish"].waitForHittable(timeout: 10)); app.buttons["workout-finish"].tap()
    XCTAssertTrue(app.buttons["workout-done"].waitForExistence(timeout: 15)); app.buttons["workout-done"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 10))
    app.navigationBars.buttons["The log"].tap()
    let workout = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).first
    XCTAssertTrue(workout.waitForExistence(timeout: 30))
    XCTAssertTrue(workout.images["iphone"].waitForNonExistence(timeout: 30), "the workout reached the server")
    app.tabBars.buttons["Coach"].tap()
    ask("Share my last workout", app)
    XCTAssertTrue(said("/gym/shared/", app).waitForExistence(timeout: 60), "share_session went through the Share door and the model read its link")
    answered(app)
  }

  func testAPictureIsSeenAndStopEndsTheTurn() throws {
    let app = try launch(["-coach-draft-photo"])
    XCTAssertTrue(app.buttons["Remove photo"].waitForExistence(timeout: 20))
    ask("What is in this picture?", app)
    XCTAssertTrue(said("I see your picture", app).waitForExistence(timeout: 60), "the model copy went to the AI service and the round read it")
    answered(app)

    ask("Take your time", app)
    XCTAssertTrue(said("Let me", app).waitForExistence(timeout: 60))
    let stop = app.buttons["coach-stop"]
    XCTAssertTrue(stop.waitForHittable(timeout: 10)); stop.tap()
    let ending = app.staticTexts["coach-ending"]
    XCTAssertTrue(ending.waitForExistence(timeout: 60))
    XCTAssertEqual(ending.label, "Stopped.")
  }

  func testAConnectionLostMidRoundIsFoundAgain() throws {
    let app = try launch()
    ask("Lose the connection", app)
    XCTAssertTrue(said("and rest two days.", app).waitForExistence(timeout: 90), "the round read again from where its stream broke")
    answered(app)
    XCTAssertFalse(app.staticTexts["coach-ending"].exists, "the answer is whole")
    XCTAssertFalse(app.staticTexts["Reconnecting…"].exists)
  }

  func testAnAppEndedInItsLastRoundReadsItsAnswerBack() throws {
    let app = try launch()
    ask("Answer slowly", app)
    XCTAssertTrue(said("Rest", app).waitForExistence(timeout: 60))
    app.terminate()
    let again = try launch(again: true)
    let history = again.buttons["coach-history"]
    XCTAssertTrue(history.waitForHittable(timeout: 10)); history.tap()
    let row = again.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Answer slowly")).first
    XCTAssertTrue(row.waitForExistence(timeout: 10)); row.tap()
    XCTAssertTrue(said("sleep well tonight.", again).waitForExistence(timeout: 90), "the turn read its last round back from the AI service")
    answered(again)
    XCTAssertFalse(again.staticTexts["coach-ending"].exists, "the answer is whole")
  }

  func testAnAppEndedAsAQuestionIsTypedKeepsItAndItsPhoto() throws {
    let app = try launch(["-coach-draft-photo"])
    XCTAssertTrue(app.buttons["Enlarge photo"].waitForExistence(timeout: 20))
    let field = app.descendants(matching: .any)["coach-question"]
    XCTAssertTrue(field.waitForHittable(timeout: 10)); field.tap(); field.typeText("What is this machine?")
    XCTAssertTrue(field.waitForValue("What is this machine?"))
    app.terminate()

    let again = try launch(again: true)
    let history = again.buttons["coach-history"]
    XCTAssertTrue(history.waitForHittable(timeout: 10)); history.tap()
    let row = again.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "What is this machine?")).first
    XCTAssertTrue(row.waitForExistence(timeout: 10), "the draft waits in History"); row.tap()
    XCTAssertTrue(again.descendants(matching: .any)["coach-question"].waitForValue("What is this machine?"), "every letter was kept as it was typed")
    XCTAssertTrue(again.buttons["Enlarge photo"].waitForExistence(timeout: 10), "the photo beside it is still there to see")
  }

  func testTheAllowanceUsedUpGivesTheQuestionBack() throws {
    let app = try launch()
    ask("Use up my allowance", app)
    XCTAssertTrue(said("That was a long answer.", app).waitForExistence(timeout: 60))
    answered(app)
    ask("One more?", app)
    let notice = app.descendants(matching: .any)["coach-allowance"]
    XCTAssertTrue(notice.waitForExistence(timeout: 60))
    XCTAssertEqual(notice.staticTexts.firstMatch.label, "You have used all of your AI allowance.")
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForValue("One more?"), "the question is given back")
  }
}
