import XCTest

// The boards of a step that opens a roadmap (Roadmap · iOS 04.6, 05.1's Roadmap row, 07.1 to 07.12b), on the simulator's
// nested boards: *Become a day skipper*, whose *Learn to sail* opens *Learn to sail*; and of a roadmap opened from many
// places (14.1 to 14.13), in Dark: *My year*'s subtree *Learn to sail*, which steps of *Holidays* and *Work* open.
final class RoadmapNestedCaptures: DesignCapture {
  // The board's Board at rest; a band stands one second, so an act's band has gone by the time a later screen is taken.
  func skipper(_ look: Look, board: String = "roadmap-nested", standing seconds: Int? = nil) -> XCUIApplication {
    let app = launch(board, look, arguments: seconds.map { ["-band-stands", String($0)] } ?? [])
    XCTAssertTrue(app.navigationBars["Become a day skipper"].waitForExistence(timeout: 60))
    XCTAssertTrue(app.roadmapStep("Day skipper exam").waitForExistence(timeout: 30))
    return app
  }

  func page(of step: String, in app: XCUIApplication) {
    XCTAssertTrue(app.roadmapStep(step).waitForHittable(timeout: 30))
    app.roadmapStep(step).tap()
    XCTAssertTrue(app.roadmapStepPage(step))
  }

  // The attach list from a step page's … menu.
  func attachList(of step: String, in app: XCUIApplication) {
    page(of: step, in: app)
    app.buttons["roadmap-step-more"].tap()
    XCTAssertTrue(app.buttons["Attach a Roadmap"].waitForExistence(timeout: 5))
    app.buttons["Attach a Roadmap"].tap()
    XCTAssertTrue(app.navigationBars["Roadmap"].waitForExistence(timeout: 10))
  }

  func paste(in app: XCUIApplication) {
    XCTAssertTrue(app.buttons["roadmap-attach-paste"].waitForHittable(timeout: 10))
    app.buttons["roadmap-attach-paste"].tap()
  }

