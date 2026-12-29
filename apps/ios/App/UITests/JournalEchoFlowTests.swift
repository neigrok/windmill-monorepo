import XCTest

@MainActor final class JournalEchoFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // Today's count opens one sheet of every passage at .medium, Useful answers it, a passage lowers the sheet over its
  // source with Back to tonight, Close and the count close it, and Not useful retires the page's echo.
  func testLightEchoOpensSourceAndAcceptsFeedback() throws {
    let canvas = EchoCanvas.launch("light", layout: true), app = canvas.app
    let disclosure = app.buttons["journal-echo-\(EchoCanvas.today)"]
    canvas.reveal(disclosure, towardTop: true)
    XCTAssertEqual(disclosure.label, "3 passages you wrote before")
    XCTAssertEqual(disclosure.value as? String, "Closed")
    XCTAssertGreaterThanOrEqual(disclosure.frame.height, 44)
    XCTAssertFalse(app.keyboards.firstMatch.exists)

    disclosure.tap()
    let sheet = app.descendants(matching: .any)["echo-sheet"]
    XCTAssertTrue(sheet.waitForExistence(timeout: 5))
    XCTAssertFalse(app.staticTexts["From your journal"].exists, "The sheet draws no title")
    XCTAssertGreaterThan(sheet.frame.minY, app.frame.height * 0.3, "The sheet opens at .medium, the page readable above it")
    let open = app.buttons["echo-open-\(EchoCanvas.firstSource)"]
    XCTAssertTrue(open.waitForExistence(timeout: 5))
    XCTAssertTrue(open.label.contains("from your voice note"))
    XCTAssertTrue(app.buttons["echo-open-\(EchoCanvas.secondSource)"].label.contains("something you copied down"))
    XCTAssertTrue(app.buttons["echo-open-\(EchoCanvas.thirdSource)"].exists, "The sheet holds every passage; there is no reader")
    XCTAssertEqual(disclosure.value as? String, "Open")
    XCTAssertTrue(disclosure.isHittable, "The count's page stands above the sheet")
    disclosure.tap()
    XCTAssertTrue(sheet.waitForNonExistence(timeout: 5), "The count again closes the sheet")
    disclosure.tap()
    XCTAssertTrue(sheet.waitForExistence(timeout: 5))
    app.descendants(matching: .any)["journal-date"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertTrue(sheet.waitForNonExistence(timeout: 5), "The keyboard closes the sheet")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    canvas.reveal(disclosure, towardTop: true); disclosure.tap()
    XCTAssertTrue(sheet.waitForExistence(timeout: 5))

    let useful = app.buttons["echo-useful-page"]
    XCTAssertTrue(useful.isHittable); useful.tap()
    let selected = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", "Selected"), object: useful)
    XCTAssertEqual(XCTWaiter.wait(for: [selected], timeout: 5), .completed)
    app.buttons["echo-close"].tap()
    XCTAssertTrue(sheet.waitForNonExistence(timeout: 5))

    canvas.reveal(disclosure, towardTop: true); disclosure.tap()
    XCTAssertTrue(open.waitForExistence(timeout: 5))
    XCTAssertEqual(useful.value as? String, "Selected")
    open.tap()
    try canvas.assertSourcePassageCentered()
    XCTAssertFalse(open.exists, "Reading a source lowers the sheet to where you are")

    let back = app.buttons["echo-back-to-tonight"]
    XCTAssertTrue(back.isHittable)
    XCTAssertGreaterThanOrEqual(back.frame.height, 44)
    back.tap()
    XCTAssertTrue(back.waitForNonExistence(timeout: 5), "Back at tonight the sheet goes")
    XCTAssertTrue(app.textViews["journal-editor"].wait(for: \.isHittable, toEqual: true, timeout: 5))

    let write = app.buttons["write-today"]
    XCTAssertTrue(write.wait(for: \.isHittable, toEqual: true, timeout: 5)); write.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertFalse(disclosure.exists, "Today's count does not draw while writing")
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    canvas.reveal(disclosure, towardTop: true); disclosure.tap()
    let notUseful = app.buttons["echo-dismiss-page"]
    XCTAssertTrue(notUseful.waitForExistence(timeout: 5)); notUseful.tap()
    XCTAssertTrue(disclosure.waitForNonExistence(timeout: 5))
    XCTAssertTrue(sheet.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["write-today"].wait(for: \.isHittable, toEqual: true, timeout: 5))
  }

  // An echo opened from the raised sheet: the canvas glides to the passage while the sheet sinks, and comes to rest with the foot it has over
  // the lowered sheet, which is as much taller as that sheet is.
  func testAnEchoOpenedFromTheRaisedSheetRestsOverTheLoweredOne() throws {
    let canvas = EchoCanvas.launch("light", board: "journal-echoes-near", layout: true, arguments: ["-year-cure", ProcessInfo.processInfo.environment["WM_PROBE"]?.components(separatedBy: "cure=").last ?? "looks"]), app = canvas.app
    let today = app.textViews["journal-editor"], passage = EchoCanvas.day(offset: -5)
    let foot = try XCTUnwrap(canvas.sourceMetrics(today)?["canvasFoot"] as? Double)
    canvas.reveal(app.buttons["journal-echo-\(EchoCanvas.today)"], towardTop: true)
    app.buttons["journal-echo-\(EchoCanvas.today)"].tap()
    let open = app.buttons["echo-open-\(passage)"], sheet = app.descendants(matching: .any)["echo-sheet"]
    XCTAssertTrue(open.waitForExistence(timeout: 5))

    // A finger can miss the grabber, so it takes hold of it up to three times.
    let raised = NSPredicate { _, _ in sheet.frame.minY < app.frame.height * 0.3 }
    for _ in 0..<3 where !raised.evaluate(with: nil) {
      let grabber = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.midX, dy: sheet.frame.minY + 8))
      grabber.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)))
      _ = XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: raised, object: nil)], timeout: 3)
    }
    guard raised.evaluate(with: nil) else {
      return XCTFail("THE SHEET WAS NOT RAISED, so this says nothing of the passage: it stands at \(sheet.frame) of \(app.frame)")
    }
    open.tap()

    XCTAssertTrue(app.descendants(matching: .any)["echo-where"].waitForExistence(timeout: 5))
    let source = app.textViews["journal-body-\(passage)"]
    XCTAssertTrue(source.waitForExistence(timeout: 5))
    let rests = NSPredicate { _, _ in (canvas.sourceMetrics(source)?["canvasFoot"] as? Double).map { abs($0 - foot - 140) < 1 } ?? false }
    XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: rests, object: source)], timeout: 5), .completed,
                   "The foot was \(foot) before the sheet; the passage's page: \(source.value ?? "missing")")
  }

  // You, reached past the open sheet, takes the screen once the sheet has stepped aside, and closing it leaves today writable.
  func testYouOverTheEchoSheetLeavesTheJournalWritable() {
    let canvas = EchoCanvas.launch("dark"), app = canvas.app
    let disclosure = app.buttons["journal-echo-\(EchoCanvas.today)"]
    canvas.reveal(disclosure, towardTop: true); disclosure.tap()
    let sheet = app.descendants(matching: .any)["echo-sheet"]
    XCTAssertTrue(sheet.waitForExistence(timeout: 5))
    app.openYou()
    XCTAssertTrue(app.navigationBars["You"].waitForExistence(timeout: 10), "You opens over the journal")
    XCTAssertFalse(sheet.exists)
    app.closeYou()
    let write = app.buttons["write-today"]
    XCTAssertTrue(write.wait(for: \.isHittable, toEqual: true, timeout: 10)); write.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertFalse(sheet.exists, "The echo sheet stays closed")
  }
}
