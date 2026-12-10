import XCTest

// Share, Export, links and the public gallery against the verify skill's backend (Roadmap on iOS §3, §4, §7.3, §7.4): signed
// in as the owner of a roadmap the account holds, the phone makes it public and exports it where the launch names; then,
// signed in as another account, Planted in Public lists it, its Fork copies it, and the copy arrives by sync and opens on
// its Board. Against tools/roadmap-e2e/drive_stack.py, each case with accounts of its own: a public roadmap's link opens on
// a cover in the app signed out; a roadmap made public on the phone opens by its link in a real browser signed out; and
// a gallery the server fails to answer reports under the gallery's name and is read again by Try Again.
@MainActor final class RoadmapIntegrationFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // The Roadmap room of a launch signed in with a session's file, each account's storage its own.
  func launch(_ server: String, session: String, scenario: String) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", scenario, "-server", server, "-telemetry", "-code-file", session, "-roadmap-export", "roadmap-e2e.md"]
    app.launch()
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 30))
    menu.tap()
    let roadmap = app.roomItem("Roadmap")
    XCTAssertTrue(roadmap.waitForExistence(timeout: 5))
    roadmap.tap()
    return app
  }

  // The title of the open roadmap, once the roadmap named stands in the bar.
  func title(_ name: String, in app: XCUIApplication) -> XCUIElement {
    let title = app.navigationBars.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
    XCTAssertTrue(title.waitForExistence(timeout: 90))
    return title
  }

  func testARoadmapMadePublicIsExportedAndAnotherAccountForksItFromTheGallery() throws {
    let environment = ProcessInfo.processInfo.environment
    guard let server = environment["WM_ROADMAP_E2E_SERVER"], let owner = environment["WM_ROADMAP_E2E_OWNER"],
          let reader = environment["WM_ROADMAP_E2E_READER"], let roadmap = environment["WM_ROADMAP_E2E_ROADMAP"] else {
      throw XCTSkip("requires the verify skill's isolated backend")
    }
    var app = launch(server, session: owner, scenario: "gym-e2e-roadmap-owner")
    let toggle = app.switches["roadmap-share-public"], footer = app.staticTexts["roadmap-share-footer"]
    title(roadmap, in: app).tap()
    app.buttons["Share"].tap()
    XCTAssertTrue(toggle.waitForExistence(timeout: 10) && toggle.isEnabled)
    toggle.switches.firstMatch.tap()
    // The sentence says what public means once the change has reached the server.
    XCTAssertTrue(footer.waitForLabel("Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.", timeout: 30))
    app.buttons["roadmap-share-copy"].tap()
    app.buttons["roadmap-share-link"].tap()
    let shareSheetCopy = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Copy'")).firstMatch
    XCTAssertTrue(shareSheetCopy.waitForExistence(timeout: 30))
    shareSheetCopy.tap()
    XCTAssertTrue(shareSheetCopy.waitForNonExistence(timeout: 10))
    app.buttons["roadmap-share-close"].tap()
    XCTAssertTrue(toggle.waitForNonExistence(timeout: 10))
    title(roadmap, in: app).tap()
    app.buttons["Export"].tap()
    // The switch's change reaches the server before the phone goes.
    app.buttons["you"].tap()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 60))
    app.terminate()

    app = launch(server, session: reader, scenario: "gym-e2e-roadmap-reader")
    XCTAssertTrue(app.buttons["roadmap-new"].waitForExistence(timeout: 60), "the reader's account holds no roadmap yet")
    app.buttons["roadmap-new"].tap()
    let name = app.textFields["roadmap-new-name"]
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    name.tap()
    name.typeText("A place to start")
    app.buttons["roadmap-new-create"].tap()
    title("A place to start", in: app).tap()
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.buttons["roadmap-gallery-open"].waitForExistence(timeout: 10))
    app.buttons["roadmap-gallery-open"].tap()
    let row = app.cells.containing(.staticText, identifier: roadmap).firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 30))
    row.buttons["roadmap-gallery-fork"].tap()
    let copy = row.buttons["roadmap-gallery-copy"]
    XCTAssertTrue(copy.waitForExistence(timeout: 60))
    copy.tap()
    XCTAssertTrue(app.staticTexts["Forked"].exists || title(roadmap, in: app).exists)
    XCTAssertTrue(app.buttons["roadmap-group-locked"].waitForExistence(timeout: 60) || app.buttons["roadmap-group-upNext"].exists)
  }

  // Roadmap · iOS 09.4: a public roadmap's link on the stack's site, handed to the app on a phone never signed in, opens on
  // a cover with the owner's progress, on its Graph, whose Board lists its steps; the cover closes to the room.
  func testASharedLinkOpensOnACoverInTheAppSignedOut() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Shared", done: ["Choose a sailing course"], public: true)
    let app = stack.launch(signedIn: nil, more: ["-roadmap-link", stack.server + "/t/" + tree])
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-graph"].waitForExistence(timeout: 60))
    XCTAssertTrue(app.staticTexts["Shared roadmap · 1 of 6 done"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.buttons["roadmap-cover-close"].exists && app.buttons["roadmap-fork"].exists)
    app.segmentedControls.buttons["Board"].tap()
    XCTAssertTrue(app.roadmapStep("Read the wind").waitForExistence(timeout: 10))
    app.buttons["roadmap-cover-close"].tap()
    XCTAssertTrue(app.buttons["roadmap-cover-close"].waitForNonExistence(timeout: 10))
    try stack.end(words: ["E2E Shared", "Read the wind"], events: ["roadmap_link_opened"])
  }

  // Roadmap · iOS 09.1 to 09.3: Share on the phone makes the roadmap public, and its link opens in a real browser that
  // holds no session: the web app draws the roadmap and its steps.
  func testARoadmapMadePublicOnThePhoneOpensInABrowserSignedOut() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    let toggle = app.switches["roadmap-share-public"], footer = app.staticTexts["roadmap-share-footer"]
    stack.title("E2E Plan", in: app).tap()
    app.buttons["Share"].tap()
    XCTAssertTrue(toggle.waitForExistence(timeout: 10) && toggle.isEnabled)
    toggle.switches.firstMatch.tap()
    XCTAssertTrue(footer.waitForLabel("Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.", timeout: 30))
    app.buttons["roadmap-share-close"].tap()
    XCTAssertTrue(toggle.waitForNonExistence(timeout: 10))
    stack.wait("public reaches the browser") { $0.roadmap("E2E Plan")?.visibility == "public" }
    let page = try stack.page("/t/" + tree, words: ["E2E Plan", "Read the wind", "Leave the dock"])
    XCTAssertEqual(page.found, ["E2E Plan", "Read the wind", "Leave the dock"], "the web app draws the roadmap signed out")
    XCTAssertFalse(page.failed)
    try stack.end(words: ["E2E Plan", "Read the wind"], events: ["roadmap_verb"])
  }

  // Roadmap on iOS §11: the gallery's read that the server answers 500 says the gallery cannot be reached, with Try Again,
  // and reports once under the gallery's name with no address or title; Try Again reads it.
  func testAGalleryTheServerFailsReportsUnderItsNameAndTryAgainReadsIt() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    let app = stack.launch()
    stack.title("E2E Plan", in: app).tap()
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.buttons["roadmap-gallery-open"].waitForExistence(timeout: 10))
    try stack.fail("/v1/gallery")
    app.buttons["roadmap-gallery-open"].tap()
    let unreached = app.staticTexts["Can’t reach the gallery just now."]
    XCTAssertTrue(unreached.waitForExistence(timeout: 30))
    app.buttons["roadmap-gallery-try-again"].tap()
    XCTAssertTrue(unreached.waitForNonExistence(timeout: 30))
    let ended = try stack.end(words: ["E2E Plan"], events: ["roadmap_gallery"], reports: 1)
    XCTAssertEqual(ended.reports, [RoadmapStack.Ended.Report(operation: "roadmap_gallery", kind: "http")])
  }
}
