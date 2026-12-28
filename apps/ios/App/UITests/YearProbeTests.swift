import XCTest

// THROWAWAY, never merged. WM_PROBE: days=365 parts=3 openings=3. Fills a journal once, then opens it again and taps its page.
@MainActor final class YearProbeTests: XCTestCase {
  var app = XCUIApplication(), log = ""

  func testAYearOpens() {
    continueAfterFailure = true
    executionTimeAllowance = 3_000
    let asked = Dictionary(uniqueKeysWithValues: (ProcessInfo.processInfo.environment["WM_PROBE"] ?? "").split(separator: " ")
      .map { $0.split(separator: "=").map(String.init) }.filter { $0.count == 2 }.map { ($0[0], $0[1]) })
    let days = asked["days"] ?? "3", parts = asked["parts"] ?? "3", openings = Int(asked["openings"] ?? "") ?? 3, patience = 240.0
    launch(days, parts, restores: false)
    print("YEAR \(days) filled \(waits(400) { self.said("QUIET opening") })")
    tell("fill"); app.terminate()

    for number in 1...openings {
      launch(days, parts, restores: true)
      let opened = waits(patience) { self.said("QUIET opening") }
      picture("\(days)-\(number)-open")
      var ended = false
      if opened, let place = text().split(separator: "\n").last(where: { $0.hasPrefix("PLACE") })?.split(separator: " ").compactMap({ Double($0) }), place.count >= 2 {
        tap(CGPoint(x: place[0], y: place[1]))
        ended = waits(patience) { self.said("KEYBOARD") && self.said("QUIET tap") }
        picture("\(days)-\(number)-tapped")
      }
      print("YEAR \(days) \(number) opened \(opened) answers a tap \(ended) state \(app.state.rawValue)")
      tell("\(number)")
      app.terminate()
    }
    print("YEAR END \(days)")
  }

  // Today's stack and the new one by turns over one journal: the opening and the switch from Gym.
  func testOpeningsAndSwitches() {
    continueAfterFailure = true
    executionTimeAllowance = 3_000
    let asked = Dictionary(uniqueKeysWithValues: (ProcessInfo.processInfo.environment["WM_PROBE"] ?? "").split(separator: " ")
      .map { $0.split(separator: "=").map(String.init) }.filter { $0.count == 2 }.map { ($0[0], $0[1]) })
    let days = asked["days"] ?? "90", rounds = Int(asked["rounds"] ?? "") ?? 8
    let parts = asked["parts"] ?? "3"
    launch(days, parts, restores: false)
    XCTAssertTrue(waits(400) { self.said("QUIET opening") }); app.terminate()
    for round in 1...rounds {
      for before in round.isMultiple(of: 2) ? [false, true] : [true, false] {
        launch(days, parts, restores: true, more: ["-year-switches", "6"] + (before ? ["-year-before", "yes"] : []))
        XCTAssertTrue(waits(120) { self.said("SWITCHES END") })
        for line in text().split(separator: "\n") where ["OPENED", "BUSY", "ASKED", "COSTS", "SWITCH ", "QUIET"].contains(where: line.hasPrefix) { print("COUNT \(days) \(before ? "before" : "new") \(round) \(line)") }
        app.terminate()
      }
    }
  }

  override func tearDown() async throws { tell("last") }

  func launch(_ days: String, _ parts: String, restores: Bool, more: [String] = []) {
    log = NSTemporaryDirectory() + "year-\(UUID().uuidString).log"
    app = XCUIApplication()
    app.launchArguments = ["-model-server", "-server", "https://journal.invalid", "-board", "probe-year-\(days)-\(parts)", "-onboarding-appearance", "light", "-AppleLocale", "en_US", "-AppleLanguages", "(en)",
                           "-year-days", days, "-year-parts", parts, "-year-log", log] + ["bare", "before", "counts", "late", "costs", "aloud"].filter { ProcessInfo.processInfo.environment["WM_PROBE"]?.contains("\($0)=yes") == true }.flatMap { ["-year-" + $0, "yes"] } + (restores ? ["-restore-board"] : []) + more
    app.launch()
  }

  func tell(_ name: String) { print("LOG \(name)\n" + text().split(separator: "\n").map { "LOG| \($0)" }.joined(separator: "\n") + "\nLOG END") }
  func text() -> String { (try? String(contentsOfFile: log, encoding: .utf8)) ?? "" }
  func said(_ words: String) -> Bool { text().split(separator: "\n").contains { $0.hasPrefix(words) } }
  func waits(_ seconds: Double, _ met: @escaping () -> Bool) -> Bool {
    XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in met() }, object: nil)], timeout: seconds) == .completed
  }
  func picture(_ name: String) { try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/year-\(name).png")) }

  // One finger by its place alone: the app is asked for none of its elements, which would hold its main thread for the asking.
  func tap(_ point: CGPoint) {
    typealias Begin = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Send = @convention(c) (AnyObject, Selector, AutoreleasingUnsafeMutablePointer<NSError?>?) -> Bool
    guard let pathKind = NSClassFromString("XCPointerEventPath"), let recordKind = NSClassFromString("XCSynthesizedEventRecord") else { return XCTFail("no events") }
    let record = (recordKind.alloc() as AnyObject).perform(NSSelectorFromString("initWithName:"), with: "tap").takeUnretainedValue()
    let begin = NSSelectorFromString("initForTouchAtPoint:offset:"), lift = NSSelectorFromString("liftUpAtOffset:"), send = NSSelectorFromString("synthesizeWithError:")
    let fresh = pathKind.alloc() as AnyObject
    let path = unsafeBitCast(fresh.method(for: begin), to: Begin.self)(fresh, begin, point, 0).takeUnretainedValue()
    unsafeBitCast(path.method(for: lift), to: Lift.self)(path, lift, 0.05)
    _ = record.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    var failure: NSError?
    if !unsafeBitCast(record.method(for: send), to: Send.self)(record, send, &failure) { XCTFail("not sent: \(String(describing: failure))") }
  }
}
