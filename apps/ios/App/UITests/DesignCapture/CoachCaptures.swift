import XCTest

final class CoachCaptures: DesignCapture {
  func ask(_ question: String, _ app: XCUIApplication) {
    let field = app.descendants(matching: .any)["coach-question"]
    field.tap(); field.typeText(question)
    app.buttons["coach-send"].tap()
  }

  func testSignedOut() {
    for look in Look.both {
      let app = launch("shell-last-room", look)
      openGymFromJournal(app, opensOn: .coach)
      XCTAssertTrue(app.staticTexts["coach-greeting"].waitForExistence(timeout: 15))
      capture("01.1-coach-greeting-signed-out", look, app)
      app.buttons["you"].tap()
      reach(app.buttons["settings-connected-log"], app).tap()
      XCTAssertTrue(app.buttons["coach-connect-tool"].waitForExistence(timeout: 5))
      capture("gym-coach-connected-log-signed-out", look, app)
    }
  }

  func testGreetingSignedIn() {
    captureBoard("01.2-coach-greeting-signed-in") { look in
      let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-setup-fixture"])
      openGymFromJournal(app, opensOn: .coach)
      let capabilities = app.descendants(matching: .any)["coach-capabilities"]
      XCTAssertTrue(capabilities.waitForExistence(timeout: 15))
      let signedIn = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", "Changes — ask me, and I suggest changes to your routines."), object: capabilities)
      XCTAssertEqual(XCTWaiter.wait(for: [signedIn], timeout: 15), .completed)
      return app
    }
  }

  // 01.18: a draft a signed-out start left on this phone waits under the greeting.
  func testSetupStates() {
    captureBoard("01.18-draft-kept") { look in
      let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-setup-fixture", "-coach-kept-draft"])
      openGymFromJournal(app, opensOn: .coach)
      XCTAssertTrue(app.buttons["Continue saved draft"].waitForExistence(timeout: 15))
      return app
    }
  }

  func testPhotoDraft() {
    captureBoard("01.4-coach-photo-signed-out") { look in
      let app = launch("shell-last-room", look, arguments: ["-coach-draft-photo"])
      openGymFromJournal(app, opensOn: .coach)
      typeOverPhoto(app)
      return app
    }
    captureBoard("01.5-coach-photo-signed-in") { look in
      let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-setup-fixture", "-coach-draft-photo"])
      openGymFromJournal(app, opensOn: .coach)
      typeOverPhoto(app)
      return app
    }
  }
  // The draft photo stands in the field; the question goes in under it with the keyboard up.
  func typeOverPhoto(_ app: XCUIApplication) {
    XCTAssertTrue(app.buttons["Remove photo"].waitForExistence(timeout: 15))
    let field = app.descendants(matching: .any)["coach-question"]
    field.tap(); field.typeText("My program, 3 days a week")
    XCTAssertTrue(app.buttons["coach-send"].waitForExistence(timeout: 5))
  }

  func testEmpty() {
    captureBoard("08.1-coach-empty") { look in launchSignedInCoach(look) }
  }

