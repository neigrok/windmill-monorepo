import XCTest

// Talk through the real door (journal-talk.md §9) against tools/talk-e2e/talk_stack.py: the backend signing passes, the AI
// service and a realtime provider the stack plays, one origin in front, and the app's own driver, sync engine and AI client
// over it with a played microphone (`-talk-microphone played`). Each case begins at the stack's control listener, which
// gives it an account of its own holding Windmill One, and ends there once the ledger has settled every session it opened.
// The page is held to the sentences the provider said; a failure names lengths and counts, never a word.
@MainActor final class JournalTalkIntegrationFlowTests: XCTestCase {
  // The stack's control listener, which the app never sees: a case's begin and end, the faults it injects, and what the
  // provider has said in each of the case's sessions, settled or still arriving.
  struct Control {
    struct Spoken: Decodable {
      let settled: [String]
      let arriving: [String]
      let closed: Bool
    }

    struct State: Decodable {
      let sessions: [Spoken]
      let held: Int
      let live: Int

      var passage: String { sessions.flatMap(\.settled).joined(separator: " ") }
      var sentences: Int { sessions.flatMap(\.settled).count }
    }

    struct Settled: Decodable, Equatable {
      let sessions: Int
      let settled: Int
      let open: Int
      let charges: Int

      init(sessions: Int) { (self.sessions, settled, open, charges) = (sessions, sessions, 0, sessions) }
    }

    struct Unanswered: Error {
      let path: String
      let status: Int
    }

    final class Answer: @unchecked Sendable {
      var data: Data?
      var status = 0
    }

    let url: URL
    let name: String

    func begin(allowance: String, ends: String?, recovered: Int? = nil) throws {
      _ = try call("POST", "case/\(name)/begin", ["allowance": allowance, "ends": ends ?? NSNull(), "recovered": recovered ?? NSNull()])
    }

    func state() throws -> State { try JSONDecoder().decode(State.self, from: call("GET", "case/\(name)/state")) }

    func fault(_ kind: String) throws { _ = try call("POST", "fault/\(kind)") }

    func end() throws -> Settled { try JSONDecoder().decode(Settled.self, from: call("POST", "case/\(name)/end")) }

    // One call, answered within the bound of the slowest, a case's end waiting for the ledger to settle.
    func call(_ method: String, _ path: String, _ body: [String: Any]? = nil) throws -> Data {
      var request = URLRequest(url: url.appending(path: path), timeoutInterval: 120)
      request.httpMethod = method
      if let body {
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      }
      let answer = Answer(), done = DispatchSemaphore(value: 0)
      URLSession.shared.dataTask(with: request) { data, response, _ in
        answer.data = data
        answer.status = (response as? HTTPURLResponse)?.statusCode ?? 0
        done.signal()
      }.resume()
      guard done.wait(timeout: .now() + 130) == .success, answer.status == 200, let data = answer.data else {
        throw Unanswered(path: path, status: answer.status)
      }
      return data
    }
  }

  var server = ""
  var session = ""

  override func setUp() { continueAfterFailure = false }

  // The case begun at the stack, and the app signed in to its account, in the Journal room with Talk on the bar.
  func begin(allowance: String = "funded", ends: String?, recovered: Int? = nil) throws -> (Control, XCUIApplication) {
    let environment = ProcessInfo.processInfo.environment
    guard let server = environment["WM_TALK_E2E_SERVER"], let session = environment["WM_TALK_E2E_SESSION"],
          let url = environment["WM_TALK_E2E_CONTROL"].flatMap(URL.init(string:)) else {
      throw XCTSkip("requires tools/talk-e2e/talk_stack.py")
    }
    (self.server, self.session) = (server, session)
    let control = Control(url: url, name: String(name.split(separator: " ")[1].dropLast()))
    try control.begin(allowance: allowance, ends: ends, recovered: recovered)
    return (control, launch(restoring: false))
  }

