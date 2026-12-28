import XCTest

// The boards of folders (Roadmap · iOS FI.1 to FI.11), on a phone never signed in: *Windmill* over four roadmaps, *Health*
// over two, *Learn to sail* and *Learn Spanish* in none, and past eight roadmaps *Windsurfing basics*.
final class RoadmapFolderCaptures: DesignCapture {
  // All Roadmaps, from the title menu.
  func list(_ look: Look, on board: String = "roadmap-folders") -> XCUIApplication {
    let app = launch(board, look)
    XCTAssertTrue(app.roadmapView("Graph").waitForExistence(timeout: 60))
    app.openRoadmapMenu("Learn to sail")
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.navigationBars["All Roadmaps"].waitForExistence(timeout: 10))
    return app
  }

  func row(_ name: String, _ app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-listed", name)).firstMatch
  }

  func folder(_ name: String, _ app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-folder", name)).firstMatch
  }

  // A folder's page.
  func page(_ name: String, _ look: Look) -> XCUIApplication {
    let app = list(look)
    XCTAssertTrue(folder(name, app).waitForHittable(timeout: 10))
    folder(name, app).tap()
    XCTAssertTrue(app.navigationBars[name].waitForExistence(timeout: 10))
    return app
  }

  // A folder's page with its menu open.
  func menu(_ name: String, _ look: Look) -> XCUIApplication {
    let app = page(name, look)
    app.buttons["roadmap-folder-more"].tap()
    XCTAssertTrue(app.buttons["roadmap-folder-rename"].waitForExistence(timeout: 5))
    return app
  }

  // The Move sheet of a roadmap, from its page's row.
  func move(_ look: Look) -> XCUIApplication {
    let app = page("Windmill", look)
    row("Marketing site", app).swipeLeft()
    XCTAssertTrue(app.buttons["Move"].waitForHittable(timeout: 5))
    app.buttons["Move"].tap()
    XCTAssertTrue(app.navigationBars["Move to Folder"].waitForExistence(timeout: 5))
    return app
  }

  // New Folder's alert over All Roadmaps, a name typed and Create tapped.
  func make(_ name: String, _ app: XCUIApplication) {
    app.buttons["roadmap-list-new"].tap()
    XCTAssertTrue(app.buttons["roadmap-list-new-folder"].waitForExistence(timeout: 5))
    app.buttons["roadmap-list-new-folder"].tap()
    let field = app.alerts.textFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5))
    XCTAssertFalse(app.alerts.buttons["Create"].isEnabled)
    field.typeText(name)
    app.alerts.buttons["Create"].tap()
  }

  func testAllRoadmaps() {
    captureBoard("FI.1-roadmap-folders") { look in list(look) }
  }

  func testAllRoadmapsAtTheLargestText() {
    captureBoard("FI.1-roadmap-folders", in: Look.bothAtAX5) { look in list(look) }
  }

  func testNewMenu() {
    captureBoard("FI.2-roadmap-new-menu", in: Look.dark) { look in
      let app = list(look)
      app.buttons["roadmap-list-new"].tap()
      XCTAssertTrue(app.buttons["roadmap-list-new-folder"].waitForExistence(timeout: 5))
      return app
    }
  }

  func testFolderPage() {
    captureBoard("FI.3-roadmap-folder-page") { look in page("Windmill", look) }
  }

  func testFolderMenu() {
    captureBoard("FI.4-roadmap-folder-menu", in: Look.dark) { look in menu("Windmill", look) }
  }

  // The same menu, by a long press on the folder's row.
  func testFolderRowMenu() {
    captureBoard("FI.4-roadmap-folder-row-menu", in: Look.dark) { look in
      let app = list(look)
      folder("Windmill", app).press(forDuration: 1)
      XCTAssertTrue(app.buttons["roadmap-folder-rename"].waitForExistence(timeout: 5))
      return app
    }
  }

  func testRowSwipe() {
    captureBoard("FI.5-roadmap-row-move-delete", in: Look.dark) { look in
      let app = page("Windmill", look)
      row("Marketing site", app).swipeLeft()
      XCTAssertTrue(app.buttons["Move"].waitForHittable(timeout: 5) && app.buttons["Delete"].exists)
      return app
    }
  }

  // A folder just made holds no roadmap.
  func testEmptyFolder() {
    captureBoard("FI.6-roadmap-folder-empty", in: Look.dark) { look in
      let app = list(look)
      make("Garden", app)
      XCTAssertTrue(folder("Garden", app).waitForHittable(timeout: 10))
      folder("Garden", app).tap()
      XCTAssertTrue(app.staticTexts["No roadmaps here yet"].waitForExistence(timeout: 10))
      return app
    }
  }

  // A tap files the roadmap at once and closes the sheet.
  func testMoveSheet() {
    captureBoard("FI.7-roadmap-move", in: Look.dark) { look in move(look) }
    let app = move(Look(appearance: .dark))
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-move-folder", "Health")).firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Move to Folder"].waitForNonExistence(timeout: 5))
    XCTAssertTrue(row("Marketing site", app).waitForNonExistence(timeout: 5))
  }

  func testTakenName() {
    captureBoard("FI.8-roadmap-folder-name-taken", in: Look.dark) { look in
      let app = list(look)
      make("windmill", app)
      XCTAssertTrue(app.alerts.staticTexts["You already have a folder named Windmill."].waitForExistence(timeout: 5))
      XCTAssertEqual(app.alerts.textFields.firstMatch.value as? String, "windmill")
      return app
    }
  }

  // Delete Folder Only leaves the page and its roadmaps in none.
  func testDeleteQuestion() {
    let ask = { (look: Look) -> XCUIApplication in
      let app = self.menu("Windmill", look)
      app.buttons["Delete Folder"].tap()
      XCTAssertTrue(app.buttons["Delete 4 Roadmaps Too"].waitForExistence(timeout: 5))
      return app
    }
    captureBoard("FI.9-roadmap-folder-delete", in: Look.dark, opening: ask)
    let app = ask(Look(appearance: .dark))
    app.buttons["Delete Folder Only"].tap()
    XCTAssertTrue(app.navigationBars["All Roadmaps"].waitForExistence(timeout: 5))
    XCTAssertTrue(row("Windmill app", app).waitForExistence(timeout: 5) && !folder("Windmill", app).exists)
  }

  func testRoadmapDetails() {
    captureBoard("FI.10-roadmap-details-folder", in: Look.dark) { look in
      let app = launch("roadmap-folders", look)
      XCTAssertTrue(app.roadmapView("Graph").waitForExistence(timeout: 60))
      app.openRoadmapDetails("Learn to sail")
      return app
    }
  }

  func testFind() {
    captureBoard("FI.11-roadmap-find", in: Look.dark) { look in
      let app = list(look, on: "roadmap-folders-many")
      let field = app.searchFields.firstMatch
      XCTAssertTrue(field.waitForHittable(timeout: 10))
      field.tap()
      field.typeText("wind")
      XCTAssertTrue(row("Windsurfing basics", app).waitForExistence(timeout: 5) && !folder("Windmill", app).exists)
      return app
    }
  }

  func testFolderGuide() {
    captureBoard("FI.4-roadmap-folder-guide", in: Look.dark) { look in
      let app = menu("Windmill", look)
      app.buttons["roadmap-folder-guide"].tap()
      XCTAssertTrue(app.navigationBars["Guide"].waitForExistence(timeout: 5))
      return app
    }
  }
}
