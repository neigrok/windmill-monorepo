import XCTest

// Apple's Shortcuts app where it lists Windmill's two App Shortcuts. Up to iOS 27.2 that is Windmill's page under Apps in the
// Library, where a tile's button runs it. iOS 27.3 has no Apps in the Library: a new shortcut lists them among its actions,
// and runs the one it was given.
@MainActor struct AppleShortcuts {
  let app = XCUIApplication(bundleIdentifier: "com.apple.shortcuts")
  var tiles: XCUIElement { app.cells.containing(.staticText, identifier: "Log set").firstMatch }

  // Opens Shortcuts at Windmill's and gives their names back. The first launch shows What's New over All Shortcuts.
  func openWindmill() -> [String] {
    app.launch()
    let whatsNew = app.buttons["Continue"], back = app.navigationBars.buttons["BackButton"]
    let windmill = app.buttons["Windmill"], newShortcut = app.buttons["main.button.newshortcut"]
    XCTAssertTrue(app.wait(timeout: 15) { whatsNew.exists || back.exists || windmill.exists || newShortcut.exists }, "Shortcuts opens")
    if whatsNew.exists { whatsNew.tap() }

    guard #available(iOS 27.3, *) else {
      if !windmill.exists, back.waitForExistence(timeout: 10) { back.tap() }
      XCTAssertTrue(windmill.waitForExistence(timeout: 10)); windmill.tap()
      XCTAssertTrue(tiles.waitForExistence(timeout: 10))
      XCTAssertEqual(tiles.buttons.allElementsBoundByIndex.map(\.identifier), ["plus", "dumbbell.fill"])
      return tiles.staticTexts.allElementsBoundByIndex.map(\.label)
    }

    XCTAssertTrue(newShortcut.waitForExistence(timeout: 10)); newShortcut.tap()
    let editor = app.buttons["Editor"], search = app.searchFields.firstMatch
    XCTAssertTrue(app.wait(timeout: 10) { editor.exists || search.exists }, "A new shortcut opens")
    if editor.exists { editor.tap() }
    XCTAssertTrue(search.waitForExistence(timeout: 10)); search.tap()
    search.typeText("Windmill")
    XCTAssertTrue(app.cells["Log set"].waitForExistence(timeout: 10), "The actions list Windmill")
    return app.cells.allElementsBoundByIndex.map(\.label).filter { !$0.isEmpty }
  }

  func startWorkout() {
    guard #available(iOS 27.3, *) else { return tiles.buttons["dumbbell.fill"].tap() }
    app.cells["Start workout"].tap()
    let play = app.buttons["play"]
    XCTAssertTrue(play.waitForExistence(timeout: 10)); play.tap()
  }
}
