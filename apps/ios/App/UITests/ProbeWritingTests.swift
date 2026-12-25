import XCTest

// For a probe alone, never merged: Keep it pressed soon after Done, and the end of a long page being written.
@MainActor final class ProbeWritingTests: XCTestCase {
  // Done and Keep it as two taps with nothing between them but the pause named, and the app notes when each arrived. A press that
  // came while the page was still being written, or beside the moving button, is told apart from a sheet that was lost.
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
    done.tap()
    XCTAssertTrue(keep.waitForHittable(timeout: 10), "Keep it is offered")
    Thread.sleep(forTimeInterval: 1.5)
    let keepAt = CGPoint(x: keep.frame.midX, y: keep.frame.midY)

    var came: [Int] = [], lost: [Int] = [], beside: [Int] = [], unasked: [Int] = []
    for round in 1...20 {
      let pause = [0.0, 0.05, 0.1, 0.15, 0.2][round % 5]
      editor.tap()
      guard done.waitForHittable(timeout: 10) else { XCTFail("Done did not come for press \(round)"); break }
      Thread.sleep(forTimeInterval: 0.6)
      let doneAt = CGPoint(x: done.frame.midX, y: done.frame.midY)
      let before = touches(notes).count
      try send(doneAt)
      if pause > 0 { Thread.sleep(forTimeInterval: pause) }
      try send(keepAt)
      var stands = sheet.waitForExistence(timeout: 6)
      let arrived = Array(touches(notes).dropFirst(before).prefix(2))
      let after = arrived.count == 2
        ? "touched \(milliseconds(arrived[1].ended - arrived[0].ended)) ms, handled \(milliseconds(arrived[1].handled - arrived[0].handled)) ms after Done"
        : "\(arrived.count) of 2 touches were noted"

      var outcome = "the sheet came"
      if stands {
        came.append(round)
      } else if app.keyboards.firstMatch.exists {
        outcome = "the page was still being written: Keep it was not asked"; unasked.append(round)
      } else if keep.waitForHittable(timeout: 5) {
        keep.tap()
        stands = sheet.waitForExistence(timeout: 6)
        outcome = stands ? "beside the button: a second press at rest brought the sheet" : "LOST: a second press at rest brought nothing either"
        if stands { beside.append(round) } else { lost.append(round) }
      } else {
        outcome = "neither the sheet nor Keep it stands: \(app.buttons.allElementsBoundByIndex.prefix(12).map(\.label))"; unasked.append(round)
      }
      print("PRESS \(round) pause \(Int(pause * 1_000)) ms, \(after): \(outcome)")

      if stands {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.04)).tap()
        if !sheet.waitForNonExistence(timeout: 3) { app.swipeDown(velocity: .fast) }
        guard sheet.waitForNonExistence(timeout: 10) else { XCTFail("The sheet did not go after press \(round)"); break }
      } else if app.keyboards.firstMatch.exists, done.waitForHittable(timeout: 5) {
        done.tap()
      } else if lost.last == round {
        break
      }
      Thread.sleep(forTimeInterval: 0.8)
    }
    print("PRESS came \(came.count), lost \(lost), beside the button \(beside), not asked \(unasked)")
    XCTAssertEqual(lost, [], "The presses whose sheet was lost")
    XCTAssertEqual(came.count, 20, "Presses that brought the sheet; beside the button \(beside), not asked \(unasked)")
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

  // One tap, sent as the raw event: XCUITest's own tap waits until the app rests, before it and after it.
  private func send(_ point: CGPoint) throws {
    typealias Begin = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Send = @convention(c) (AnyObject, Selector, AutoreleasingUnsafeMutablePointer<NSError?>?) -> Bool
    guard let pathKind = NSClassFromString("XCPointerEventPath"), let recordKind = NSClassFromString("XCSynthesizedEventRecord") else {
      return XCTFail("This XCTest has no such events")
    }
    let record = (recordKind.alloc() as AnyObject).perform(NSSelectorFromString("initWithName:"), with: "tap").takeUnretainedValue()
    let begin = NSSelectorFromString("initForTouchAtPoint:offset:"), lift = NSSelectorFromString("liftUpAtOffset:")
    let fresh = pathKind.alloc() as AnyObject
    let path = unsafeBitCast(fresh.method(for: begin), to: Begin.self)(fresh, begin, point, 0).takeUnretainedValue()
    unsafeBitCast(path.method(for: lift), to: Lift.self)(path, lift, 0.05)
    _ = record.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    let synthesize = NSSelectorFromString("synthesizeWithError:")
    var failure: NSError?
    if !unsafeBitCast(record.method(for: synthesize), to: Send.self)(record, synthesize, &failure) { XCTFail("The tap was not sent: \(String(describing: failure))") }
  }
}
