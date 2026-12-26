import XCTest

// THROWAWAY. WM_PROBE names the run: places=gym,roadmap launches=10 keyboards=3. The sides of a place take turns, launch by launch.
@MainActor final class KeyboardProbeTests: XCTestCase {
  let sides: [String: [String]] = ["gym": ["on", "off"], "roadmap": ["on", "off"], "ask": ["on", "none"], "page": ["on", "off"], "write": ["on", "off"], "band": ["on", "off"],
                                   "email": ["on", "off"], "code": ["on", "off"], "step": ["on", "off"], "new": ["on", "none"], "details": ["on", "none"],
                                   "ways": ["today", "product"], "behind": ["product", "stays"], "load": ["on", "none"], "find": ["on", "none"], "bare": ["on"]]
  var app = XCUIApplication()
  var log = ""
  var traces: [String] = [], more: [String] = []

  // What the probe had said, also where the app is gone and the test ends at once.
  override func tearDown() async throws { print("LAST\n\(text().suffix(6_000))\nLAST END") }

  func testKeyboards() {
    continueAfterFailure = true
    executionTimeAllowance = 3_000
    let run = ProcessInfo.processInfo.environment["WM_PROBE"] ?? ""
    let asked = Dictionary(uniqueKeysWithValues: run.split(separator: " ").map { $0.split(separator: "=").map(String.init) }.filter { $0.count == 2 }.map { ($0[0], $0[1]) })
    let places = (asked["places"] ?? "gym").split(separator: ",").map(String.init), launches = Int(asked["launches"] ?? "") ?? 1, keyboards = Int(asked["keyboards"] ?? "") ?? 3, from = Int(asked["from"] ?? "") ?? 1
    more = asked["fill"].map { ["-probe-fill", $0, "-probe-patience", "60"] } ?? []
    let stop = Date().addingTimeInterval(Double(asked["seconds"] ?? "") ?? 1_500)
    traces = asked["trace"] == nil ? [] : ["-probe-trace", "yes"]
    var filled: Set<String> = []
    for place in places {
      let board = ["email", "code", "ways", "behind"].contains(place) ? "probe-out" : "probe-in"
      if filled.insert(board).inserted {
        launch(board, place: "fill-" + board, motion: "off", restores: false)
        let done = waits(420) { self.said("FILLED") > 0 }
        print("PROBE fill \(board) \(done) \(text())")
        rest(3); app.terminate()
      }
      for number in from..<(from + launches) {
        let asks = asked["sides"].map { $0.split(separator: ",").map(String.init) } ?? sides[place]!
        for motion in asks.indices.map({ asks[(number + $0) % asks.count] }) where Date() < stop {
          launch(board, place: place, motion: motion, restores: true)
          if place == "ways" { walk(motion, number) }
          if place == "behind" { behind(motion, number) }
          for keyboard in ["ways", "behind"].contains(place) ? [] : Array(1...(place == "code" ? 2 : keyboards)) {
            guard measure(place, keyboard) else { print("PROBE \(place) \(motion) launch \(number) keyboard \(keyboard) NOT REACHED"); break }
            let ended = waits(20) { self.said("GONE") >= keyboard || self.said("FROZEN") > 0 || place == "code" && self.said("KEY") >= keyboard }
            if !ended || said("FROZEN") > 0 { print("PROBE \(place) \(motion) launch \(number) keyboard \(keyboard) \(said("FROZEN") > 0 ? "FROZEN" : "NO END")"); break }
          }
          for line in text().split(separator: "\n") where line.hasPrefix("KEY") || line.hasPrefix("FROZEN") || line.hasPrefix("THREAD none") || line.hasPrefix("no take") { print("PROBE launch \(number) \(line)") }
          if !traces.isEmpty { print("TRACE \(place) \(motion) launch \(number)\n\(text())\nTRACE END") }
          app.terminate()
        }
      }
    }
    print("PROBE DONE \(run)")
  }

