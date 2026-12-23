import XCTest

// Roadmap Coach in the room (Roadmap · iOS section 11) on the simulator's boards, a turn played by the service a Debug
// launch plays (`-coach-play`), so no flow calls the AI service: asked from the foot of the Board, by Send and by the
// keyboard's return, and of the Graph, from a step's page and a Board row's Ask Coach; a turn whose chat closes, and its
// answer waiting at the foot; a direct write's receipt, which opens its step; the thread's History and What Coach Read.
@MainActor final class RoadmapCoachFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func launch(_ board: String = "roadmap-learn-to-sail", asking more: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board, "-band-stands", "600", "-coach-play"] + more
    app.launch()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    return app
  }

  func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)[identifier] }

  // A question typed into the composer and sent from the keyboard; the composer's first arrival after a launch takes a
  // loaded runner up to half a minute.
  func ask(_ question: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let field = element("roadmap-coach-field", in: app)
    XCTAssertTrue(field.waitForHittable(timeout: 30), file: file, line: line)
    field.tap()
    field.typeText(question + "\n")
  }

  func answer(in app: XCUIApplication) -> XCUIElement { app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch }

  // The bar's title over what the chat is about.
  func title(_ about: String, in app: XCUIApplication) -> Bool {
    app.navigationBars["Coach"].staticTexts.matching(NSPredicate(format: "label CONTAINS %@", about)).firstMatch.waitForExistence(timeout: 10)
  }

  func testAQuestionFromTheBoardStreamsItsAnswerIntoItsChat() {
    let app = launch()
    app.openRoadmapCoach()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    // The answer streams in word by word, so it is read once it has all come.
    XCTAssertTrue(answer(in: app).waitForLabel("Read the wind. It’s open now, and Tie a bowline can wait.", timeout: 30))
    XCTAssertTrue(element("roadmap-coach-read", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["roadmap-coach-asked"].exists)
    XCTAssertTrue(title("Learn to sail", in: app))
    app.closeRoadmapCoach()
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10), "Ask Coach is back at the room's foot")
    XCTAssertEqual(app.buttons["roadmap-ask-coach"].label, "Ask Coach", "an answer read in its chat is told nowhere else")
  }

  // F.16, F.17: the chat closed while Coach works, the foot says what it is doing and opens the chat with the keyboard down;
  // closed again, it says Answer ready, which opens the chat at its answer, and then Ask Coach.
  func testAChatClosedWhileCoachWorksLeavesItsAnswerWaitingAtTheFoot() {
    let app = launch()
    let foot = app.buttons["roadmap-ask-coach"], stop = app.buttons["roadmap-coach-stop"]
    app.openRoadmapCoach()
    ask("What’s next? Take your time.", in: app)
    XCTAssertTrue(stop.waitForExistence(timeout: 10))
    app.closeRoadmapCoach()
    XCTAssertTrue(foot.waitForLabel("Reading your roadmap…", timeout: 10), "the foot says what Coach is doing")

    foot.tap()
    XCTAssertTrue(stop.waitForHittable(timeout: 10), "the chat of the turn that runs")
    XCTAssertFalse(app.keyboards.firstMatch.exists, "the person came to read")
    app.navigationBars["Coach"].buttons.firstMatch.tap()
    XCTAssertTrue(foot.waitForLabel("Answer ready", timeout: 60))

    foot.tap()
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 10))
    XCTAssertFalse(app.keyboards.firstMatch.exists)
    app.closeRoadmapCoach()
    XCTAssertTrue(foot.waitForLabel("Ask Coach", timeout: 10), "read once, the foot asks again")
  }

  // F.15: a receipt opens the page of its step over the chat, and Back returns to the line it was read on.
  func testAReceiptOpensItsStepAndBackReturnsToItsLine() {
    let app = launch()
    let row = app.roadmapStep("Read the wind")
    XCTAssertTrue(row.waitForHittable(timeout: 10))
    row.press(forDuration: 1)
    XCTAssertTrue(app.buttons["roadmap-row-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-row-ask-coach"].tap()
    ask("add a subtask: note the wind direction", in: app)
    let line = receipt("Subtask added · Note the wind direction", in: app)
    XCTAssertTrue(line.waitForHittable(timeout: 30))
    app.putCoachKeyboardAway()
    let stood = line.frame

    line.tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(line.waitForHittable(timeout: 10))
    XCTAssertEqual(line.frame.minY, stood.minY, accuracy: 1)
    XCTAssertFalse(app.keyboards.firstMatch.exists)
  }

  // 11.1, 11.2: Ask Coach opens its chat to be typed in, its suggestions over the field and the attach circle beside it, and a
  // question leaves the field by Send at the foot, then by the keyboard's return, on iOS 26 as on iOS 27.
  func testAskCoachOpensAChatToTypeInAndAQuestionLeavesBySendAndByReturn() {
    let app = launch()
    let field = element("roadmap-coach-field", in: app)
    app.openRoadmapCoach()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10) && element("roadmap-coach-attach", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(element("roadmap-coach-suggestion", in: app).waitForExistence(timeout: 10))
    field.typeText("What’s next?")
    XCTAssertTrue(app.buttons["roadmap-coach-send"].waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-send"].tap()
    XCTAssertTrue(answer(in: app).waitForLabel("Read the wind. It’s open now, and Tie a bowline can wait.", timeout: 30), "Send sent the question")
    XCTAssertTrue(field.waitForHittable(timeout: 30))
    field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    field.typeText("Is this realistic?")
    app.keyboards.buttons["send"].tap()
    let asked = app.staticTexts.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-coach-asked", "Is this realistic?")).firstMatch
    XCTAssertTrue(asked.waitForExistence(timeout: 30), "the keyboard's return sent the question")
  }

  func testAQuestionFromTheGraph() {
    let app = launch()
    app.roadmapView("Graph").tap()
    app.openRoadmapCoach()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
  }

  // The receipt of a direct write in the conversation, by what it says.
  func receipt(_ words: String, in app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-receipt", words)).firstMatch
  }

  func testADirectWriteAskedFromABoardRowShowsItsReceipt() {
    let app = launch()
    let row = app.roadmapStep("Read the wind")
    XCTAssertTrue(row.waitForHittable(timeout: 10))
    row.press(forDuration: 1)
    XCTAssertTrue(app.buttons["roadmap-row-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-row-ask-coach"].tap()
    ask("add a subtask: note the wind direction", in: app)
    XCTAssertTrue(receipt("Subtask added · Note the wind direction", in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(title("Read the wind", in: app))
  }

  func testAStepsPageAsksAboutItsStepAndItsConversationKeepsTheReceipt() {
    let app = launch()
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-ask-coach"].tap()
    ask("add a subtask: note the wind direction", in: app)
    XCTAssertTrue(receipt("Subtask added · Note the wind direction", in: app).waitForExistence(timeout: 30))
    ask("How do I start?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(title("Read the wind", in: app))
    app.closeRoadmapCoach()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    // 11.3: Coach is a circle beside Complete again.
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
  }

  func testHistoryAndWhatCoachReadReadTheConversationFromThePhone() {
    let app = launch()
    app.openRoadmapCoach()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(element("roadmap-coach-read", in: app).waitForHittable(timeout: 30))
    element("roadmap-coach-read", in: app).tap()
    XCTAssertTrue(app.navigationBars["What Coach Read"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["8 steps · 3 done"].exists, "the context Coach was told, its steps and how many are done")
    app.navigationBars["What Coach Read"].buttons.firstMatch.tap()
    XCTAssertTrue(element("roadmap-coach-history", in: app).waitForHittable(timeout: 10))
    element("roadmap-coach-history", in: app).tap()
    XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 10))
    let row = element("roadmap-coach-history-row", in: app)
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    row.tap()
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 10))
  }

  func testNewChatEmptiesTheThread() {
    let app = launch()
    app.openRoadmapCoach()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    element("roadmap-coach-new-chat", in: app).tap()
    XCTAssertTrue(answer(in: app).waitForNonExistence(timeout: 10))
    XCTAssertTrue(element("roadmap-coach-suggestion", in: app).waitForExistence(timeout: 10))
  }

  func testASpentAllowanceStandsAboveTheComposerAndKeepsTheQuestion() {
    let app = launch(asking: ["-coach-allowance", "spent"])
    app.openRoadmapCoach()
    ask("Should I add a night sail?", in: app)
    let notice = app.staticTexts.matching(identifier: "roadmap-coach-notice").firstMatch
    XCTAssertTrue(notice.waitForExistence(timeout: 30))
    XCTAssertTrue(notice.label.hasPrefix("You have used all of your AI allowance."))
    XCTAssertEqual(element("roadmap-coach-field", in: app).value as? String, "Should I add a night sail?")
  }
}
