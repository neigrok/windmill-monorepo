import XCTest

// Roadmap Coach in the room (Roadmap · iOS section 11), on *Learn to sail* with Coach switched on and a turn played by the
// service a Debug launch plays: the boards of part 1, then part 2's proposals, their review and a photo, the New step form
// whose draft Coach fills (section 05), and section 12's review at the largest text and answer on iOS 18.
final class RoadmapCoachCaptures: DesignCapture {
  // The Board read, which shows once Up next heads it: at the largest text the groups below it stand past the fold.
  func coach(_ look: Look, board: String = "roadmap-learn-to-sail", arguments: [String] = []) -> XCUIApplication {
    let app = launch(board, look, arguments: ["-roadmap-coach", "on", "-coach-play", "-band-stands", "600"] + arguments)
    XCTAssertTrue(app.buttons["roadmap-group-upNext"].waitForExistence(timeout: 60))
    return app
  }

  func field(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["roadmap-coach-field"] }

  func ask(_ question: String, _ app: XCUIApplication) {
    XCTAssertTrue(field(app).waitForHittable(timeout: 10))
    field(app).tap()
    field(app).typeText(question + "\n")
  }

  // The answer has come and its turn has ended: the line of what Coach read stands under it once the turn's end is written.
  func answered(_ app: XCUIApplication) {
    XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch.waitForExistence(timeout: 30))
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-read"].firstMatch.waitForExistence(timeout: 30))
  }

  // 11.1: the composer focused, its suggestions above it and New step gone.
  func testComposerFocused() {
    captureBoard("11.1-roadmap-coach-composer-focused") { look in
      let app = coach(look)
      XCTAssertTrue(field(app).waitForHittable(timeout: 10))
      field(app).tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-suggestion"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 11.2: a turn running: the step line in the field's place and Stop.
  func testTurnRunning() {
    captureBoard("11.2-roadmap-coach-turn-running") { look in
      let app = coach(look)
      ask("Take your time", app)
      XCTAssertTrue(app.buttons["roadmap-coach-stop"].waitForExistence(timeout: 5))
      return app
    }
  }

  // 11.3: a subtask added from Read the wind's page, the band its receipt; 11.4: its Undo.
  func testDirectWrite() {
    captureBoard("11.3-roadmap-coach-direct-write") { look in
      let app = stepPage(look)
      ask("add a subtask: note the wind direction", app)
      XCTAssertTrue(app.staticTexts["Subtask added · Note the wind direction"].waitForExistence(timeout: 30))
      return app
    }
    captureBoard("11.4-roadmap-coach-undone") { look in
      let app = stepPage(look)
      ask("add a subtask: note the wind direction", app)
      XCTAssertTrue(app.buttons["roadmap-undo"].waitForHittable(timeout: 30))
      app.buttons["roadmap-undo"].tap()
      XCTAssertTrue(app.staticTexts["Undone"].waitForExistence(timeout: 30))
      return app
    }
  }

  func stepPage(_ look: Look) -> XCUIApplication {
    let app = coach(look)
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    circle(app)
    return app
  }

  // The sheet's grabber, above the middle of its title bar, dragged to the top: the sheet at large.
  func large(_ app: XCUIApplication) {
    let close = app.buttons["roadmap-coach-close"].firstMatch
    let grabber = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: close.frame.minY - 20))
    grabber.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)))
    let large = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in close.frame.minY < app.frame.height / 4 }, object: nil)
    XCTAssertEqual(XCTWaiter().wait(for: [large], timeout: 10), .completed)
  }

  // 11.3: on an Up next page the composer is a circle beside Complete until it is tapped.
  func circle(_ app: XCUIApplication) {
    XCTAssertTrue(app.buttons["roadmap-coach-circle"].waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-circle"].tap()
  }

  // 11.5: an answer in the sheet at medium over the live Board; 11.6: the thread at large with a second question; 11.6b: New
  // Chat; 11.8: What Coach Read; 11.7: History.
  func testConversation() {
    captureBoard("11.5-roadmap-coach-answer") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      return app
    }
    captureBoard("11.6-roadmap-coach-thread-at-large") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      ask("Is this realistic?", app)
      XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").element(boundBy: 1).waitForExistence(timeout: 30))
      large(app)
      return app
    }
    captureBoard("11.6b-roadmap-coach-new-chat") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      app.buttons["roadmap-coach-new-chat"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-suggestion"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("11.8-roadmap-coach-what-coach-read") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      app.descendants(matching: .any)["roadmap-coach-read"].tap()
      XCTAssertTrue(app.navigationBars["What Coach Read"].waitForExistence(timeout: 10))
      return app
    }
    // 11.7: the board's account has had five conversations, two about Read the wind, today and yesterday, one about every
    // roadmap and two about other roadmaps days before; What's next? is asked now.
    captureBoard("11.7-roadmap-coach-history") { look in
      let app = coach(look, board: "roadmap-coach-history")
      ask("What’s next?", app)
      answered(app)
      large(app)
      app.buttons["roadmap-coach-history"].tap()
      XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.staticTexts["Yesterday"].waitForExistence(timeout: 10) && app.staticTexts["Other conversations"].exists)
      return app
    }
  }

  // 11.6c: the thread keeps the direct writes, one of them undone, asked on Read the wind's page.
  func testThreadKeepsDirectWrites() {
    captureBoard("11.6c-roadmap-coach-thread-keeps-direct-writes") { look in
      let app = stepPage(look)
      ask("add a subtask: check the tide", app)
      XCTAssertTrue(app.buttons["roadmap-undo"].waitForHittable(timeout: 30))
      app.buttons["roadmap-undo"].tap()
      XCTAssertTrue(app.staticTexts["Undone"].waitForExistence(timeout: 30))
      circle(app)
      ask("add a subtask: note the wind direction", app)
      XCTAssertTrue(app.staticTexts["Subtask added · Note the wind direction"].waitForExistence(timeout: 30))
      circle(app)
      ask("How do I start?", app)
      answered(app)
      return app
    }
  }

  // 11.17: Ask Coach on a Board row opens the composer about the step.
  func testAskFromARow() {
    captureBoard("11.17-roadmap-coach-from-a-step") { look in
      let app = coach(look)
      app.roadmapStep("Read the wind").press(forDuration: 1)
      XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
      app.buttons["roadmap-ask-coach"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-suggestion"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 11.18: signed out, Coach completes a step and the Board's own sentence is the receipt.
  func testSignedOut() {
    captureBoard("11.18-roadmap-coach-signed-out") { look in
      let app = coach(look, board: "roadmap-signed-out")
      ask("I finished Read the wind", app)
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-band"].waitForExistence(timeout: 30))
      return app
    }
  }

  // 11.19a, 11.19b, 11.20: the allowance spent signed out and signed in, and the shared capacity used, each above the
  // composer with the question kept; 11.21: offline.
  func testAccessStates() {
    let states: [(String, String, [String])] = [
      ("11.19a-roadmap-coach-allowance-signed-out", "roadmap-signed-out", ["-coach-allowance", "spent"]),
      ("11.19b-roadmap-coach-allowance-signed-in", "roadmap-learn-to-sail", ["-coach-allowance", "spent"]),
      ("11.20-roadmap-coach-shared-capacity", "roadmap-learn-to-sail", ["-coach-allowance", "capacity"]),
    ]
    for (screen, board, arguments) in states {
      captureBoard(screen) { look in
        let app = coach(look, board: board, arguments: arguments)
        ask("Should I add a night sail?", app)
        XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-notice").firstMatch.waitForExistence(timeout: 30))
        return app
      }
    }
    captureBoard("11.21-roadmap-coach-offline") { look in
      let app = launch("roadmap-sync-offline", look, arguments: ["-roadmap-coach", "on", "-coach-play"])
      XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label ENDSWITH %@", "· Offline")).firstMatch.waitForExistence(timeout: 60))
      ask("Should I add a night sail?", app)
      XCTAssertTrue(app.staticTexts["Asking needs a connection."].waitForExistence(timeout: 30))
      return app
    }
  }

  // MARK: - Part 2: proposals, their review, and a photo

  func card(_ app: XCUIApplication) {
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-proposal"].firstMatch.waitForExistence(timeout: 30))
  }

  // The review of the pending card, opened from it once a scroll of the thread has put the keyboard away.
  func review(_ app: XCUIApplication) {
    app.descendants(matching: .any)["roadmap-coach-proposal"].firstMatch.swipeUp()
    XCTAssertTrue(app.buttons["roadmap-coach-review"].firstMatch.waitForHittable(timeout: 30))
    app.buttons["roadmap-coach-review"].firstMatch.tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-review-graph"].waitForExistence(timeout: 30))
  }

  // A conversation History lists, opened in the sheet a question raised.
  func history(_ question: String, _ app: XCUIApplication) {
    ask("What’s next?", app)
    answered(app)
    XCTAssertTrue(app.buttons["roadmap-coach-history"].waitForHittable(timeout: 30))
    app.buttons["roadmap-coach-history"].tap()
    let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", question)).firstMatch
    XCTAssertTrue(row.waitForHittable(timeout: 30))
    row.tap()
  }

  func proposed(_ look: Look, arguments: [String] = []) -> XCUIApplication {
    let app = coach(look, arguments: arguments)
    ask("Plan a supervised sail", app)
    card(app)
    return app
  }

  // 11.9: the card in the sheet; 11.9b: a newer proposal replaces it.
  func testProposalCard() {
    captureBoard("11.9-roadmap-coach-proposal") { look in proposed(look) }
    captureBoard("11.9b-roadmap-coach-proposal-replaced") { look in
      let app = proposed(look)
      ask("Add a night sail too", app)
      XCTAssertTrue(app.staticTexts["A newer suggestion replaced this one. Nothing was applied."].waitForExistence(timeout: 30))
      large(app)
      return app
    }
  }

  // 11.10: the review on the Graph; 11.11: its Changes; 11.11b: a removal's cost.
  func testReview() {
    captureBoard("11.10-roadmap-coach-review-graph") { look in
      let app = proposed(look)
      review(app)
      return app
    }
    captureBoard("11.11-roadmap-coach-review-changes") { look in
      let app = proposed(look)
      review(app)
      app.buttons["Changes"].tap()
      XCTAssertTrue(app.staticTexts["Requires changed"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("11.11b-roadmap-coach-removal-cost") { look in
      let app = coach(look)
      ask("Remove Rig the boat", app)
      card(app)
      review(app)
      app.buttons["Changes"].tap()
      XCTAssertTrue(app.staticTexts["Remove step"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 11.11c: the review over a step the other device deleted since the proposal.
  func testReviewOverAStepDeletedSince() {
    captureBoard("11.11c-roadmap-coach-review-step-deleted") { look in
      let app = coach(look, board: "roadmap-coach-proposal-deleted")
      XCTAssertTrue(app.staticTexts["2 of 7 done"].waitForExistence(timeout: 60))
      history("Plan a supervised sail", app)
      review(app)
      XCTAssertTrue(app.staticTexts["Rig the boat was deleted after this suggestion. Ask Coach for a new one."].waitForExistence(timeout: 10))
      return app
    }
  }

  // 11.12: applied, the band offering Undo; 11.24: applied, then undone; 11.13: rejected.
  func testDecisions() {
    captureBoard("11.12-roadmap-coach-applied") { look in
      let app = proposed(look)
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      XCTAssertTrue(app.staticTexts["Applied · 3 changes"].waitForExistence(timeout: 30))
      return app
    }
    captureBoard("11.24-roadmap-coach-applied-then-undone") { look in
      let app = proposed(look)
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      XCTAssertTrue(app.buttons["roadmap-undo"].waitForHittable(timeout: 30))
      app.buttons["roadmap-undo"].tap()
      let undone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", "Undone"),
                                             object: app.descendants(matching: .any)["roadmap-coach-proposal-outcome"].firstMatch)
      XCTAssertEqual(XCTWaiter().wait(for: [undone], timeout: 30), .completed)
      return app
    }
    captureBoard("11.13-roadmap-coach-rejected") { look in
      let app = proposed(look)
      XCTAssertTrue(app.buttons["roadmap-coach-reject"].firstMatch.waitForHittable(timeout: 10))
      app.buttons["roadmap-coach-reject"].firstMatch.tap()
      XCTAssertTrue(app.staticTexts["Rejected"].waitForExistence(timeout: 30))
      return app
    }
  }

  // 11.14: out of date, Rig the boat's description rewritten on the other device since; 11.14b to 11.14d: an Apply refused.
  func testOutOfDateAndRefused() {
    captureBoard("11.14-roadmap-coach-out-of-date") { look in
      let app = coach(look, board: "roadmap-coach-proposal-changed")
      history("Plan a supervised sail", app)
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      XCTAssertTrue(app.staticTexts["The roadmap changed since. Nothing was applied."].waitForExistence(timeout: 30))
      return app
    }
    let refusals: [(String, String, String)] = [
      ("11.14b-roadmap-coach-apply-arriving", "arriving", "Your roadmap is still arriving on this phone. Apply again in a moment."),
      ("11.14c-roadmap-coach-apply-held-delete", "heldDelete", "There’s room for these changes once your delete is final. Apply again in a moment."),
      ("11.14d-roadmap-coach-apply-roadmap-gone", "gone", "The roadmap was deleted elsewhere. Nothing was applied."),
    ]
    for (screen, refused, words) in refusals {
      captureBoard(screen) { look in
        let app = proposed(look, arguments: ["-coach-refuse", refused])
        review(app)
        app.buttons["roadmap-review-apply"].tap()
        XCTAssertTrue(app.staticTexts[words].waitForExistence(timeout: 10))
        return app
      }
    }
  }

  // 11.15: a proposal applied with no connection, the bar saying Offline.
  func testAppliedOffline() {
    captureBoard("11.15-roadmap-coach-applied-offline") { look in
      let app = coach(look, board: "roadmap-coach-proposal-offline")
      ask("What’s next?", app)
      answered(app)
      XCTAssertTrue(app.staticTexts["3 of 8 done · Offline"].waitForExistence(timeout: 30))
      XCTAssertTrue(app.buttons["roadmap-coach-history"].waitForHittable(timeout: 30))
      app.buttons["roadmap-coach-history"].tap()
      let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", "Plan a supervised sail")).firstMatch
      XCTAssertTrue(row.waitForHittable(timeout: 30))
      row.tap()
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      XCTAssertTrue(app.staticTexts["Applied · 3 changes"].waitForExistence(timeout: 30))
      return app
    }
  }

  // 11.16a: the attach menu; 11.16b: the photo in the draft; 11.16c: the proposal it becomes.
  func testPhoto() {
    func attached(_ look: Look) -> XCUIApplication {
      let app = coach(look, arguments: ["-coach-photo"])
      XCTAssertTrue(field(app).waitForHittable(timeout: 10))
      field(app).tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-attach"].firstMatch.waitForHittable(timeout: 10))
      app.descendants(matching: .any)["roadmap-coach-attach"].firstMatch.tap()
      XCTAssertTrue(app.buttons["Choose File"].waitForHittable(timeout: 10))
      return app
    }
    captureBoard("11.16a-roadmap-coach-attach-menu") { look in attached(look) }
    captureBoard("11.16b-roadmap-coach-photo-draft") { look in
      let app = attached(look)
      app.buttons["Choose File"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-photo"].waitForExistence(timeout: 10))
      field(app).typeText("Turn this into steps")
      return app
    }
    captureBoard("11.16c-roadmap-coach-photo-proposal") { look in
      let app = attached(look)
      app.buttons["Choose File"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-photo"].waitForExistence(timeout: 10))
      field(app).typeText("Turn this into steps\n")
      card(app)
      large(app)
      return app
    }
  }

  // 11.7b: History's swipe holds a conversation's delete, the band naming what went.
  func testHistoryDelete() {
    captureBoard("11.7b-roadmap-coach-history-deleted") { look in
      let app = coach(look, board: "roadmap-coach-history")
      ask("What’s next?", app)
      answered(app)
      large(app)
      app.buttons["roadmap-coach-history"].tap()
      let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", "What’s next?")).firstMatch
      XCTAssertTrue(row.waitForHittable(timeout: 10))
      row.swipeLeft()
      XCTAssertTrue(app.buttons["Delete"].waitForHittable(timeout: 10))
      app.buttons["Delete"].tap()
      XCTAssertTrue(app.staticTexts["Conversation deleted"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 11.22b: before Coach opens, an Up next step's page: Complete alone at its foot.
  func testStepPageBeforeCoachOpens() {
    captureBoard("11.22b-roadmap-coach-off-step-page") { look in
      let app = launch("roadmap-workspace", look, arguments: ["-roadmap-coach", "off"])
      XCTAssertTrue(app.buttons["roadmap-group-locked"].waitForExistence(timeout: 60))
      app.roadmapStep("Read the wind").tap()
      XCTAssertTrue(app.roadmapStepPage("Read the wind"))
      XCTAssertTrue(app.buttons["roadmap-complete"].waitForHittable(timeout: 10))
      return app
    }
  }

  // MARK: - Section 05: Coach fills the New step form

  // New Step from the foot, a name typed and the keyboard put away by its return, so the form's composer stands at its foot.
  func newStep(_ app: XCUIApplication, named name: String? = nil) {
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    app.buttons["roadmap-new-step"].tap()
    let field = app.descendants(matching: .any)["roadmap-form-name"]
    XCTAssertTrue(field.waitForHittable(timeout: 10))
    guard let name else { return }
    field.tap()
    field.typeText(name + "\n")
    XCTAssertTrue(field.waitForValue(name))
  }

  // *Draft this step* from the form's composer, with a name typed: Coach fills the rest.
  func drafted(_ look: Look) -> XCUIApplication {
    let app = coach(look)
    newStep(app, named: "Reefing basics")
    XCTAssertTrue(field(app).waitForHittable(timeout: 10))
    field(app).tap()
    XCTAssertTrue(app.buttons["Draft this step"].waitForHittable(timeout: 10))
    app.buttons["Draft this step"].tap()
    XCTAssertTrue(app.staticTexts["Draft updated"].waitForExistence(timeout: 30))
    return app
  }

  // 05.9: the draft Coach filled, Draft updated with Undo over the composer; 05.9b: its Undo, the sentence back in the field.
  func testFormFilled() {
    captureBoard("05.9-roadmap-form-coach-filled") { look in drafted(look) }
    captureBoard("05.9b-roadmap-form-coach-undone") { look in
      let app = drafted(look)
      app.buttons["roadmap-undo"].tap()
      XCTAssertTrue(field(app).waitForValue("Draft this step"))
      return app
    }
  }

  // 05.10b: the composer has the keyboard, with the attach circle and one suggestion.
  func testFormComposerFocused() {
    captureBoard("05.10b-roadmap-form-coach-composer") { look in
      let app = coach(look)
      newStep(app)
      XCTAssertTrue(field(app).waitForHittable(timeout: 10))
      field(app).tap()
      XCTAssertTrue(app.buttons["Draft this step"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 05.11: a question back; 05.11b: a fill refused, said in words, the typed name kept; 05.11c: a long answer in the sheet.
  func testFormAnswers() {
    let answers: [(String, String?, String)] = [
      ("05.11-roadmap-form-coach-question", nil, "Something for stronger wind"),
      ("05.11b-roadmap-form-coach-refused", "Reef", "Make it need and open Read the wind"),
    ]
    for (screen, name, sentence) in answers {
      captureBoard(screen) { look in
        let app = coach(look)
        newStep(app, named: name)
        ask(sentence, app)
        XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-words"].waitForExistence(timeout: 30))
        return app
      }
    }
    captureBoard("05.11c-roadmap-form-coach-long-answer") { look in
      let app = coach(look)
      newStep(app)
      ask("How do I practise reefing?", app)
      XCTAssertTrue(app.buttons["roadmap-coach-close"].waitForExistence(timeout: 30))
      XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch.waitForLabel(
        "Start on a calm day at the mooring, then reef under way in a light breeze. Practise the slab reef first: ease the vang, lower the "
          + "halyard to the mark, hook the tack, tension the reefing line, and hoist again. Time yourself, and repeat until it takes under two minutes. "
          + "Then try it on each tack, and once with someone else at the helm.", timeout: 30))
      return app
    }
  }

  // 05.12: Coach working: the step line and Stop, Create off, the form live.
  func testFormWorking() {
    captureBoard("05.12-roadmap-form-coach-working") { look in
      let app = coach(look)
      newStep(app, named: "Reefing basics")
      ask("Make it open Leave the dock", app)
      XCTAssertTrue(app.buttons["roadmap-coach-stop"].waitForExistence(timeout: 5))
      return app
    }
  }

  // 05.13: offline, the sentence kept and the room's one line over it; 05.14: the allowance used.
  func testFormAccess() {
    captureBoard("05.13-roadmap-form-coach-offline") { look in
      let app = launch("roadmap-sync-offline", look, arguments: ["-roadmap-coach", "on", "-coach-play"])
      XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label ENDSWITH %@", "· Offline")).firstMatch.waitForExistence(timeout: 60))
      newStep(app)
      ask("Reefing", app)
      XCTAssertTrue(app.staticTexts["Asking needs a connection."].waitForExistence(timeout: 30))
      return app
    }
    captureBoard("05.14-roadmap-form-coach-allowance") { look in
      let app = coach(look, arguments: ["-coach-allowance", "spent"])
      newStep(app)
      ask("Reefing", app)
      XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-notice").firstMatch.waitForExistence(timeout: 30))
      return app
    }
  }

  // 05.15: the form's conversation in History: a question back, a fill, and a turn cut short by closing the form.
  func testFormConversationInHistory() {
    captureBoard("05.15-roadmap-form-coach-history") { look in
      let app = coach(look)
      newStep(app)
      ask("Something for stronger wind", app)
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-words"].waitForExistence(timeout: 30))
      ask("Reefing", app)
      XCTAssertTrue(app.staticTexts["Draft updated"].waitForExistence(timeout: 30))
      ask("Make it open Leave the dock", app)
      XCTAssertTrue(app.buttons["roadmap-coach-stop"].waitForExistence(timeout: 5))
      app.buttons["roadmap-form-cancel"].tap()
      XCTAssertTrue(app.buttons["Discard"].waitForHittable(timeout: 10))
      app.buttons["Discard"].tap()
      history("Something for stronger wind", app)
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-stopped"].waitForExistence(timeout: 30))
      return app
    }
  }

  // MARK: - Section 12: the largest text and iOS 18

  // 12.4: the review on Changes at the largest text, Apply over Reject at its foot, each at the full width; and on its Graph,
  // which no board draws at that size, its legend one mark to a line.
  func testReviewAtLargestText() {
    captureBoard("12.4-roadmap-coach-review-graph", in: Look.bothAtAX5) { look in
      let app = proposed(look)
      review(app)
      XCTAssertTrue(app.staticTexts["New link"].waitForExistence(timeout: 10))
      targets([app.buttons["roadmap-review-apply"], app.buttons["roadmap-review-reject"]])
      return app
    }
    captureBoard("12.4-roadmap-coach-review", in: Look.bothAtAX5) { look in
      let app = proposed(look)
      review(app)
      app.buttons["Changes"].tap()
      XCTAssertTrue(app.staticTexts["Sail with an instructor"].waitForExistence(timeout: 10))
      targets([app.buttons["roadmap-review-apply"], app.buttons["roadmap-review-reject"]])
      return app
    }
  }

  // 12.10: 11.5's answer as iOS 18 draws the sheet at medium: full width and opaque, its Close a word.
  func testAnswerOnIOS18() throws {
    try requireIOS18(board: "12.10")
    captureBoard("12.10-roadmap-coach-answer") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      return app
    }
  }
}
