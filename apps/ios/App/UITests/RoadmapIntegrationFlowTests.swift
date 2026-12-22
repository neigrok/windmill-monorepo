import XCTest

// Share, Export and links against the verify skill's backend (Roadmap on iOS §3, §4, §6, §7.3, §7.4): signed in as the owner
// of a roadmap the account holds, the phone makes it public, copies its link and exports it where the launch names; then,
// signed in as another account, the link pasted into Attach a Roadmap is forked first, the copy arrives by sync and is
// attached to the reader's own step, which opens it. Against tools/roadmap-e2e/drive_stack.py, each case with accounts of
// its own: a public roadmap's link opens on a cover in the app signed out; and a roadmap made public on the phone opens by
// its link in a real browser signed out.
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

  func testARoadmapMadePublicIsExportedAndAnotherAccountForksItFromItsLink() throws {
    let environment = ProcessInfo.processInfo.environment
    guard let server = environment["WM_ROADMAP_E2E_SERVER"], let owner = environment["WM_ROADMAP_E2E_OWNER"],
          let reader = environment["WM_ROADMAP_E2E_READER"], let roadmap = environment["WM_ROADMAP_E2E_ROADMAP"] else {
      throw XCTSkip("requires the verify skill's isolated backend")
    }
    var app = launch(server, session: owner, scenario: "gym-e2e-roadmap-owner")
    let toggle = app.switches["roadmap-share-public"], footer = app.staticTexts["roadmap-share-footer"]
    XCTAssertTrue(title(roadmap, in: app).exists)
    app.openRoadmapMenu(roadmap)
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
    app.openRoadmapDetails(roadmap, page: "export")
    app.closeRoadmapDetails()
    // The switch's change reaches the server before the phone goes.
    app.openYou()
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
    // The blank roadmap's one step, named as the roadmap, is given the owner's roadmap by the link the owner copied.
    XCTAssertTrue(title("A place to start", in: app).exists && app.roadmapStep("A place to start").waitForHittable(timeout: 30))
    app.roadmapStep("A place to start").tap()
    XCTAssertTrue(app.roadmapStepPage("A place to start"))
    app.buttons["roadmap-step-more"].tap()
    XCTAssertTrue(app.buttons["Attach a Roadmap"].waitForExistence(timeout: 5))
    app.buttons["Attach a Roadmap"].tap()
    XCTAssertTrue(app.buttons["roadmap-attach-paste"].waitForHittable(timeout: 10))
    app.buttons["roadmap-attach-paste"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-attach-pasted"].waitForExistence(timeout: 60))
    let fork = app.buttons["roadmap-attach-fork"]
    XCTAssertTrue(fork.waitForHittable(timeout: 10) && fork.label == "Fork Roadmap")
    fork.tap()
    let copy = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-attach-row", roadmap)).firstMatch
    XCTAssertTrue(copy.waitForHittable(timeout: 90), "the copy arrives by sync among the reader's roadmaps")
    copy.tap()
    XCTAssertTrue(app.roadmapStepPage("A place to start"))
    let attached = app.buttons["roadmap-step-roadmap"]
    XCTAssertTrue(attached.waitForHittable(timeout: 10) && attached.label.hasPrefix(roadmap))
    attached.tap()
    XCTAssertTrue(title(roadmap, in: app).exists)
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
    app.roadmapView("Board").tap()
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
    XCTAssertTrue(stack.title("E2E Plan", in: app).exists)
    app.openRoadmapMenu("E2E Plan")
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
}
