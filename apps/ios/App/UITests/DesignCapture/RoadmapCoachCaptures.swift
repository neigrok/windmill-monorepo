import XCTest

// Roadmap Coach over the whole screen (Roadmap · iOS F.11 to F.17, F.30, F.33 and F.34, and section 11 where section F draws nothing
// else), on *Learn to sail* with a turn played by the service a Debug launch plays: the chat, the foot while a turn runs and
// once it has ended, History, the access states, proposals with their review, a photo, and section 12's review at the largest
// text.
final class RoadmapCoachCaptures: DesignCapture {
  // The Board read, which shows once Up next heads it: at the largest text the groups below it stand past the fold.
  func coach(_ look: Look, board: String = "roadmap-learn-to-sail", arguments: [String] = []) -> XCUIApplication {
    let app = launch(board, look, arguments: ["-coach-play", "-band-stands", "600"] + arguments)
    XCTAssertTrue(app.roadmapGroup("upNext").waitForExistence(timeout: 60))
    return app
  }

  func field(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["roadmap-coach-field"] }

  // A question typed into the composer on screen, or into the chat Ask Coach opens where a foot stands.
  func ask(_ question: String, _ app: XCUIApplication) {
    if !field(app).exists && app.buttons["roadmap-ask-coach"].exists { app.openRoadmapCoach() }
    XCTAssertTrue(field(app).waitForHittable(timeout: 10))
    field(app).tap()
    field(app).typeText(question + "\n")
  }

