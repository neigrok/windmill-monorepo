import XCTest

// The boards of one step (Roadmap · iOS S.1 to S.16): its page, its words edited where they stand, its Details, and New
// Step; then a step's delete question and its History, and the page and New Step as iOS 18 draws them (section 12).
final class RoadmapStepCaptures: DesignCapture {
  // Dark, Daylight and the largest text, which a board that only adds a menu or a question to another goes without.
  static let looks = Look.both + [Look(appearance: .dark, text: .ax5)]

  // *Learn to sail*'s Board, read once Up next heads it.
  func board(_ look: Look, _ board: String = "roadmap-workspace", standing: Bool = false) -> XCUIApplication {
    let app = launch(board, look, arguments: standing ? ["-band-stands", "600"] : [])
    XCTAssertTrue(app.roadmapGroup("upNext").waitForExistence(timeout: 30))
    return app
  }

  func page(of step: String, in app: XCUIApplication) {
    app.reach(app.roadmapStep(step)).tap()
    XCTAssertTrue(app.roadmapStepPage(step))
  }

  func readTheWind(_ look: Look, standing: Bool = false) -> XCUIApplication {
    let app = board(look, standing: standing)
    page(of: "Read the wind", in: app)
    return app
  }

  // New Step named *Reefing basics*, the words S.13 draws.
  func reefingBasics(_ look: Look) -> XCUIApplication {
    let app = board(look)
    let name = app.openNewStep()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Reefing basics")
    return app
  }

  // The same with its line unfolded and S.14's choices made.
  func reefingBasicsPlaced(_ look: Look) -> XCUIApplication {
    let app = reefingBasics(look)
    app.stepField("roadmap-new-step-line").tap()
    app.chooseStep("Read the wind", in: "Requires")
    app.chooseStep("Leave the dock", in: "Opens")
    return app
  }

  // *Reefing basics* created with a name alone, and its page: the one bare step.
  func bareStep(_ look: Look) -> XCUIApplication {
    let app = reefingBasics(look)
    app.buttons["roadmap-new-step-create"].tap()
    page(of: "Reefing basics", in: app)
    return app
  }

  // S.1: a full step, everyone's part over the person's own card.
  func testFullStep() {
    captureBoard("S.1-roadmap-step", in: Self.looks) { look in
      let app = readTheWind(look)
      targets([app.buttons["roadmap-complete"], app.buttons["roadmap-ask-coach"]])
      return app
    }
  }

  // S.2: a bare step, whose line has no chevron and whose card is New Subtask alone.
  func testBareStep() {
    captureBoard("S.2-roadmap-step-bare", in: Self.looks) { look in bareStep(look) }
  }

  // S.3: a Locked step keeps the ones it waits for in view.
  func testLocked() {
    captureBoard("S.3-roadmap-step-locked", in: Self.looks) { look in
      let app = board(look)
      page(of: "Sail solo", in: app)
      return app
    }
  }

  // S.4: a Done step, and its … menu with Reset and what that costs.
  func testDone() {
    let done = { (look: Look) -> XCUIApplication in
      let app = self.board(look)
      app.reach(app.buttons["roadmap-done"]).tap()
      XCTAssertTrue(app.navigationBars["Done"].waitForExistence(timeout: 10))
      self.page(of: "Name the boat parts", in: app)
      return app
    }
    captureBoard("S.4-roadmap-step-done", in: Self.looks, opening: done)
    captureBoard("S.4b-roadmap-step-done-menu") { look in
      let app = done(look)
      app.buttons["roadmap-step-more"].tap()
      XCTAssertTrue(app.buttons["roadmap-reset"].waitForExistence(timeout: 5))
      return app
    }
  }

