import XCTest

@MainActor final class OnboardingFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // A fresh phone reads the four pages in order, lands on Where to start?, and replays them from You's About Windmill,
  // whose Done leaves from its last page or from any other.
  func testFirstLaunchFourScreensThenWhereToStart() {
    let pages = OnboardingPages.launch(), app = pages.app
    for page in 0..<4 {
      pages.assertPage(page)
      // VoiceOver reads the page top to bottom, and its picture is one image with nothing inside it.
      let snapshot = app.debugDescription
      let identifiers = snapshot.components(separatedBy: "Path to element:")[0].split(separator: "\n").compactMap { text -> String? in
        guard let start = text.range(of: "identifier: '")?.upperBound else { return nil }
        let value = text[start...]
        guard value.hasPrefix("onboarding-"), let end = value.firstIndex(of: "'") else { return nil }
        return String(value[..<end])
      }
      XCTAssertEqual(identifiers, page == 0
        ? ["onboarding-identity", "onboarding-exit", "onboarding-title", "onboarding-body", "onboarding-picture", "onboarding-page-control", "onboarding-next"]
        : (page < 3 ? ["onboarding-exit"] : []) + ["onboarding-eyebrow", "onboarding-title", "onboarding-body", "onboarding-tag", "onboarding-picture",
                                                  "onboarding-page-control", "onboarding-next"], snapshot)
      let picture = pages.picture(page)
      XCTAssertEqual([picture.staticTexts.count, picture.buttons.count, picture.images.count], [0, 0, 0])
      XCTAssertFalse(app.buttons["open-journal"].exists)
      app.buttons["onboarding-next"].tap()
    }
    pages.assertWhereToStart()
    XCTAssertFalse(app.textViews["journal-editor"].exists)

    app.buttons["open-journal"].tap()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10)); editor.tap()
    let doneWriting = app.buttons["done-writing"]
    XCTAssertTrue(doneWriting.waitForExistence(timeout: 5)); doneWriting.tap()
    app.buttons["you"].tap()
    let about = app.buttons["about-windmill"]
    XCTAssertTrue(about.waitForExistence(timeout: 5))
    XCTAssertEqual(about.label, "About Windmill")
    about.tap()
    for page in 0..<4 {
      pages.assertPage(page, replay: true)
      app.buttons["onboarding-next"].tap()
    }
    XCTAssertTrue(about.waitForExistence(timeout: 5))
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
    about.tap()
    pages.assertPage(0, replay: true)
    app.buttons["onboarding-next"].tap()
    pages.assertPage(1, replay: true)
    app.buttons["onboarding-exit"].tap()
    XCTAssertTrue(about.waitForExistence(timeout: 5))
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
    XCTAssertFalse(app.buttons["open-journal"].exists)
    app.buttons["Done"].tap()
    XCTAssertTrue(editor.waitForExistence(timeout: 5))
    XCTAssertEqual(editor.value as? String, "")
  }

  // A phone that already holds a page reads the introduction on its first plain launch too, and leaving it opens the
  // journal on that page, with no Where to start? between.
  func testAPhoneHoldingAPageReadsTheIntroductionThenOpensItsJournal() {
    let pages = OnboardingPages.launch(board: "onboarding-holding"), app = pages.app
    pages.assertPage(0)
    XCTAssertFalse(app.textViews["journal-editor"].exists)
    app.buttons["onboarding-exit"].tap()
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    XCTAssertEqual(editor.value as? String, "A page on this phone.")
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
    XCTAssertFalse(app.buttons["open-journal"].exists)
  }

  // A first launch through a link opens the link's door, the Gym room for a workout's, with no introduction over it, and the
  // next plain launch presents the introduction.
  func testAFirstLaunchThroughALinkOpensItsDoorAndTheNextPlainLaunchPresentsTheIntroduction() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "onboarding-fresh"]
    app.open(URL(string: "windmill://workout")!)
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 30))
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
    XCTAssertFalse(app.buttons["open-journal"].exists)
    app.terminate()
    app.launchArguments.append("-restore-board"); app.launch()
    OnboardingPages(app: app).assertPage(0)
  }

  // A link that arrives while the introduction is up closes it and opens the link's door, and the next plain launch
  // presents the introduction again; left by its own Skip, it stays away.
  func testALinkOverTheIntroductionClosesItAndTheNextPlainLaunchPresentsItAgain() {
    let pages = OnboardingPages.launch(), app = pages.app
    pages.assertPage(0)
    XCUIDevice.shared.system.open(URL(string: "windmill://workout")!)
    let open = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Open"]
    if open.waitForExistence(timeout: 5) { open.tap() }
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 15))
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
    app.terminate()
    app.launchArguments.append("-restore-board"); app.launch()
    pages.assertPage(0)
    app.buttons["onboarding-exit"].tap()
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 10))
    app.terminate(); app.launch()
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 20))
    XCTAssertFalse(app.staticTexts["onboarding-title"].exists)
  }
}
