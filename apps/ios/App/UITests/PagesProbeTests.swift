import XCTest

// THROWAWAY, never merged. The canvas under a real finger: a year of uneven pages read from its end to its beginning, an older page coming in
// while the finger holds and while the canvas glides, the flight to the beginning and back, and the page's end behind the taller band.
@MainActor final class PagesProbeTests: XCTestCase {
  var app = XCUIApplication(), log = "", echoes = false
  var asked: [String: String] {
    Dictionary(uniqueKeysWithValues: (ProcessInfo.processInfo.environment["WM_PROBE"] ?? "").split(separator: " ").map { $0.split(separator: "=").map(String.init) }.filter { $0.count == 2 }.map { ($0[0], $0[1]) })
  }

  override func setUp() async throws { continueAfterFailure = true; executionTimeAllowance = 3_000 }

  var faults: String?, today: String?, cure: String?, passages: String?, echo = "yes"
  func opened(_ days: String, film: String, restores: Bool, before: Bool = false, commits: Bool = false) {
    log = NSTemporaryDirectory() + "pages-\(UUID().uuidString).log"
    app = XCUIApplication()
    app.launchArguments = ["-model-server", "-server", "https://journal.invalid", "-board", "probe-pages-\(days)-\(asked["parts"] ?? "uneven")-\(name.filter(\.isLetter).suffix(24))", "-onboarding-appearance", "light", "-AppleLocale", "en_US", "-AppleLanguages", "(en)",
                           "-year-days", days, "-year-parts", asked["parts"] ?? "uneven", "-year-film", film, "-year-log", log] + (restores ? ["-restore-board"] : [])
      + (before || asked["before"] != nil ? ["-year-before", "yes"] : []) + (commits || asked["commits"] != nil ? ["-year-commits", "yes"] : []) + (echoes ? ["-year-echo", echo] : [])
      + ["oldkeys", "late", "counts", "allatonce", "aloud", "keep", "blank", "signs", "swipes"].flatMap { asked[$0] == nil ? [] : ["-year-\($0)", "yes"] }
    if let switches = asked["switches"] { app.launchArguments += ["-year-switches", switches] }
    if let rolls = asked["rolls"] { app.launchArguments += ["-year-rolls", rolls] }
    if asked["motion"] != "off" { app.launchArguments += ["-year-moves", "yes"] }
    if asked["stalls"] != nil { app.launchArguments += ["-year-stalls", "yes"] }
    if asked["still"] != nil { app.launchArguments += ["-year-still", "yes"] }
    if asked["sides"] != nil { app.launchArguments += ["-year-watch", "yes"]; if asked["words"] != nil { app.launchArguments += ["-year-words", "yes"] } }
    if asked["who"] != nil { app.launchArguments += ["-year-who", "yes"] }
    if asked["pool"] != nil { app.launchEnvironment["LIBDISPATCH_COOPERATIVE_POOL_STRICT"] = "1" }
    if let faults { app.launchEnvironment["WM_PROBE"] = faults }
    if let cure { app.launchArguments += ["-year-cure", cure] }
    if let passages { app.launchArguments += ["-year-passages", passages] }
    if let today { app.launchArguments += ["-year-today", today] }
    if let wrong = asked["wrong"] { app.launchEnvironment["WM_PROBE"] = "wrong=\(wrong)" }
    app.launch()
  }
  func text() -> String { (try? String(contentsOfFile: log, encoding: .utf8)) ?? "" }
  func waits(_ seconds: Double, _ met: @escaping () -> Bool) -> Bool {
    XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in met() }, object: nil)], timeout: seconds) == .completed
  }
  // SwiftUI's own log is read once a walk rests, so its line comes a little after the walk's.
  func logRead() { _ = waits(8) { self.text().split(separator: "\n").filter { $0.hasPrefix("SAID") }.count >= self.walks } }
  func tell(_ name: String) { logRead(); print("LOG \(name)\n" + text().split(separator: "\n").filter { !$0.hasPrefix("TURN") }.map { "LOG| \($0)" }.joined(separator: "\n") + "\nLOG END") }
  func rest(_ seconds: Double) { _ = XCTWaiter.wait(for: [XCTestExpectation(description: "rest")], timeout: seconds) }

  // One finger after another, each along points at their times, by place alone, so the app is asked for none of its elements.
  func fingers(_ ways: [[(CGPoint, Double)]]) {
    typealias Begin = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Move = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Void
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Send = @convention(c) (AnyObject, Selector, AutoreleasingUnsafeMutablePointer<NSError?>?) -> Bool
    guard let pathKind = NSClassFromString("XCPointerEventPath"), let recordKind = NSClassFromString("XCSynthesizedEventRecord") else { return XCTFail("no events") }
    let record = (recordKind.alloc() as AnyObject).perform(NSSelectorFromString("initWithName:"), with: "drag").takeUnretainedValue()
    let begin = NSSelectorFromString("initForTouchAtPoint:offset:"), move = NSSelectorFromString("moveToPoint:atOffset:")
    let lift = NSSelectorFromString("liftUpAtOffset:"), send = NSSelectorFromString("synthesizeWithError:")
    for way in ways {
      let fresh = pathKind.alloc() as AnyObject
      let path = unsafeBitCast(fresh.method(for: begin), to: Begin.self)(fresh, begin, way[0].0, way[0].1).takeUnretainedValue()
      for (point, at) in way.dropFirst() { unsafeBitCast(path.method(for: move), to: Move.self)(path, move, point, at) }
      unsafeBitCast(path.method(for: lift), to: Lift.self)(path, lift, way.last!.1 + 0.01)
      _ = record.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    }
    var failure: NSError?
    if !unsafeBitCast(record.method(for: send), to: Send.self)(record, send, &failure) { XCTFail("not sent: \(String(describing: failure))") }
  }
  func finger(_ way: [(CGPoint, Double)]) { fingers([way]) }
  // From one place to another in steps of a frame.
  func steps(from: CGPoint, to: CGPoint, at begins: Double, in seconds: Double) -> [(CGPoint, Double)] {
    let count = max(2, Int(seconds * 60))
    return (1...count).map { step in
      let part = CGFloat(step) / CGFloat(count)
      return (CGPoint(x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part), begins + seconds * Double(step) / Double(count))
    }
  }
  // Down the screen in steps of a frame, so the canvas goes up: `points` in `seconds`, then held still for `holds`.
  func drag(_ points: CGFloat, in seconds: Double, holds: Double = 0) {
    let steps = max(2, Int(seconds * 60)), start = CGPoint(x: 190, y: points > 0 ? 190 : 560)
    var way = [(start, 0.0)]
    for step in 1...steps { way.append((CGPoint(x: start.x, y: start.y + points * CGFloat(step) / CGFloat(steps)), seconds * Double(step) / Double(steps))) }
    if holds > 0 { way.append((CGPoint(x: start.x, y: start.y + points + 0.5), seconds + holds)) }
    finger(way)
  }

  func filled(_ film: String) {
    let days = asked["days"] ?? "365"
    opened(days, film: "none", restores: false)
    XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") }); app.terminate()
    opened(days, film: film, restores: true)
    XCTAssertTrue(waits(240) { self.text().contains("QUIET opening") })
  }
  var walks: Int { text().split(separator: "\n").filter { $0.hasPrefix("WALK") }.count }
  func rested(_ before: Int) { XCTAssertTrue(waits(30) { self.walks > before }); rest(0.5) }

  // The finger flings, an older page of 1,000 characters coming in a third of a second into every glide.
  func testAnOlderPageInAGlide() {
    filled("glides")
    for _ in 0..<12 { let before = walks; drag(420, in: 0.08); rested(before) }
    tell("glides")
  }

  // The finger goes slowly, then rests on the canvas; a page comes in as it goes and another as it rests, and it lets go.
  func testAnOlderPageUnderAFinger() {
    filled("held")
    var before = walks; drag(420, in: 0.08); rested(before)
    for _ in 0..<5 { before = walks; drag(200, in: 1.6, holds: 1.2); rested(before) }
    tell("held")
  }

  // An older page coming in under a finger and into a glide, today's stack and the new one by turns over one journal.
  func testArrivalsByTurns() {
    let days = asked["days"] ?? "90", rounds = Int(asked["rounds"] ?? "") ?? 4
    opened(days, film: "none", restores: false)
    XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") }); app.terminate()
    for round in 1...(rounds + 1) {
      for before in round.isMultiple(of: 2) ? [false, true] : [true, false] {
        for film in ["held", "glides"] {
          opened(days, film: film, restores: true, before: before, commits: round > rounds)
          XCTAssertTrue(waits(240) { self.text().contains("QUIET opening") })
          for turn in 0..<4 {
            let was = walks
            if film == "held" && turn > 0 { drag(200, in: 1.6, holds: 1.2) } else { drag(420, in: 0.08) }
            rested(was)
          }
          logRead()
          for line in text().split(separator: "\n") where ["ARRIVAL", "CAME", "JUMP", "WALK", "LONG", "SAID", "SENT", "QUIET opening"].contains(where: line.hasPrefix) { print("COUNT \(days) \(before ? "before" : "new") \(film) \(round) \(line)") }
          app.terminate()
        }
      }
    }
  }

  // One walk by both rooms in turn over one journal, `rounds` times, then once more each with every commit that carries the canvas counted.
  func byTurns(_ name: String, film: String = "none", counted: Bool = true, _ walk: () -> Void) {
    let days = asked["days"] ?? "365", rounds = Int(asked["rounds"] ?? "") ?? 2
    opened(days, film: "none", restores: false)
    XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") }); app.terminate()
    for round in 1...(counted ? rounds + 1 : rounds) {
      for before in round.isMultiple(of: 2) ? [false, true] : [true, false] {
        opened(days, film: film, restores: true, before: before, commits: round > rounds)
        XCTAssertTrue(waits(240) { self.text().contains("QUIET opening") })
        walk(); logRead()
        for line in text().split(separator: "\n") where ["WALK", "LONG", "SHORT", "SENT", "STANDS", "FINGERS"].contains(where: line.hasPrefix) { print("COUNT \(name) \(days) \(before ? "1.0" : "new") \(round) \(line)") }
        app.terminate()
      }
    }
  }

  // An echo's short way with an older page coming in as it begins, and without one.
  func testShortWays() { byTurns("short", film: "short", counted: false) { XCTAssertTrue(waits(400) { self.text().contains("SHORT END") }) } }

  // A cut asked for while the canvas rolls, after a fling, by the clock or by a key, and while a finger holds it.
  func testACutOverWhatRolls() {
    let rolls = asked["rolls"] ?? "fling"
    opened(asked["days"] ?? "365", film: asked["stops"] == nil ? "rolls" : "stops", restores: false)
    for turn in 0..<(asked["stops"] == nil ? 6 : 10) {
      guard waits(240, { self.text().contains("ROLLS ready \(turn)") }) else { XCTFail("not ready \(turn)"); break }
      switch rolls {
      case "clock": app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 20)).tap()
      case "key": app.typeKey(XCUIKeyboardKey.home, modifierFlags: [])
      case "held": drag(300, in: 0.4, holds: 2.5)
      case "thrown": finger([(CGPoint(x: 190, y: 190), 0.0)] + steps(from: CGPoint(x: 190, y: 190), to: CGPoint(x: 190, y: 290), at: 0, in: 0.3) + [(CGPoint(x: 190, y: 290.5), 2.5)] + steps(from: CGPoint(x: 190, y: 290), to: CGPoint(x: 190, y: 690), at: 2.5, in: 0.08))
      default: drag(420, in: 0.08)
      }
    }
    XCTAssertTrue(waits(60) { self.text().contains("ROLLS END") })
    for line in text().split(separator: "\n") where line.hasPrefix("STOPS") || line.hasPrefix("ROLLS") && !line.contains("ready") { print("COUNT \(rolls) \(line)") }
    app.terminate()
  }

  // One finger holds the canvas a screen or two up, another taps Write, and then an echo's Open: what opens, and what stands in sight once
  // both are off.
  func testWaysUnderAFinger() {
    let days = asked["days"] ?? "90"
    echoes = true
    func holds(_ button: XCUIElement) {
      let at = CGPoint(x: button.frame.midX, y: button.frame.midY), from = CGPoint(x: 190, y: 180), to = CGPoint(x: 190, y: 240)
      fingers([[(from, 0.0)] + steps(from: from, to: to, at: 0, in: 0.3) + [(CGPoint(x: 190, y: 240.5), 3)], [(at, 1.5), (at, 1.56)]])
    }
    for before in asked["order"] == "new" ? [false, true] : [true, false] {
      let side = "\(before ? "1.0" : "new")\(asked["still"] == nil ? "" : ", motion reduced")"
      opened(days, film: "none", restores: false, before: before)
      XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") && self.text().contains("ECHO") })
      let said = text().split(separator: "\n").first { $0.hasPrefix("ECHO") }?.split(separator: " ").map(String.init) ?? []
      guard said.count == 3 else { return XCTFail("no echo") }
      let write = app.buttons["write-today"], editor = app.textViews["journal-editor"], keyboard = app.keyboards.firstMatch
      XCTAssertTrue(write.waitForExistence(timeout: 30))
      for _ in 0..<2 { drag(420, in: 0.2); rest(2) }
      holds(write); rest(4)
      print("COUNT under a finger, \(side), Write: keyboard \(keyboard.exists ? "from \(keyboard.frame.minY) of \(app.frame.maxY)" : "none"), today's page \(editor.exists ? "\(editor.frame)" : "none")")
      for line in text().split(separator: "\n") where line.hasPrefix("WRITE") { print("COUNT under a finger, \(side), \(line)") }
      XCTAssertTrue(keyboard.exists, "\(side): Write opens the keyboard")
      app.terminate()

      opened(days, film: "none", restores: false, before: before)
      XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") && self.text().contains("ECHO") })
      let count = app.buttons["journal-echo-\(said[1])"], open = app.buttons["echo-open-\(said[2])"]
      XCTAssertTrue(count.waitForExistence(timeout: 60)); count.tap()
      XCTAssertTrue(open.waitForExistence(timeout: 30)); rest(2)
      let stood = editor.frame.minY
      holds(open); rest(4)
      print("COUNT under a finger, \(side), echo: sheet's Open \(open.exists), light \(app.descendants(matching: .any)["echo-light"].exists), Back \(app.buttons["echo-back-to-tonight"].exists), today's page from \(stood) to \(editor.exists ? "\(editor.frame.minY)" : "none"), the passage's page \(app.textViews["journal-body-\(said[2])"].exists)")
      app.terminate()
    }
  }

  // The passes that measure the pages' words: at the first opening, over switches there and back, with an echo's sheet, and as the person
  // signs out and in again.
  func testPasses() {
    echoes = asked["echo"] != "no"; executionTimeAllowance = 900
    for restores in [false, true] {
      opened(asked["days"] ?? "90", film: "none", restores: restores)
      XCTAssertTrue(waits(170) { self.text().contains("SWITCHES END") })
      for line in text().split(separator: "\n") where ["OPENED", "QUIET", "PASS", "LANDS", "ASKED", "SWITCH", "FAILED", "PLACE", "FILLED", "KEEPS", "CHANGES"].contains(where: line.hasPrefix) { print("COUNT passes, \(restores ? "opened again" : "filled"): \(line)") }
      app.terminate()
    }
  }

  // Write under a finger, by turns: 1.0, ours that refuses the way as SwiftUI's phase tells of the finger, the same by the scroll view's word,
  // and ours that lets the way wait. A finger that lies still, one that moved before it lay still, and one that throws as it lifts.
  // Where the pages' words show, by one picture of the app: pages come and go as the canvas rests, so asking for them one by one may miss.
  func pagesShown() -> [CGRect] {
    guard let picture = try? app.snapshot() else { return [] }
    var rest: [XCUIElementSnapshot] = [picture], shown: [CGRect] = []
    while let one = rest.popLast() {
      rest += one.children
      if one.elementType == .textView, one.identifier.hasPrefix("journal-body-") { shown.append(one.frame.intersection(CGRect(x: 0, y: 150, width: 402, height: 380))) }
    }
    return shown.filter { !$0.isNull }
  }
  // The phone's own alert, as "Enable Dictation?" on 26.5: named, closed with its own refusal, and the turn isn't read. An app opened under it
  // shows nothing, so one is, to see whether it comes up once the alert is closed.
  func alertLies(_ turn: String, opens: () -> Void) -> Bool {
    let phone = XCUIApplication(bundleIdentifier: "com.apple.springboard"), asks = phone.alerts.firstMatch, refusal = phone.buttons["Not Now"]
    guard asks.exists || refusal.exists else { return false }
    print("COUNT the phone's own alert lay over the app, \(turn): \(asks.exists ? asks.label : "without a name")")
    app.terminate(); opens()

    let page = app.buttons["write-today"], under = page.waitForExistence(timeout: 8)
    (refusal.exists ? refusal : asks.buttons.firstMatch).tap()
    let closed = Date(), after = page.waitForExistence(timeout: 30)
    print("COUNT an app opened under the alert shows its page \(under ? "under it" : "not under it"), \(after ? "and \(Int(Date().timeIntervalSince(closed) * 1000)) ms after it was closed" : "nor in 30 s after it was closed")")
    app.terminate()
    return true
  }

  func testWriteUnderAFingerByTurns() {
    let rounds = Int(asked["rounds"] ?? "") ?? 5, days = asked["days"] ?? "90", kinds = (asked["fingers"] ?? "lies,moved,throws").split(separator: ",").map(String.init)
    let sides = [("1.0", nil), ("refuses", "wrong=refused wrong=phase"), ("refuses, tracking", "wrong=refused"), ("waits", "wrong=waits"), ("reverted", "wrong=waits wrong=over"), ("ends", nil)].filter { asked["sides"]?.contains($0.0) != false } as [(String, String?)]
    var filled = false, inSight: [String: Int] = [:], times: [String: Int] = [:], unasked: [String: Int] = [:]
    for round in 0..<(rounds * 2) {
      for (turn, kind) in kinds.enumerated() {
        let first = (round * kinds.count + turn + (asked["order"] == "new" ? 1 : 0)) % sides.count
        for (number, side) in (sides[first...] + sides[..<first]).enumerated() {
          let what = "\(kind), \(side.0)"
          guard times[what, default: 0] < (side.0 == "ends" ? rounds : Int(asked["beside"] ?? "") ?? rounds) else { continue }
          faults = side.1
          opened(days, film: "none", restores: filled, before: side.0 == "1.0")
          filled = true
          XCTAssertTrue(waits(170) { self.text().contains("QUIET opening") })
          let write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch
          XCTAssertTrue(write.waitForExistence(timeout: 30))
          if !["beyond", "stops", "warm"].contains(kind) { for _ in 0..<2 { drag(420, in: 0.2); rest(1.5) } }
          // The launch's first keyboard is loaded by a Write before.
          if ["stops", "warm"].contains(kind) { write.tap(); rest(2.5); app.buttons["done-writing"].tap(); XCTAssertTrue(waits(30) { self.text().contains("WRITE stood") }); rest(1); for _ in 0..<2 { drag(420, in: 0.2); rest(1.5) } }
          // A page's words that show, away from its date and its last line.
          if ["chosen", "selects"].contains(kind) { rest(3) }
          let bodies = ["chosen", "selects"].contains(kind) ? pagesShown() : []
          let page = bodies.max { $0.height < $1.height } ?? .zero, words = CGPoint(x: page.minX + 90, y: page.midY)
          if ["chosen", "selects"].contains(kind), page == .zero { XCTFail("no page's words show"); app.terminate(); continue }
          if kind == "chosen" { finger([(words, 0.0), (CGPoint(x: words.x, y: words.y + 0.2), 1.2)]); rest(1.5); print("COUNT WORDS pressed at \(words) on \(page): Copy is offered \(app.menuItems["Copy"].exists || app.buttons["Copy"].exists)") }
          let at = CGPoint(x: write.frame.midX, y: write.frame.midY), from = CGPoint(x: 190, y: 180), lies = CGPoint(x: 190, y: 240)
          var way = kind == "moved" ? [(from, 0.0)] + steps(from: from, to: lies, at: 0, in: 0.3) : [(lies, 0.0)]
          let after = (asked["lifts"] ?? "1.45").split(separator: ",").compactMap { Double($0) }, lifts = 1.5 + after[round % after.count]
          while way.last!.1 < lifts { way.append((CGPoint(x: 190, y: 240 + (way.count % 2 == 0 ? 0.2 : 0)), way.last!.1 + 0.05)) }
          var shows: [(CGPoint, Double)] = []
          if kind == "indicator" {
            guard let bar = text().split(separator: "\n").last(where: { $0.hasPrefix("INDICATOR") })?.split(separator: " ").compactMap({ Double($0) }), bar.count == 3 else { XCTFail("no indicator"); continue }
            let end = CGPoint(x: bar[0], y: bar[1]), still = CGPoint(x: 190, y: 500), stops = CGPoint(x: bar[0], y: bar[1] - 60)
            shows = [(still, 0.0)] + steps(from: still, to: CGPoint(x: 190, y: 470), at: 0, in: 0.25)
            way = [(end, 0.5), (CGPoint(x: end.x, y: end.y - 0.5), 1.0)] + steps(from: end, to: stops, at: 1.0, in: 0.4) + [(stops, 2.95)]
          }
          if kind == "throws" { way += steps(from: lies, to: CGPoint(x: 190, y: 540), at: way.last!.1, in: 0.08) }
          // On after Write: down the screen for a second, back a little, and still until the lift.
          if kind == "goes" || kind == "selects" { way += steps(from: lies, to: CGPoint(x: 190, y: 440), at: way.last!.1, in: 0.8) + steps(from: CGPoint(x: 190, y: 440), to: CGPoint(x: 190, y: 340), at: way.last!.1 + 0.8, in: 0.4) + [(CGPoint(x: 190, y: 340), way.last!.1 + 1.7)] }
          // Words are being chosen as Write is tapped: a long press, then a pull over them.
          if kind == "selects" {
            let far = CGPoint(x: words.x + 60, y: words.y + 40), farther = CGPoint(x: words.x + 20, y: words.y + 90)
            way = [(words, 0.0), (words, 1.0)] + steps(from: words, to: far, at: 1.0, in: 0.3) + [(far, 2.4)] + steps(from: far, to: farther, at: 2.4, in: 0.5) + [(farther, 3.6)]
          }
          // The canvas is pulled beyond its end.
          if kind == "beyond" { let low = CGPoint(x: 190, y: 560), high = CGPoint(x: 190, y: 360); way = [(low, 0.0)] + steps(from: low, to: high, at: 0, in: 0.4) + [(high, 3.0)] }
          if kind == "on" {
            guard let bar = text().split(separator: "\n").last(where: { $0.hasPrefix("INDICATOR") })?.split(separator: " ").compactMap({ Double($0) }), bar.count == 3 else { XCTFail("no indicator"); continue }
            let end = CGPoint(x: bar[0], y: bar[1]), still = CGPoint(x: 190, y: 500), stops = CGPoint(x: bar[0], y: bar[1] - 60), high = CGPoint(x: bar[0], y: bar[1] - 200)
            shows = [(still, 0.0)] + steps(from: still, to: CGPoint(x: 190, y: 470), at: 0, in: 0.25)
            way = [(end, 0.5), (CGPoint(x: end.x, y: end.y - 0.5), 1.0)] + steps(from: end, to: stops, at: 1.0, in: 0.4) + [(stops, 2.6)] + steps(from: stops, to: high, at: 2.6, in: 0.8) + [(high, 4.0)]
          }
          // Write first, and the finger lands on the canvas during its glide.
          let lands = Double(asked["lands"] ?? "0.25") ?? 0.25
          if kind == "stops" { way = [(lies, lands), (CGPoint(x: 190, y: 240.3), lands + 0.8), (lies, lands + 2.5)] }
          let before = text().split(separator: "\n").count
          func told() -> [Substring] { Array(text().split(separator: "\n").dropFirst(before)) }
          if kind == "none" || kind == "warm" { fingers([[(at, 0.0), (at, 0.06)]]) } else { fingers((shows.isEmpty ? [] : [shows]) + [way, kind == "stops" ? [(at, 0.0), (at, 0.06)] : [(at, kind == "indicator" || kind == "on" ? 2.0 : 1.5), (at, kind == "indicator" || kind == "on" ? 2.06 : 1.56)]]) }
          let said = waits(40) { told().contains { $0.hasPrefix("WRITE stood") } }
          let places = told().first { $0.hasPrefix("WRITE stood") }?.split(separator: " ").compactMap { Int($0) } ?? []
          let top = keyboard.exists ? keyboard.frame.minY : -1, line = places.count == 4 ? CGFloat(places[2]) : -9_999, seen = line > 40 && line + 40 < (top > 0 ? top : app.frame.maxY)
          let lift = told().last { $0.hasPrefix("LIFT longest") }?.components(separatedBy: " LIFTED ").dropFirst().first ?? ""
          let isAsked = ["none", "warm"].contains(kind) ? said : ["chosen", "selects"].contains(kind) ? told().first { $0.hasPrefix("WORDS a finger comes, 2 down") }?.contains("words chosen") == true : side.0 == "ends" ? !lift.isEmpty || text().contains("LETS on again") : kind == "throws" ? lift.prefix(400).contains("DR") : !lift.isEmpty
          if isAsked { times[what, default: 0] += 1; if seen { inSight[what, default: 0] += 1 } } else { unasked[what, default: 0] += 1 }
          print("COUNT write \(round + 1).\(number + 1) \(kind), \(side.0): today's page before the lift \(places.first ?? -9_999), at it \(places.dropFirst().first ?? -9_999), at last \(places.dropFirst(2).first ?? -9_999), keyboard from \(top) of \(app.frame.maxY), \(said ? seen ? "in sight" : "NOT in sight" : "nothing said")\(isAsked ? "" : ", NOT ASKED"), lifted after \(places.last ?? -1)")
          for line in told() where line.hasPrefix("LIFT") || line.hasPrefix("STALLED") || line.hasPrefix("JUMPED") || line.hasPrefix("HOLD") || line.hasPrefix("LETS") || line.hasPrefix("PATH") || line.hasPrefix("SEEN") || line.hasPrefix("WORDS") || line.hasPrefix("WRITE arrived") || line.hasPrefix("WRITE finger") || line.hasPrefix("WRITE responds") || line.hasPrefix("SCROLLS") || line.hasPrefix("SENT under") || line.hasPrefix("GAP") { print("COUNT \(line)") }
          if alertLies("\(kind), \(side.0)", opens: { opened(days, film: "none", restores: true, before: side.0 == "1.0") }) { continue }
          if app.buttons["Delete Page"].exists { drag(150, in: 0.3); rest(2); print("COUNT a page's menu stood open and was closed first, open still: \(app.buttons["Delete Page"].exists)") }
          let today = app.textViews["journal-editor"], stood = today.exists ? today.frame.minY : -1
          let since = text().split(separator: "\n").count, stops = keyboard.exists ? keyboard.frame.minY : -1
          drag(150, in: 0.6); rest(1.5)
          for line in text().split(separator: "\n").dropFirst(since) where line.hasPrefix("WORDS") { print("COUNT NEXT \(line)") }
          print("COUNT the keyboard stood at \(stops) before the new finger and at \(keyboard.exists ? keyboard.frame.minY : -1) after it")
          let moved = today.exists ? today.frame.minY : -1
          print("COUNT then a finger scrolls today's page from \(Int(stood)) to \(Int(moved))")
          var next = moved
          if next < stood + 40 { drag(150, in: 0.6); rest(1.5); next = today.exists ? today.frame.minY : -1; print("COUNT and a second finger to \(Int(next))") }
          if side.0 == "ends" { XCTAssertNotEqual(stood, next, "\(what): the next finger scrolls") }
          app.terminate()
        }
      }
    }
    for kind in Set(kinds).sorted() { for side in sides { print("COUNT write, in sight: \(kind), \(side.0) \(inSight["\(kind), \(side.0)"] ?? 0) of \(times["\(kind), \(side.0)"] ?? 0) asked, \(unasked["\(kind), \(side.0)"] ?? 0) not asked") } }
  }

  // The app opens the passages itself, the main thread held for a second at one place or another: 1.0, ours, and ours with the candidate by
  // turns. Each case is told as it's done, so a walk that breaks off still counts.
  func testPassagesWithAStandstill() {
    echoes = true; echo = "to-14-45"
    let holds = (asked["holds"] ?? "none,tapped,commit,sheet").split(separator: ",").map(String.init)
    let sizes = (asked["sizes"] ?? "large-1-today,medium-1-today,large-16,medium-16,medium-15,medium-16-below,large-16-below").split(separator: ",").map(String.init), all = (asked["sides"] ?? "1.0,ours,foot,anew").split(separator: ",").map { ($0 == "1.0", $0 == "1.0" || $0 == "ours" ? String?.none : String($0)) }
    for round in 0..<(Int(asked["rounds"] ?? "") ?? 2) {
      for turn in all.indices {
        let side = all[(round + turn) % all.count]
        cure = side.1; passages = sizes.flatMap { size in holds.map { "\($0)-\(size)" } }.joined(separator: ",")
        opened(asked["days"] ?? "90", film: "none", restores: false, before: side.0)
        follows("\(round + 1)") { line in
          guard let top = line.split(separator: " ").last.flatMap({ Double($0) }) else { return }
          if line.hasPrefix("TAKE swipe") { self.fingers([[(CGPoint(x: 200, y: top + 12), 0.0), (CGPoint(x: 200, y: top + 160), 0.15)]]) }
          if line.hasPrefix("TAKE raise") { self.fingers([[(CGPoint(x: 200, y: top + 12), 0.0), (CGPoint(x: 200, y: top - 280), 1.0), (CGPoint(x: 200, y: top - 282), 1.3)]]) }
        }
        app.terminate()
      }
    }
    (cure, passages) = (nil, nil)
  }

  // Where the bar's room goes as a passage is opened from the large sheet: ours with one piece of it switched off after another, and 1.0.
  func testBarsRoom() {
    echoes = true; echo = "to-14-45"
    let pieces = (asked["pieces"] ?? "none,barlate,barmount,barhold,barscrolled,bartransaction,unwatched,cuts,1.0").split(separator: ",").map(String.init)
    for round in 0..<(Int(asked["rounds"] ?? "") ?? 2) {
      for piece in pieces {
        faults = piece == "none" || piece == "1.0" ? nil : "wrong=\(piece)"; passages = "none-large-16-swiped,none-large-16-back"
        opened(asked["days"] ?? "90", film: "none", restores: false, before: piece == "1.0")
        follows("\(round + 1) \(piece)") { line in
          let top = line.split(separator: " ").last.flatMap({ Double($0) }) ?? 0
          if line.hasPrefix("TAKE swipe") { self.fingers([[(CGPoint(x: 200, y: top + 12), 0.0), (CGPoint(x: 200, y: top + 160), 0.15)]]) }
          if line.hasPrefix("TAKE scroll") { self.fingers([[(CGPoint(x: 200, y: 300), 0.0), (CGPoint(x: 200, y: 360), 0.4), (CGPoint(x: 200, y: 361), 0.7)]]) }
          if line.hasPrefix("TAKE fling") { self.fingers([[(CGPoint(x: 200, y: 600), 0.0), (CGPoint(x: 200, y: 200), 0.12)]]) }
        }
        app.terminate()
      }
    }
    (faults, passages) = (nil, nil)
  }

  // With the candidate, somebody takes the canvas in the middle of a way of two seconds, or as it has come to rest before the sheet sinks:
  // a finger that rests, the clock's way set by the app, the status bar's tap over a lowered sheet, and an offset set at once, as VoiceOver
  // moves the canvas.
  func testTakersOfAnEchosWay() {
    echoes = true; echo = "to-14-45"
    for round in 0..<(Int(asked["rounds"] ?? "") ?? 2) {
      cure = asked["cure"] ?? "anew"; passages = "takers"
      opened(asked["days"] ?? "90", film: "none", restores: false)
      follows("\(round + 1)") {
        if $0 == "TAKE finger" { self.fingers([[(CGPoint(x: 200, y: 240), 0.0), (CGPoint(x: 200, y: 290), 0.4), (CGPoint(x: 200, y: 292), 3.4)]]) }
        if $0 == "TAKE tap" { let at = CGPoint(x: 200, y: 20); self.fingers([[(at, 0.0), (at, 0.06)]]) }
      }
      app.terminate()
    }
    (cure, passages) = (nil, nil)
  }

  // The app's lines as they come, until it says that its cases are through.
  func follows(_ round: String, _ takes: (String) -> Void) {
    var told = 0, latest = Date().addingTimeInterval(400)
    while Date() < latest {
      let lines = text().split(separator: "\n").map(String.init)
      for line in lines.dropFirst(told) {
        takes(line)
        if line.hasPrefix("AIM") { print("COUNT round \(round) \(line)"); latest = Date().addingTimeInterval(120) }
      }
      told = lines.count
      if lines.contains("AIMS END") { return }
      rest(0.05)
    }
    XCTFail("round \(round): the app told nothing for two minutes")
  }

  // A plain Write from two screens up, today's page empty or of fourteen lines, 1.0 and the new one by turns: where the caret's line stands.
  func testWriteShowsTheCaretsLine() {
    let rounds = Int(asked["rounds"] ?? "") ?? 2
    for page in ["empty", "fourteen"] {
      today = page
      var read: [String: Int] = [:]
      for round in 0..<(rounds * 2) {
        for before in round % 2 == 0 ? [true, false] : [false, true] {
          let side = before ? "1.0" : "ends", what = "caret, \(page), \(side) \(round + 1)"
          guard read[side, default: 0] < rounds else { continue }
          opened("90", film: "none", restores: false, before: before)
          XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") })
          let write = app.buttons["write-today"], done = app.buttons["done-writing"], keyboard = app.keyboards.firstMatch
          XCTAssertTrue(write.waitForExistence(timeout: 30))
          for _ in 0..<2 { drag(420, in: 0.2); rest(1.5) }
          let at = CGPoint(x: write.frame.midX, y: write.frame.midY)
          fingers([[(at, 0.0), (at, 0.06)]])
          let told = waits(40) { self.text().contains("WRITE stood") }
          if alertLies(what, opens: { opened("90", film: "none", restores: true, before: before) }) { print("COUNT \(what): NOT READ, the phone's own alert lay over it"); continue }

          let said = text().split(separator: "\n").last { $0.hasPrefix("CARET") }.map(String.init) ?? "", places = said.split(separator: " ").compactMap { Double($0) }
          guard told, places.count == 5, done.exists, keyboard.exists else { XCTFail("\(what): nothing told, Done \(done.exists), keyboard \(keyboard.exists)"); app.terminate(); continue }
          read[side, default: 0] += 1
          let free = min(done.frame.minY, keyboard.frame.minY), whole = places[0] >= places[2] && places[1] <= free
          print("COUNT \(what): the caret's line from \(places[0]) to \(places[1]), \(whole ? "whole" : "NOT WHOLE") between the title's foot at \(places[2]) and Done at \(done.frame.minY), the keyboard at \(keyboard.frame.minY), the canvas's room ends at \(places[3]), \(places[4]) short of the end, it \(said.contains("doesn't") ? "doesn't write" : "writes")")
          if !before { XCTAssertTrue(whole, what) }
          try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/year-caret-\(page)-\(before ? "old" : "new")-\(round + 1).png"))
          app.terminate()
        }
      }
      XCTAssertEqual(read["ends"], rounds, "\(page): so many turns of ours were read")
    }
    today = nil
  }

  // From a page twelve above today's to one next to it and to one fifty further, each a short and a long page, by the sheet at its middle size,
  // at its large one, and from the keyboard: 1.0 and the new one by turns.
  func testEchoToAPassage() {
    echoes = true
    let cases = (asked["cases"] ?? "15-medium,16-medium,48-medium,45-medium,16-large,45-large,45-keyboard").split(separator: ",").map { $0.split(separator: "-").map(String.init) }
    // XCTest closes an alert of its own accord before a tap; the turn it lay over is named and not read.
    var interrupted = false
    let watch = addUIInterruptionMonitor(withDescription: "an alert of the phone's own") { alert in
      print("COUNT the phone's own alert lay over the app, a passage: \(alert.label)")
      interrupted = true
      (alert.buttons["Not Now"].exists ? alert.buttons["Not Now"] : alert.buttons.firstMatch).tap()
      return true
    }
    defer { removeUIInterruptionMonitor(watch) }
    for round in asked["round"].flatMap({ Int($0) }).map({ $0...$0 }) ?? 1...2 {
      for one in cases {
        for before in round % 2 == 0 ? [false, true] : [true, false] {
          let aim = one[0], how = one[1], side = "\(before ? "1.0" : "new") \(round), page \(aim), \(how)"
          echo = "to-\(how == "keyboard" ? 3 : 14)-\(aim)"
          opened(asked["days"] ?? "90", film: "none", restores: false, before: before)
          XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") && self.text().contains("EARLIER") })
          let said = text().split(separator: "\n").first { $0.hasPrefix("EARLIER") }?.split(separator: " ").map(String.init) ?? []
          guard said.count == 3 else { XCTFail("no echo"); app.terminate(); continue }

          let write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch, count = app.buttons["journal-echo-\(said[1])"], open = app.buttons["echo-open-\(said[2])"]
          XCTAssertTrue(write.waitForExistence(timeout: 30))
          if how == "keyboard" { write.tap(); XCTAssertTrue(keyboard.waitForExistence(timeout: 30)); rest(2) }
          let foot = how == "keyboard" ? keyboard.frame.minY : app.frame.maxY - 120
          // By a snapshot, for a page that has gone since it was asked about ends the test.
          func place() -> CGRect? { (try? count.snapshot())?.frame }
          func stands() -> Bool { place().map { $0.midY > 140 && $0.maxY < foot } ?? false }
          // Without a throw, and back up once the count has gone by below the foot: on a slow Mac a throw took it past the screen for good.
          var past = false, drags = 0
          while drags < 40, !stands() {
            let to = place().map { 380 - $0.midY } ?? (past ? -300 : 300)
            past = to < 0; drags += 1
            drag(past ? max(-300, min(-40, to)) : min(300, max(40, to)), in: 0.4, holds: 0.2); rest(0.6)
          }
          print("COUNT place, \(side): the count stands at \(place().map { Int($0.midY) } ?? -1) after \(drags) drags")
          guard stands() else { XCTFail("\(side): the count never stood on the screen"); app.terminate(); continue }

          rest(1); count.tap()
          guard open.waitForExistence(timeout: 30) else {
            if alertLies(side, opens: { opened(asked["days"] ?? "90", film: "none", restores: true, before: before) }) { print("COUNT place, \(side): NOT READ, the phone's own alert lay over it") } else { XCTFail("\(side): the sheet never stood") }
            app.terminate(); continue
          }
          if how == "large" {
            rest(1.5)
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 201, dy: app.frame.maxY - 430)).press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 201, dy: 70)))
            rest(1.5)
          }
          print("COUNT place, \(side): Open stands at \(Int(open.frame.midY)), the keyboard is \(keyboard.exists ? "UP" : "down"), it can \(open.isHittable ? "" : "NOT ")be tapped")
          guard open.isHittable else { XCTFail("\(side): Open can't be tapped"); app.terminate(); continue }
          open.tap()
          let told = waits(40) { self.text().contains("PLACE ends") }
          let alert = alertLies(side, opens: { opened(asked["days"] ?? "90", film: "none", restores: true, before: before) }) || interrupted
          interrupted = false
          guard !alert else { print("COUNT place, \(side): NOT READ, the phone's own alert lay over it"); app.terminate(); continue }
          XCTAssertTrue(told, "\(side): nothing told of the passage's place")
          try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "/tmp/year-place-\(before ? "old" : "new")-\(round)-\(aim)-\(how).png"))
          for line in text().split(separator: "\n") where line.hasPrefix("PLACE") { print("COUNT place, \(side): \(line)") }
          app.terminate()
        }
      }
    }
  }

  // Write, then the echo count on the page above today's with the keyboard open, then Open, at once and two seconds later: where the keyboard
  // and the passage's page stand.
  func testEchoWhileWriting() {
    echoes = true; echo = "earlier"
    for round in 1...(Int(asked["rounds"] ?? "") ?? 3) {
      for before in round % 2 == 0 ? [false, true] : [true, false] {
        for later in [0.0, 2.0] {
          let side = "\(before ? "1.0" : "new") \(round), Open \(later == 0 ? "at once" : "2 s later")"
          opened(asked["days"] ?? "90", film: "none", restores: false, before: before)
          XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") && self.text().contains("EARLIER") })
          let said = text().split(separator: "\n").first { $0.hasPrefix("EARLIER") }?.split(separator: " ").map(String.init) ?? []
          guard said.count == 3 else { XCTFail("no echo"); app.terminate(); continue }

          let write = app.buttons["write-today"], keyboard = app.keyboards.firstMatch
          func edge() -> CGFloat { keyboard.exists ? keyboard.frame.minY : -1 }
          XCTAssertTrue(write.waitForExistence(timeout: 30)); write.tap()
          XCTAssertTrue(keyboard.waitForExistence(timeout: 30)); rest(2)
          let count = app.buttons["journal-echo-\(said[1])"], open = app.buttons["echo-open-\(said[2])"]
          for _ in 0..<14 where !(count.exists && count.frame.midY > 130 && count.frame.maxY < edge()) { drag(120, in: 0.6); rest(1) }
          guard count.exists, count.frame.midY > 130, count.frame.maxY < edge() else { XCTFail("\(side): the count never stood above the keyboard"); app.terminate(); continue }
          print("COUNT while writing, \(side): the count at \(Int(count.frame.midY)), the keyboard's edge at \(edge()) of \(app.frame.maxY)")

          count.tap()
          XCTAssertTrue(open.waitForExistence(timeout: 30)); if later > 0 { rest(later) }
          let covers = edge()
          open.tap(); rest(5)
          let page = app.textViews["journal-body-\(said[2])"]
          print("COUNT while writing, \(side): the keyboard's edge at \(covers) as Open is tapped and at \(edge()) at last, the passage's page at \(page.exists ? "\(Int(page.frame.minY))" : "none")")
          for line in text().split(separator: "\n") where line.hasPrefix("COVERED") { print("COUNT while writing, \(side): \(line)") }
          app.terminate()
        }
      }
    }
  }

  // Home by Write from two screens up, and from the beginning.
  func testWriteHome() {
    byTurns("write", counted: false) {
      for fling in [false, true] {
        let was = walks
        if fling { app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 20)).tap() } else { drag(420, in: 0.08) }
        rested(was); let above = walks
        app.buttons["write-today"].tap(); rested(above); rest(2)
        app.buttons["done-writing"].tap(); rest(3)
      }
    }
  }

  // The keyboard comes and goes with an older page in the same moment, writing at the page's end; then the text grows over a reader in the middle.
  func testTheKeyboardAndTheTextSize() {
    filled("keyboard")
    app.buttons["write-today"].tap(); rest(5)
    let before = walks; drag(420, in: 0.3); _ = waits(10) { self.walks > before }; rest(4)
    tell("keyboard"); app.terminate()
    opened(asked["days"] ?? "365", film: "size", restores: true)
    XCTAssertTrue(waits(240) { self.text().contains("QUIET opening") })
    let still = walks; drag(420, in: 0.08); rested(still); rest(7)
    tell("size")
  }

  // To the beginning with the fastest flings; then home by Write, and to the top by the clock.
  func testFlights() {
    filled("none")
    for _ in 0..<(Int(asked["whole"] ?? "") ?? 40) {
      for _ in 0..<3 { drag(480, in: 0.05); rest(0.25) }
      if let last = text().split(separator: "\n").last(where: { $0.hasPrefix("WALK") }), let at = last.range(of: " to "), (Double(last[at.upperBound...].split(separator: " ")[0]) ?? 1) < 0 { break }
    }
    rest(4); tell("whole")
    app.buttons["write-today"].tap(); rest(4)
    print("PAGES home: keyboard \(app.keyboards.firstMatch.exists), today's page \(app.textViews["journal-editor"].frame), the keyboard's top \(app.keyboards.firstMatch.frame.minY)")
    tell("home"); app.terminate()
    opened(asked["days"] ?? "365", film: "none", restores: true)
    XCTAssertTrue(waits(240) { self.text().contains("QUIET opening") })
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 20)).tap(); rest(6); tell("clock")
  }

  // The clock is tapped at the page's end, and again half a screen under the beginning: the system takes the canvas there each time.
  func testClock() {
    filled("none")
    let clock = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 20))
    clock.tap(); rest(6)
    drag(-420, in: 0.5); rest(4)
    clock.tap(); rest(5); tell("clock")
  }

  // *Write* at the year's beginning leads home to today's page.
  func testWriteFromTheBeginning() {
    filled("none")
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 60, dy: 20)).tap(); rest(6)
    app.buttons["write-today"].tap(); rest(6)
    print("PAGES home: keyboard \(app.keyboards.firstMatch.exists), today's page \(app.textViews["journal-editor"].frame), the keyboard's top \(app.keyboards.firstMatch.frame.minY)")
    tell("write")
  }

  // Bold Text goes on over the open journal, and off again.
  func testBoldText() {
    filled("bold")
    let before = walks; drag(420, in: 0.08); rested(before); rest(14)
    tell("bold")
  }

  // A finger takes the scroll indicator from the canvas's end to its beginning in two seconds, and back.
  func testIndicator() {
    byTurns("indicator") {
      let was = walks
      drag(60, in: 0.3); XCTAssertTrue(waits(15) { self.text().contains("INDICATOR") }); rest(1)
      guard let bar = text().split(separator: "\n").last(where: { $0.hasPrefix("INDICATOR") })?.split(separator: " ").compactMap({ Double($0) }), bar.count == 3 else { return XCTFail("no indicator") }
      let end = CGPoint(x: bar[0], y: bar[1]), beginning = CGPoint(x: bar[0], y: 130), still = CGPoint(x: 190, y: 500)
      let shown = [(still, 0.0)] + steps(from: still, to: CGPoint(x: 190, y: 470), at: 0, in: 0.25)
      let way = [(end, 0.5), (CGPoint(x: end.x, y: end.y - 0.5), 1.1)] + steps(from: end, to: beginning, at: 1.1, in: 2) + [(beginning, 3.6)] + steps(from: beginning, to: end, at: 3.6, in: 2)
      fingers([shown, way]); XCTAssertTrue(waits(30) { self.walks > was }); rest(4)
    }
  }

  // Tonight's echo leads to the year's first page, and Back to tonight leads home.
  func testEchoThereAndBack() {
    let days = asked["days"] ?? "365"
    echoes = true
    for before in [true, false] {
      opened(days, film: "none", restores: false, before: before)
      XCTAssertTrue(waits(400) { self.text().contains("QUIET opening") && self.text().contains("ECHO") })
      let said = text().split(separator: "\n").first { $0.hasPrefix("ECHO") }?.split(separator: " ").map(String.init) ?? []
      guard said.count == 3 else { return XCTFail("no echo") }
      let count = app.buttons["journal-echo-\(said[1])"], open = app.buttons["echo-open-\(said[2])"], back = app.buttons["echo-back-to-tonight"]
      XCTAssertTrue(count.waitForExistence(timeout: 60)); count.tap()
      XCTAssertTrue(open.waitForExistence(timeout: 30)); rest(2); open.tap()
      XCTAssertTrue(back.waitForExistence(timeout: 30)); rest(4)
      print("COUNT echo \(days) \(before ? "1.0" : "new") the first page at \(app.textViews["journal-body-\(said[2])"].frame)")
      back.tap(); rest(5)
      print("COUNT echo \(days) \(before ? "1.0" : "new") back: today's page at \(app.textViews["journal-editor"].frame)")
      logRead()
      for line in text().split(separator: "\n") where ["WALK", "LONG", "LIT"].contains(where: line.hasPrefix) { print("COUNT echo \(days) \(before ? "1.0" : "new") \(line)") }
      app.terminate()
    }
  }

  // What VoiceOver is given for a page whose words are not mounted, and in what order it meets the pages.
  func testPlacesSpeak() {
    opened("40", film: "none", restores: false)
    XCTAssertTrue(waits(200) { self.text().contains("QUIET opening") })
    let words = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'journal-body-'")).allElementsBoundByIndex
    print("SPEAKS \(words.count) pages")
    for index in [0, 1, 20, words.count - 2, words.count - 1] where words.indices.contains(index) {
      let page = words[index]
      print("SPEAKS \(index) type \(page.elementType.rawValue) \(page.identifier) label \(page.label) value \((page.value as? String ?? "none").prefix(60)) of \((page.value as? String ?? "").count)")
    }
    let order = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'journal-body-' OR identifier BEGINSWITH 'journal-date-'")).allElementsBoundByIndex.map(\.identifier)
    print("SPEAKS order \(order.prefix(6)) … \(order.suffix(4))")
  }

  // The page's end once the longest band stands at the largest text, in a journal's first days and in a long one: four launches a stack.
  func testLosingBoard() {
    for (days, parts) in [("3", "1"), ("13", "uneven"), ("366", "uneven")] {
      for turn in 1...4 {
        for before in turn % 2 == 0 ? [true, false] : [false, true] {
          let language = turn < 3 ? "de" : "ru", name = "LEFT \(before ? "before" : "new") \(days) \(language) \(turn)"
          log = NSTemporaryDirectory() + "pages-\(UUID().uuidString).log"
          app = XCUIApplication()
          app.launchArguments = ["-model-server", "-server", "https://journal.invalid", "-board", "journal-talk-limit", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL", "-AppleLanguages", "(\(language))",
                                 "-year-days", days, "-year-parts", parts, "-year-log", log] + (before ? ["-year-before", "yes"] : [])
          app.launch()
          guard app.buttons["talk"].waitForExistence(timeout: 90) else { print("\(name): no Talk, \(text().prefix(300))"); continue }
          rest(1); let stood = Int(app.textViews["journal-editor"].frame.maxY); app.buttons["talk"].tap()
          guard app.buttons["talk-band-action"].waitForExistence(timeout: 60) else { print("\(name): no band"); continue }
          rest(2)
          let band = Int(app.descendants(matching: .any)["talk-band"].frame.minY), end = Int(app.textViews["journal-editor"].frame.maxY)
          print("\(name): band from \(band), page ends \(end), before the band \(stood), \(end > band ? "LOST" : "held"), \(text().split(separator: "\n").filter { $0.hasPrefix("FILLED") || $0.hasPrefix("FAILED") }.joined(separator: " "))")
        }
      }
    }
  }
}