  // S.5: just completed, Reset in Complete's place, and then Coach's whole row.
  func testJustCompleted() {
    captureBoard("S.5-roadmap-step-just-completed", in: Self.looks) { look in
      let app = readTheWind(look, standing: true)
      app.buttons["roadmap-complete"].tap()
      XCTAssertTrue(app.buttons["roadmap-take-back"].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("S.5b-roadmap-step-completed") { look in
      let app = readTheWind(look)
      app.buttons["roadmap-complete"].tap()
      XCTAssertTrue(app.buttons["roadmap-complete"].waitForNonExistence(timeout: 10) && app.buttons["roadmap-take-back"].waitForNonExistence(timeout: 10))
      return app
    }
  }

  // S.6: a step that opens a roadmap, its bar on the page and its door at the foot.
  func testOpensARoadmap() {
    captureBoard("S.6-roadmap-step-opens-a-roadmap", in: Self.looks) { look in
      let app = board(look, "roadmap-nested")
      page(of: "Learn to sail", in: app)
      return app
    }
  }

  // S.7: the line open on what the step requires and what it opens.
  func testLineOpen() {
    captureBoard("S.7-roadmap-step-line-open", in: Self.looks) { look in
      let app = readTheWind(look)
      app.stepField("roadmap-step-status").tap()
      XCTAssertTrue(app.stepField("roadmap-step-opens").waitForExistence(timeout: 5))
      return app
    }
  }

  // S.8: the step of a roadmap other people can see, whose card says it is the person's alone.
  func testSharedRoadmapsStep() {
    captureBoard("S.8-roadmap-step-of-a-shared-roadmap") { look in
      let app = board(look)
      app.openRoadmapMenu("Learn to sail")
      app.buttons["Share"].tap()
      let toggle = app.switches["roadmap-share-public"].switches.firstMatch
      XCTAssertTrue(app.tap({ toggle.tap() }, until: { toggle.waitForValue("1", timeout: 5) }))
      XCTAssertTrue(app.buttons["roadmap-share-copy"].waitForExistence(timeout: 30))
      app.buttons["roadmap-share-close"].tap()
      page(of: "Read the wind", in: app)
      app.reach(app.stepField("roadmap-step-private"))
      return app
    }
  }

  // S.9: a subtask typed where New Subtask stood, the two symbols between the cross and the check.
  func testAddingASubtask() {
    captureBoard("S.9-roadmap-step-adding-a-subtask", in: Self.looks) { look in
      let app = bareStep(look)
      app.reach(app.stepField("roadmap-new-subtask")).tap()
      app.stepField("roadmap-new-subtask").typeText("Tie in the first reef")
      return app
    }
  }

  // S.10: the description edited where it stands; the cross asking before a changed one goes; and the note, a word of it
  // set bold on the system's Format menu, which iOS 26 has.
  func testEditingTheText() {
    captureBoard("S.10-roadmap-step-editing-the-text", in: Self.looks) { look in
      let app = readTheWind(look)
      let text = app.stepField("roadmap-step-description")
      // At the largest text the last line stands under the foot.
      if look.text == nil { text.tapPastItsWords() } else { text.tap() }
      XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
      return app
    }
    captureBoard("S.10b-roadmap-step-discard-changes") { look in
      let app = readTheWind(look)
      let text = app.stepField("roadmap-step-description")
      text.tapPastItsWords()
      XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
      text.typeText(" Then name them.")
      app.buttons["roadmap-edit-cancel"].tap()
      XCTAssertTrue(app.buttons["roadmap-discard"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("S.10c-roadmap-step-editing-the-note") { look in
      let app = readTheWind(look)
      app.reach(app.stepField("roadmap-note")).tap()
      let note = app.stepField("roadmap-note-field")
      XCTAssertTrue(note.waitForExistence(timeout: 10) && app.keyboards.firstMatch.waitForExistence(timeout: 10))
      guard #available(iOS 26.0, *) else { return app }
      note.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 30, dy: 12)).doubleTap()
      XCTAssertTrue(app.menuItems["Copy"].waitForExistence(timeout: 5))
      // The edit menu's page turn, which iOS 26 calls Forward and iOS 27 Next Page.
      app.buttons.matching(NSPredicate(format: "label IN %@", ["Forward", "Next Page"])).firstMatch.tap()
      XCTAssertTrue(app.buttons["Format"].waitForExistence(timeout: 5))
      app.buttons["Format"].tap()
      XCTAssertTrue(app.buttons["Bold"].waitForExistence(timeout: 5) && app.buttons["Italic"].exists && !app.buttons["Underline"].exists)
      app.buttons["Bold"].tap()
      XCTAssertTrue(app.buttons["Bold"].waitForNonExistence(timeout: 5))
      return app
    }
  }

  // S.11: the … menu of an Up next step.
  func testMenu() {
    captureBoard("S.11-roadmap-step-menu") { look in
      let app = readTheWind(look)
      app.buttons["roadmap-step-more"].tap()
      XCTAssertTrue(app.buttons["Delete Step"].waitForExistence(timeout: 5))
      return app
    }
  }

  // S.12: Details over the page, and the four lists its rows open at the whole height.
  func testDetails() {
    captureBoard("S.12-roadmap-step-details", in: Self.looks) { look in
      let app = readTheWind(look)
      app.openStepDetails()
      return app
    }
    let places = [("S.12b", "requires", "Requires"), ("S.12c", "opens", "Opens"), ("S.12d", "roadmap", "Roadmap"), ("S.12e", "links", "Links")]
    for (board, place, title) in places {
      captureBoard(board + "-roadmap-step-" + place) { look in
        let app = readTheWind(look)
        app.openStepDetails()
        app.stepPlace(place).tap()
        XCTAssertTrue(app.navigationBars[title].waitForExistence(timeout: 5))
        return app
      }
    }
  }

  // S.13 and S.14: New Step with a name, and with its line unfolded and its places chosen; the Kind row's menu; and the
  // question its close asks once a description is typed.
  func testNewStep() {
    captureBoard("S.13-roadmap-new-step", in: Self.looks) { look in reefingBasics(look) }
    captureBoard("S.14-roadmap-new-step-details-open", in: Self.looks) { look in reefingBasicsPlaced(look) }
    captureBoard("S.14b-roadmap-new-step-kind") { look in
      let app = reefingBasicsPlaced(look)
      app.stepPlace("kind").tap()
      XCTAssertTrue(app.buttons["roadmap-edit-kinds"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("S.13b-roadmap-new-step-discard") { look in
      let app = reefingBasics(look)
      app.stepField("roadmap-new-step-description").tap()
      app.stepField("roadmap-new-step-description").typeText("Reduce sail early.")
      app.buttons["roadmap-new-step-close"].tap()
      XCTAssertTrue(app.buttons["roadmap-discard"].waitForExistence(timeout: 5))
      return app
    }
  }

  // S.15: Requires, the step chosen first and those that come after the new one behind the last line.
  func testRequires() {
    captureBoard("S.15-roadmap-new-step-requires", in: Self.looks) { look in
      let app = reefingBasicsPlaced(look)
      app.reach(app.stepPlace("requires")).tap()
      XCTAssertTrue(app.roadmapChoice("Read the wind").waitForExistence(timeout: 5))
      return app
    }
  }

  // S.16: a note's Delete, held on the note, asks once.
  func testDeletingANote() {
    captureBoard("S.16-roadmap-step-deleting-a-note") { look in
      let app = readTheWind(look)
      app.reach(app.stepField("roadmap-note")).press(forDuration: 1)
      XCTAssertTrue(app.buttons["Delete"].waitForHittable(timeout: 5))
      app.buttons["Delete"].tap()
      XCTAssertTrue(app.buttons["Delete Note"].waitForExistence(timeout: 5))
      return app
    }
  }

  // 03.8: the delete question on the page's … button, with what the delete costs.
  func testDeleteQuestion() {
    captureBoard("03.8-roadmap-step-delete-question", settle: 4) { look in
      let app = readTheWind(look)
      askDelete(app)
      return app
    }
  }

  // Delete Step from the page's … menu, up to its question.
  func askDelete(_ app: XCUIApplication) {
    app.buttons["roadmap-step-more"].tap()
    XCTAssertTrue(app.buttons["Delete Step"].waitForExistence(timeout: 5))
    app.buttons["Delete Step"].tap()
    XCTAssertTrue(app.staticTexts["Delete Read the wind?"].waitForExistence(timeout: 5))
  }

  // 03.12: *Read the wind* completed on its page, then its History from the page's … menu.
  func testHistory() {
    captureBoard("03.12-roadmap-step-history") { look in
      let app = readTheWind(look)
      app.buttons["roadmap-complete"].tap()
      XCTAssertTrue(app.buttons["roadmap-complete"].waitForNonExistence(timeout: 10))
      app.buttons["roadmap-step-more"].tap()
      XCTAssertTrue(app.buttons["roadmap-step-history"].waitForHittable(timeout: 5))
      app.buttons["roadmap-step-history"].tap()
      XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "roadmap-history-row").firstMatch.waitForExistence(timeout: 10))
      return app
    }
  }

  // 05.7: the step created, shown washed in Locked on the Board.
  func testCreated() {
    captureBoard("05.7-roadmap-created") { look in
      let app = reefingBasicsPlaced(look)
      app.buttons["roadmap-new-step-create"].tap()
      XCTAssertTrue(app.roadmapStep("Reefing basics").waitForHittable(timeout: 10))
      return app
    }
  }

  // 12.7 to 12.9: S.1, S.14 and the page's delete question as iOS 18 draws them: the bar's own material, bordered controls
  // at the foot, and the question an action sheet over the dim.
  func testOnIOS18() throws {
    try requireIOS18(board: "12.7")
    captureBoard("12.7-roadmap-step-page") { look in readTheWind(look) }
    captureBoard("12.8-roadmap-new-step") { look in reefingBasicsPlaced(look) }
    captureBoard("12.9-roadmap-step-delete-question") { look in
      let app = readTheWind(look)
      askDelete(app)
      return app
    }
  }
}
