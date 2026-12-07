import XCTest

// The four introduction pages as the onboarding flows read them, and Where to start? after them.
@MainActor struct OnboardingPages {
  let app: XCUIApplication
  static let titles = ["Three ways to grow.", "Map what you're learning.", "A page a night.", "Log the set."]
  static let bodies = [
    "A skill tree, a journal and a workout log under one roof. You can start without an account.",
    "Plant a goal as a tree of steps. Each one you finish opens the next, and you watch it grow.",
    "End the day with a line or a page, in your own words. Nothing is graded or shared.",
    "Two taps a set, and next time your numbers are already there."
  ]
  static let scenes = [
    "A traveller walks a winding path toward a windmill at sunset.",
    "A picker reaches for ripe fruit on a tree at dusk.",
    "A writer at a table, writing by candlelight under the moon.",
    "A lifter raises a barbell from the floor at dawn."
  ]

  static func launch(arguments: [String] = []) -> OnboardingPages {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "onboarding-fresh"] + arguments
    app.launch()
    return OnboardingPages(app: app)
  }

  func title(_ page: Int) -> XCUIElement {
    app.staticTexts.matching(identifier: "onboarding-title").matching(NSPredicate(format: "label == %@", Self.titles[page])).firstMatch
  }

  func picture(_ page: Int) -> XCUIElement {
    app.images.matching(identifier: "onboarding-picture").matching(NSPredicate(format: "label == %@", Self.scenes[page])).firstMatch
  }

  // The page names where it lives; Skip stands on the first three, Done on every page of a replay.
  func assertPage(_ page: Int, replay: Bool = false, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(title(page).waitForExistence(timeout: 10), file: file, line: line)
    XCTAssertTrue(app.staticTexts[Self.bodies[page]].exists, file: file, line: line)
    XCTAssertTrue(picture(page).exists, file: file, line: line)
    let control = app.pageIndicators["onboarding-page-control"]
    XCTAssertTrue(control.exists, file: file, line: line)
    XCTAssertEqual(app.pageIndicators.count, 1, file: file, line: line)
    XCTAssertEqual(control.label, "Page \(page + 1) of 4", file: file, line: line)
    if page > 0 {
      XCTAssertTrue(app.staticTexts[["ROADMAP", "JOURNAL", "GYM"][page - 1]].exists, file: file, line: line)
      XCTAssertTrue(app.staticTexts[["On the web", "In this app", "In this app"][page - 1]].exists, file: file, line: line)
    }
    let exit = app.buttons["onboarding-exit"]
    if replay || page < 3 {
      XCTAssertTrue(exit.exists, file: file, line: line)
      XCTAssertEqual(exit.label, replay ? "Done" : "Skip", file: file, line: line)
    } else {
      XCTAssertFalse(exit.exists, file: file, line: line)
    }
    let next = app.buttons["onboarding-next"]
    XCTAssertTrue(next.isHittable, file: file, line: line)
    XCTAssertEqual(next.label, page < 3 ? "Next" : replay ? "Done" : "Get started", file: file, line: line)
  }

  func assertWhereToStart(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 10), file: file, line: line)
    XCTAssertTrue(app.buttons["open-gym"].exists, file: file, line: line)
    XCTAssertTrue(app.staticTexts["Where to start?"].exists, file: file, line: line)
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists, file: file, line: line)
  }
}