  // The answer has come and its turn has ended: the line of what Coach read stands under it once the turn's end is written.
  func answered(_ app: XCUIApplication) {
    XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch.waitForExistence(timeout: 30))
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-read"].firstMatch.waitForExistence(timeout: 30))
  }

  // The receipt of a direct write in the conversation, by what it says.
  func receipt(_ words: String, _ app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-receipt", words)).firstMatch
  }

  // F.11: Ask Coach opened the roadmap's chat, to be typed in, its suggestions over the field; F.14: a step's, from its page.
  func testAskCoach() {
    captureBoard("F.11-roadmap-coach-ask", in: Look.both + Look.bothAtAX5) { look in
      let app = coach(look)
      app.openRoadmapCoach()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-suggestion"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("F.14-roadmap-coach-ask-about-a-step") { look in
      let app = stepPage(look)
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

  // F.16: the chat of a turn that runs closed, the foot saying what Coach is doing; F.17: its answer waiting there.
  func testTurnOutOfSight() {
    captureBoard("F.16-roadmap-coach-works") { look in
      let app = closedOverATurn(look)
      XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForLabel("Reading your roadmap…", timeout: 10))
      return app
    }
    captureBoard("F.17-roadmap-coach-answer-ready") { look in
      let app = closedOverATurn(look)
      XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForLabel("Answer ready", timeout: 60))
      return app
    }
  }

  func closedOverATurn(_ look: Look) -> XCUIApplication {
    let app = coach(look)
    ask("What’s next? Take your time.", app)
    XCTAssertTrue(app.buttons["roadmap-coach-stop"].waitForExistence(timeout: 5))
    app.closeRoadmapCoach()
    return app
  }

  // The chat about Read the wind, opened from its page by the circle beside Complete.
  func stepPage(_ look: Look) -> XCUIApplication {
    let app = coach(look)
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-ask-coach"].tap()
    return app
  }

  // F.12: a conversation of two questions; 11.8: What Coach Read; 11.7: History.
  func testConversation() {
    captureBoard("F.12-roadmap-coach-conversation") { look in
      let app = coach(look)
      ask("What’s next?", app)
      answered(app)
      ask("Is this realistic?", app)
      XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").element(boundBy: 1).waitForExistence(timeout: 30))
      app.putCoachKeyboardAway()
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
      app.buttons["roadmap-coach-history"].tap()
      XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.staticTexts["Yesterday"].waitForExistence(timeout: 10) && app.staticTexts["Other conversations"].exists)
      return app
    }
  }

  // F.15: a direct write's receipt, and a rewrite of the step suggested after it, in the step's chat.
  func testReceiptAndSuggestion() {
    captureBoard("F.15-roadmap-coach-receipt") { look in
      let app = stepPage(look)
      ask("Add a subtask: note the wind direction", app)
      XCTAssertTrue(receipt("Subtask added · Note the wind direction", app).waitForExistence(timeout: 30))
      ask("Now rewrite the step for a gusty day", app)
      card(app)
      app.putCoachKeyboardAway()
      return app
    }
  }

  // 11.18: signed out, Coach completes a step and its receipt stands in the conversation.
  func testSignedOut() {
    captureBoard("11.18-roadmap-coach-signed-out") { look in
      let app = coach(look, board: "roadmap-signed-out")
      ask("I finished Read the wind", app)
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-receipt"].waitForExistence(timeout: 30))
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
      let app = launch("roadmap-sync-offline", look, arguments: ["-coach-play"])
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

  // The review of the pending card, opened from it.
  func review(_ app: XCUIApplication) {
    app.putCoachKeyboardAway()
    XCTAssertTrue(app.buttons["roadmap-coach-review"].firstMatch.waitForHittable(timeout: 30))
    app.buttons["roadmap-coach-review"].firstMatch.tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-review-graph"].waitForExistence(timeout: 30))
  }

  // A conversation History lists, opened in its chat.
  func history(_ question: String, _ app: XCUIApplication) {
    app.openRoadmapCoach()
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

  // F.13: a proposal's card; 11.9b: a newer proposal replaces it.
  func testProposalCard() {
    captureBoard("F.13-roadmap-coach-proposal", in: Look.both + Look.bothAtAX5) { look in
      let app = proposed(look)
      app.putCoachKeyboardAway()
      return app
    }
    captureBoard("11.9b-roadmap-coach-proposal-replaced") { look in
      let app = proposed(look)
      ask("Add a night sail too", app)
      XCTAssertTrue(app.staticTexts["Sail solo follows both"].waitForExistence(timeout: 30))
      app.putCoachKeyboardAway()
      app.scrollBack(to: app.staticTexts["A newer suggestion replaced this one. Nothing was applied."], in: app.roadmapCoachTranscript)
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

  // The card of a proposal applied.
  func applied(_ app: XCUIApplication) -> XCUIElement {
    let card = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-proposal", "Applied")).firstMatch
    XCTAssertTrue(card.waitForHittable(timeout: 30))
    return card
  }

  // F.33: applied; F.34: its record; 11.13: rejected.
  func testDecisions() {
    captureBoard("F.33-roadmap-coach-applied") { look in
      let app = proposed(look)
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      _ = applied(app)
      return app
    }
    captureBoard("F.34-roadmap-coach-record", in: Look.both + Look.bothAtAX5) { look in
      let app = proposed(look)
      review(app)
      app.buttons["roadmap-review-apply"].tap()
      applied(app).tap()
      XCTAssertTrue(app.staticTexts["3 changes applied"].waitForExistence(timeout: 10))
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

  // 11.14: out of date, Rig the boat's description rewritten on the other device since; 11.14b and 11.14d: an Apply refused.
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
      _ = applied(app)
      return app
    }
  }

  // 11.16a: the attach menu; 11.16b: the photo in the draft; 11.16c: the proposal it becomes.
  func testPhoto() {
    func attached(_ look: Look) -> XCUIApplication {
      let app = coach(look, arguments: ["-coach-photo"])
      app.openRoadmapCoach()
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
      app.putCoachKeyboardAway()
      return app
    }
  }

  // F.30: Delete under History's swipe asks once on the conversation's row, naming the suggested changes that go with it.
  func testHistoryDelete() {
    captureBoard("F.30-roadmap-coach-history-delete-question", in: Look.both + Look.bothAtAX5) { look in
      let app = coach(look, board: "roadmap-coach-history")
      ask("Plan a supervised sail", app)
      card(app)
      app.buttons["roadmap-coach-history"].tap()
      let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", "Plan a supervised sail")).firstMatch
      XCTAssertTrue(row.waitForHittable(timeout: 10))
      row.swipeLeft()
      XCTAssertTrue(app.buttons["Delete"].waitForHittable(timeout: 10))
      app.buttons["Delete"].tap()
      XCTAssertTrue(app.staticTexts["Delete this conversation?"].waitForExistence(timeout: 10))
      return app
    }
  }

  // MARK: - Section 12: the largest text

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
}
