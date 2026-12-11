import XCTest

// Roadmap Coach in the room (Roadmap · iOS section 11) on the simulator's boards, a turn played by the service a Debug launch
// plays (`-coach-play`), so no flow calls the AI service: asked from the Board, by Send and by the keyboard's return, the
// Graph, a step's page and a Board row's Ask Coach; a direct write's receipt in the band and its Undo; the thread's History
// and What Coach Read; the New step form, whose draft Coach fills (05.9 to 05.15); and the room as it is with Coach switched
// off (11.22a).
@MainActor final class RoadmapCoachFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func launch(_ board: String = "roadmap-learn-to-sail", coach: Bool = true, asking more: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board, "-band-stands", "600"] + (coach ? ["-roadmap-coach", "on", "-coach-play"] : []) + more
    app.launch()
    XCTAssertTrue(app.buttons["roadmap-group-locked"].waitForExistence(timeout: 30))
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

  func testAQuestionFromTheBoardStreamsItsAnswerIntoTheSheet() {
    let app = launch()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    // The answer streams in word by word, so it is read once it has all come.
    XCTAssertTrue(answer(in: app).waitForLabel("Read the wind. It’s open now, and Tie a bowline can wait.", timeout: 30))
    XCTAssertTrue(element("roadmap-coach-read", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["roadmap-coach-question"].exists)
    element("roadmap-coach-close", in: app).tap()
    XCTAssertTrue(element("roadmap-coach-field", in: app).waitForHittable(timeout: 10), "the composer is back at the room's foot")
  }

  // 11.1, 11.2: a tap on the field opens Coach, its suggestions over the field and the attach circle beside it, and a question
  // leaves the field by Send at the foot, then by the keyboard's return in the sheet, on iOS 26 as on iOS 27.
  func testATappedFieldOpensCoachAndAQuestionLeavesBySendAndByReturn() {
    let app = launch()
    let field = element("roadmap-coach-field", in: app)
    XCTAssertTrue(field.waitForHittable(timeout: 30))
    field.tap()
    XCTAssertTrue(element("roadmap-coach-attach", in: app).waitForExistence(timeout: 10), "the tap on the field opened Coach")
    XCTAssertTrue(element("roadmap-coach-suggestion", in: app).waitForExistence(timeout: 10))
    field.typeText("What’s next?")
    XCTAssertTrue(app.buttons["roadmap-coach-send"].waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-send"].tap()
    XCTAssertTrue(answer(in: app).waitForLabel("Read the wind. It’s open now, and Tie a bowline can wait.", timeout: 30), "Send sent the question")
    // The field is now the sheet's, at its foot.
    XCTAssertTrue(field.waitForHittable(timeout: 30))
    field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    field.typeText("Is this realistic?")
    app.keyboards.buttons["send"].tap()
    let asked = app.staticTexts.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-coach-question", "Is this realistic?")).firstMatch
    XCTAssertTrue(asked.waitForExistence(timeout: 30), "the keyboard's return sent the question")
  }

  func testAQuestionFromTheGraph() {
    let app = launch()
    app.buttons["Graph"].tap()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
  }

  func testADirectWriteFromABoardRowIsItsReceiptAndItsUndoReadsUndone() {
    let app = launch()
    let row = app.roadmapStep("Read the wind")
    XCTAssertTrue(row.waitForHittable(timeout: 10))
    row.press(forDuration: 1)
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-ask-coach"].tap()
    ask("add a subtask: note the wind direction", in: app)
    let band = element("roadmap-band", in: app)
    XCTAssertTrue(band.waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Subtask added · Note the wind direction"].exists)
    XCTAssertFalse(element("roadmap-coach-close", in: app).exists, "a direct write raises no sheet")
    app.buttons["roadmap-undo"].tap()
    XCTAssertTrue(app.staticTexts["Undone"].waitForExistence(timeout: 30))
  }

  func testAStepsPageAsksAboutItsStepAndItsConversationKeepsTheReceipt() {
    let app = launch()
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertTrue(app.buttons["roadmap-coach-circle"].waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-circle"].tap()
    ask("add a subtask: note the wind direction", in: app)
    XCTAssertTrue(app.staticTexts["Subtask added · Note the wind direction"].waitForExistence(timeout: 30))
    // 11.3: the composer is back to its circle beside Complete.
    XCTAssertTrue(app.buttons["roadmap-coach-circle"].waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-circle"].tap()
    ask("How do I start?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["About Read the wind"].exists || app.navigationBars.staticTexts["About Read the wind"].exists)
    XCTAssertTrue(element("roadmap-coach-receipt", in: app).waitForExistence(timeout: 10))
  }

  func testHistoryAndWhatCoachReadReadTheConversationFromThePhone() {
    let app = launch()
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
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    element("roadmap-coach-new-chat", in: app).tap()
    XCTAssertTrue(answer(in: app).waitForNonExistence(timeout: 10))
    XCTAssertTrue(element("roadmap-coach-suggestion", in: app).waitForExistence(timeout: 10))
  }

  func testASpentAllowanceStandsAboveTheComposerAndKeepsTheQuestion() {
    let app = launch(asking: ["-coach-allowance", "spent"])
    ask("Should I add a night sail?", in: app)
    let notice = app.staticTexts.matching(identifier: "roadmap-coach-notice").firstMatch
    XCTAssertTrue(notice.waitForExistence(timeout: 30))
    XCTAssertTrue(notice.label.hasPrefix("You have used all of your AI allowance."))
    XCTAssertEqual(element("roadmap-coach-field", in: app).value as? String, "Should I add a night sail?")
  }

  // MARK: - The New step form

  // New Step from the foot, a name typed and the keyboard put away by its return, so the form's composer stands at its foot.
  func newStep(named name: String? = nil, in app: XCUIApplication) {
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    app.buttons["roadmap-new-step"].tap()
    let field = element("roadmap-form-name", in: app)
    XCTAssertTrue(field.waitForHittable())
    guard let name else { return }
    field.tap()
    field.typeText(name + "\n")
    XCTAssertTrue(field.waitForValue(name))
  }

  // 05.9, 05.9b: Draft this step fills the draft and keeps the typed name; Undo puts back what Coach wrote and the sentence;
  // nothing is written until Create, so a draft discarded leaves the Board as it was.
  func testDraftThisStepFillsTheFormAndUndoPutsItBack() {
    let app = launch()
    newStep(named: "Reefing basics", in: app)
    let composer = element("roadmap-coach-field", in: app)
    XCTAssertTrue(composer.waitForHittable(timeout: 10))
    composer.tap()
    let suggestion = app.buttons["Draft this step"]
    XCTAssertTrue(suggestion.waitForHittable(timeout: 10))
    suggestion.tap()
    XCTAssertTrue(app.staticTexts["Draft updated"].waitForExistence(timeout: 30))
    let description = element("roadmap-form-description", in: app)
    XCTAssertTrue(description.waitForValue("How to reduce sail area safely in stronger wind."))
    XCTAssertEqual(element("roadmap-form-name", in: app).value as? String, "Reefing basics")
    XCTAssertTrue(app.buttons["roadmap-form-commit"].isEnabled)
    app.buttons["roadmap-undo"].tap()
    XCTAssertTrue(app.staticTexts["Undone"].waitForExistence(timeout: 10))
    XCTAssertTrue(composer.waitForValue("Draft this step"))
    XCTAssertEqual(element("roadmap-form-name", in: app).value as? String, "Reefing basics")
    app.buttons["roadmap-form-cancel"].tap()
    XCTAssertTrue(app.buttons["Discard"].waitForHittable(timeout: 10))
    app.buttons["Discard"].tap()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    XCTAssertFalse(app.roadmapStep("Reefing basics").exists, "nothing was written")
  }

  // 05.11, 05.11c: a question back stands over the form's composer, which asks for a reply; a long answer raises the
  // conversation over the form, its subtitle the form's, with no History.
  func testCoachsWordsStandOverTheFormsComposerAndALongAnswerRaisesTheSheet() {
    let app = launch()
    newStep(in: app)
    ask("Something for stronger wind", in: app)
    let words = element("roadmap-coach-words", in: app)
    XCTAssertTrue(words.waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Reefing or heaving to? Each is a step of its own."].waitForExistence(timeout: 10))
    // The composer asks for a reply once the turn has ended, so the next question is sent, not held behind a running turn.
    let reply = XCTNSPredicateExpectation(predicate: NSPredicate(format: "placeholderValue == %@", "Reply to Coach"), object: element("roadmap-coach-field", in: app))
    XCTAssertEqual(XCTWaiter.wait(for: [reply], timeout: 10), .completed)
    ask("How do I practise reefing?", in: app)
    XCTAssertTrue(element("roadmap-coach-close", in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Learn to sail · New Step"].waitForExistence(timeout: 10))
    XCTAssertFalse(element("roadmap-coach-history", in: app).exists)
  }

  // 05.12, 05.15: while Coach writes only Create is off; the form closed stops the turn, and History lists the form's
  // conversation under the form's tag, the stopped turn reading Stopped. The played fill waits for the Stop, so Discard always
  // lands on a running turn.
  func testTheFormsConversationIsTaggedInHistoryAndItsStoppedTurnSaysSo() {
    let app = launch()
    newStep(named: "Reefing basics", in: app)
    ask("Make it open Leave the dock", in: app)
    XCTAssertTrue(element("roadmap-coach-stop", in: app).waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["roadmap-form-commit"].isEnabled, "Create waits for Coach's turn")
    XCTAssertTrue(element("roadmap-form-description", in: app).isHittable, "the form stays live")
    app.buttons["roadmap-form-cancel"].tap()
    XCTAssertTrue(app.buttons["Discard"].waitForHittable(timeout: 10))
    app.buttons["Discard"].tap()
    ask("What’s next?", in: app)
    XCTAssertTrue(answer(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(element("roadmap-coach-history", in: app).waitForHittable(timeout: 30))
    element("roadmap-coach-history", in: app).tap()
    let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row",
                                                                   "Learn to sail · New Step")).firstMatch
    XCTAssertTrue(row.waitForHittable(timeout: 30))
    row.tap()
    XCTAssertTrue(element("roadmap-coach-stopped", in: app).waitForExistence(timeout: 30))
  }

  // 05.14: with the allowance used the form's sentence never leaves its field, and the notice stands over it.
  func testASpentAllowanceKeepsTheFormsSentence() {
    let app = launch(asking: ["-coach-allowance", "spent"])
    newStep(in: app)
    ask("Reefing", in: app)
    XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-notice").firstMatch.waitForExistence(timeout: 30))
    XCTAssertEqual(element("roadmap-coach-field", in: app).value as? String, "Reefing")
  }

  // 11.22a: Coach switched off, the room is as it is without it: no composer, New step at the foot, no Ask Coach.
  func testWithCoachSwitchedOffTheRoomHasNoComposer() {
    let app = launch(coach: false)
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    XCTAssertFalse(element("roadmap-coach-field", in: app).exists)
    app.roadmapStep("Read the wind").press(forDuration: 1)
    XCTAssertTrue(app.buttons["Edit"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["roadmap-ask-coach"].exists)
    app.buttons["Edit"].tap()
    XCTAssertTrue(element("roadmap-form-name", in: app).waitForExistence(timeout: 10))
    XCTAssertFalse(element("roadmap-coach-field", in: app).exists, "the form has no composer")
  }
}