  // A launch on the stack's origin, the store kept from the last where `restoring`.
  func launch(restoring: Bool) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-e2e", "-server", server, "-telemetry", "-code-file", session, "-talk-microphone", "played"]
      + (restoring ? ["-restore-board"] : [])
    app.launch()
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 30))
    if menu.label != "Journal" {
      menu.tap()
      let journal = app.roomItem("Journal")
      XCTAssertTrue(journal.waitForExistence(timeout: 5))
      journal.tap()
    }
    XCTAssertTrue(app.buttons["talk"].waitForExistence(timeout: 20))
    return app
  }

  func talk(_ app: XCUIApplication) {
    app.buttons["talk"].tap()
    XCTAssertTrue(app.buttons["talk-stop"].waitForExistence(timeout: 30), "The take opens and listens")
  }

  // A condition on what the provider has said, read again at each poll within `timeout`.
  func wait(_ what: String, on control: Control, timeout: TimeInterval = 30, until holds: @escaping (Control.State) -> Bool) {
    let reached = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in (try? control.state()).map(holds) ?? false }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [reached], timeout: timeout), .completed, what)
  }

  // The page holds every sentence the provider settled in every session of the case, once each and in its order. The
  // predicate is a block, so XCTest's log of the wait names no word.
  func assertPage(_ app: XCUIApplication, holds state: Control.State, file: StaticString = #filePath, line: UInt = #line) {
    let editor = app.textViews["journal-editor"], passage = state.passage
    let holds = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in editor.value as? String == passage }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [holds], timeout: 30), .completed,
                  "The page holds \((editor.value as? String)?.count ?? 0) characters of the passage's \(state.passage.count)",
                  file: file, line: line)
  }

  func band(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["talk-band"] }

  func testATakeEndsWithItsWordsOnThePage() throws {
    let (control, app) = try begin(ends: "person")
    talk(app)
    wait("Three turns settle", on: control) { $0.sessions.first.map { $0.settled.count >= 3 } ?? false }
    app.buttons["talk-stop"].tap()
    XCTAssertTrue(band(app).waitForExistence(timeout: 30))
    XCTAssertTrue(band(app).staticTexts["Added to today"].exists)
    XCTAssertEqual(try control.end(), Control.Settled(sessions: 1))
    let state = try control.state()
    XCTAssertGreaterThanOrEqual(state.sentences, 3)
    assertPage(app, holds: state)
    app.terminate()
    let again = launch(restoring: false)
    assertPage(again, holds: state)
  }

  // The service cuts the take once a LIVE_SLICE of audio, a minute, has been heard under an allowance of one slice, so that
  // minute is waited for at the stack, which reads no screen, and the band then within the take's end.
  func testATakeTheAllowanceCutsKeepsItsWords() throws {
    let (control, app) = try begin(allowance: "short", ends: "service")
    talk(app)
    wait("The service ends the session", on: control, timeout: 120) { $0.sessions.count == 1 && $0.sessions[0].closed }
    XCTAssertTrue(band(app).waitForExistence(timeout: 20), "The take ends")
    XCTAssertFalse(app.buttons["talk-stop"].exists)
    let used = band(app).staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Your AI allowance is used.")).firstMatch
    XCTAssertTrue(used.exists, "The band says the allowance is used")
    let sentence = used.label
    XCTAssertEqual(app.buttons["talk-band-action"].label, "Undo")
    XCTAssertEqual(try control.end(), Control.Settled(sessions: 1))
    let state = try control.state()
    XCTAssertGreaterThanOrEqual(state.sentences, 1)
    assertPage(app, holds: state)

    app.buttons["talk"].tap()
    XCTAssertTrue(app.buttons["talk-band-action"].waitForLabel("Dismiss", timeout: 30), "A second press is refused")
    XCTAssertTrue(band(app).staticTexts[sentence].exists, "with the same reason")
    XCTAssertFalse(app.buttons["talk-stop"].exists)
    XCTAssertEqual(try control.state().sessions.count, 1, "The refused press opened no session")
  }

  func testATakeBridgedKeepsEveryWord() throws {
    let (control, app) = try begin(ends: "person")
    talk(app)
    wait("A turn settles", on: control) { $0.sessions.first.map { !$0.settled.isEmpty } ?? false }
    try control.fault("cut")
    wait("The take goes on in a new session and two more turns settle", on: control) { $0.sessions.count == 2 && $0.sessions[1].settled.count >= 2 }
    app.buttons["talk-stop"].tap()
    XCTAssertTrue(band(app).waitForExistence(timeout: 30))
    XCTAssertEqual(try control.end(), Control.Settled(sessions: 2))
    assertPage(app, holds: try control.state())
  }

  func testAConnectionThatDiesSilentlyIsBridged() throws {
    let (control, app) = try begin(ends: "person")
    talk(app)
    wait("A turn settles", on: control) { $0.sessions.first.map { !$0.settled.isEmpty } ?? false }
    try control.fault("silence")
    wait("The app gives the silent connection up by its own check and opens another", on: control) { $0.held >= 1 }
    try control.fault("clear")
    wait("A turn settles in the new session", on: control) { $0.sessions.count == 2 && !$0.sessions[1].settled.isEmpty }
    app.buttons["talk-stop"].tap()
    XCTAssertTrue(band(app).waitForExistence(timeout: 30))
    XCTAssertEqual(try control.end(), Control.Settled(sessions: 2))
    assertPage(app, holds: try control.state())
  }

  // The app ended while a turn's words arrive: launched again, the page holds what the take had saved, the turns settled
  // before it was ended, for as long as the service's answer is held at the origin; then that answer replaces the part once.
  func testATakeTheAppWasEndedDuringIsRecoveredFromTheService() throws {
    let (control, app) = try begin(ends: nil, recovered: 1)
    talk(app)
    wait("A turn settles and words of the next arrive", on: control) { state in
      state.sessions.first.map { !$0.settled.isEmpty && !$0.arriving.isEmpty } ?? false
    }
    try control.fault("hold")
    app.terminate()
    let again = launch(restoring: true)
    XCTAssertFalse(again.buttons["talk-stop"].exists, "No take runs after the relaunch")
    wait("The service has settled the session the app left", on: control) { $0.sessions.allSatisfy(\.closed) }
    let state = try control.state()
    let editor = again.textViews["journal-editor"]
    let saved = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value.length > 0"), object: editor)
    XCTAssertEqual(XCTWaiter.wait(for: [saved], timeout: 10), .completed, "The page holds the take's saved words")
    let first = editor.value as? String ?? ""
    XCTAssertTrue(state.passage.hasPrefix(first) && first.count < state.passage.count,
                  "The page holds \(first.count) characters, a part of the \(state.passage.count) the service kept")
    try control.fault("clear")
    assertPage(again, holds: state)
    XCTAssertFalse(again.buttons["talk-stop"].exists || again.descendants(matching: .any)["talk-line"].exists, "No microphone opened")
    XCTAssertEqual(try control.end(), Control.Settled(sessions: 1))
  }
}
