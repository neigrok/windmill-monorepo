import XCTest

@MainActor final class GymCoachFlowTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
    addUIInterruptionMonitor(withDescription: "Wait for notification banners to dismiss") { interruption in
      MainActor.assumeIsolated {
        guard interruption.identifier == "NotificationShortLookView" else { return false }
        return interruption.waitForNonExistence(timeout: 30)
      }
    }
  }

  // The board's clock stands at noon UTC on Sep 26; the app reads it in UTC and en_US, so every time it draws is fixed.
  func launch(arguments: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchEnvironment["TZ"] = "UTC"
    app.launchArguments = ["-model-server", "-board", "shell-last-room", "-onboarding-appearance", "light",
                           "-AppleLocale", "en_US", "-AppleLanguages", "(en)", "-coach-fixture"] + arguments
    app.launch()
    XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 10))
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForExistence(timeout: 10)); menu.tap()
    let gym = app.roomItem("Gym")
    XCTAssertTrue(gym.waitForExistence(timeout: 5)); gym.tap()
    openTab("Coach", app)
    XCTAssertTrue(app.descendants(matching: .any)["gym-coach"].waitForExistence(timeout: 10))
    return app
  }
  // A drafted photo stands in the field and says nothing of where it goes, signed out or signed in: the privacy policy does.
  func testADraftedPhotoSaysNothingOfWhereItGoesOnEitherSeat() {
    for seat in [[], ["-coach-fixture", "-coach-setup-fixture"]] {
      let app = XCUIApplication()
      app.launchEnvironment["TZ"] = "UTC"
      app.launchArguments = ["-model-server", "-board", "shell-last-room", "-onboarding-appearance", "light",
                             "-AppleLocale", "en_US", "-AppleLanguages", "(en)", "-coach-draft-photo"] + seat
      app.launch()
      XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 10))
      let menu = app.buttons["room-menu"]
      XCTAssertTrue(menu.waitForExistence(timeout: 10)); menu.tap()
      let gym = app.roomItem("Gym")
      XCTAssertTrue(gym.waitForExistence(timeout: 5)); gym.tap()
      XCTAssertTrue(app.buttons["Remove photo"].waitForExistence(timeout: 20))
      for words in ["Anthropic", "AI provider", "A copy goes", "Windmill keeps none", "Kept only on this phone", "Saved only on this phone", "Sent to Coach"] {
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label CONTAINS[c] %@", words)).count, 0, words)
      }
      app.terminate()
    }
  }
  func waitForVisible(_ element: XCUIElement, in app: XCUIApplication) -> Bool {
    let viewport = app.frame
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
      guard let snapshot = try? element.snapshot() else { return false }
      return snapshot.isEnabled && !snapshot.frame.isEmpty && viewport.contains(snapshot.frame)
    }, object: nil)
    return XCTWaiter.wait(for: [ready], timeout: 30) == .completed
  }
  // Other tabs may minimize while scrolling; Coach keeps all tabs visible.
  func openTab(_ name: String, _ app: XCUIApplication) {
    let viewport = app.frame
    let tabBar = app.tabBars.firstMatch
    var minimized = false
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
      guard let bar = try? tabBar.snapshot(), !bar.frame.isEmpty, viewport.contains(bar.frame) else { return false }
      @MainActor func buttons(_ element: any XCUIElementSnapshot) -> [any XCUIElementSnapshot] {
        (element.elementType == .button ? [element] : []) + element.children.flatMap(buttons)
      }
      let shown = buttons(bar).filter { $0.isEnabled && !$0.frame.isEmpty && viewport.contains($0.frame) }
      minimized = shown.contains { $0.value as? String == "Collapsed" }
      return minimized || shown.contains { $0.identifier == name || $0.label == name }
    }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 30), .completed)
    if minimized { app.tabBars.buttons.firstMatch.tap() }
    let tab = app.tabBars.buttons[name]
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: true, timeout: 10)); tab.tap()
  }
  func ask(_ question: String, _ app: XCUIApplication) {
    let field = app.descendants(matching: .any)["coach-question"]
    XCTAssertTrue(field.waitForExistence(timeout: 15))
    XCTAssertFalse(app.buttons["coach-send"].exists, "An empty question has no Send.")
    field.tap(); field.typeText(question)
    let done = app.buttons["coach-keyboard-done"], send = app.buttons["coach-send"]
    let keyboard = app.keyboards.firstMatch, tab = app.tabBars.buttons["Coach"]
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
    XCTAssertTrue(done.wait(for: \.isHittable, toEqual: true, timeout: 5))
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: false, timeout: 5))
    XCTAssertFalse(done.frame.intersects(send.frame))
    done.tap()
    XCTAssertTrue(done.waitForNonExistence(timeout: 5))
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: true, timeout: 5))
    XCTAssertEqual(field.value as? String, question)
    field.tap()
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
    XCTAssertTrue(done.wait(for: \.isHittable, toEqual: true, timeout: 5))
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: false, timeout: 5))
    send.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(done.waitForNonExistence(timeout: 5))
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: true, timeout: 5))
  }
  func back(_ app: XCUIApplication) {
    let previous = app.navigationBars.firstMatch
    let previousTitle = previous.identifier
    let button = previous.buttons.element(boundBy: 0)
    XCTAssertTrue(waitForVisible(button, in: app))
    let frame = button.frame
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY)).press(forDuration: 0.1)
    XCTAssertTrue(app.navigationBars[previousTitle].waitForNonExistence(timeout: 5))
  }

  // Coach not yet turned on (ai-consent.md): Send asks first; Not now keeps the question in the field, unsent, and after
  // Turn on the same question goes with no second press.
  func testSendAsksToTurnCoachOnAndTurnOnSendsTheQuestion() {
    let app = launch(arguments: ["-ai-services-unasked", "coach"])
    let field = app.descendants(matching: .any)["coach-question"]
    let send = app.buttons["coach-send"]
    let title = app.staticTexts["ai-consent-title"]
    XCTAssertTrue(field.waitForExistence(timeout: 15))
    field.tap(); field.typeText("Is Push A still doing anything?")
    XCTAssertTrue(send.waitForExistence(timeout: 5)); send.tap()

    XCTAssertTrue(title.waitForExistence(timeout: 10))
    XCTAssertEqual(title.label, "Turn on Coach?")
    XCTAssertEqual(app.buttons["ai-consent-refuse"].label, "Not now")
    app.buttons["ai-consent-refuse"].tap()
    XCTAssertTrue(title.waitForNonExistence(timeout: 10))
    XCTAssertEqual(field.value as? String, "Is Push A still doing anything?")
    XCTAssertFalse(app.descendants(matching: .any)["coach-proposal-header"].exists)

    XCTAssertTrue(send.waitForExistence(timeout: 5)); send.tap()
    XCTAssertTrue(title.waitForExistence(timeout: 10))
    app.buttons["ai-consent-turn-on"].tap()
    XCTAssertTrue(title.waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 15))
  }

  // Signed in: a question gets an answer with a proposal; What Coach read lists the workout it read, which opens its
  // detail; the disclosure reveals every change, Apply applies them, and History keeps the conversation, which reopens.
  func testAskReadReceiptApplyAndHistory() {
    let app = launch()
    ask("Is Push A still doing anything?", app)
    // The receipt row stands over the proposal card, which fills a compact screen: drag it into view.
    let sources = app.buttons["coach-read-receipt"]
    for _ in 0..<4 where !sources.isHittable { app.scrollViews.firstMatch.swipeDown(velocity: .slow) }
    XCTAssertTrue(waitForVisible(sources, in: app))
    XCTAssertEqual(sources.label, "Read 1 workout · 1 week")
    sources.tap()
    XCTAssertTrue(app.navigationBars["What Coach read"].waitForExistence(timeout: 5))
    // One step per call, in order: the context reads, the workout the batch read again (counted once), the proposal;
    // the sheet opens at half height, so its tail is dragged up before it is read.
    XCTAssertTrue(app.staticTexts["What Coach used, in order"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["Read 1 workout"].exists && app.staticTexts["1 week · Sep 26"].exists)
    XCTAssertTrue(app.staticTexts["Read your notes"].exists && app.staticTexts["2 notes"].exists)
    let proposed = app.staticTexts["Wrote a proposal for one of your routines"]
    for _ in 0..<4 where !proposed.exists { app.swipeUp(velocity: .slow) }
    XCTAssertTrue(proposed.waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["Push A · 3 changes"].exists && app.staticTexts["Read one workout"].exists && app.staticTexts["Read your program"].exists)
    app.buttons["Close"].tap()
    XCTAssertTrue(app.navigationBars["What Coach read"].waitForNonExistence(timeout: 5))
    openTab("Routines", app)
    openTab("Coach", app)
    XCTAssertFalse(app.descendants(matching: .any)["coach-proposal-header"].exists)
    app.buttons["coach-history"].tap()
    let previous = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Is Push A still doing anything?")).firstMatch
    XCTAssertTrue(previous.waitForExistence(timeout: 5)); previous.tap()
    let card = app.descendants(matching: .any)["coach-proposal-header"]
    XCTAssertTrue(waitForVisible(card, in: app))
    XCTAssertEqual(card.value as? String ?? "", "")
    let apply = app.buttons["coach-apply-proposal"], reject = app.buttons["coach-reject-proposal"]
    for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp() }
    XCTAssertEqual(apply.label, "Apply")
    XCTAssertTrue(reject.isEnabled)
    let expand = app.buttons["coach-proposal-expand"]
    XCTAssertEqual(expand.label, "1 more change")
    expand.tap()
    XCTAssertTrue(expand.waitForLabel("Show less", timeout: 5))
    for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp() }
    apply.tap()
    XCTAssertTrue(card.waitForValue("Applied", timeout: 10))
    XCTAssertFalse(apply.exists || reject.exists)
    let history = app.buttons["coach-history"]
    XCTAssertTrue(waitForVisible(history, in: app)); history.tap()
    XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 5))
    let conversation = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Is Push A still doing anything?")).firstMatch
    XCTAssertTrue(conversation.waitForExistence(timeout: 5))
    XCTAssertFalse(conversation.label.contains("waiting"), conversation.label)
    conversation.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForExistence(timeout: 5))
  }
  // During a workout: Coach's change to this workout applies to the running plan, which the rack then shows; a later
  // change goes out of date once a set is logged on the movement it changes, and its card says why with no buttons.
  func testAWorkoutProposalChangesTheRunningPlanAndGoesOutOfDateOnALoggedSet() {
    let app = launch(arguments: ["-coach-board", "workout"])
    openTab("Routines", app)
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Upper A")).firstMatch
    XCTAssertTrue(routine.waitForExistence(timeout: 10)); routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 10)); app.buttons["routine-start"].tap()
    let log = app.buttons["workout-log"], coach = app.buttons["workout-coach"]
    XCTAssertTrue(log.waitForExistence(timeout: 10)); log.tap()
    func askOverTheWorkout(_ question: String) -> XCUIElement {
      XCTAssertTrue(coach.wait(for: \.isHittable, toEqual: true, timeout: 10)); coach.tap()
      let field = app.descendants(matching: .any)["coach-question"]
      XCTAssertTrue(field.waitForExistence(timeout: 10)); field.tap(); field.typeText(question)
      app.buttons["coach-send"].tap()
      let header = app.descendants(matching: .any)["coach-workout-proposal-header"]
      XCTAssertTrue(header.waitForExistence(timeout: 15))
      XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
      if app.keyboards.firstMatch.exists { app.buttons["coach-keyboard-done"].tap() }
      return header
    }
    func closeCoach() {
      app.buttons["coach-close"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForNonExistence(timeout: 5))
    }
    func page(to movement: String) {
      for _ in 0..<4 where !app.movementHeader(movement).exists {
        app.descendants(matching: .any)["workout-current-set"].swipeLeft(); RunLoop.current.run(until: Date().addingTimeInterval(0.6))
      }
      XCTAssertTrue(app.movementHeader(movement).waitForExistence(timeout: 5))
    }
    let lighter = askOverTheWorkout("Shoulder feels off on bench. What should I change today?")
    XCTAssertTrue(lighter.label.hasPrefix("This workout"), lighter.label)
    let apply = app.buttons["coach-apply-workout-proposal"]
    for _ in 0..<4 where !apply.isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
    apply.tap()
    XCTAssertTrue(lighter.waitForValue("Applied", timeout: 10))
    XCTAssertTrue(lighter.label.hasPrefix("Applied · this workout"), lighter.label)
    XCTAssertFalse(apply.exists || app.buttons["coach-reject-workout-proposal"].exists)
    closeCoach()
    page(to: "Seated Cable Row")
    XCTAssertTrue(app.buttons["workout-reps"].waitForLabel("12 reps", timeout: 5), "The rack takes the applied plan's target")
    XCTAssertTrue(app.textFields["workout-load"].label.contains("40"), app.textFields["workout-load"].label)
    let belt = askOverTheWorkout("And the pull-ups?")
    XCTAssertTrue(belt.label.hasPrefix("This workout"), belt.label)
    closeCoach()
    page(to: "Pull Up")
    log.tap()
    XCTAssertTrue(coach.wait(for: \.isHittable, toEqual: true, timeout: 10)); coach.tap()
    XCTAssertTrue(app.buttons["coach-history"].waitForExistence(timeout: 10)); app.buttons["coach-history"].tap()
    let conversation = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "And the pull-ups?")).firstMatch
    XCTAssertTrue(conversation.waitForExistence(timeout: 5)); conversation.tap()
    let stale = app.descendants(matching: .any)["coach-workout-proposal-header"]
    XCTAssertTrue(stale.waitForValue("Out of date", timeout: 10))
    XCTAssertEqual(app.staticTexts["coach-workout-proposal-out-of-date"].label, "You logged Pull Up since this suggestion. Nothing was applied.")
    XCTAssertFalse(app.buttons["coach-apply-workout-proposal"].exists || app.buttons["coach-reject-workout-proposal"].exists)
  }

  func testFreshCanvasKeepsThePendingAnswerAndDraftInHistory() {
    let app = launch(arguments: ["-coach-streaming"])
    let question = app.descendants(matching: .any)["coach-question"]
    question.tap(); question.typeText("What should Thursday look like?")
    app.buttons["coach-send"].tap()
    XCTAssertTrue(app.buttons["coach-stop"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    app.scrollViews.firstMatch.swipeUp()
    for name in ["Routines", "The log", "Coach"] {
      XCTAssertTrue(app.tabBars.buttons[name].isHittable, "Coach scrolling keeps every tab visible")
    }
    openTab("Routines", app); openTab("Coach", app)
    XCTAssertTrue(app.descendants(matching: .any)["coach-answer-in-progress"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["coach-stop"].exists)
    question.tap(); question.typeText("A separate draft")
    XCTAssertFalse(app.buttons["coach-send"].isEnabled)
    app.buttons["coach-keyboard-done"].tap()
    XCTAssertTrue(app.buttons["coach-view-answer"].waitForExistence(timeout: 10)); app.buttons["coach-view-answer"].tap()
    XCTAssertTrue(app.buttons["coach-stop"].waitForExistence(timeout: 5))
    app.buttons["coach-stop"].tap()
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    app.buttons["coach-history"].tap()
    let draft = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "A separate draft")).firstMatch
    XCTAssertTrue(draft.waitForExistence(timeout: 5)); draft.tap()
    XCTAssertEqual(question.value as? String, "A separate draft")
    XCTAssertTrue(app.buttons["coach-send"].isEnabled)
  }
}
