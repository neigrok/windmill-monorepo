import XCTest

// The drive's local stack (tools/roadmap-e2e/drive_stack.py) as a roadmap case reaches it: the phone's origin and the Sentry
// DSN on it, which the app is told, and the control listener, which it is not. A case begins there with accounts of its
// own, has a browser of an account plant, change and read it, opens a page of the web app in a real browser, takes the
// phone's connection away and gives it back, fails a route once, has an account's sign-in code made the fixture code once
// the backend has mailed it, and ends with what the stack saw of it: the events the phone sent, the server's write lines
// and the phone's Sentry reports, and how many of the case's words, ids, emails and the stack's hosts any of them
// carried. A case without the stack skips.
@MainActor struct RoadmapStack {
  struct Account: Decodable {
    let email: String
    let session: String
  }

  // An account as a browser reads it by sync: its roadmaps, each step by its label, its folders, each with the titles of the
  // roadmaps in it, and Coach's conversations.
  struct Read: Decodable {
    struct Roadmap: Decodable {
      let tree: String
      let title: String
      let visibility: String
      let steps: [Step]

      func step(_ label: String) -> Step? { steps.first { $0.label == label } }
    }

    struct Step: Decodable, Equatable {
      let label: String
      let done: Bool
      let follows: [String]
      let subtasks: [String]
    }

    struct Folder: Decodable, Equatable {
      let name: String
      let roadmaps: [String]
    }

    struct Thread: Decodable {
      let title: String
      let messages: Int
    }

    let roadmaps: [Roadmap]
    let folders: [Folder]
    let threads: [Thread]
    let proposals: [String]

    func roadmap(_ title: String) -> Roadmap? { roadmaps.first { $0.title == title } }
  }

  // What the stack saw of a case: the names of the events the phone sent, the server's write lines by operation and
  // outcome, the phone's Sentry reports, and how many of the words, ids, emails and hosts the stack searched for its
  // events and its reports carried.
  struct Ended: Decodable {
    struct Report: Decodable, Equatable {
      let operation: String
      let kind: String
    }

    struct Leaks: Decodable, Equatable {
      let events: Int
      let reports: Int
    }

    let events: [String]
    let writes: [String: Int]
    let reports: [Report]
    let leaks: Leaks
  }

  struct Page: Decodable {
    let found: [String]
    let failed: Bool
  }

  // A call the stack did not answer, or answered with the cause it could not carry the call out.
  struct Unanswered: Error {
    let path: String
    let status: Int
    let cause: String
  }

  // A browser that closed with writes the server never took: what the case set up did not happen.
  struct Unsent: Error {
    let command: String
    let count: Int
  }

  final class Answer: @unchecked Sendable {
    var data: Data?
    var status = 0
  }

  let server: String
  let sentry: String
  let web: String
  let control: URL
  let name: String
  let accounts: [Account]

  // The case begun with `count` accounts, named by the test's method.
  init(_ test: XCTestCase, accounts count: Int = 1) throws {
    let told = try stackVariables("WM_ROADMAP_E2E_SERVER", "WM_ROADMAP_E2E_SENTRY", "WM_ROADMAP_E2E_WEB", "WM_ROADMAP_E2E_CONTROL",
                                  from: "tools/roadmap-e2e/drive_stack.py")
    (server, sentry, web) = (told[0], told[1], told[2])
    control = try XCTUnwrap(URL(string: told[3]))
    name = String(test.name.split(separator: " ")[1].dropLast())
    struct Begun: Decodable { let accounts: [Account] }
    accounts = try JSONDecoder().decode(Begun.self, from: Self.call(control, "POST", "case/\(name)/begin", ["accounts": count])).accounts
  }