  func launch(_ board: String, place: String, motion: String, restores: Bool) {
    log = NSTemporaryDirectory() + "keyboard-\(UUID().uuidString).log"
    app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board, "-coach-fixture", "-coach-play", "-onboarding-appearance", "light", "-AppleLocale", "en_US", "-AppleLanguages", "(en)",
                           "-probe-place", place, "-probe-motion", motion, "-probe-log", log] + more + (restores ? ["-restore-board"] : []) + (["ways", "behind"].contains(place) ? ["-probe-shape", motion, "-probe-trace", "yes"] : traces)
    app.launch()
  }

  // The code's page as a person has it, and with the address's page left standing behind it for good: the same elements by name, the
  // same picture, the same stops for the Tab key, and the digits typed go to the code alone.
  func behind(_ shape: String, _ number: Int) {
    guard finger(center(app.buttons["email-sign-in"])) else { return print("BEHIND \(shape) NOT REACHED") }
    rest(4); app.typeText("john.doe@example.com"); rest(1)
    taps([(center(app.buttons["Send code"])!, 0)]); rest(3.5)
    let all = app.descendants(matching: .any).allElementsBoundByIndex.filter { $0.frame.minY < 700 }
    print("BEHIND \(shape) fields \(app.textFields.count) emails \(app.textFields.matching(identifier: "email-address").count) buttons \(app.buttons.allElementsBoundByIndex.map(\.label).joined(separator: "|")) texts \(app.staticTexts.allElementsBoundByIndex.map { $0.label.hasPrefix("Resend") ? "Resend" : $0.label }.joined(separator: "|")) elements \(all.count)")
    try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/signin-behind-\(shape).png"))
    let code = app.textFields["email-code"]
    for press in 1...3 {
      app.typeKey(.tab, modifierFlags: []); rest(0.6)
      app.typeText("\(press)"); rest(0.6)
      print("BEHIND \(shape) tab \(press) code \(code.value ?? "none") sent \(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'john.doe'")).firstMatch.label)")
    }
    app.buttons["Change"].tap(); rest(3)
    print("BEHIND \(shape) back fields \(app.textFields.count) address \(app.textFields["email-address"].value ?? "none")")
  }

  // Where the sheet has not come by itself: what stands there instead, then in by You, as a person goes.
  func throughYou(_ shape: String, _ number: Int) -> Bool {
    print("STANDS \(shape) \(number) state \(app.state.rawValue)\n\(app.debugDescription.prefix(6_000))\nSTANDS END\n\(text().suffix(1_500))")
    try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/signin-instead-\(shape)-\(number).png"))
    let menu = app.buttons["room-menu"]
    guard menu.waitForExistence(timeout: 10) else { return false }
    menu.tap()
    guard app.youItem.waitForExistence(timeout: 10) else { return false }
    app.youItem.tap()
    return finger(center(app.buttons["email-sign-in"]))
  }

  // Every way from one field to the next, each told by whether the keyboard went, and what the new field is called and holds.
  func walk(_ shape: String, _ number: Int) {
    let mail = "john.doe@example.com", rounds = 3
    guard finger(center(app.buttons["email-sign-in"])) || throughYou(shape, number) else { return print("WAY \(shape) \(number) NOT REACHED") }
    rest(4); app.typeText(mail); rest(1)
    func step(_ name: String, _ button: XCUIElement, _ field: String) {
      let from = text().split(separator: "\n").count
      guard let point = center(button) else { return print("WAY \(shape) \(number) \(name) no button") }
      taps([(point, 0)]); rest(3.5)
      let told = text().split(separator: "\n").dropFirst(from).filter { $0.hasPrefix("MARK") }
      let goes = told.contains { $0.contains("will HIDE") }, stands = app.keyboards.firstMatch.exists, next = app.textFields[field]
      let fields = app.textFields.allElementsBoundByIndex.map(\.identifier).joined(separator: ",")
      print("WAY \(shape) \(number) \(name) \(goes ? "GOES" : "stays") keyboard \(stands) fields \(fields) value \(next.exists ? "\(next.value ?? "none")" : "missing") label \(next.exists ? next.label : "missing") frame \(next.exists ? "\(Int(next.frame.minY))" : "-")\(said("FROZEN") > 0 ? " FROZEN" : "")")
      let holds = (0...9).map { app.keys["\($0)"].exists }.filter { $0 }.count, letters = app.keys["a"].exists || app.keys["A"].exists
      print("KEYS \(shape) \(number) \(name) \(letters ? "letters" : holds == 10 ? "digits" : "none")")
      print("STOOD \(shape) \(number) \(name) \(text().split(separator: "\n").last { $0.hasPrefix("PAGE") } ?? "nowhere")")
      // A person types on: does it land in the field that is seen?
      if name == "change" || name == "link-to-email" {
        app.typeText("x"); rest(0.5)
        print("TYPED \(shape) \(number) \(name) \(next.value ?? "none")")
        app.typeText(XCUIKeyboardKey.delete.rawValue); rest(0.3)
      }
    }
    for _ in 1...rounds {
      step("email-to-code", app.buttons["Send code"], "email-code")
      if app.keyboards.firstMatch.exists { app.typeText("12") }
      step("change", app.buttons["Change"], "email-address")
      step("email-to-code-again", app.buttons["Send code"], "email-code")
      step("code-to-link", app.buttons["link-sign-in"], "sign-in-link")
      if app.keyboards.firstMatch.exists { app.typeText("abc") }
      step("link-to-email", app.buttons.matching(NSPredicate(format: "label IN {'Use email instead', 'Continue with email'}")).firstMatch, "email-address")
    }
  }

  func text() -> String { (try? String(contentsOfFile: log, encoding: .utf8)) ?? "" }
  func said(_ word: String) -> Int { text().split(separator: "\n").filter { $0.hasPrefix(word) }.count }
  func rest(_ seconds: Double) { let quiet = XCTestExpectation(); quiet.isInverted = true; _ = XCTWaiter.wait(for: [quiet], timeout: seconds) }
  func waits(_ seconds: Double, _ met: @escaping () -> Bool) -> Bool {
    XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in met() }, object: nil)], timeout: seconds) == .completed
  }

  // UIKit's animations come on once the place is reached: an open menu that animates holds XCTest up.
  func go() {
    if !FileManager.default.fileExists(atPath: log + ".go") { FileManager.default.createFile(atPath: log + ".go", contents: Data()) }
    _ = waits(5) { self.said("GO") > 0 }
    rest(1.5)
  }

  func center(_ element: XCUIElement) -> CGPoint? {
    guard element.waitForExistence(timeout: 25) else { return nil }
    let frame = element.frame
    return CGPoint(x: frame.midX, y: frame.midY)
  }

  // One finger, by its place alone: nothing asks the app for its elements until the keyboard's figures are written.
  func finger(_ point: CGPoint?) -> Bool {
    guard let point else { return false }
    go()
    taps([(point, 0)])
    return true
  }

  func field(_ identifier: String) -> XCUIElement { app.stepField(identifier) }

  func measure(_ place: String, _ keyboard: Int) -> Bool {
    switch place {
    case "gym", "bare":
      if keyboard == 1 {
        let coach = app.tabBars.buttons["Coach"].firstMatch
        guard coach.waitForExistence(timeout: 30) else { return false }
        coach.tap()
      }
      return finger(center(place == "bare" ? app.textFields["probe-bare"] : app.descendants(matching: .any)["coach-question"].firstMatch))
    case "roadmap":
      return finger(center(app.descendants(matching: .any)["roadmap-coach-field"].firstMatch))
    case "ask":
      if keyboard > 1 { app.navigationBars["Coach"].buttons.element(boundBy: 0).tap(); rest(1) } else { rest(2) }
      return finger(center(app.buttons["roadmap-ask-coach"].firstMatch))
    case "page":
      guard let page = shown(app.textViews["journal-editor"]) else { return false }
      return finger(page)
    case "write":
      // Read from an earlier page, so that today has a way to come.
      _ = app.buttons["write-today"].waitForExistence(timeout: 30)
      app.swipeDown(); app.swipeDown(); rest(2)
      print("PROBE today stands at \(app.textViews["journal-editor"].exists ? "\(app.textViews["journal-editor"].frame)" : "nowhere")")
      return finger(center(app.buttons["write-today"]))
    case "band":
      let talk = app.buttons["talk"]
      guard talk.waitForExistence(timeout: 30) else { return false }
      rest(1); talk.tap()
      guard app.descendants(matching: .any)["talk-band"].waitForExistence(timeout: 10) else { return false }
      return finger(shown(app.textViews["journal-editor"]))
    case "email":
      if keyboard > 1 { app.buttons["Back"].firstMatch.tap(); rest(1) }
      return finger(center(app.buttons["email-sign-in"]))
    case "code":
      if keyboard == 1 { return finger(center(app.buttons["email-sign-in"])) }
      if keyboard == 2 {
        app.typeText("john.doe@example.com")
      }
      return finger(center(app.buttons["Send code"]))
    case "step", "details":
      if keyboard == 1 {
        let row = app.buttons["roadmap-step"].firstMatch
        guard row.waitForExistence(timeout: 40) else { print("PROBE no row \(app.debugDescription.prefix(6_000))"); return false }
        row.tap()
        if place == "details" { app.buttons["roadmap-step-more"].tap(); app.buttons["roadmap-step-details"].tap(); _ = app.navigationBars["Details"].waitForExistence(timeout: 10) }
      }
      return finger(center(field(place == "step" ? "roadmap-step-description" : "roadmap-step-details-name")))
    case "new":
      if keyboard > 1 { app.buttons["roadmap-new-step-close"].firstMatch.tap(); rest(1) }
      return finger(center(app.buttons["roadmap-new-step"]))
    case "find":
      return finger(center(app.buttons["roadmap-find"]))
    case "load":
      if keyboard == 1 {
        app.tabBars.buttons["The log"].firstMatch.tap()
        let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'gym-log-session-'")).firstMatch
        guard session.waitForExistence(timeout: 30) else { return false }
        session.tap()
      } else { app.buttons["gym-fix-cancel"].firstMatch.tap(); rest(1) }
      let set = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'gym-finished-set-'")).firstMatch
      guard set.waitForExistence(timeout: 20) else { return false }
      set.tap()
      return finger(center(app.textFields["gym-fix-load"]))
    default: return false
    }
  }

  // The middle of what the screen shows of a page.
  func shown(_ page: XCUIElement) -> CGPoint? {
    guard page.waitForExistence(timeout: 30) else { return nil }
    let frame = page.frame.intersection(app.frame.insetBy(dx: 40, dy: 160))
    return CGPoint(x: frame.midX, y: frame.midY)
  }

  // Taps in one event, each at its own time in seconds: nothing waits for the app between them.
  func taps(_ points: [(CGPoint, Double)]) {
    typealias Begin = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Send = @convention(c) (AnyObject, Selector, AutoreleasingUnsafeMutablePointer<NSError?>?) -> Bool
    guard let pathKind = NSClassFromString("XCPointerEventPath"), let recordKind = NSClassFromString("XCSynthesizedEventRecord") else { return XCTFail("no events") }
    let record = (recordKind.alloc() as AnyObject).perform(NSSelectorFromString("initWithName:"), with: "taps").takeUnretainedValue()
    for (point, at) in points {
      let begin = NSSelectorFromString("initForTouchAtPoint:offset:"), lift = NSSelectorFromString("liftUpAtOffset:")
      let fresh = pathKind.alloc() as AnyObject
      let path = unsafeBitCast(fresh.method(for: begin), to: Begin.self)(fresh, begin, point, at).takeUnretainedValue()
      unsafeBitCast(path.method(for: lift), to: Lift.self)(path, lift, at + 0.05)
      _ = record.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    }
    let send = NSSelectorFromString("synthesizeWithError:")
    var failure: NSError?
    if !unsafeBitCast(record.method(for: send), to: Send.self)(record, send, &failure) { XCTFail("not sent: \(String(describing: failure))") }
  }
}
