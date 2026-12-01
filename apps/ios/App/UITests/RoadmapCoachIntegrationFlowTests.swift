import XCTest

// Roadmap Coach against a local stack (tools/coach-e2e/room_stack.py): the backend signing passes and serving roadmap
// through the sync engine, the AI service and a provider the stack plays, one origin in front. Signed in to the account a
// browser seeded, the phone opens the browser's conversation from History, asks from the Board and has its answer stream
// into the sheet, and a direct write lands on the phone's copy with its receipt and an Undo that takes it back; and a
// proposal the browser's domain minted opens from History and applies on the phone, which the stack's read-back then has a
// second browser read applied by sync; and a sentence in the New step form is a turn the AI service takes, whose draft_step
// fills the form's draft, which Create alone writes.
@MainActor final class RoadmapCoachIntegrationFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // The phone signed in to the stack's account, in the Roadmap room once the browser's roadmap has arrived by sync.
  func launch() throws -> XCUIApplication {
    let environment = ProcessInfo.processInfo.environment
    guard let server = environment["WM_COACH_E2E_SERVER"], let session = environment["WM_COACH_E2E_SESSION"] else {
      throw XCTSkip("requires tools/coach-e2e/room_stack.py")
    }
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e-roadmap-coach", "-server", server, "-telemetry", "-code-file", session, "-roadmap-coach", "on",
                           "-band-stands", "600"]
    app.launch()
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 30))
    menu.tap()
    let roadmap = app.roomItem("Roadmap")
    XCTAssertTrue(roadmap.waitForExistence(timeout: 5))
    roadmap.tap()
    XCTAssertTrue(app.roadmapStep("Read the wind").waitForExistence(timeout: 90), "the browser's roadmap arrives by sync")
    return app
  }

  func testAConversationBegunInABrowserOpensAndATurnRunsAgainstTheStack() throws {
    let app = try launch()
    let field = app.descendants(matching: .any)["roadmap-coach-field"]
    XCTAssertTrue(field.waitForHittable(timeout: 10))
    field.tap()
    field.typeText("What’s next?\n")
    let answer = app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch
    XCTAssertTrue(answer.waitForExistence(timeout: 90), "the turn's answer streams into the sheet")
    // The answer streams in word by word, so it is read once its words have come.
    let said = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", "open now"), object: answer)
    XCTAssertEqual(XCTWaiter().wait(for: [said], timeout: 30), .completed)

    app.buttons["roadmap-coach-history"].tap()
    let browsers = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row",
                                                                         "Which step is first?")).firstMatch
    XCTAssertTrue(browsers.waitForExistence(timeout: 30), "the conversation begun in a browser is in History")
    browsers.tap()
    XCTAssertTrue(app.staticTexts["Choose a sailing course comes first."].waitForExistence(timeout: 10))
    app.buttons["roadmap-coach-close"].tap()

    let row = app.roadmapStep("Read the wind")
    XCTAssertTrue(row.waitForHittable(timeout: 10))
    row.press(forDuration: 1)
    XCTAssertTrue(app.buttons["roadmap-ask-coach"].waitForHittable(timeout: 10))
    app.buttons["roadmap-ask-coach"].tap()
    field.tap()
    field.typeText("add a subtask: note the wind direction\n")
    XCTAssertTrue(app.staticTexts["Subtask added · Note the wind direction"].waitForExistence(timeout: 90), "the direct write's receipt")
    app.buttons["roadmap-undo"].tap()
    XCTAssertTrue(app.staticTexts["Undone"].waitForExistence(timeout: 30), "its Undo takes it back")
  }

  func testASentenceInTheNewStepFormFillsTheDraftThroughTheStack() throws {
    let app = try launch()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    app.buttons["roadmap-new-step"].tap()
    let name = app.descendants(matching: .any)["roadmap-form-name"]
    XCTAssertTrue(name.waitForHittable(timeout: 10))
    name.tap()
    name.typeText("Reefing basics\n")
    let field = app.descendants(matching: .any)["roadmap-coach-field"]
    XCTAssertTrue(field.waitForHittable(timeout: 10))
    field.tap()
    field.typeText("Something for stronger wind\n")
    XCTAssertTrue(app.staticTexts["Draft updated"].waitForExistence(timeout: 90), "the form's turn ran through the AI service and filled the draft")
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-form-description"].waitForValue("How to reduce sail area safely in stronger wind."))
    XCTAssertFalse(app.roadmapStep("Reefing basics").exists, "nothing is written until Create")
    XCTAssertTrue(app.buttons["roadmap-form-commit"].waitForHittable(timeout: 10))
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.roadmapStep("Reefing basics").waitForExistence(timeout: 30), "Create writes the person's step")
  }

  func testAProposalMintedInABrowserAppliesOnThePhone() throws {
    let app = try launch()
    let field = app.descendants(matching: .any)["roadmap-coach-field"]
    XCTAssertTrue(field.waitForHittable(timeout: 10))
    field.tap()
    field.typeText("What’s next?\n")
    XCTAssertTrue(app.staticTexts.matching(identifier: "roadmap-coach-answer").firstMatch.waitForExistence(timeout: 90))
    app.buttons["roadmap-coach-history"].tap()
    let browsers = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-coach-history-row",
                                                                         "Plan a supervised sail")).firstMatch
    XCTAssertTrue(browsers.waitForHittable(timeout: 30), "the browser's conversation holding a proposal is in History")
    browsers.tap()
    let card = app.descendants(matching: .any)["roadmap-coach-proposal"].firstMatch
    XCTAssertTrue(card.waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["2 suggested changes"].waitForExistence(timeout: 10))
    card.swipeUp()
    XCTAssertTrue(app.buttons["roadmap-coach-review"].firstMatch.waitForHittable(timeout: 10))
    app.buttons["roadmap-coach-review"].firstMatch.tap()
    XCTAssertTrue(app.buttons["roadmap-review-apply"].waitForHittable(timeout: 30))
    app.buttons["roadmap-review-apply"].tap()
    XCTAssertTrue(app.staticTexts["Applied · 2 changes"].waitForExistence(timeout: 30), "the browser's proposal applies on the phone")
    app.buttons["roadmap-coach-close"].tap()
    XCTAssertTrue(app.roadmapStep("Sail with an instructor").waitForExistence(timeout: 30), "its new step stands on the Board")
  }
}
