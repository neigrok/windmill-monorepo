import XCTest

// For a probe alone, never merged: Keep it pressed soon after Done, and the end of a long page being written.
@MainActor final class ProbeWritingTests: XCTestCase {
  // Taps sent as one event, each at its own time, so nothing waits for the app between them. The app notes when each arrived.
  func testKeepItSoonAfterDoneBringsTheSheetTwentyTimes() throws {
    continueAfterFailure = true
    let notes = NSTemporaryDirectory() + "notes-\(UUID().uuidString).txt"
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "02a-where-to-start-signed-out", "-probe-notes", notes]
    app.launch()
    XCTAssertTrue(app.buttons["open-journal"].waitForHittable(timeout: 60))
    app.buttons["open-journal"].tap()
    let editor = app.textViews["journal-editor"], done = app.buttons["done-writing"], keep = app.buttons["Keep it"]
    let sheet = app.buttons["email-sign-in"]
    XCTAssertTrue(editor.waitForExistence(timeout: 30))
    editor.tap(); editor.typeText("Twenty presses. ")
    XCTAssertTrue(done.waitForHittable(timeout: 10))
    let doneAt = CGPoint(x: done.frame.midX, y: done.frame.midY)
    done.tap()
    XCTAssertTrue(keep.waitForHittable(timeout: 10), "Keep it is offered")
    Thread.sleep(forTimeInterval: 1.5)
    let keepAt = CGPoint(x: keep.frame.midX, y: keep.frame.midY), pageAt = CGPoint(x: 200, y: 500)
    print("PRESS the page is tapped at \(pageAt), Done at \(doneAt), Keep it at \(keepAt)")

    var lost: [Int] = [], beside: [Int] = [], pressed = 0
    for round in 1...20 {
      let delay = [200.0, 250, 300, 350, 400][round % 5]
      let before = touches(notes).count
      try send([(pageAt, 0), (doneAt, 1.2), (keepAt, 1.2 + 0.05 + delay / 1_000)])
      let came = sheet.waitForExistence(timeout: 6)
      pressed += 1
      let arrived = Array(touches(notes).dropFirst(before).prefix(3))
      let after = arrived.count == 3
        ? "touched \(milliseconds(arrived[2].ended - arrived[1].ended)) ms, handled \(milliseconds(arrived[2].handled - arrived[1].handled)) ms after Done"
        : "only \(arrived.count) of 3 touches were noted"
      // The fault kept the sheet away from a second press too, where a press beside the moving button does not.
      var outcome = "the sheet came"
      if !came {
        if keep.waitForHittable(timeout: 5) { keep.tap() }
        let second = sheet.waitForExistence(timeout: 6)
        outcome = second ? "no sheet, but a second press brought it: beside the button" : "LOST, a second press brought nothing"
        if second { beside.append(round) } else { lost.append(round) }
      }
      print("PRESS \(round) asked \(Int(delay)) ms, \(after): \(outcome)")
      guard sheet.exists else { break }

      app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.04)).tap()
      if !sheet.waitForNonExistence(timeout: 3) { app.swipeDown(velocity: .fast) }
      guard sheet.waitForNonExistence(timeout: 10) else { XCTFail("The sheet did not go after press \(round)"); break }
      Thread.sleep(forTimeInterval: 0.8)
    }
    print("PRESS \(pressed) pressed, lost \(lost), beside the button \(beside)")
    XCTAssertEqual(pressed, 20)
    XCTAssertEqual(lost, [], "The presses whose sheet was lost")
    XCTAssertEqual(beside, [], "The presses that fell beside the button say nothing of the sheet")
  }

  // Thirty lines at the end of today, under twelve earlier pages: after each few the caret stands under the bar and over the keyboard.
  func testTheEndOfALongPageStaysInSightAsItIsWritten() {
    continueAfterFailure = true
    let notes = NSTemporaryDirectory() + "notes-\(UUID().uuidString).txt"
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history", "-probe-notes", notes]
    app.launch()
    let write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch, bar = app.navigationBars.firstMatch
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(write.waitForHittable(timeout: 60))
    write.tap()
    XCTAssertTrue(keyboard.waitForExistence(timeout: 10))

    var out: [String] = []
    for part in 1...6 {
      let before = lines(notes, "CARET").count
      editor.typeText(String(repeating: "\nBig task", count: 5))
      let end = Date().addingTimeInterval(10)
      while lines(notes, "CARET").count == before, Date() < end { Thread.sleep(forTimeInterval: 0.2) }
      let noted = lines(notes, "CARET")
      XCTAssertGreaterThan(noted.count, before, "The app noted its caret")
      guard let caret = noted.last, caret.count >= 2 else { continue }
      let top = bar.exists ? bar.frame.maxY : 0, foot = keyboard.frame.minY
      print("CARET after \(part * 5) lines: \(caret[0]) to \(caret[1]), the bar ends at \(top), the keyboard begins at \(foot)")
      if caret[0] < top || caret[1] > foot { out.append("after \(part * 5) lines \(caret[0]) to \(caret[1]), outside \(top) to \(foot)") }
    }
    let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    picture.name = "end-of-a-long-page"; picture.lifetime = .keepAlways
    add(picture)
    XCTAssertEqual(out, [], "The caret out of sight")
  }

  private func lines(_ path: String, _ kind: String) -> [[Double]] {
    ((try? String(contentsOfFile: path, encoding: .utf8)) ?? "").split(separator: "\n").filter { $0.hasPrefix(kind) }
      .map { $0.split(separator: " ").dropFirst().compactMap { Double($0) } }
  }

  private func touches(_ path: String) -> [(ended: Double, handled: Double)] {
    lines(path, "TOUCH").filter { $0.count >= 2 }.map { (ended: $0[0], handled: $0[1]) }
  }

  private func milliseconds(_ seconds: Double) -> Int { Int((seconds * 1_000).rounded()) }

  private func send(_ points: [(CGPoint, Double)]) throws {
    typealias Begin = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Send = @convention(c) (AnyObject, Selector, AutoreleasingUnsafeMutablePointer<NSError?>?) -> Bool
    guard let pathKind = NSClassFromString("XCPointerEventPath"), let recordKind = NSClassFromString("XCSynthesizedEventRecord") else {
      return XCTFail("This XCTest has no such events")
    }
    let record = (recordKind.alloc() as AnyObject).perform(NSSelectorFromString("initWithName:"), with: "taps").takeUnretainedValue()
    for (point, at) in points {
      let begin = NSSelectorFromString("initForTouchAtPoint:offset:"), lift = NSSelectorFromString("liftUpAtOffset:")
      let fresh = pathKind.alloc() as AnyObject
      let path = unsafeBitCast(fresh.method(for: begin), to: Begin.self)(fresh, begin, point, at).takeUnretainedValue()
      unsafeBitCast(path.method(for: lift), to: Lift.self)(path, lift, at + 0.05)
      _ = record.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    }
    let synthesize = NSSelectorFromString("synthesizeWithError:")
    var failure: NSError?
    if !unsafeBitCast(record.method(for: synthesize), to: Send.self)(record, synthesize, &failure) { XCTFail("The taps were not sent: \(String(describing: failure))") }
  }
}
