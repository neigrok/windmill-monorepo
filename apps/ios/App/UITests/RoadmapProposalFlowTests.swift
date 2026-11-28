import XCTest

// Roadmap Coach's proposals in the room (Roadmap · iOS 11.9 to 11.16c), a turn played by the service a Debug launch plays,
// so no flow calls the AI service: a proposal's card and its review, Apply as one act and its Undo, a newer proposal and
// Reject, a photo that becomes a proposal, a proposal made on the account's other device applied here, a review over a step
// deleted since, and an Apply refused.
@MainActor final class RoadmapProposalFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func launch(_ board: String = "roadmap-learn-to-sail", asking more: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board, "-band-stands", "600", "-roadmap-coach", "on", "-coach-play"] + more
    app.launch()
    XCTAssertTrue(app.buttons["roadmap-group-locked"].waitForExistence(timeout: 30))
    return app
  }

  func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)[identifier].firstMatch }

  // A question typed into the composer and sent from the keyboard. The field stands only once the turn before has ended,
  // which a loaded runner can take twelve seconds to stream after its card shows.
  func ask(_ question: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let field = element("roadmap-coach-field", in: app)
    XCTAssertTrue(field.waitForHittable(timeout: 30), file: file, line: line)
    field.tap()
    field.typeText(question + "\n")
  }

  func card(in app: XCUIApplication) -> XCUIElement { element("roadmap-coach-proposal", in: app) }

  // An element whose label says `words`, alone or, as a Changes row's fact joins its label and value, among others.
  func saying(_ words: String, in app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
  }

  // The keyboard put away by a scroll of the thread, so the card's decisions are in reach.
  func settleThread(in app: XCUIApplication) {
    card(in: app).swipeUp()
    let away = XCTNSPredicateExpectation(predicate: NSPredicate(format: "count == 0"), object: app.keyboards)
    XCTAssertEqual(XCTWaiter().wait(for: [away], timeout: 10), .completed)
  }

  // The review of the pending card, opened from it.
  func review(in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    settleThread(in: app)
    XCTAssertTrue(app.buttons["roadmap-coach-review"].firstMatch.waitForHittable(timeout: 30), file: file, line: line)
    app.buttons["roadmap-coach-review"].firstMatch.tap()
    XCTAssertTrue(element("roadmap-review-graph", in: app).waitForExistence(timeout: 30), file: file, line: line)
  }

  // A conversation History lists, opened in the sheet a question raised.
  func history(_ question: String, in app: XCUIApplication) {
    ask("What’s next?", in: app)
    XCTAssertTrue(app.buttons["roadmap-coach-history"].waitForHittable(timeout: 30))
    app.buttons["roadmap-coach-history"].tap()
    let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", question)).firstMatch
    XCTAssertTrue(row.waitForHittable(timeout: 30))
    row.tap()
  }

  func testAProposalIsItsCardItsReviewAndOneApplyThatOneUndoTakesBack() {
    let app = launch()
    ask("Plan a supervised sail", in: app)
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Sail solo follows the new step"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["3 suggested changes"].waitForExistence(timeout: 10))
    review(in: app)
    app.buttons["Changes"].tap()
    XCTAssertTrue(app.staticTexts["Requires changed"].waitForExistence(timeout: 10))
    XCTAssertTrue(saying("Link from Sail a triangle", in: app).waitForExistence(timeout: 10))
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(app.staticTexts["Applied · 3 changes"].waitForExistence(timeout: 30), "the band offers Undo of the act")
    // 11.12: the Board behind the sheet brings the new step above it.
    let added = app.roadmapStep("Sail with an instructor")
    XCTAssertTrue(added.waitForExistence(timeout: 10))
    let above = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in added.frame.maxY <= self.element("roadmap-coach-close", in: app).frame.minY }, object: nil)
    XCTAssertEqual(XCTWaiter().wait(for: [above], timeout: 10), .completed, "the new step stands above the sheet")
    let applied = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", "Applied"), object: element("roadmap-coach-proposal-outcome", in: app))
    XCTAssertEqual(XCTWaiter().wait(for: [applied], timeout: 10), .completed, "the card reads Applied")
    app.buttons["roadmap-undo"].tap()
    let undone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", "Undone"), object: element("roadmap-coach-proposal-outcome", in: app))
    XCTAssertEqual(XCTWaiter().wait(for: [undone], timeout: 30), .completed, "the card reads Undone once the act is taken back")
  }

  func testANewerProposalReplacesThePendingOneAndRejectWritesNothing() {
    let app = launch()
    ask("Plan a supervised sail", in: app)
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    ask("Add a night sail too", in: app)
    XCTAssertTrue(app.staticTexts["A newer suggestion replaced this one. Nothing was applied."].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Sail solo follows both"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["and 1 more"].waitForExistence(timeout: 10))
    settleThread(in: app)
    XCTAssertTrue(app.buttons["roadmap-coach-reject"].firstMatch.waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-reject"].firstMatch.tap()
    XCTAssertTrue(app.staticTexts["Rejected"].waitForExistence(timeout: 30))
    XCTAssertFalse(app.buttons["roadmap-coach-review"].exists, "no card is left to review")
  }

  func testAPhotoAttachedToAQuestionBecomesAProposal() {
    let app = launch(asking: ["-coach-photo"])
    let field = element("roadmap-coach-field", in: app)
    XCTAssertTrue(field.waitForHittable(timeout: 10))
    field.tap()
    XCTAssertTrue(element("roadmap-coach-attach", in: app).waitForHittable(timeout: 10))
    element("roadmap-coach-attach", in: app).tap()
    XCTAssertTrue(app.buttons["Choose File"].waitForHittable(timeout: 10))
    XCTAssertTrue(app.buttons["Photo Library"].exists)
    app.buttons["Choose File"].tap()
    XCTAssertTrue(element("roadmap-coach-photo", in: app).waitForExistence(timeout: 10))
    field.typeText("Turn this into steps\n")
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Add Capsize drill"].waitForExistence(timeout: 10))
    XCTAssertTrue(element("roadmap-coach-question-photo", in: app).waitForExistence(timeout: 10))
  }

  // A proposal made on the account's other device, as a browser would make it, opens from History and applies here.
  func testAProposalMadeOnAnotherDeviceOpensFromHistoryAndAppliesHere() {
    let app = launch("roadmap-coach-proposal")
    history("Plan a supervised sail", in: app)
    review(in: app)
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(app.staticTexts["Applied · 3 changes"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.roadmapStep("Sail with an instructor").waitForExistence(timeout: 30), "the new step stands on the Board")
  }

  // 11.11c: a step the proposal rewrites, deleted on this phone since and not yet confirmed, makes the review say so, with
  // nothing to apply.
  func testAReviewOverAStepDeletedSinceIsOutOfDateAndOffersNothing() {
    let app = launch("roadmap-coach-proposal-deleted")
    XCTAssertTrue(app.staticTexts["2 of 7 done"].waitForExistence(timeout: 60), "Rig the boat is deleted on this phone")
    history("Plan a supervised sail", in: app)
    review(in: app)
    XCTAssertTrue(app.staticTexts["Rig the boat was deleted after this suggestion. Ask Coach for a new one."].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["roadmap-review-apply"].exists || app.buttons["roadmap-review-reject"].exists)
    element("roadmap-review-close", in: app).tap()
    XCTAssertTrue(app.staticTexts["The roadmap changed since. Nothing was applied."].waitForExistence(timeout: 10), "the card is out of date")
  }

  // 11.14b: an Apply the domain refuses writes nothing, and the review says why with Apply still on.
  func testAnApplyRefusedSaysWhyAndKeepsApply() {
    let app = launch(asking: ["-coach-refuse", "arriving"])
    ask("Plan a supervised sail", in: app)
    review(in: app)
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(app.staticTexts["Your roadmap is still arriving on this phone. Apply again in a moment."].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["roadmap-review-apply"].isEnabled)
  }
}