  func testConversation() {
    for look in Look.both {
      let app = launchSignedInCoach(look, arguments: ["-coach-draft-photo"])
      app.buttons["you"].tap()
      reach(app.buttons["settings-connected-log"], app).tap()
      XCTAssertTrue(app.staticTexts["Claude Desktop"].waitForExistence(timeout: 5))
      capture("gym-coach-connected-log", look, app)
      app.buttons["coach-connected-how"].tap()
      XCTAssertTrue(app.navigationBars["How this works"].waitForExistence(timeout: 5))
      capture("gym-coach-connected-log-details", look, app)
      back(app); back(app); closeSheet(app)
      let question = app.descendants(matching: .any)["coach-question"]
      XCTAssertTrue(question.waitForExistence(timeout: 5)); question.tap(); question.typeText("Is Push A still doing anything?")
      capture("gym-coach-composing", look, app)
      app.buttons["coach-send"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      let photo = app.buttons["Enlarge photo"].firstMatch
      for _ in 0..<4 where !photo.isHittable { app.scrollViews.firstMatch.swipeDown() }
      capture("gym-coach-conversation-top", look, app)
      XCTAssertTrue(photo.waitForExistence(timeout: 5)); photo.tap()
      let cover = app.descendants(matching: .any)["coach-photo-cover"]
      XCTAssertTrue(cover.waitForExistence(timeout: 5))
      capture("gym-coach-photo", look, app)
      cover.swipeDown(velocity: .fast)
      XCTAssertTrue(cover.waitForNonExistence(timeout: 5))
      let sources = app.buttons["coach-read-receipt"]
      XCTAssertTrue(sources.wait(for: \.isHittable, toEqual: true, timeout: 5)); sources.tap()
      XCTAssertTrue(app.navigationBars["What Coach read"].waitForExistence(timeout: 5))
      capture("08.5-coach-what-coach-read", look, app)
      app.buttons["Close"].tap()
      XCTAssertTrue(app.navigationBars["What Coach read"].waitForNonExistence(timeout: 5))
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.wait(for: \.isHittable, toEqual: true, timeout: 5)); history.tap()
      XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 5))
      capture("gym-coach-history-one", look, app)
      let conversations = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Is Push A still doing anything?"))
      let conversation = conversations.firstMatch
      XCTAssertTrue(conversation.waitForExistence(timeout: 5))
      XCTAssertEqual(conversations.count, 1, "Local and server history describe one conversation identity")
      conversation.swipeLeft()
      XCTAssertTrue(app.buttons["trash-swipe"].waitForExistence(timeout: 5)); app.buttons["trash-swipe"].tap()
      XCTAssertTrue(app.alerts["Delete this conversation?"].buttons["Delete"].waitForExistence(timeout: 5))
      capture("gym-coach-history-delete-confirmation", look, app)
      app.alerts["Delete this conversation?"].buttons["Delete"].tap()
      XCTAssertTrue(conversation.waitForNonExistence(timeout: 5))
      XCTAssertFalse(app.buttons["coach-engine-undo"].exists)
      capture("gym-coach-history-deleted", look, app)
    }
  }

  // Ask a board's question and wait for its card to settle at the conversation's end.
  func askBoard(_ board: String, _ question: String, _ look: Look, arguments: [String] = []) -> XCUIApplication {
    let app = launchSignedInCoach(look, arguments: ["-coach-board", board] + arguments)
    ask(question, app)
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    return app
  }
  // Open the rest of the changes, then drag until the card's decisions stand over the composer, both in reach.
  func expandCard(_ app: XCUIApplication) {
    let expand = app.buttons["coach-proposal-expand"]
    XCTAssertTrue(expand.waitForExistence(timeout: 5)); expand.tap()
    XCTAssertTrue(expand.waitForLabel("Show less", timeout: 5))
    let apply = app.buttons["coach-apply-proposal"], reject = app.buttons["coach-reject-proposal"]
    for _ in 0..<10 where !(apply.isHittable && reject.isHittable) { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
    XCTAssertTrue(apply.isHittable && reject.isHittable, "Apply and Reject both stand in reach")
  }

  func testProposalPending() {
    captureBoard("08.2-coach-proposal-pending") { look in askBoard("change", "Is Push A still doing anything?", look) }
    captureBoard("08.3-coach-proposal-expanded", in: Look.both + Look.bothAtAX3) { look in
      let app = askBoard("change", "Is Push A still doing anything?", look)
      expandCard(app)
      return app
    }
  }

  func testMarkdownAnswer() {
    captureBoard("08.10-coach-markdown") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-markdown"])
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-read-receipt"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  func testStreaming() {
    captureBoard("08.11-coach-streaming") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-streaming"])
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-answer"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].exists)
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  func testFreshEntryWhileAnswering() {
    for look in Look.both {
      let app = launchSignedInCoach(look, arguments: ["-coach-streaming"])
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.buttons["coach-stop"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      open(.routines, app); open(.coach, app)
      XCTAssertTrue(app.buttons["coach-view-answer"].waitForExistence(timeout: 5))
      let field = app.descendants(matching: .any)["coach-question"]
      field.tap(); field.typeText("How was my week?")
      XCTAssertFalse(app.buttons["coach-send"].isEnabled)
      app.buttons["coach-keyboard-done"].tap()
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      capture("08.33-coach-fresh-pending", look, app)
      app.buttons["coach-history"].tap()
      XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 5))
      capture("08.34-coach-local-history", look, app)
    }
  }

  func testThinking() {
    captureBoard("01.6-coach-thinking") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-thinking", "-coach-draft-photo"])
      ask("My program, 3 days a week", app)
      XCTAssertTrue(app.buttons["Enlarge photo"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.descendants(matching: .any)["coach-typing"].exists)
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  func testRoutineSaved() {
    for look in Look.both {
      let app = launchSignedInCoach(look, arguments: ["-coach-created"])
      ask("Build me a routine.", app)
      XCTAssertTrue(app.buttons["Open routine · Push A"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      capture("gym-coach-routine-created", look, app)
    }
  }

  func testDecided() {
    captureBoard("08.12-coach-proposal-applied") { look in
      let app = askBoard("change", "Is Push A still doing anything?", look)
      reachDecision(app).tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Applied", timeout: 10))
      return app
    }
    captureBoard("08.13-coach-proposal-rejected") { look in
      let app = askBoard("change", "Is Push A still doing anything?", look)
      _ = reachDecision(app); app.buttons["coach-reject-proposal"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Rejected", timeout: 5))
      return app
    }
    captureBoard("08.14-coach-proposal-out-of-date") { look in
      let app = askBoard("routine-changed", "Is Push A still doing anything?", look)
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Out of date", timeout: 10))
      return app
    }
    captureBoard("08.28-coach-two-proposals") { look in
      let app = askBoard("two", "Is Push A still doing anything?", look)
      reachDecision(app).tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Applied", timeout: 10))
      ask("And Pull A?", app)
      XCTAssertTrue(app.buttons["coach-apply-proposal"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      for _ in 0..<4 where !app.buttons["coach-reject-proposal"].isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
      return app
    }
  }
  func testRoutineChanges() {
    captureBoard("08.15-coach-proposal-rename") { look in askBoard("rename", "Can Push A have a better name?", look) }
    captureBoard("08.16-coach-proposal-remove") { look in askBoard("remove", "Should I keep Arms?", look) }
    for look in Look.both {
      let app = askBoard("remove", "Should I keep Arms?", look)
      reachDecision(app).tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Removed", timeout: 10))
      capture("gym-coach-proposal-removal-applied", look, app)
      app.terminate()
    }
  }
  func testMovementChanges() {
    captureBoard("08.17-coach-proposal-add") { look in askBoard("add", "My shoulders feel tight.", look) }
    captureBoard("08.18-coach-proposal-remove-movement") { look in askBoard("drop", "Upright Row hurts my shoulder.", look) }
    captureBoard("08.19-coach-proposal-swap") { look in askBoard("swap", "I can’t do chin-ups yet.", look) }
    captureBoard("08.20-coach-proposal-move") { look in askBoard("move", "What should I do first?", look) }
  }
  func testTargetChanges() {
    captureBoard("08.21-coach-proposal-targets") { look in askBoard("targets", "Give me more work.", look) }
    captureBoard("08.22-coach-proposal-vary") { look in askBoard("vary", "Make the last set heavier.", look) }
    captureBoard("08.23-coach-proposal-ramp") { look in askBoard("ramp", "Warm up to your top set.", look) }
    captureBoard("08.24-coach-proposal-rest") { look in askBoard("rest", "Dips have no target.", look) }
  }
  func testLongFailureRetry() {
    captureBoard("08.27-coach-proposal-long", in: Look.both + Look.bothAtAX3) { look in
      let app = askBoard("long", "Rebuild Push A for strength", look)
      expandCard(app)
      return app
    }
    for look in Look.both {
      let app = askBoard("bench", "Is Push A still doing anything?", look, arguments: ["-coach-decision-unreachable"])
      let apply = reachDecision(app)
      apply.tap()
      XCTAssertTrue(apply.waitForLabel("Try again", timeout: 12))
      XCTAssertEqual(app.descendants(matching: .any)["coach-proposal-failure"].label, "No connection. Not applied.")
      capture("08.29-coach-proposal-apply-failed", look, app)
      apply.tap()
      XCTAssertTrue(apply.waitForLabel("Applying…", timeout: 5))
      capture("08.30-coach-proposal-applying", look, app, settle: 0.3)
      app.terminate()
    }
  }
  // A board where Coach writes while it answers: its card stands under the answer when the answer settles.
  func askWrite(_ board: String, _ question: String, _ card: String, _ look: Look) -> XCUIApplication {
    let app = launchSignedInCoach(look, arguments: ["-coach-board", board])
    ask(question, app)
    XCTAssertTrue(app.descendants(matching: .any)[card].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    return app
  }

  // The note's card reads the record the turn's call created: what Coach did, then the note's own title and body.
  func testWriteReceipts() {
    captureBoard("08.25-coach-saved-note", settle: 2) { look in
      let app = askWrite("note", "My left shoulder hurts on wide-grip bench.", "coach-saved-note", look)
      XCTAssertTrue(app.buttons["coach-saved-note"].label.hasPrefix("Saved a note"))
      XCTAssertTrue(app.buttons["coach-saved-note"].label.contains("Shoulder"))
      return app
    }
    captureBoard("08.32-copy-menu", settle: 1) { look in
      let app = askWrite("note", "My left shoulder hurts on wide-grip bench.", "coach-saved-note", look)
      app.descendants(matching: .any)["coach-answer"].firstMatch.press(forDuration: 1)
      XCTAssertTrue(app.buttons["Copy answer"].waitForExistence(timeout: 5))
      return app
    }
  }
  func testAccessStates() {
    captureBoard("08.6-coach-account-changing") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "account-changing"])
      XCTAssertTrue(app.staticTexts["Your account is changing. Your question is kept here."].waitForExistence(timeout: 15))
      XCTAssertEqual(app.descendants(matching: .any)["coach-question"].value as? String, "What should Thursday look like?", "The draft stays in the field")
      return app
    }
    captureBoard("08.7-coach-not-carried") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-unavailable"])
      ask("How is my training?", app)
      XCTAssertTrue(app.staticTexts["This Windmill does not have Coach. You can still read your log."].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("08.8-coach-daily-cap") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "stalled", "-coach-daily-cap"])
      ask("Bench has stalled for three weeks. Is Push A still doing anything?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-read-receipt"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-daily-cap"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.staticTexts["You can ask again later."].exists)
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      XCTAssertEqual(app.descendants(matching: .any)["coach-question"].value as? String, "What should Thursday look like?", "The refused question stays in the field")
      return app
    }
    captureBoard("08.31-coach-change-needs-account") { look in
      let app = XCUIApplication()
      app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-server", "https://gym.invalid", "-model-server",
                             "-coach-fixture", "-coach-board", "needs-account", "-AppleLocale", "en_US", "-AppleLanguages", "(en)"] + look.launchArguments
      app.launch()
      let field = app.descendants(matching: .any)["coach-question"]
      XCTAssertTrue(field.waitForExistence(timeout: 30))
      field.tap(); field.typeText("Make Push A harder")
      app.buttons["coach-send"].tap()
      XCTAssertTrue(app.buttons["coach-sign-in"].waitForExistence(timeout: 15))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  func testAllowanceUsed() {
    captureBoard("01.10-coach-allowance-signed-out") { look in
      let app = XCUIApplication()
      app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-server", "https://gym.invalid", "-model-server",
                             "-coach-fixture", "-coach-board", "squats", "-coach-allowance-spent", "-AppleLocale", "en_US", "-AppleLanguages", "(en)"] + look.launchArguments
      app.launch()
      XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 30))
      ask("How heavy should I start squats?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-answer"].waitForExistence(timeout: 15))
      ask("Swap chin-ups for pulldowns", app)
      XCTAssertTrue(app.buttons["coach-sign-in"].waitForExistence(timeout: 15))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
    captureBoard("01.11-coach-allowance-signed-in") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "squats", "-coach-allowance-spent"])
      ask("How heavy should I start squats?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-answer"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      ask("Swap chin-ups for pulldowns", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-allowance"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      XCTAssertFalse(app.buttons["coach-sign-in"].exists, "Signed in, a spent allowance offers no upgrade")
      return app
    }
  }

  func testHistory() {
    captureBoard("08.4-coach-history") { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-history"])
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.wait(for: \.isHittable, toEqual: true, timeout: 10)); history.tap()
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "My program")).firstMatch.waitForExistence(timeout: 10))
      app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Pull-ups")).firstMatch.swipeLeft()
      XCTAssertTrue(app.buttons["trash-swipe"].wait(for: \.isHittable, toEqual: true, timeout: 5))
      return app
    }
  }

  // A signed-in gym with no routines holds the signed-out answer an earlier version archived: Coach's drafts on one card.
  func askDrafts(_ look: Look, arguments: [String] = []) -> XCUIApplication {
    let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-setup-fixture", "-coach-archived-answer"] + arguments)
    openGymFromJournal(app, opensOn: .routines)
    open(.coach, app)
    // Entering the tab opens a fresh canvas; the archived answer is reopened from History.
    let history = app.buttons["coach-history"]
    XCTAssertTrue(history.waitForExistence(timeout: 15)); history.tap()
    let archived = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "My program")).firstMatch
    XCTAssertTrue(archived.waitForExistence(timeout: 10)); archived.tap()
    let apply = app.buttons["coach-save-routines"]
    XCTAssertTrue(apply.waitForExistence(timeout: 15))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
    return app
  }

  func testDrafts() {
    captureBoard("01.7-coach-drafts") { look in askDrafts(look) }
    captureBoard("01.14-coach-one-draft") { look in askDrafts(look, arguments: ["-coach-one-draft"]) }
    captureBoard("01.15-coach-drafts-rejected") { look in
      let app = askDrafts(look)
      app.buttons["coach-reject-routines"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-drafts-rejected"].waitForExistence(timeout: 5))
      return app
    }
  }

  func testDraftsSaved() {
    captureBoard("01.8-coach-drafts-saved") { look in
      let app = askDrafts(look)
      app.buttons["coach-save-routines"].tap()
      XCTAssertTrue(app.buttons["coach-created-setup-operation-2"].waitForExistence(timeout: 15))
      return app
    }
    captureBoard("01.9-coach-routine-summary") { look in
      let app = askDrafts(look)
      app.buttons["coach-save-routines"].tap()
      let first = app.buttons["coach-created-setup-operation-0"]
      XCTAssertTrue(first.waitForExistence(timeout: 15)); first.tap()
      XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10))
      return app
    }
  }

  func testAfterSignIn() {
    captureBoard("01.13-coach-after-sign-in") { look in
      let app = XCUIApplication()
      app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-server", "https://gym.invalid", "-model-server",
                             "-coach-fixture", "-coach-board", "after-sign-in", "-AppleLocale", "en_US", "-AppleLanguages", "(en)"] + look.launchArguments
      app.launch()
      XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 30))
      ask("Build me a three day full body program", app)
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "coach-created-")).firstMatch.waitForExistence(timeout: 30))
      app.buttons["you"].tap()
      XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 10)); app.buttons["email-sign-in"].tap()
      let address = app.textFields["email-address"]; address.tap(); address.typeText("after-sign-in-" + UUID().uuidString.prefix(8).lowercased() + "@example.com")
      app.buttons["Send code"].tap()
      let code = app.textFields["email-code"]; XCTAssertTrue(code.waitForExistence(timeout: 10)); code.tap(); code.typeText("482913")
      if app.alerts.buttons["Add"].waitForExistence(timeout: 15) { app.alerts.buttons["Add"].tap() }
      if app.buttons["Close"].waitForExistence(timeout: 3) { app.buttons["Close"].tap() }
      ask("Swap chin-ups for pulldowns", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 20))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      let reject = app.buttons["coach-reject-proposal"]
      for _ in 0..<4 where !reject.isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
      return app
    }
  }

  // The card's Apply, dragged into reach.
  func reachDecision(_ app: XCUIApplication) -> XCUIElement {
    let apply = app.buttons["coach-apply-proposal"]
    for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
    return apply
  }

  func testOffline() {
    for look in Look.both {
      let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-offline"])
      openGymFromJournal(app, opensOn: .routines)
      open(.coach, app)
      XCTAssertTrue(app.staticTexts["Coach needs a connection."].waitForExistence(timeout: 15))
      capture("gym-coach-offline", look, app)
    }
  }

  func testRemovalWait() {
    for look in Look.both {
      let app = launchSignedInCoach(look, arguments: ["-coach-removal", "-coach-decision-stall"])
      ask("Remove Push A.", app)
      let apply = app.buttons["coach-apply-proposal"]
      XCTAssertTrue(apply.waitForExistence(timeout: 10))
      for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp() }
      apply.tap()
      XCTAssertTrue(apply.waitForLabel("Removing…", timeout: 5))
      capture("gym-coach-removal-waiting", look, app)
      XCTAssertTrue(apply.waitForLabel("Try again", timeout: 25))
      capture("gym-coach-removal-still-waiting", look, app)
    }
  }

  // MARK: - The local Coach's states

  // A signed-out gym with its own workouts on this phone: Coach's answer and the receipt that counts them.
  func launchSignedOutCoach(_ look: Look, board: String) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e-anonymous-" + UUID().uuidString, "-server", "https://gym.invalid", "-model-server",
                           "-coach-fixture", "-coach-board", board, "-AppleLocale", "en_US", "-AppleLanguages", "(en)"] + look.launchArguments
    app.launch()
    // An empty gym opens on Coach; one the board seeded workouts into opens on Routines.
    if !app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 20) { open(.coach, app) }
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 10))
    return app
  }
  // The question's answer settles: the receipt row stands and Stop is gone.
  func askSettled(_ question: String, _ app: XCUIApplication) {
    ask(question, app)
    XCTAssertTrue(app.descendants(matching: .any)["coach-read-receipt"].waitForExistence(timeout: 15))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
  }
  // A second question Coach refuses: the notice stands at the conversation's end with the question kept in the field.
  func askRefused(_ question: String, _ app: XCUIApplication, door: String?) {
    let field = app.descendants(matching: .any)["coach-question"]
    field.tap(); field.typeText(question)
    app.buttons["coach-send"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-notice"].waitForExistence(timeout: 15))
    if let door { XCTAssertTrue(app.buttons[door].exists) }
    if app.keyboards.firstMatch.exists { app.buttons["coach-keyboard-done"].tap() }
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertEqual(field.value as? String, question, "The refused question stays in the field")
  }

  func testSignedOutReads() {
    captureBoard("01.19-coach-signed-out-reads", in: Look.dark) { look in
      let app = launchSignedOutCoach(look, board: "signed-out-reads")
      askSettled("How heavy should I start squats?", app)
      XCTAssertEqual(app.descendants(matching: .any)["coach-read-receipt"].label, "Read 2 workouts · 1 week")
      return app
    }
  }

  func testStepLine() {
    captureBoard("08.35-coach-step-line", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "steps"])
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-step-line"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.buttons["coach-stop"].exists)
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  func testWhatCoachUsed() {
    captureBoard("08.36-coach-what-coach-used", in: Look.dark) { look in
      let app = askBoard("change", "Is Push A still doing anything?", look)
      let sources = app.buttons["coach-read-receipt"]
      for _ in 0..<4 where !sources.isHittable { app.scrollViews.firstMatch.swipeDown(velocity: .slow) }
      XCTAssertTrue(sources.wait(for: \.isHittable, toEqual: true, timeout: 5)); sources.tap()
      XCTAssertTrue(app.navigationBars["What Coach read"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.staticTexts["What Coach used, in order"].exists && app.staticTexts["Read 1 workout"].exists)
      return app
    }
  }

  func testMadeMovement() {
    captureBoard("08.37-coach-made-movement", in: Look.dark) { look in
      let app = askWrite("movement", "Add incline dumbbell press to my movements. I go up in 2.5 kg steps.", "coach-made-movement", look)
      XCTAssertTrue(app.descendants(matching: .any)["coach-made-movement"].label.contains("Incline Dumbbell Press"))
      return app
    }
  }

  // Every send refused after an answer landed (08.38–08.45), the question kept in the field under the notice.
  func testSendRefusals() {
    let stalled = "Bench has stalled for three weeks. Is Push A still doing anything?", thursday = "What should Thursday look like?"
    captureBoard("08.38-coach-refused-no-connection", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "no-connection"])
      askSettled(stalled, app)
      askRefused(thursday, app, door: "coach-try-again")
      return app
    }
    captureBoard("08.40-coach-refused-log-arriving", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "log-arriving"])
      askSettled(stalled, app)
      askRefused(thursday, app, door: nil)
      return app
    }
    captureBoard("08.41-coach-refused-too-long", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "too-long"])
      askSettled(stalled, app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-too-long"].waitForExistence(timeout: 10))
      XCTAssertFalse(app.buttons["coach-send"].isEnabled)
      return app
    }
    captureBoard("08.42-coach-refused-invalid-installation", in: Look.dark) { look in
      let app = launchSignedOutCoach(look, board: "invalid-installation")
      askSettled("How heavy should I start squats?", app)
      askRefused(thursday, app, door: "coach-sign-in")
      return app
    }
    captureBoard("08.43-coach-refused-device-bound", in: Look.dark) { look in
      let app = launchSignedOutCoach(look, board: "device-bound")
      askSettled("How heavy should I start squats?", app)
      askRefused(thursday, app, door: "coach-sign-in")
      return app
    }
    captureBoard("08.44-coach-refused-free-month", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "free-month"])
      askSettled(stalled, app)
      askRefused(thursday, app, door: "coach-own-agent")
      // The day the server names, in the phone's own date order.
      let paused = app.descendants(matching: .any)["coach-notice"].staticTexts.firstMatch.label
      XCTAssertTrue(paused.hasPrefix("Coach is paused for everyone this month. It comes back on "), paused)
      return app
    }
    captureBoard("08.45-coach-refused-update-required", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "update-required"])
      askSettled(stalled, app)
      askRefused(thursday, app, door: "coach-update")
      return app
    }
  }

  // Every way a turn ends short of a whole answer (08.46–08.50): what arrived stays, with the board's line under it.
  func testEndedStates() {
    let thursday = "What should Thursday look like?"
    func ended(_ board: String, _ question: String, _ line: String, _ look: Look) -> XCUIApplication {
      let app = launchSignedInCoach(look, arguments: ["-coach-board", board])
      ask(question, app)
      let ending = app.staticTexts["coach-ending"]
      XCTAssertTrue(ending.waitForExistence(timeout: 15))
      XCTAssertEqual(ending.label, line)
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
    captureBoard("08.46-coach-ended-truncated", in: Look.dark) { look in ended("truncated", thursday, "Cut short. Ask Coach to go on.", look) }
    captureBoard("08.47-coach-ended-declined", in: Look.dark) { look in ended("declined", "Bench has stalled for three weeks. Is Push A still doing anything?", "Coach declined to answer this.", look) }
    captureBoard("08.48-coach-ended-failed", in: Look.dark) { look in ended("failed", thursday, "Coach couldn’t finish. Ask again.", look) }
    captureBoard("08.49-coach-ended-stopped", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "stopped"])
      ask(thursday, app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-made-movement"].waitForExistence(timeout: 15))
      XCTAssertTrue(app.buttons["coach-stop"].waitForExistence(timeout: 5)); app.buttons["coach-stop"].tap()
      let ending = app.staticTexts["coach-ending"]
      XCTAssertTrue(ending.waitForExistence(timeout: 10))
      XCTAssertEqual(ending.label, "Stopped.")
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
    // The app ended in the round whose stream broke: launched again, the turn reads its round back, finds it gone and ends.
    captureBoard("08.50-coach-ended-interrupted", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "interrupted"])
      ask(thursday, app)
      XCTAssertTrue(app.descendants(matching: .any)["coach-made-movement"].waitForExistence(timeout: 15))
      app.terminate(); app.launchArguments.append("-restore-board"); app.launch()
      // The phone opens again in the room it was left in.
      XCTAssertTrue(app.descendants(matching: .any)[GymTab.routines.screen].waitForExistence(timeout: 20))
      open(.coach, app)
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.wait(for: \.isHittable, toEqual: true, timeout: 10)); history.tap()
      let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", thursday)).firstMatch
      XCTAssertTrue(row.waitForExistence(timeout: 10)); row.tap()
      let ending = app.staticTexts["coach-ending"]
      XCTAssertTrue(ending.waitForExistence(timeout: 15))
      XCTAssertEqual(ending.label, "Interrupted. What arrived is kept.")
      XCTAssertFalse(app.buttons["coach-stop"].exists)
      return app
    }
  }

  func testAnsweringOnAnotherDevice() {
    captureBoard("08.51-coach-answering-elsewhere", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "another-device"])
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.wait(for: \.isHittable, toEqual: true, timeout: 10)); history.tap()
      let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Bench has stalled")).firstMatch
      XCTAssertTrue(row.waitForExistence(timeout: 10))
      XCTAssertTrue(row.label.contains("Answering"), row.label)
      row.tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-answering-elsewhere"].waitForExistence(timeout: 10))
      XCTAssertFalse(app.buttons["coach-stop"].exists)
      return app
    }
  }

  // The stream drops mid-answer and the turn reads its round's result from where it broke, its step line and Stop as before.
  func testResume() {
    captureBoard("08.52-coach-resumed", in: Look.dark) { look in
      let app = launchSignedInCoach(look, arguments: ["-coach-board", "resume"])
      ask("What should Thursday look like?", app)
      XCTAssertTrue(app.staticTexts["Reconnecting…"].waitForExistence(timeout: 15))
      XCTAssertTrue(app.staticTexts["Reconnecting…"].waitForNonExistence(timeout: 15))
      XCTAssertTrue(app.descendants(matching: .any)["coach-step-line"].exists && app.buttons["coach-stop"].exists)
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      return app
    }
  }

  // Push A's workout running, Coach opened from its toolbar on a fresh chat, then Close back to the rack exactly as it was.
  func openCoachOverTheWorkout(_ look: Look, board: String = "change") -> XCUIApplication {
    let app = launchSignedInCoach(look, arguments: ["-coach-board", board])
    open(.routines, app)
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Push A")).firstMatch
    XCTAssertTrue(routine.waitForExistence(timeout: 10)); routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10)); app.buttons["routine-start"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
    app.buttons["workout-weight-step-2"].tap()
    let weight = app.textFields["workout-load"].label, reps = app.buttons["workout-reps"].label
    let coach = app.buttons["workout-coach"]
    XCTAssertTrue(coach.wait(for: \.isHittable, toEqual: true, timeout: 5)); coach.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["coach-history"].exists && !app.descendants(matching: .any)["coach-proposal-header"].exists)
    app.buttons["coach-close"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForNonExistence(timeout: 5))
    XCTAssertEqual([app.textFields["workout-load"].label, app.buttons["workout-reps"].label], [weight, reps], "Close leaves the rack's draft as it was")
    XCTAssertTrue(app.buttons["workout-log"].isHittable)
    coach.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 10))
    return app
  }

  func testCoachOverTheWorkout() {
    captureBoard("08.54-coach-over-the-workout", settle: 1.5) { look in openCoachOverTheWorkout(look) }
    captureBoard("08.56-coach-routine-card-next-time", settle: 1.5) { look in
      let app = openCoachOverTheWorkout(look)
      ask("Is Push A still doing anything?", app)
      let header = app.descendants(matching: .any)["coach-proposal-header"]
      XCTAssertTrue(header.waitForExistence(timeout: 15))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      XCTAssertTrue(header.label.hasPrefix("Push A, ") && header.label.hasSuffix("suggested changes · next time"), header.label)
      if app.keyboards.firstMatch.exists { app.buttons["coach-keyboard-done"].tap() }
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      let bar = app.navigationBars["Coach"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
      bar.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)))
      RunLoop.current.run(until: Date().addingTimeInterval(1))
      XCTAssertLessThan(app.navigationBars["Coach"].frame.minY, app.frame.height / 4, "The sheet stands at its large detent")
      for _ in 0..<6 where header.frame.minY < app.navigationBars["Coach"].frame.maxY { app.scrollViews.firstMatch.swipeDown(velocity: .slow) }
      return app
    }
  }

  // Upper A's workout running with two bench sets logged, Coach opened over it and asked about the shoulder: the answer's
  // change to this workout, and with `workout-and-routine` a change to Upper A for next time beside it.
  func askOverUpperA(_ look: Look, board: String) -> XCUIApplication {
    let app = launchSignedInCoach(look, arguments: ["-coach-board", board])
    open(.routines, app)
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Upper A")).firstMatch
    XCTAssertTrue(routine.waitForExistence(timeout: 10)); routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10)); app.buttons["routine-start"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
    for _ in 0..<2 { app.buttons["workout-log"].tap(); RunLoop.current.run(until: Date().addingTimeInterval(0.6)) }
    let coach = app.buttons["workout-coach"]
    XCTAssertTrue(coach.wait(for: \.isHittable, toEqual: true, timeout: 5)); coach.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForExistence(timeout: 10))
    ask("Shoulder feels off on bench. What should I change today?", app)
    XCTAssertTrue(app.descendants(matching: .any)["coach-workout-proposal-header"].waitForExistence(timeout: 15))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    if app.keyboards.firstMatch.exists { app.buttons["coach-keyboard-done"].tap() }
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    return app
  }
  // The sheet at its large detent, the conversation dragged until `element` stands under its bar.
  func raise(_ app: XCUIApplication, showing element: XCUIElement) {
    let bar = app.navigationBars["Coach"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    bar.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)))
    RunLoop.current.run(until: Date().addingTimeInterval(1))
    XCTAssertLessThan(app.navigationBars["Coach"].frame.minY, app.frame.height / 4, "The sheet stands at its large detent")
    for _ in 0..<6 where element.frame.minY < app.navigationBars["Coach"].frame.maxY { app.scrollViews.firstMatch.swipeDown(velocity: .slow) }
  }

  func testWorkoutProposals() {
    captureBoard("08.56-coach-proposal-this-workout", settle: 1.5) { look in
      let app = askOverUpperA(look, board: "workout")
      let header = app.descendants(matching: .any)["coach-workout-proposal-header"]
      XCTAssertTrue(header.label == "This workout, 1 suggested change · now", header.label)
      raise(app, showing: app.descendants(matching: .any)["coach-answer"].firstMatch)
      return app
    }
    // Both waiting: this workout's Apply is the prominent one, the routine's waits for next time in glass (08.56P); then
    // this workout's applied, decided apart.
    captureBoard("08.56-coach-proposal-one-of-each", settle: 1.5) { look in
      let app = askOverUpperA(look, board: "workout-and-routine")
      let header = app.descendants(matching: .any)["coach-workout-proposal-header"]
      XCTAssertEqual(app.descendants(matching: .any)["coach-proposal-header"].label, "Upper A, 1 suggested change · next time")
      raise(app, showing: header)
      return app
    }
    captureBoard("08.56-coach-proposal-one-of-each-applied", settle: 1.5) { look in
      let app = askOverUpperA(look, board: "workout-and-routine")
      // The answer settles on the routine's card, this workout's under the bar: raise the sheet and bring it down to reach.
      let apply = app.buttons["coach-apply-workout-proposal"]
      raise(app, showing: apply)
      apply.tap()
      let header = app.descendants(matching: .any)["coach-workout-proposal-header"]
      XCTAssertTrue(header.waitForValue("Applied", timeout: 10))
      XCTAssertTrue(app.buttons["coach-apply-proposal"].isEnabled, "The routine's change is decided apart")
      XCTAssertEqual(app.descendants(matching: .any)["coach-proposal-header"].label, "Upper A, 1 suggested change · next time")
      raise(app, showing: header)
      return app
    }
    captureBoard("08.57-coach-proposal-out-of-date", settle: 1.5) { look in
      let app = askOverUpperA(look, board: "workout")
      app.buttons["coach-close"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForNonExistence(timeout: 5))
      for _ in 0..<2 where !app.movementHeader("Seated Cable Row").exists {
        app.descendants(matching: .any)["workout-current-set"].swipeLeft(); RunLoop.current.run(until: Date().addingTimeInterval(0.6))
      }
      XCTAssertTrue(app.movementHeader("Seated Cable Row").waitForExistence(timeout: 5))
      app.buttons["workout-log"].tap()
      app.buttons["workout-coach"].tap()
      XCTAssertTrue(app.buttons["coach-history"].waitForExistence(timeout: 10)); app.buttons["coach-history"].tap()
      let conversation = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Shoulder feels off on bench.")).firstMatch
      XCTAssertTrue(conversation.waitForExistence(timeout: 5)); conversation.tap()
      let header = app.descendants(matching: .any)["coach-workout-proposal-header"]
      XCTAssertTrue(header.waitForValue("Out of date", timeout: 10))
      XCTAssertEqual(app.staticTexts["coach-workout-proposal-out-of-date"].label, "You logged Seated Cable Row since this suggestion. Nothing was applied.")
      raise(app, showing: app.descendants(matching: .any)["coach-answer"].firstMatch)
      return app
    }
  }

  func testEmptyHistory() {
    captureBoard("08.53-coach-history-empty", in: Look.dark) { look in
      let app = launch("shell-last-room", look, arguments: ["-coach-fixture", "-coach-setup-fixture"])
      openGymFromJournal(app, opensOn: .coach)
      let history = app.buttons["coach-history"]
      XCTAssertTrue(history.wait(for: \.isHittable, toEqual: true, timeout: 15)); history.tap()
      XCTAssertTrue(app.staticTexts["No conversations yet.\nWhat you ask Coach on this phone is listed here."].waitForExistence(timeout: 10))
      return app
    }
  }
}