  // 04.6: the step that opens a roadmap on the Graph, its mark beside its caption and the roadmap's progress under it.
  func testGraph() {
    captureBoard("04.6-roadmap-graph-opens-a-roadmap", settle: 2) { look in
      let app = skipper(look)
      // Opened from its row, the step is brought to the centre at a zoom where its caption, mark and line show.
      XCTAssertTrue(app.roadmapStep("Learn to sail").waitForHittable(timeout: 10))
      app.roadmapStep("Learn to sail").press(forDuration: 1)
      XCTAssertTrue(app.buttons["Open in Graph"].waitForExistence(timeout: 5))
      app.buttons["Open in Graph"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["roadmap-graph"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 07.1 and 07.1b: the Board with the row's second line saying the roadmap it opens, and the row slid right for Open.
  func testBoard() {
    captureBoard("07.1-roadmap-board-opens-a-roadmap", settle: 1.5) { look in skipper(look) }
    captureBoard("07.1b-roadmap-swipe-reveals-open") { look in
      let app = skipper(look)
      app.roadmapStep("Learn to sail").swipeRight()
      XCTAssertTrue(app.buttons["Open"].waitForExistence(timeout: 5))
      return app
    }
  }

  // 07.2 and 07.2b: the step's page Up next, and Locked once its prerequisite is reset.
  func testStepPage() {
    captureBoard("07.2-roadmap-step-opens-a-roadmap") { look in
      let app = skipper(look)
      page(of: "Learn to sail", in: app)
      return app
    }
    captureBoard("07.2b-roadmap-step-locked-opens-a-roadmap") { look in
      let app = skipper(look, standing: 1)
      page(of: "Learn to sail", in: app)
      page(of: "Day skipper theory", in: app)
      app.buttons["roadmap-reset"].tap()
      XCTAssertTrue(app.buttons["roadmap-reset"].waitForNonExistence(timeout: 10))
      app.navigationBars.firstMatch.buttons.element(boundBy: 0).tap()
      XCTAssertTrue(app.roadmapStepPage("Learn to sail"))
      return app
    }
  }

  // F.35: Learn to sail's Board, gone into from its step's page.
  func testGoneIn() {
    captureBoard("07.3-roadmap-gone-in", settle: 1.5) { look in
      let app = skipper(look)
      page(of: "Learn to sail", in: app)
      app.buttons["roadmap-open-roadmap"].tap()
      XCTAssertTrue(app.navigationBars["Learn to sail"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.roadmapStep("Read the wind").waitForExistence(timeout: 10))
      return app
    }
  }

  // 07.4: the step Done by its roadmap, every step of which is done.
  func testDoneByItsRoadmap() {
    captureBoard("07.4-roadmap-step-done-by-its-roadmap") { look in
      let app = skipper(look, board: "roadmap-nested-done")
      app.reach(app.buttons["roadmap-done"]).tap()
      XCTAssertTrue(app.navigationBars["Done"].waitForExistence(timeout: 10))
      page(of: "Learn to sail", in: app)
      return app
    }
  }

  // 07.5a to 07.5d: the odd ends, each on its step's page, and the three on the Board.
  func testOddEnds() {
    for (screen, step) in [("07.5a-roadmap-odd-end-no-steps", "Night passage"), ("07.5b-roadmap-odd-end-loops-back", "Learn to sail"),
                           ("07.5c-roadmap-odd-end-not-found", "Log 100 miles")] {
      captureBoard(screen) { look in
        let app = skipper(look, board: "roadmap-nested-odd")
        page(of: step, in: app)
        return app
      }
    }
    captureBoard("07.5d-roadmap-odd-ends-on-the-board", settle: 1.5) { look in skipper(look, board: "roadmap-nested-odd") }
  }

  // 07.6, 07.6b and 07.6c: the attach list from the … menu, with no other roadmap, and from Change Roadmap.
  func testAttachList() {
    captureBoard("07.6-roadmap-attach-a-roadmap") { look in
      let app = skipper(look)
      attachList(of: "Log 100 miles", in: app)
      return app
    }
    captureBoard("07.6b-roadmap-attach-no-other-roadmaps") { look in
      let app = launch("roadmap-learn-to-sail", look)
      XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
      attachList(of: "Read the wind", in: app)
      return app
    }
    captureBoard("07.6c-roadmap-attach-step-opens-one") { look in
      let app = skipper(look)
      page(of: "Learn to sail", in: app)
      app.buttons["roadmap-step-roadmap-more"].tap()
      XCTAssertTrue(app.buttons["Change Roadmap"].waitForExistence(timeout: 5))
      app.buttons["Change Roadmap"].tap()
      XCTAssertTrue(app.buttons["roadmap-attach-none"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 07.7 and 07.7b: a pasted link to someone else's roadmap, and one with no roadmap the person can read.
  func testPastedLink() {
    captureBoard("07.7-roadmap-attach-someone-elses") { look in
      let app = skipper(look)
      attachList(of: "Log 100 miles", in: app)
      paste(in: app)
      XCTAssertTrue(app.buttons["roadmap-attach-fork"].waitForHittable(timeout: 30))
      return app
    }
    captureBoard("07.7b-roadmap-attach-nothing-there") { look in
      let app = skipper(look)
      UIPasteboard.general.url = URL(string: "https://windmill.works/t/t_00000000000000fe")
      attachList(of: "Log 100 miles", in: app)
      paste(in: app)
      XCTAssertTrue(app.staticTexts["No roadmap you can read is at that address."].waitForExistence(timeout: 30))
      return app
    }
  }

  // 07.8 to 07.10: *Learn to sail* attached with the band; the … menu; marked Done by hand first, attached with the mark
  // set aside; and detached with the mark back. The board whose step opens no roadmap yet is attached afresh.
  func testAttachAndDetach() {
    let attached = { (app: XCUIApplication, completing: Bool) in
      self.page(of: "Learn to sail", in: app)
      XCTAssertTrue(app.buttons["roadmap-complete"].waitForHittable(timeout: 10))
      if completing {
        app.buttons["roadmap-complete"].tap()
        XCTAssertTrue(app.buttons["roadmap-reset"].waitForHittable(timeout: 10))
      }
      app.buttons["roadmap-step-more"].tap()
      XCTAssertTrue(app.buttons["Attach a Roadmap"].waitForExistence(timeout: 5))
      app.buttons["Attach a Roadmap"].tap()
      let sail = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-attach-row", "Learn to sail")).firstMatch
      XCTAssertTrue(sail.waitForHittable(timeout: 10))
      sail.tap()
      XCTAssertTrue(app.staticTexts["Roadmap attached"].waitForExistence(timeout: 10))
    }
    captureBoard("07.8-roadmap-attached") { look in
      let app = skipper(look, board: "roadmap-nested-unattached")
      attached(app, false)
      return app
    }
    captureBoard("07.8b-roadmap-attached-mark-set-aside") { look in
      let app = skipper(look, board: "roadmap-nested-unattached")
      attached(app, true)
      return app
    }
    captureBoard("07.9-roadmap-row-menu") { look in
      let app = skipper(look)
      page(of: "Learn to sail", in: app)
      app.buttons["roadmap-step-roadmap-more"].tap()
      XCTAssertTrue(app.buttons["Detach Roadmap"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("07.10-roadmap-detached-mark-back") { look in
      let app = skipper(look, board: "roadmap-nested-unattached")
      attached(app, true)
      app.buttons["roadmap-step-roadmap-more"].tap()
      XCTAssertTrue(app.buttons["Detach Roadmap"].waitForExistence(timeout: 5))
      app.buttons["Detach Roadmap"].tap()
      XCTAssertTrue(app.buttons["roadmap-step-roadmap-more"].waitForNonExistence(timeout: 10))
      return app
    }
  }

  // 07.11 and 07.11b: a step with a subtree, and the subtree gone into with its title's menu open.
  func testSubtree() {
    captureBoard("07.11-roadmap-step-with-a-subtree") { look in
      let app = skipper(look, board: "roadmap-nested-subtree")
      page(of: "Night passage", in: app)
      return app
    }
    captureBoard("07.11b-roadmap-inside-a-subtree-menu") { look in
      let app = skipper(look, board: "roadmap-nested-subtree")
      page(of: "Night passage", in: app)
      app.buttons["roadmap-open-roadmap"].tap()
      XCTAssertTrue(app.navigationBars["Night passage"].waitForExistence(timeout: 10))
      app.openRoadmapMenu("Night passage")
      return app
    }
  }

  // F.27, on the Board: the question on the row of a step that owns a subtree, with what goes with it.
  func testDeleteQuestionOnAStepThatOwnsARoadmap() {
    captureBoard("03.8c-roadmap-delete-question-with-a-subtree", settle: 2.5) { look in
      let app = skipper(look, board: "roadmap-nested-subtree")
      app.reach(app.roadmapStep("Night passage")).swipeLeft()
      XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
      app.buttons["Delete"].tap()
      XCTAssertTrue(app.staticTexts["Delete Night passage?"].waitForExistence(timeout: 5))
      return app
    }
  }

  // 07.12a and 07.12b: fork first, tapped with no connection, and signed out.
  func testForkFirst() {
    captureBoard("07.12a-roadmap-fork-first-no-connection") { look in
      let app = skipper(look, board: "roadmap-nested-offline")
      attachList(of: "Log 100 miles", in: app)
      paste(in: app)
      XCTAssertTrue(app.buttons["roadmap-attach-fork"].waitForHittable(timeout: 30))
      app.buttons["roadmap-attach-fork"].tap()
      XCTAssertTrue(app.staticTexts["Forking needs a connection."].waitForExistence(timeout: 10))
      return app
    }
    captureBoard("07.12b-roadmap-fork-first-signed-out") { look in
      let app = skipper(look, board: "roadmap-nested-signed-out")
      attachList(of: "Log 100 miles", in: app)
      paste(in: app)
      XCTAssertTrue(app.buttons["roadmap-attach-fork"].waitForHittable(timeout: 30))
      return app
    }
  }

  // 05.1: New Step with its Roadmap row.
  func testNewStepRoadmapRow() {
    captureBoard("05.1-roadmap-new-step-roadmap-row") { look in
      let app = skipper(look)
      XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 30))
      app.buttons["roadmap-new-step"].tap()
      XCTAssertTrue(app.buttons["roadmap-form-roadmap"].waitForExistence(timeout: 10))
      return app
    }
  }

  // Section 14's board at rest, on *Holidays* unless the variation opens another roadmap.
  func manyPlaces(_ look: Look, board: String = "roadmap-nested-many", on roadmap: String = "Holidays", showing step: String = "Charter a boat") -> XCUIApplication {
    let app = launch(board, look)
    XCTAssertTrue(app.navigationBars[roadmap].waitForExistence(timeout: 60))
    XCTAssertTrue(app.roadmapStep(step).waitForExistence(timeout: 30))
    return app
  }

  // An attach list's row by the roadmap's name, and its disclosure opened by the chevron at the row's end, past the name
  // that chooses it.
  func choice(_ name: String, in app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-attach-row", name)).firstMatch
  }

  func disclose(_ name: String, in app: XCUIApplication) {
    let row = choice(name, in: app)
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.maxX - 36, dy: row.frame.midY)).tap()
  }

  // Inside *Learn to sail*, gone into through *Holidays*' *Charter a boat*, by its page's Roadmap row.
  func insideLearnToSail(_ app: XCUIApplication) {
    page(of: "Charter a boat", in: app)
    app.buttons["roadmap-step-roadmap"].tap()
    XCTAssertTrue(app.navigationBars["Learn to sail"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.roadmapStep("Sail solo").waitForExistence(timeout: 10))
  }

  // 14.1 to 14.4b: Attach a Roadmap from *Holidays*, collapsed, disclosed, from Change Roadmap with *Learn to sail* checked
  // and searched; and from inside *Learn to sail*, with the roadmaps a step there would close a loop with dimmed, and
  // *Work*'s copied link pasted.
  func testAttachFromManyPlaces() {
    captureBoard("14.1-roadmap-attach-outline", in: Look.dark) { look in
      let app = manyPlaces(look)
      attachList(of: "Sail to the islands", in: app)
      XCTAssertTrue(choice("Reading list", in: app).waitForExistence(timeout: 10))
      return app
    }
    captureBoard("14.2-roadmap-attach-outline-disclosed", in: Look.dark) { look in
      let app = manyPlaces(look)
      attachList(of: "Sail to the islands", in: app)
      disclose("My year", in: app)
      disclose("Learn to sail", in: app)
      XCTAssertTrue(choice("Rig the boat", in: app).waitForExistence(timeout: 10))
      return app
    }
    captureBoard("14.2b-roadmap-change-roadmap-to-a-subtree", in: Look.dark) { look in
      let app = manyPlaces(look)
      page(of: "Charter a boat", in: app)
      app.buttons["roadmap-step-roadmap-more"].tap()
      XCTAssertTrue(app.buttons["Change Roadmap"].waitForExistence(timeout: 5))
      app.buttons["Change Roadmap"].tap()
      // The roadmap the step opens stands checked under the roadmap above it, disclosed as the list opens.
      let checked = NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@ AND selected == true", "roadmap-attach-row", "Learn to sail")
      XCTAssertTrue(app.buttons.matching(checked).firstMatch.waitForExistence(timeout: 10))
      return app
    }
    captureBoard("14.3-roadmap-attach-outline-searched", in: Look.dark) { look in
      let app = manyPlaces(look)
      attachList(of: "Sail to the islands", in: app)
      let field = app.searchFields.firstMatch
      XCTAssertTrue(field.waitForHittable(timeout: 10))
      field.tap()
      field.typeText("sail")
      XCTAssertTrue(choice("Sail training budget", in: app).waitForExistence(timeout: 10))
      return app
    }
    captureBoard("14.4-roadmap-attach-outline-loops", in: Look.dark) { look in
      let app = manyPlaces(look)
      insideLearnToSail(app)
      attachList(of: "Sail solo", in: app)
      disclose("My year", in: app)
      disclose("Learn to sail", in: app)
      XCTAssertTrue(choice("Rig the boat", in: app).waitForExistence(timeout: 10))
      return app
    }
    captureBoard("14.4b-roadmap-attach-pasted-loop", in: Look.dark) { look in
      let app = manyPlaces(look)
      insideLearnToSail(app)
      attachList(of: "Sail solo", in: app)
      paste(in: app)
      XCTAssertTrue(app.staticTexts["roadmap-attach-refusal"].waitForExistence(timeout: 10))
      XCTAssertTrue(app.navigationBars["Roadmap"].exists)
      return app
    }
  }

  // 14.5 to 14.8: *Holidays*' Board with the pill of the subtree its step opens, that step's page, the way back from the
  // subtree gone into through it, and *Work*, two of whose steps open it.
  func testOpenedFromManyPlaces() {
    captureBoard("14.5-roadmap-board-opens-a-subtree", in: Look.dark, settle: 1.5) { look in manyPlaces(look) }
    captureBoard("14.6-roadmap-step-opens-a-subtree", in: Look.dark) { look in
      let app = manyPlaces(look)
      page(of: "Charter a boat", in: app)
      return app
    }
    captureBoard("14.7-roadmap-way-back", in: Look.dark) { look in
      let app = manyPlaces(look)
      insideLearnToSail(app)
      // Back held down lists the way back, and a finger lifted away from the list leaves it standing.
      let back = app.navigationBars.firstMatch.buttons.element(boundBy: 0)
      XCTAssertTrue(back.waitForHittable(timeout: 10))
      back.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        .press(forDuration: 1.2, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.03)))
      for screen in ["Charter a boat", "Holidays"] {
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label == %@ AND identifier == %@", screen, "")).firstMatch.waitForExistence(timeout: 5))
      }
      return app
    }
    captureBoard("14.8-roadmap-board-two-steps-open-a-subtree", in: Look.dark, settle: 1.5) { look in
      manyPlaces(look, board: "roadmap-nested-many-work", on: "Work", showing: "Team sail day")
    }
  }

  // 14.11 to 14.13: deleting *My year*, deleting its *Learn to sail*, and *Holidays* once it is gone.
  func testDeleteWhatManyPlacesOpen() {
    captureBoard("14.11-roadmap-delete-roadmap-opened-elsewhere", in: Look.dark) { look in
      let app = manyPlaces(look, board: "roadmap-nested-many-year", on: "My year", showing: "Learn to sail")
      app.openRoadmapDetails("My year", page: "delete")
      XCTAssertTrue(app.staticTexts["Delete My year?"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("14.12-roadmap-delete-step-with-a-subtree-opened-elsewhere", in: Look.dark) { look in
      let app = manyPlaces(look, board: "roadmap-nested-many-year", on: "My year", showing: "Learn to sail")
      page(of: "Learn to sail", in: app)
      app.buttons["roadmap-step-more"].tap()
      XCTAssertTrue(app.buttons["Delete Step"].waitForExistence(timeout: 5))
      app.buttons["Delete Step"].tap()
      XCTAssertTrue(app.staticTexts["Delete Learn to sail?"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("14.13-roadmap-board-subtree-not-found", in: Look.dark, settle: 1.5) { look in
      manyPlaces(look, board: "roadmap-nested-many-gone")
    }
  }
}
