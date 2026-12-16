import XCTest

// Shell · iOS 9, Turning on an AI feature (docs/design/ios/ai-consent.md): the ask over Coach and the journal, what each
// answer leaves, and You › Settings › AI services. A board starts with every feature on but those `-ai-services-unasked`
// names.
final class AiConsentCaptures: DesignCapture {
  // 36a, 37b: gym Coach signed out asks at Send, and Not now leaves the question in the field, unsent.
  func testCoachAsks() {
    for look in Look.both {
      let app = launch("shell-last-room", look, arguments: ["-ai-services-unasked", "coach"])
      openGymFromJournal(app, opensOn: .coach)
      let field = app.descendants(matching: .any)["coach-question"]
      XCTAssertTrue(field.waitForExistence(timeout: 15))
      field.tap(); field.typeText("How heavy should I squat?")
      app.buttons["coach-send"].tap()
      XCTAssertTrue(app.staticTexts["ai-consent-title"].waitForExistence(timeout: 10))
      capture("36a-coach-asks", look, app, settle: 1.5)

      app.buttons["ai-consent-refuse"].tap()
      XCTAssertTrue(app.staticTexts["ai-consent-title"].waitForNonExistence(timeout: 10))
      capture("37b-coach-not-now", look, app)
      app.terminate()
    }
  }

  // 36c, 36d, 37c, 37d: the journal's blocking ask at its first open, at the largest text too, and the journal after each
  // answer.
  func openJournalAsk(_ look: Look) -> XCUIApplication {
    let app = launch("05-journal-first-open", look, arguments: ["-ai-services-unasked", "echoes"])
    XCTAssertTrue(app.staticTexts["ai-consent-title"].waitForExistence(timeout: 30))
    return app
  }
  func answerJournalAsk(_ look: Look, with answer: String) -> XCUIApplication {
    let app = openJournalAsk(look)
    app.buttons[answer].tap()
    XCTAssertTrue(app.staticTexts["ai-consent-title"].waitForNonExistence(timeout: 10))
    return app
  }
  func testJournalAsks() {
    captureBoard("36c-journal-asks-about-echoes", settle: 1.5) { look in openJournalAsk(look) }
    captureBoard("36d-journal-asks-at-ax5", in: Look.bothAtAX5, settle: 1.5) { look in openJournalAsk(look) }
    captureBoard("37c-journal-after-turn-on", settle: 1.5) { look in answerJournalAsk(look, with: "ai-consent-turn-on") }
    captureBoard("37d-journal-after-leave-off", settle: 1.5) { look in answerJournalAsk(look, with: "ai-consent-refuse") }
  }

  // 38a–38d: You signed in, its AI services row, and the page all on, mixed and all off.
  func openAiServices(_ look: Look, unasked: [String] = []) -> XCUIApplication {
    let app = launch("24b", look, arguments: ["-apple-fixture", "linking"] + (unasked.isEmpty ? [] : ["-ai-services-unasked", unasked.joined(separator: ",")]))
    reach(app.buttons["settings-ai-services"], app).tap()
    XCTAssertTrue(app.switches["ai-services-coach"].waitForExistence(timeout: 10))
    return app
  }
  func testSettings() {
    captureBoard("38a-you-ai-services-row") { look in
      let app = launch("24b", look, arguments: ["-apple-fixture", "linking"])
      _ = reach(app.buttons["settings-ai-services"], app)
      return app
    }
    captureBoard("38b-ai-services-all-on") { look in openAiServices(look) }
    captureBoard("38c-ai-services-mixed") { look in openAiServices(look, unasked: ["talk"]) }
    captureBoard("38d-ai-services-all-off") { look in
      let app = openAiServices(look)
      for feature in ["coach", "talk", "echoes"] {
        let toggle = app.switches["ai-services-\(feature)"]
        toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
        XCTAssertTrue(toggle.waitForValue("0", timeout: 5))
      }
      return app
    }
  }

  // 38e: You signed out, the same row.
  func testSettingsSignedOut() {
    captureBoard("38e-you-signed-out-ai-services-row") { look in
      let app = launch("shell-last-room", look)
      XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 10))
      app.buttons["you"].tap()
      _ = reach(app.buttons["settings-ai-services"], app)
      return app
    }
  }
}
