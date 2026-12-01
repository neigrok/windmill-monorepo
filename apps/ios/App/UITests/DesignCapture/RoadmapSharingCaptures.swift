import XCTest

// The boards of Share, Export and the public gallery (Roadmap · iOS 09.1a to 09.3, 09.12a, 09.12b), each in Dark and
// Daylight unless a board is drawn in Dark alone: the Share sheet over the open roadmap on the boards' accounts, before and
// after its change reaches Windmill, the system's exporter, and Planted in Public under
// All Roadmaps over the board's gallery.
final class RoadmapSharingCaptures: DesignCapture {
  // A board's roadmap with an item of its title menu chosen, once the roadmap's name stands in the bar and its Board is
  // read: Locked stands, or at the largest text, where Locked is below the fold, Up next.
  func titleMenu(of board: String, named roadmap: String = "Learn to sail", item: String, _ look: Look) -> XCUIApplication {
    let app = launch(board, look)
    let title = app.navigationBars.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", roadmap)).firstMatch
    XCTAssertTrue(title.waitForExistence(timeout: 60))
    XCTAssertTrue(app.buttons[look.text == nil ? "roadmap-group-locked" : "roadmap-group-upNext"].waitForExistence(timeout: 30))
    title.tap()
    // At the largest text the menu scrolls, its later items below the fold.
    reach(app.buttons[item], app).tap()
    return app
  }

  // The Share sheet raised, its switch turned where the board asks for the roadmap's visibility changed, until the sentence
  // under it reads `footer`.
  func share(on board: String, named roadmap: String = "Learn to sail", turning turned: Bool = false, until footer: String? = nil,
             _ look: Look) -> XCUIApplication {
    let app = titleMenu(of: board, named: roadmap, item: "Share", look)
    let toggle = app.switches["roadmap-share-public"]
    XCTAssertTrue(toggle.waitForExistence(timeout: 10))
    if turned { toggle.switches.firstMatch.tap() }
    if let footer { XCTAssertTrue(app.staticTexts["roadmap-share-footer"].waitForLabel(footer, timeout: 30)) }
    return app
  }

  // Planted in Public, from All Roadmaps, on the gallery's board.
  func gallery(_ board: String, _ look: Look) -> XCUIApplication {
    let app = titleMenu(of: board, named: "Spanish B1", item: "All Roadmaps…", look)
    XCTAssertTrue(app.buttons["roadmap-gallery-open"].waitForExistence(timeout: 10))
    app.buttons["roadmap-gallery-open"].tap()
    return app
  }

  // 09.1a: a private roadmap's Share sheet.
  func testSharePrivate() {
    captureBoard("09.1a-roadmap-share-private") { look in share(on: "roadmap-learn-to-sail", look) }
  }

  // 09.1b: the switch on, with Share Link and Copy Link, once the change has reached Windmill.
  func testSharePublic() {
    captureBoard("09.1b-roadmap-share-public") { look in
      share(on: "roadmap-learn-to-sail", turning: true,
            until: "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.", look)
    }
  }

  // 09.1c: *Become a day skipper*, whose *Night passage* owns a subtree, made public.
  func testSharePublicWithSubtrees() {
    captureBoard("09.1c-roadmap-share-public-subtrees") { look in
      share(on: "roadmap-nested-subtree", named: "Become a day skipper", turning: true,
            until: "Anyone with this link can view and fork this roadmap, subtrees included, and it can appear in the public gallery.", look)
    }
  }

  // 09.1d: the switch on, before the change reaches Windmill.
  func testSharePublicNotYetSent() {
    captureBoard("09.1d-roadmap-share-public-not-yet-sent") { look in
      share(on: "roadmap-share-pending", turning: true, until: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.", look)
    }
  }

  // 09.1e: the same once the connection has gone, the switch waiting.
  func testSharePublicNotYetSentWithNoConnection() {
    captureBoard("09.1e-roadmap-share-public-not-yet-sent-no-connection", in: Look.dark) { look in
      share(on: "roadmap-share-pending-offline", turning: true, until: "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.", look)
    }
  }

  // 09.1f: a roadmap Windmill holds public, turned private before the change reaches it.
  func testSharePrivateNotYetSent() {
    captureBoard("09.1f-roadmap-share-private-not-yet-sent", in: Look.dark) { look in
      share(on: "roadmap-share-pending-public", turning: true, until: "The link keeps opening until the change reaches Windmill.", look)
    }
  }

  // 09.1g: 09.1d at the largest text.
  func testSharePublicNotYetSentAtTheLargestText() {
    captureBoard("09.1g-roadmap-share-public-not-yet-sent", in: [Look(appearance: .dark, text: .ax5)]) { look in
      share(on: "roadmap-share-pending", turning: true, until: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.", look)
    }
  }

  // 09.2a: signed out, on a phone never signed in.
  func testShareSignedOut() {
    captureBoard("09.2a-roadmap-share-signed-out") { look in
      let app = share(on: "roadmap-many", look)
      XCTAssertTrue(app.buttons["roadmap-share-sign-in"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 09.2b: with no connection.
  func testShareWithNoConnection() {
    captureBoard("09.2b-roadmap-share-no-connection") { look in
      let app = share(on: "roadmap-sync-offline", look)
      XCTAssertTrue(app.staticTexts["Sharing needs a connection."].waitForExistence(timeout: 10))
      return app
    }
  }

  // 09.3: the system's exporter over the room, handed *Learn to sail*'s file.
  func testExport() {
    captureBoard("09.3-roadmap-export", settle: 3) { look in titleMenu(of: "roadmap-learn-to-sail", item: "Export", look) }
  }

  // 09.12a: Planted in Public, both pages read, *Room makeover* forked so it offers the copy.
  func testGallery() {
    captureBoard("09.12a-roadmap-gallery") { look in
      let app = gallery("roadmap-gallery", look)
      let makeover = app.cells.containing(.staticText, identifier: "Room makeover").firstMatch
      XCTAssertTrue(makeover.waitForExistence(timeout: 30) && app.staticTexts["ML foundations"].waitForExistence(timeout: 30))
      makeover.buttons["roadmap-gallery-fork"].tap()
      XCTAssertTrue(makeover.buttons["roadmap-gallery-copy"].waitForExistence(timeout: 60))
      return app
    }
  }

  // 09.12b: a gallery that cannot be reached.
  func testGalleryUnreachable() {
    captureBoard("09.12b-roadmap-gallery-unreachable") { look in
      let app = gallery("roadmap-gallery-unreachable", look)
      XCTAssertTrue(app.buttons["roadmap-gallery-try-again"].waitForExistence(timeout: 30))
      return app
    }
  }
}