  // The phone on the stack, in the Roadmap room: signed in to an account of the case, or never signed in, its storage and
  // keychain empty, as a scenario's launch begins; every band stands ten minutes, so a slow runner cannot outlast one
  // the case reads. Text `copying` names, the app copies itself at launch, as Paste Steps reads it without the system's
  // question.
  func launch(signedIn account: Int? = 0, copying copied: String? = nil, more: [String] = []) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", account == nil ? "gym-e2e-anonymous-roadmap" : "gym-e2e-roadmap", "-server", server,
                           "-telemetry", "-sentry-dsn", sentry, "-band-stands", "600"]
      + (account.map { ["-code-file", accounts[$0].session] } ?? []) + more
    app.launchEnvironment["WM_COPIED_STEPS"] = copied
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
  func title(_ roadmap: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    let title = app.navigationBars.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", roadmap)).first
    XCTAssertTrue(title.waitForHittable(timeout: 90), "\(roadmap) stands in the bar", file: file, line: line)
    return title
  }

  // A step's page, opened from its Board row.
  func page(of step: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(app.roadmapStep(step).waitForHittable(timeout: 30), file: file, line: line)
    app.roadmapStep(step).tap()
    XCTAssertTrue(app.roadmapStepPage(step), file: file, line: line)
  }

  // Sign In from the room's You, by the account's address and the code the stack made its own once the backend mailed it.
  func signIn(_ app: XCUIApplication, account: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws {
    let address = accounts[account].email
    app.openYou(file: file, line: line)
    XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 10), file: file, line: line)
    app.buttons["email-sign-in"].tap()
    let email = app.textFields["email-address"], code = app.textFields["email-code"]
    XCTAssertTrue(email.waitForExistence(timeout: 5), file: file, line: line)
    email.tap()
    email.typeText(address)
    XCTAssertTrue(email.waitForValue(address), file: file, line: line)
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 30), file: file, line: line)
    code.tap()
    code.typeText(try self.code(account: account))
  }

  // The phone goes to the home screen and back, as a person opens the app again once their connection is back: coming to
  // the front asks the engine to sync at once.
  func kick(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    XCUIDevice.shared.press(.home)
    app.activate()
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10), file: file, line: line)
  }

  // *Learn to sail*'s six steps planted by a browser of the account under `title`: its tree's id.
  @discardableResult func plant(_ title: String, done: [String] = [], public open: Bool = false, account: Int = 0) throws -> String {
    struct Planted: Decodable { let tree: String }
    let arguments: [String: Any] = ["title": title, "done": done, "public": open]
    return try JSONDecoder().decode(Planted.self, from: browser("plant", arguments, account: account)).tree
  }

  // A browser's acts on a roadmap, each one of `{complete}`, `{rename, to}`, `{delete}` or `{add, after}` by step labels.
  func edit(_ tree: String, _ ops: [[String: String]], account: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws {
    struct Edited: Decodable { let refused: [String] }
    XCTAssertEqual(try JSONDecoder().decode(Edited.self, from: browser("edit", ["tree": tree, "ops": ops], account: account)).refused, [],
                   file: file, line: line)
  }

  func deleteRoadmap(_ tree: String, account: Int = 0) throws {
    _ = try browser("delete-roadmap", ["tree": tree], account: account)
  }

  // A folder a browser makes, with the roadmap it then files in it.
  func makeFolder(_ name: String, holding tree: String, account: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws {
    struct Made: Decodable { let refused: [String] }
    let answer = try browser("make-folder", ["name": name, "roadmap": tree], account: account)
    XCTAssertEqual(try JSONDecoder().decode(Made.self, from: answer).refused, [], file: file, line: line)
  }

  func read(account: Int = 0) throws -> Read { try JSONDecoder().decode(Read.self, from: browser("read", [:], account: account)) }

  // A browser's read of the account, again at each poll within `timeout`, until it holds what the case waits for.
  func wait(_ what: String, account: Int = 0, timeout: TimeInterval = 90, file: StaticString = #filePath, line: UInt = #line,
            until holds: @escaping (Read) -> Bool) {
    let reached = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in (try? read(account: account)).map(holds) ?? false }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [reached], timeout: timeout), .completed, what, file: file, line: line)
  }

  // Coach's two conversations about *Learn to sail* seeded for the account as the Coach suite's are, or, read back, whether
  // a second browser reads their proposal applied.
  func coach(readBack: Bool = false, account: Int = 0) throws -> Bool {
    struct Ran: Decodable { let ok: Bool }
    return try JSONDecoder().decode(Ran.self, from: Self.call(control, "POST", "case/\(name)/coach", ["account": account, "readBack": readBack])).ok
  }

  // A path of the web app opened in a real browser signed out: which of `words` its page shows.
  func page(_ path: String, words: [String]) throws -> Page {
    try JSONDecoder().decode(Page.self, from: Self.call(control, "POST", "case/\(name)/page", ["path": path, "words": words]))
  }

  // The phone's connection taken away: every request to the origin unanswered, every socket ended; and given back.
  func away() throws { _ = try Self.call(control, "POST", "fault/away") }

  func back() throws { _ = try Self.call(control, "POST", "fault/back") }

  // The next `times` requests to the route answered 500.
  func fail(_ route: String, times: Int = 1) throws { _ = try Self.call(control, "POST", "fault/fail", ["route": route, "times": times]) }

  // One product's service taken away from the phone alone (`stopped`), made to find the phone too old (`outdated`), or given
  // back (`running`): every socket ends, and the phone comes back to each service as it then stands.
  func service(_ product: String, _ state: String) throws {
    _ = try Self.call(control, "POST", "fault/service", ["product": product, "state": state])
  }

  // A finished workout an agent of the account's writes, over the time named.
  func train(from started: Date, to finished: Date, account: Int = 0) throws {
    let times = ["startedAt": Int(started.timeIntervalSince1970 * 1000), "finishedAt": Int(finished.timeIntervalSince1970 * 1000)]
    _ = try Self.call(control, "POST", "case/\(name)/train", ["account": account].merging(times) { $1 })
  }

  // What a product's service holds for the account, a record a line, as a pull carries it.
  func held(by product: String, account: Int = 0) throws -> String {
    struct Held: Decodable { let records: [String] }
    let answer = try Self.call(control, "POST", "case/\(name)/held", ["account": account, "product": product])
    return try JSONDecoder().decode(Held.self, from: answer).records.joined(separator: "\n")
  }

  // The fixture code, made the account's sign-in code once the backend has mailed it one of its own, which no test reads.
  func code(account: Int = 0) throws -> String {
    struct Given: Decodable { let code: String }
    return try JSONDecoder().decode(Given.self, from: Self.call(control, "POST", "case/\(name)/code", ["account": account])).code
  }

  // The case ended at the stack, which writes its evidence once the phone's events and reports have stopped arriving, and
  // the `events` and the `reports` asked for have come: no event or report carries the names the case wrote, `words`, an id
  // its browsers planted, an account's email or the stack's host, and every event named in `events` arrived.
  @discardableResult func end(words: [String], events expected: [String], reports: Int = 0, file: StaticString = #filePath,
                              line: UInt = #line) throws -> Ended {
    let ended = try JSONDecoder().decode(Ended.self, from: Self.call(control, "POST", "case/\(name)/end", ["words": words, "events": expected, "reports": reports]))
    XCTAssertEqual(ended.leaks, Ended.Leaks(events: 0, reports: 0), "no event or report carries a word, an id, an email or an address",
                   file: file, line: line)
    XCTAssertEqual(expected.filter { !ended.events.contains($0) }, [], "every event the case's steps emit arrived", file: file, line: line)
    return ended
  }

  // One browser command run to its end: its answer, once the server has taken every write it made.
  func browser(_ command: String, _ arguments: [String: Any], account: Int) throws -> Data {
    struct Closed: Decodable { let unsent: Int? }
    let answer = try Self.call(control, "POST", "case/\(name)/browser", ["account": account, "command": command, "arguments": arguments])
    let unsent = try JSONDecoder().decode(Closed.self, from: answer).unsent ?? -1
    guard unsent == 0 else { throw Unsent(command: command, count: unsent) }
    return answer
  }

  // One call, answered within the bound of the slowest, a script the stack runs for 150 s at most.
  static func call(_ control: URL, _ method: String, _ path: String, _ body: [String: Any]? = nil) throws -> Data {
    var request = URLRequest(url: control.appending(path: path), timeoutInterval: 170)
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
    guard done.wait(timeout: .now() + 180) == .success, answer.status == 200, let data = answer.data else {
      struct Refusal: Decodable { let error: String }
      throw Unanswered(path: path, status: answer.status, cause: answer.data.flatMap { try? JSONDecoder().decode(Refusal.self, from: $0).error } ?? "")
    }
    return data
  }
}
