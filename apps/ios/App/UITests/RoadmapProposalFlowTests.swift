import XCTest

// Roadmap Coach's proposals in the room (Roadmap · iOS 11.9 to 11.16c), a turn played by the service a Debug launch
// plays, so no flow calls the AI service: a proposal's card and its review, Apply as one act, a newer proposal and
// Reject, a photo taken from the phone's library, a photo that becomes a proposal, a proposal made on the account's other
// device applied here, a review over a step deleted since, and an Apply refused.
@MainActor final class RoadmapProposalFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func launch(_ board: String = "roadmap-learn-to-sail", asking more: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board, "-band-stands", "600", "-coach-play"] + more
    app.launch()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    return app
  }

  func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any).matching(identifier: identifier).first }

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
    app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).first
  }

  // The review of the pending card, opened from it.
  func review(in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    app.putCoachKeyboardAway()
    XCTAssertTrue(app.buttons["roadmap-coach-review"].firstMatch.waitForHittable(timeout: 30), file: file, line: line)
    app.buttons["roadmap-coach-review"].firstMatch.tap()
    XCTAssertTrue(element("roadmap-review-graph", in: app).waitForExistence(timeout: 30), file: file, line: line)
  }

  // A conversation History lists, opened in its chat.
  func history(_ question: String, in app: XCUIApplication) {
    app.openRoadmapCoach()
    XCTAssertTrue(app.buttons["roadmap-coach-history"].waitForHittable(timeout: 30))
    app.buttons["roadmap-coach-history"].tap()
    let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row", question)).first
    XCTAssertTrue(row.waitForHittable(timeout: 30))
    row.tap()
    XCTAssertTrue(app.navigationBars["Coach"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "the person came to read")
  }

  // The card of an applied proposal, one button that opens its record.
  func applied(in app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-proposal", "Applied")).first
  }

  func testAProposalIsItsCardItsReviewAndOneApply() {
    let app = launch()
    app.openRoadmapCoach()
    ask("Plan a supervised sail", in: app)
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Sail solo follows the new step"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["3 suggested changes"].waitForExistence(timeout: 10))
    review(in: app)
    app.buttons["Changes"].tap()
    XCTAssertTrue(app.staticTexts["Requires changed"].waitForExistence(timeout: 10))
    XCTAssertTrue(saying("Link from Sail a triangle", in: app).waitForExistence(timeout: 10))
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(applied(in: app).waitForHittable(timeout: 30), "the card reads Applied")

    // F.33, F.34: the card opens its record, on Changes, which keeps the words it replaced and offers nothing.
    applied(in: app).tap()
    XCTAssertTrue(app.staticTexts["3 changes applied"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Before"].waitForExistence(timeout: 10) && app.staticTexts["Now"].exists)
    XCTAssertTrue(app.buttons["roadmap-review-copy"].waitForHittable())
    XCTAssertFalse(app.buttons["roadmap-review-apply"].exists || app.buttons["roadmap-review-reject"].exists)
    element("roadmap-review-close", in: app).tap()

    // The chat closed, the Board brings the new step into view.
    app.closeRoadmapCoach()
    XCTAssertTrue(app.roadmapStep("Sail with an instructor").waitForHittable(timeout: 30))
  }

  func testANewerProposalReplacesThePendingOneAndRejectWritesNothing() {
    let app = launch()
    app.openRoadmapCoach()
    ask("Plan a supervised sail", in: app)
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    ask("Add a night sail too", in: app)
    XCTAssertTrue(app.staticTexts["Sail solo follows both"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["and 1 more"].waitForExistence(timeout: 10))
    app.putCoachKeyboardAway()
    app.scrollBack(to: app.staticTexts["A newer suggestion replaced this one. Nothing was applied."], in: app.roadmapCoachTranscript)
    app.reach(app.buttons["roadmap-coach-reject"].firstMatch).tap()
    XCTAssertTrue(app.staticTexts["Rejected"].waitForExistence(timeout: 30))
    XCTAssertFalse(app.buttons["roadmap-coach-review"].exists, "no card is left to review")
  }

  func testAPhotoAttachedToAQuestionBecomesAProposal() {
    let app = launch(asking: ["-coach-photo"])
    let field = element("roadmap-coach-field", in: app)
    app.openRoadmapCoach()
    XCTAssertTrue(element("roadmap-coach-attach", in: app).waitForPageMenu())
    element("roadmap-coach-attach", in: app).tap()
    XCTAssertTrue(app.buttons["Choose File"].waitForHittable())
    XCTAssertTrue(app.buttons["Photo Library"].exists)
    app.buttons["Choose File"].tap()
    XCTAssertTrue(element("roadmap-coach-photo", in: app).waitForExistence(timeout: 10))
    field.typeText("Turn this into steps\n")
    XCTAssertTrue(card(in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Add Capsize drill"].waitForExistence(timeout: 10))
    app.scrollBack(to: element("roadmap-coach-question-photo", in: app), in: app.roadmapCoachTranscript)
  }

  // The menu's Photo Library raises the phone's own library, which a simulator comes with photos in, and the one chosen there
  // stands in the field.
  func testAPhotoOfThePhonesLibraryStandsInTheField() {
    let app = launch()
    app.openRoadmapCoach()
    XCTAssertTrue(element("roadmap-coach-attach", in: app).waitForPageMenu())
    element("roadmap-coach-attach", in: app).tap()
    XCTAssertTrue(app.buttons["Photo Library"].waitForHittable())
    app.buttons["Photo Library"].tap()
    let photo = app.images.matching(NSPredicate(format: "label BEGINSWITH %@", "Photo, ")).first
    XCTAssertTrue(photo.waitForHittable(timeout: 30), "the phone's library opens")
    photo.tap()
    XCTAssertTrue(element("roadmap-coach-photo", in: app).waitForExistence(timeout: 30), "the photo stands in the field")
  }

  // A proposal made on the account's other device, as a browser would make it, opens from History and applies here.
  func testAProposalMadeOnAnotherDeviceOpensFromHistoryAndAppliesHere() {
    let app = launch("roadmap-coach-proposal")
    history("Plan a supervised sail", in: app)
    review(in: app)
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(applied(in: app).waitForExistence(timeout: 30))
    app.closeRoadmapCoach()
    XCTAssertTrue(app.roadmapStep("Sail with an instructor").waitForExistence(timeout: 30), "the new step stands on the Board")
  }

  // The review is read from every step of the roadmap, so a finger's moves, dozens to a drag, ask for no reading. What lands
  // on the phone meanwhile may ask for one, so of three drags one with none is enough.
  func testAFingerMovesTheReviewsGraphAndReadsTheReviewNoMore() {
    let file = FileManager.default.temporaryDirectory.appending(path: "review-measures-\(UUID().uuidString).jsonl")
    defer { try? FileManager.default.removeItem(at: file) }
    let measures = { () -> [String] in
      ((try? String(contentsOf: file, encoding: .utf8)) ?? "").split(separator: "\n").compactMap { (line: Substring) -> String? in
        ((try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any])?["measure"] as? String
      }
    }
    let app = launch("roadmap-coach-proposal", asking: ["-graph-measures", file.path])
    history("Plan a supervised sail", in: app)
    review(in: app)
    XCTAssertTrue(measures().contains("reviewRead"), "the review was read as it opened")

    let middle = element("roadmap-review-graph", in: app).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    var readings: [Int] = []
    for right in [120.0, -120, 120] {
      let before = measures().count
      middle.press(forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: right, dy: 0)), withVelocity: 240, thenHoldForDuration: 0.05)
      let moved = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in measures().dropFirst(before).contains("frames") }, object: nil)
      XCTAssertEqual(XCTWaiter.wait(for: [moved], timeout: 30), .completed, "the drag moved the picture")
      readings.append(measures().dropFirst(before).count { $0 == "reviewRead" })
    }
    XCTAssertEqual(readings.min(), 0, "readings over each drag: \(readings)")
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
    app.openRoadmapCoach()
    ask("Plan a supervised sail", in: app)
    review(in: app)
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(app.staticTexts["Your roadmap is still arriving on this phone. Apply again in a moment."].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["roadmap-review-apply"].isEnabled)
  }
}
