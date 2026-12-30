import XCTest

@MainActor final class GymIntegrationFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }
  var server: String? { ProcessInfo.processInfo.environment["WM_GYM_E2E_SERVER"] }
  // The accounts tools/gym-e2e/drive_stack.py minted, one a case, each with the file its launch signs in from (`session`) and the key
  // the case reads the server with (`key`).
  var identities: [String: [String: String]] {
    guard let file = ProcessInfo.processInfo.environment["WM_GYM_E2E_IDENTITIES"],
          let data = try? Data(contentsOf: URL(fileURLWithPath: file)),
          let values = try? JSONSerialization.jsonObject(with: data) as? [String: [String: String]] else { return [:] }
    return values
  }
  func launch(as account: String = "signed", anonymous: Bool = false, appearance: String? = nil, conflict: Bool = false) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", anonymous ? "gym-e2e-anonymous" : "gym-e2e"]
    if conflict, server == nil { app.launchArguments[1] = "gym-e2e-conflict" }
    if let appearance { app.launchArguments += ["-onboarding-appearance", appearance] }
    if let server {
      app.launchArguments += ["-server", server, "-telemetry"]
      if let dsn = ProcessInfo.processInfo.environment["WM_GYM_E2E_SENTRY"] { app.launchArguments += ["-sentry-dsn", dsn] }
      if !anonymous { app.launchArguments += ["-code-file", identities[account]!["session"]!] }
    } else { app.launchArguments += ["-model-server", "-server", "http://127.0.0.1:1"] }
    app.launch()
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 20)); app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForExistence(timeout: 20))
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: app.buttons["new-routine"])
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 20), .completed)
    return app
  }
  func replace(_ field: XCUIElement, _ text: String) {
    XCTAssertTrue(field.waitForExistence(timeout: 5)); field.tap()
    if let value = field.value as? String, !["Routine name", "open", "max", "last time"].contains(value) {
      field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: value.count))
    }
    field.typeText(text)
  }

  // What the server holds for an account, read as an agent of its reads it: the answer of one of gym's tools.
  func read(_ tool: String, _ arguments: [String: String] = [:], as identity: [String: String]) async throws -> [String: Any] {
    var request = URLRequest(url: try XCTUnwrap(URL(string: try XCTUnwrap(server) + "/mcp")), timeoutInterval: 5)
    request.httpMethod = "POST"
    request.setValue("Bearer " + (try XCTUnwrap(identity["key"])), forHTTPHeaderField: "Authorization")
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.setValue("2025-06-18", forHTTPHeaderField: "MCP-Protocol-Version")
    request.httpBody = try JSONSerialization.data(withJSONObject: ["jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                                                   "params": ["name": tool, "arguments": arguments]])
    let (data, _) = try await URLSession.shared.data(for: request)
    let answer = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    return try XCTUnwrap((answer["result"] as? [String: Any])?["structuredContent"] as? [String: Any], "\(tool) was refused")
  }

  func testFiniteLoadsKeepTheirValueOnThePadAndSyncBeyondTheOldLimitIncludingZero() async throws {
    let told = try stackVariables("WM_GYM_E2E_SERVER", "WM_GYM_LOAD_CASES", from: "tools/gym-e2e/drive_stack.py")
    let data = try Data(contentsOf: URL(fileURLWithPath: told[1]))
    let cases = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [[String: Any]])
    let identity = try XCTUnwrap(identities["loads"])
    func shown(_ field: XCUIElement) throws -> Double {
      let value = try XCTUnwrap(field.value as? String)
      return try XCTUnwrap(Double(value.replacingOccurrences(of: ",", with: ".").replacingOccurrences(of: "−", with: "-")))
    }
    for item in cases {
      let load = try XCTUnwrap(item["weightKg"] as? Double), routine = try XCTUnwrap(item["routineId"] as? String)
      let before = try await read("gym_list_sessions", as: identity)["sessions"] as? [[String: Any]] ?? []
      let earlier = Set(before.compactMap { $0["id"] as? String })
      let app = launch(as: "loads")
      let row = app.buttons["routine-" + routine]
      XCTAssertTrue(row.waitForExistence(timeout: 15)); row.tap()
      XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 5)); app.buttons["routine-start"].tap()
      let field = app.textFields["workout-load"]
      XCTAssertTrue(field.waitForExistence(timeout: 10)); XCTAssertEqual(try shown(field), load)
      XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5)); app.buttons["workout-log"].tap()
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).first.waitForExistence(timeout: 5))
      app.buttons["workout-finish"].tap()
      XCTAssertTrue(app.buttons["workout-done"].waitForExistence(timeout: 15)); app.buttons["workout-done"].tap()
      var confirmed = false
      for _ in 0..<80 {
        let sessions = try await read("gym_list_sessions", as: identity)["sessions"] as? [[String: Any]] ?? []
        for session in sessions where session["finishedAt"] is NSNumber && !earlier.contains(session["id"] as? String ?? "") {
          let detail = try await read("gym_get_session", ["sessionId": try XCTUnwrap(session["id"] as? String)], as: identity)
          let sets = detail["sets"] as? [[String: Any]] ?? []
          confirmed = sets.count == 1 && sets.first?["weightKg"] as? Double == load
          if confirmed { break }
        }
        if confirmed { break }
        try await Task.sleep(for: .milliseconds(250))
      }
      XCTAssertTrue(confirmed, "The load the phone trained must reach the server exactly")
      app.terminate()
    }
  }
  // A connected tool's proposal, made over MCP as the signed account, waits at the head of Routines; its row opens the
  // sheet, the toolbar's Apply lands once the log answers, and the server's routine carries the change.
  func testAConnectedToolsProposalAppliesFromItsRoutinesRow() async throws {
    let told = try stackVariables("WM_GYM_E2E_SERVER", "WM_GYM_E2E_PROPOSAL", from: "tools/gym-e2e/drive_stack.py")
    let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: told[1]))) as? [String: Any])
    let routine = try XCTUnwrap(fixture["routineId"] as? String), load = try XCTUnwrap(fixture["proposedWeightKg"] as? Double)
    let identity = try XCTUnwrap(identities["proposal"])
    let app = launch(as: "proposal")
    let row = app.buttons["routine-proposal"]
    XCTAssertTrue(row.waitForExistence(timeout: 30))
    XCTAssertTrue(row.label.contains("From "), row.label)
    row.tap()
    let apply = app.buttons["coach-apply-proposal"]
    XCTAssertTrue(apply.waitForExistence(timeout: 10)); apply.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Applied", timeout: 30))
    let routines = try await read("gym_list_routines", as: identity)["routines"] as? [[String: Any]] ?? []
    let entries = try XCTUnwrap(routines.first { $0["id"] as? String == routine }?["entries"] as? [[String: Any]])
    let sets = try XCTUnwrap(entries.first?["sets"] as? [[String: Any]])
    XCTAssertEqual(sets.compactMap { $0["weightKg"] as? Double }, Array(repeating: load, count: sets.count))
    app.terminate()
  }
  // A connected tool's removal, made over MCP, asks on its sheet in the name the tool's credential carries (02L.11P);
  // Cancel leaves it waiting, Remove routine removes the routine on the server, and its past workout stays in the log.
  func testAConnectedToolsRemovalAsksThenRemovesItsRoutine() async throws {
    let told = try stackVariables("WM_GYM_E2E_SERVER", "WM_GYM_E2E_REMOVAL", from: "tools/gym-e2e/drive_stack.py")
    let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: told[1]))) as? [String: String])
    let name = try XCTUnwrap(fixture["routineName"])
    let workout = try XCTUnwrap(fixture["sessionId"]), agent = try XCTUnwrap(fixture["agent"])
    let identity = try XCTUnwrap(identities["removal"])
    let app = launch(as: "removal")
    let rows = app.buttons.matching(identifier: "routine-proposal")
    XCTAssertTrue(rows.first.waitForExistence(timeout: 30))
    XCTAssertEqual(rows.count, 1)
    XCTAssertTrue(rows.first.label.hasPrefix("\(name) · a removal, From \(agent)"), rows.first.label)
    rows.first.tap()
    let remove = app.buttons["coach-apply-proposal"], confirm = app.buttons["Remove routine"]
    XCTAssertTrue(remove.waitForExistence(timeout: 10)); remove.tap()
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["\(agent) suggested this. Your past \(name) workouts stay in the log."].exists)
    app.cancelConfirmation()
    XCTAssertTrue(confirm.waitForNonExistence(timeout: 5) && remove.waitForExistence(timeout: 5))
    remove.tap()
    XCTAssertTrue(confirm.waitForExistence(timeout: 5)); confirm.tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-proposal-header"].waitForValue("Removed", timeout: 30))
    let routines = try await read("gym_list_routines", as: identity)["routines"] as? [[String: Any]]
    XCTAssertEqual(routines?.count, 0)
    let sessions = try await read("gym_list_sessions", as: identity)["sessions"] as? [[String: Any]] ?? []
    XCTAssertEqual(sessions.compactMap { $0["id"] as? String }, [workout])
    app.terminate()
  }
  func pickBench(_ app: XCUIApplication, routineEditor: Bool = false) {
    let search = app.searchFields.firstMatch
    XCTAssertTrue(search.waitForExistence(timeout: 5)); search.tap(); search.typeText("Bench")
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForExistence(timeout: 5)); app.buttons["gym-movement-bench-press"].tap()
    if routineEditor {
      let commit = app.buttons["gym-movement-editor-commit"]
      XCTAssertTrue(commit.waitForHittable(timeout: 5))
      XCTAssertTrue(app.tap({ commit.tap() }, until: { commit.waitForNonExistence(timeout: 5) }), "The movement editor must close")
    }
  }
  func back(_ app: XCUIApplication) { app.navigationBars.buttons.element(boundBy: 0).tap() }
  // Logs `count` sets on the rack, after `logged` the caller put there, fixes the first set and finishes.
  func logAndFinish(_ app: XCUIApplication, close: Bool = true, count: Int = 4, logged: Int = 0, keep: Bool = false) {
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
    for _ in 0..<count { app.buttons["workout-log"].tap() }
    let set = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).first
    XCTAssertTrue(set.waitForExistence(timeout: 5)); set.tap()
    app.typeLoad("62.5", into: "workout-fix-load")
    app.buttons["workout-fix-save"].tap()
    XCTAssertTrue(app.buttons["workout-finish"].waitForExistence(timeout: 5)); app.buttons["workout-finish"].tap()
    XCTAssertTrue(app.staticTexts[count + logged < 4 ? "Ended early." : "Well done."].waitForExistence(timeout: 20))
    XCTAssertTrue(app.buttons["workout-share-coach"].exists)
    XCTAssertTrue(app.buttons["workout-done"].exists)
    if keep { XCTAssertEqual(app.buttons["workout-keep"].label, "Only on this phone · Keep it") }
    if !close { return }
    app.buttons["workout-done"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 10))
  }
  func testRoutineWorkoutReceiptLogRecordWeightNoteAndEdit() throws {
    let app = launch()
    app.buttons["new-routine"].tap()

    // Add Movement over the name being typed: neither Cancel nor a movement chosen brings the name's keyboard back over the plan.
    let name = app.textFields["routine-name"], addMovement = app.buttons["add-movement"], keyboard = app.keyboards.firstMatch
    replace(name, "Integration")
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5)); addMovement.tap()
    let cancel = app.navigationBars["Add movement"].buttons["Cancel"]
    XCTAssertTrue(cancel.waitForHittable(timeout: 5)); cancel.tap()
    XCTAssertTrue(addMovement.waitForHittable(timeout: 5))
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "Cancel leaves the keyboard away")

    name.tap(); name.typeText(" A")
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5)); addMovement.tap()
    pickBench(app, routineEditor: true)
    XCTAssertFalse(keyboard.waitForExistence(timeout: 2), "A movement chosen leaves the keyboard away")
    XCTAssertEqual(name.value as? String, "Integration A")

    app.buttons["builder-movement-bench-press"].tap()
    XCTAssertTrue(app.navigationBars["Edit movement"].waitForExistence(timeout: 5))
    app.plan(sets: 4, reps: 8, load: "60")
    XCTAssertTrue(app.staticTexts["Sets: 4"].exists && app.staticTexts["Reps: 8"].exists)
    XCTAssertEqual(app.textFields["gym-target-load"].value as? String, "60")
    app.buttons["gym-movement-editor-commit"].tap(); app.buttons["save-routine"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["routine-detail"].waitForExistence(timeout: 5))
    // Start spans the summary sheet's reach band, never a content-sized capsule.
    let start = app.buttons["routine-start"]
    XCTAssertGreaterThanOrEqual(start.frame.width, app.windows.firstMatch.frame.width * 0.85)
    start.tap()
    hideAndReturn(app)
    let rackWeight = app.textFields["workout-load"].label
    let rackSet = app.descendants(matching: .any)["workout-current-set"].label
    app.buttons["workout-assembly"].tap()
    XCTAssertTrue(app.buttons["workout-assembly-add"].waitForExistence(timeout: 5)); app.buttons["workout-assembly-add"].tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 5))
    app.navigationBars.buttons["Cancel"].tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5))
    XCTAssertEqual(app.textFields["workout-load"].label, rackWeight)
    XCTAssertEqual(app.descendants(matching: .any)["workout-current-set"].label, rackSet)
    XCTAssertFalse(app.buttons["workout-assembly-add"].exists)
    // The first set's load is typed through the rack's field and landed by the keyboard row's ✓, so a typed load's open and
    // land report on the real server, and the set Log set logs after it carries the landed load to the server.
    app.typeLoad("65")
    app.buttons["workout-load-done"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.textFields["workout-load"].waitForLabel("Weight, 65 kg total"))
    XCTAssertFalse(app.loggedSet(1).exists, "The ✓ logs nothing")
    app.buttons["workout-log"].tap()
    XCTAssertTrue(app.loggedSet(1).waitForLabel("Set 1, logged, 65 kilograms, 8 reps"))
    if server != nil { waitForOpenWorkoutSet(weightKg: 65, kind: "signed") }

    // A note written on that set while the workout runs stands on its row, and the server holds it on that set.
    app.loggedSet(1).tap()
    let setNote = app.descendants(matching: .any)["workout-fix-note"]
    XCTAssertTrue(setNote.waitForExistence(timeout: 5)); setNote.tap(); setNote.typeText("Smooth last rep")
    XCTAssertTrue(setNote.waitForValue("Smooth last rep"))
    app.buttons["workout-fix-save"].tap()
    XCTAssertTrue(app.loggedSet(1).waitForLabel("Set 1, logged, 65 kilograms, 8 reps, Smooth last rep"))
    if server != nil { waitForOpenWorkoutSet(weightKg: 65, note: "Smooth last rep", kind: "signed") }

    logAndFinish(app, count: 3, logged: 1)
    app.buttons["gym-session-movement"].firstMatch.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-movement-record"].waitForExistence(timeout: 5))
    back(app); back(app)
    let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).first
    XCTAssertTrue(session.waitForExistence(timeout: 10)); session.tap()
    let first = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-finished-set-")).first
    XCTAssertTrue(first.waitForExistence(timeout: 10)); first.tap()
    XCTAssertTrue(app.buttons["gym-fix-save"].waitForExistence(timeout: 5))
    app.typeLoad("70", into: "gym-fix-load"); app.buttons["gym-fix-save"].tap()
    XCTAssertTrue(first.waitForLabel("1 · 70 × 8, +10 over plan, Smooth last rep"), first.label)
    back(app)
    XCTAssertTrue(session.waitForExistence(timeout: 10))
    app.buttons["gym-weigh-in"].tap()
    let weight = app.textFields["gym-weigh-in-weight"]
    replace(weight, "82.4")
    let date = app.buttons["gym-weigh-in-date"], originalDate = app.buttons["gym-weigh-in-date"].value as? String
    date.tap()
    let calendar = app.descendants(matching: .any)["gym-weigh-in-calendar"]
    XCTAssertTrue(calendar.waitForExistence(timeout: 5))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.frame.contains(calendar.frame), "The calendar is cut at \(calendar.frame)")
    XCTAssertGreaterThan(calendar.frame.height, 250)
    // The system can draw a sheet smaller than the screen, so the calendar fills its sheet, not the screen.
    XCTAssertGreaterThan(calendar.frame.width, app.navigationBars["Date"].frame.width * 0.8)
    app.buttons["gym-weigh-in-date-back"].tap()
    XCTAssertTrue(weight.waitForExistence(timeout: 5))
    XCTAssertEqual(weight.value as? String, "82.4")
    XCTAssertEqual(date.value as? String, originalDate)
    app.buttons["gym-weigh-in-save"].tap()
    app.tabBars.buttons["Routines"].tap()
    if !app.buttons["edit-routine"].exists {
      let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "routine-", "Integration A")).first
      XCTAssertTrue(routine.waitForExistence(timeout: 5)); routine.tap()
    }
    XCTAssertTrue(app.buttons["edit-routine"].waitForExistence(timeout: 5)); app.buttons["edit-routine"].tap(); replace(app.textFields["routine-name"], "Integration B"); app.buttons["save-routine"].tap(); app.buttons["routine-close"].tap()
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.buttons["coach-notes"].waitForHittable()); app.buttons["coach-notes"].tap()
    app.buttons["coach-add-note"].tap(); replace(app.textFields["coach-note-text"], "Training focus\nKeep the bench controlled.")
    app.buttons["coach-note-save"].tap()
    XCTAssertTrue(app.staticTexts["Training focus"].waitForExistence(timeout: 5)); XCTAssertTrue(app.staticTexts["Keep the bench controlled."].exists)
    back(app)
    if server != nil {
      let question = app.descendants(matching: .any)["coach-question"]
      XCTAssertTrue(question.waitForExistence(timeout: 10)); question.tap(); question.typeText("How is my training?")
      app.buttons["coach-send"].tap()
      XCTAssertTrue(app.staticTexts["This Windmill does not have Coach. You can still read your log."].waitForExistence(timeout: 10))
      XCTAssertFalse(question.exists)
      verifyServer("signed", edited: true)
    }
    discardAskingFirst(app)
  }
  // A past workout's discard asks first: Cancel leaves it in the log, and only the question's Discard takes it out.
  func discardAskingFirst(_ app: XCUIApplication) {
    app.tabBars.buttons["The log"].tap()
    let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).first
    XCTAssertTrue(session.waitForExistence(timeout: 10)); session.tap()
    let detail = app.descendants(matching: .any)["gym-session-detail"], question = app.alerts["Discard this workout?"]
    for answer in ["Cancel", "Discard"] {
      XCTAssertTrue(app.buttons["gym-session-more"].waitForExistence(timeout: 5)); app.buttons["gym-session-more"].tap()
      XCTAssertTrue(app.buttons["gym-session-discard"].waitForExistence(timeout: 5)); app.buttons["gym-session-discard"].tap()
      XCTAssertTrue(question.waitForExistence(timeout: 5))
      XCTAssertTrue(question.staticTexts["This deletes the workout and its 4 sets. You can’t undo this."].exists)
      question.buttons[answer].tap()
      XCTAssertTrue(question.waitForNonExistence(timeout: 5))
      if answer == "Cancel" { XCTAssertTrue(detail.exists) }
    }
    XCTAssertTrue(detail.waitForNonExistence(timeout: 10))
    XCTAssertTrue(session.waitForNonExistence(timeout: 10))
  }
  // iOS 26 keeps a hidden workout in the tab bar's accessory, which goes where the tab bar goes: a routine's summary over
  // the room draws neither, and back at the root one tap brings the logger back.
  func hideAndReturn(_ app: XCUIApplication) {
    app.chooseFromWorkoutTitle("Hide Workout")
    let accessory = app.buttons["gym-hidden-workout"]
    XCTAssertTrue(accessory.waitForExistence(timeout: 5))
    XCTAssertEqual(accessory.label, "Integration A, in progress")
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Integration A,")).first
    XCTAssertTrue(routine.waitForExistence(timeout: 5)); routine.tap()
    let close = app.buttons["routine-close"]
    XCTAssertTrue(close.waitForExistence(timeout: 5))
    XCTAssertFalse(accessory.isHittable)
    // The tab bar rebuilds its accessory as the summary leaves, so the accessory is asked once the summary has gone.
    close.tap()
    XCTAssertTrue(close.waitForNonExistence(timeout: 5))
    XCTAssertTrue(accessory.waitForHittable(timeout: 5)); accessory.tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5))
  }
  func testAnonymousWorkoutAdoptedAtSignIn() throws {
    let app = launch(anonymous: true)
    XCTAssertTrue(app.buttons["new-routine"].waitForExistence(timeout: 15)); app.buttons["new-routine"].tap()
    replace(app.textFields["routine-name"], "Training day\n")
    app.buttons["add-movement"].tap(); pickBench(app, routineEditor: true)
    app.buttons["save-routine"].tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 5)); app.buttons["routine-start"].tap()
    logAndFinish(app, keep: true); back(app)
    app.openYou()
    if let link = identities["adopt"]?["link"] {
      app.buttons["email-sign-in"].tap(); replace(app.textFields["email-address"], "gym-mail-failure@example.com")
      XCTAssertTrue(app.textFields["email-address"].waitForValue("gym-mail-failure@example.com")); app.buttons["Send code"].tap()
      XCTAssertTrue(app.staticTexts["Can't reach windmill.works. Nothing you've written is lost."].waitForExistence(timeout: 10))
      app.terminate(); app.launchArguments += ["-restore-board", "-sign-in-link-fixture"]; app.launch()
      app.launchArguments.removeAll { $0 == "-restore-board" || $0 == "-sign-in-link-fixture" }
      XCTAssertTrue(app.buttons["link-sign-in"].waitForExistence(timeout: 10)); app.buttons["link-sign-in"].tap()
      replace(app.textFields["sign-in-link"], link); app.buttons["sign-in-link-submit"].tap()
    } else {
      app.buttons["email-sign-in"].tap(); replace(app.textFields["email-address"], "gym-adopt@example.com")
      XCTAssertTrue(app.textFields["email-address"].waitForValue("gym-adopt@example.com")); app.buttons["Send code"].tap()
      replace(app.textFields["email-code"], "482913")
    }
    if app.alerts.buttons["Add"].waitForExistence(timeout: 5) { app.alerts.buttons["Add"].tap() }
    XCTAssertTrue(app.buttons["room-menu"].waitForExistence(timeout: 15))
    if server != nil { verifyServer("adopt", edited: false) }
  }
  func testFinishedAndOpenAnonymousWorkoutsStaySeparateFromAccountsOpenWorkout() throws {
    let app = launch(anonymous: true, appearance: "light", conflict: true)
    let identity = try server == nil
      ? XCTUnwrap(conflictModelSnapshot(app, expectedSessions: 1)["identity"] as? [String: String])
      : XCTUnwrap(identities["conflict"])
    let accountWorkout = try XCTUnwrap(identity["openSession"])
    XCTAssertTrue(app.buttons["new-routine"].waitForExistence(timeout: 15)); app.buttons["new-routine"].tap()
    replace(app.textFields["routine-name"], "Training day\n")
    app.buttons["add-movement"].tap(); pickBench(app, routineEditor: true)
    app.buttons["save-routine"].tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 5)); app.buttons["routine-start"].tap()
    logAndFinish(app, count: 2); back(app)
    app.tabBars.buttons["Routines"].tap()
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Training day,")).first
    XCTAssertTrue(routine.waitForExistence(timeout: 5)); routine.tap()
    let start = app.buttons["routine-start"]
    XCTAssertTrue(start.waitForExistence(timeout: 5)); XCTAssertTrue(start.wait(for: \.isEnabled, toEqual: true, timeout: 10)); start.tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5))
    let currentSet = app.descendants(matching: .any)["workout-current-set"]
    let loggedSets = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-"))
    app.buttons["workout-log"].tap()
    XCTAssertTrue(currentSet.waitForLabel("Set 2, current, open target"))
    XCTAssertEqual(loggedSets.count, 1)
    app.buttons["workout-log"].tap()
    XCTAssertTrue(currentSet.waitForLabel("Set 3, current, open target"))
    XCTAssertEqual(loggedSets.count, 2)
    app.chooseFromWorkoutTitle("Hide Workout")
    app.openYou()
    if server != nil {
      let link = try XCTUnwrap(identity["link"])
      app.terminate(); app.launchArguments += ["-restore-board", "-sign-in-link-fixture"]; app.launch()
      app.launchArguments.removeAll { $0 == "-restore-board" || $0 == "-sign-in-link-fixture" }
      XCTAssertTrue(app.buttons["link-sign-in"].waitForExistence(timeout: 10)); app.buttons["link-sign-in"].tap()
      replace(app.textFields["sign-in-link"], link); app.buttons["sign-in-link-submit"].tap()
    } else {
      let address = try XCTUnwrap(identity["email"])
      app.buttons["email-sign-in"].tap(); replace(app.textFields["email-address"], address)
      XCTAssertTrue(app.textFields["email-address"].waitForValue(address)); app.buttons["Send code"].tap(); replace(app.textFields["email-code"], "482913")
    }
    XCTAssertTrue(app.alerts.buttons["Add"].waitForExistence(timeout: 15)); app.alerts.buttons["Add"].tap()
    let rows = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "recovery-row-"))
    openLog(app)
    let row = rows.first
    XCTAssertTrue(row.waitForExistence(timeout: 20))
    let recoveredID = String(row.identifier.dropFirst("recovery-row-".count))
    XCTAssertFalse(recoveredID.isEmpty); XCTAssertNotEqual(recoveredID, accountWorkout)
    XCTAssertTrue(row.label.hasSuffix("Your account has an open workout — keep this one as finished."), row.label)
    let keep = app.buttons["recovery-primary"]
    row.tap(); XCTAssertTrue(keep.waitForExistence(timeout: 10)); XCTAssertEqual(keep.label, "Keep as finished")
    let finishedSets = verifyConflictServer(app, identity: identity, stage: "before-keep")
    XCTAssertEqual(finishedSets.count, 2)
    app.terminate()
    if let appearance = app.launchArguments.firstIndex(of: "-onboarding-appearance") { app.launchArguments[appearance + 1] = "dark" }
    app.launchArguments += ["-restore-board"]; app.launch()
    openLog(app)
    let restoredRow = app.buttons["recovery-row-" + recoveredID]
    XCTAssertTrue(restoredRow.waitForExistence(timeout: 20)); restoredRow.tap()
    XCTAssertTrue(keep.waitForExistence(timeout: 10)); XCTAssertEqual(keep.label, "Keep as finished")
    XCTAssertEqual(verifyConflictServer(app, identity: identity, stage: "restored-before-keep"), finishedSets)
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in keep.isEnabled && keep.isHittable }, object: keep)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 20), .completed); keep.tap()
    XCTAssertTrue(keep.waitForNonExistence(timeout: 10), "A queued Keep leaves the band")
    let adding = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@ AND label ENDSWITH %@", "Adding ", " to your log.")).first
    XCTAssertTrue(adding.waitForNonExistence(timeout: 30), "Inspect says the workout is on its way only until the log confirms it")
    back(app)
    XCTAssertTrue(restoredRow.waitForNonExistence(timeout: 30), "A kept workout's row leaves once the log confirms it")
    let allAnonymousSets = verifyConflictServer(app, identity: identity, stage: "after-keep", recoveryID: recoveredID)
    XCTAssertEqual(allAnonymousSets.count, 4); XCTAssertTrue(allAnonymousSets.isSuperset(of: finishedSets))
    app.terminate(); app.launch()
    openLog(app)
    XCTAssertTrue(app.descendants(matching: .any)["gym-log"].waitForExistence(timeout: 20))
    XCTAssertEqual(rows.count, 0)
    XCTAssertEqual(verifyConflictServer(app, identity: identity, stage: "relaunch-after-keep", recoveryID: recoveredID), allAnonymousSets)
  }

  // Signed in, a workout the account has not taken waits under On this phone at the head of The log; the account's own
  // open workout, when it comes to the front, is hidden first.
  func openLog(_ app: XCUIApplication) {
    let log = app.tabBars.buttons["The log"], rack = app.buttons["workout-log"]
    let either = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in rack.exists || log.isHittable }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [either], timeout: 30), .completed)
    if rack.exists { app.chooseFromWorkoutTitle("Hide Workout") }
    XCTAssertTrue(log.wait(for: \.isHittable, toEqual: true, timeout: 30)); log.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-log"].waitForExistence(timeout: 20))
  }

  func conflictModelSnapshot(_ app: XCUIApplication, expectedSessions: Int) throws -> [String: Any] {
    let status = app.descendants(matching: .any)["gym-conflict-server"]
    XCTAssertTrue(status.waitForExistence(timeout: 20))
    var snapshot: [String: Any]?
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
      guard let value = status.value as? String,
            let decoded = try? JSONSerialization.jsonObject(with: Data(value.utf8)) as? [String: Any] else { return false }
      snapshot = decoded
      return decoded["error"] != nil || (decoded["ready"] as? Bool == true && (decoded["sessions"] as? [[String: Any]])?.count == expectedSessions)
    }, object: status)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 20), .completed)
    let confirmed = try XCTUnwrap(snapshot)
    XCTAssertNil(confirmed["error"], String(describing: confirmed["error"]))
    return confirmed
  }

  func verifyConflictServer(_ app: XCUIApplication, identity: [String: String], stage: String, recoveryID: String? = nil) -> Set<String> {
    if server == nil {
      if app.buttons["workout-log"].exists {
        app.chooseFromWorkoutTitle("Hide Workout")
        XCTAssertTrue(app.buttons["room-menu"].waitForExistence(timeout: 5))
      }
      do {
        let snapshot = try conflictModelSnapshot(app, expectedSessions: recoveryID == nil ? 2 : 3)
        return try assertConflictSessions(XCTUnwrap(snapshot["sessions"] as? [[String: Any]]),
          identity: identity, stage: stage, recoveryID: recoveryID)
      } catch { XCTFail("Conflicting adoption model verification failed: \(error)"); return [] }
    }
    let confirmed = expectation(description: "Anonymous workouts retained separately and exactly once")
    var setIDs = Set<String>()
    Task {
      do { setIDs = try await verifyConflictServerAsync(identity: identity, stage: stage, recoveryID: recoveryID) }
      catch { XCTFail("Conflicting adoption verification failed: \(error)") }
      confirmed.fulfill()
    }
    wait(for: [confirmed], timeout: 30)
    return setIDs
  }
  func verifyConflictServerAsync(identity: [String: String], stage: String, recoveryID: String?) async throws -> Set<String> {
    let accountWorkout = try XCTUnwrap(identity["openSession"])
    let expectedSessions = recoveryID == nil ? 2 : 3
    for _ in 0..<100 {
      let sessions = try await read("gym_list_sessions", as: identity)["sessions"] as? [[String: Any]] ?? []
      guard sessions.count == expectedSessions else { try await Task.sleep(for: .milliseconds(200)); continue }
      var details: [[String: Any]] = []
      for listed in sessions {
        let id = try XCTUnwrap(listed["id"] as? String), detail = try await read("gym_get_session", ["sessionId": id], as: identity)
        XCTAssertEqual((detail["session"] as? [String: Any])?["id"] as? String, id)
        details.append(detail)
      }
      XCTAssertEqual(sessions.filter { $0["finishedAt"] == nil }.compactMap { $0["id"] as? String }, [accountWorkout])
      if let recoveryID { XCTAssertTrue(sessions.contains { $0["id"] as? String == recoveryID }) }
      return try assertConflictSessions(details, identity: identity, stage: stage, recoveryID: recoveryID)
    }
    XCTFail("The expected anonymous sessions did not reach the backend within 20 seconds.")
    return []
  }

  func assertConflictSessions(_ details: [[String: Any]], identity: [String: String], stage: String, recoveryID: String?) throws -> Set<String> {
    let accountWorkout = try XCTUnwrap(identity["openSession"]), accountSet = try XCTUnwrap(identity["openSet"])
    let startedAt = try XCTUnwrap(identity["openStartedAt"].flatMap(Int64.init)), completedAt = try XCTUnwrap(identity["openCompletedAt"].flatMap(Int64.init))
    var sessions: [[String: Any]] = [], anonymousSets: [[String: Any]] = []
    for detail in details {
      let session = try XCTUnwrap(detail["session"] as? [String: Any]), sets = try XCTUnwrap(detail["sets"] as? [[String: Any]])
      let id = try XCTUnwrap(session["id"] as? String)
      sessions.append(session)
      if id == accountWorkout {
        XCTAssertNil(session["finishedAt"]); XCTAssertEqual(sets.count, 1)
        XCTAssertEqual(session["startedAt"] as? Int64, startedAt); XCTAssertEqual(sets.first?["completedAt"] as? Int64, completedAt)
        XCTAssertNil(sets.first?["kind"]); XCTAssertEqual(sets.first?["note"] as? String, "")
        XCTAssertEqual(sets.first?["id"] as? String, accountSet)
        XCTAssertEqual(sets.first?["exerciseId"] as? String, "barbell-row")
        XCTAssertEqual(sets.first?["weightKg"] as? Double, 35); XCTAssertEqual(sets.first?["reps"] as? Int, 11)
      } else {
        XCTAssertNotNil(session["finishedAt"]); XCTAssertEqual(sets.count, 2)
        XCTAssertTrue(sets.allSatisfy { $0["exerciseId"] as? String == "bench-press" })
        if id == recoveryID {
          XCTAssertEqual(session["finishedAt"] as? Int64, sets.compactMap { $0["completedAt"] as? Int64 }.max())
        } else { XCTAssertTrue(sets.contains { $0["weightKg"] as? Double == 62.5 }) }
        anonymousSets += sets
      }
    }
    let ids = Set(anonymousSets.compactMap { $0["id"] as? String })
    XCTAssertEqual(ids.count, anonymousSets.count); XCTAssertFalse(ids.contains(accountSet))
    XCTAssertEqual(sessions.filter { $0["finishedAt"] == nil }.compactMap { $0["id"] as? String }, [accountWorkout])
    if let recoveryID { XCTAssertTrue(sessions.contains { $0["id"] as? String == recoveryID }) }
    let data = try JSONSerialization.data(withJSONObject: ["stage": stage, "sessions": details], options: [.prettyPrinted, .sortedKeys])
    let evidence = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
    evidence.name = (server == nil ? "conflict-model-" : "conflict-server-") + stage; evidence.lifetime = .keepAlways; add(evidence)
    return ids
  }

  // Coach over a signed-out workout leads out of it: Build my own leaves Coach, hides the workout and opens a new
  // routine in Routines, and the hidden workout comes back as it was.
  func testCoachOverTheWorkoutOpensItsDoorsBehindIt() {
    let app = XCUIApplication()
    app.launchArguments = ["-scenario", "gym-coach-doors-" + UUID().uuidString, "-model-server", "-server", "http://127.0.0.1:1"]
    app.launch()
    XCTAssertTrue(app.buttons["open-gym"].waitForExistence(timeout: 20)); app.buttons["open-gym"].tap()
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 20)); app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForExistence(timeout: 20)); app.buttons["new-routine"].tap()
    replace(app.textFields["routine-name"], "Training day\n")
    app.buttons["add-movement"].tap(); pickBench(app, routineEditor: true)
    app.buttons["save-routine"].tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 5)); app.buttons["routine-start"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10)); app.buttons["workout-log"].tap()
    let coach = app.buttons["workout-coach"]
    XCTAssertTrue(coach.wait(for: \.isHittable, toEqual: true, timeout: 5)); coach.tap()
    let build = app.buttons["coach-setup-build_manually"]
    XCTAssertTrue(build.waitForExistence(timeout: 10)); build.tap()
    XCTAssertTrue(app.textFields["routine-name"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["workout-log"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["coach-question"].exists)
    app.navigationBars.buttons["Cancel"].tap()
    let hidden = app.buttons["gym-hidden-workout"]
    XCTAssertTrue(hidden.waitForExistence(timeout: 10)); hidden.tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).first.exists, "The hidden workout keeps its set")
  }

  // Signed out, the receipt's Coach asks about the workout at once, and once, with no account.
  func testReceiptAsksCoachSignedOut() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-server", "http://127.0.0.1:1", "-scenario", "gym-e2e-anonymous", "-coach-fixture", "-coach-board", "squats"]
    app.launch()
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForExistence(timeout: 15)); app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForExistence(timeout: 15)); app.buttons["new-routine"].tap()
    replace(app.textFields["routine-name"], "Training day\n")
    app.buttons["add-movement"].tap(); pickBench(app, routineEditor: true)
    app.buttons["save-routine"].tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForExistence(timeout: 5)); app.buttons["routine-start"].tap()
    logAndFinish(app, close: false)
    let coach = app.buttons["workout-share-coach"]
    for _ in 0..<4 where !coach.isHittable { app.swipeUp() }
    coach.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-coach"].waitForExistence(timeout: 15))
    XCTAssertTrue(app.descendants(matching: .any)["coach-answer"].waitForExistence(timeout: 15))
    XCTAssertTrue(app.buttons["coach-stop"].waitForNonExistence(timeout: 10))
    XCTAssertFalse(app.staticTexts["Keep your log"].exists)
    let question = app.staticTexts["Check my last workout."]
    for _ in 0..<4 where !question.isHittable { app.swipeDown() }
    XCTAssertTrue(question.waitForExistence(timeout: 5))
    XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == %@", "Check my last workout.")).count, 1)
  }

  // The server's open workout holds a set at this load once the phone's push lands.
  func waitForOpenWorkoutSet(weightKg: Double, note: String = "", kind: String) {
    let landed = expectation(description: "The server's open workout holds a set at \(weightKg) kg, noted '\(note)'")
    Task {
      do { try await openWorkoutHoldsSet(weightKg: weightKg, note: note, kind: kind) }
      catch { XCTFail("Backend read failed: \(error)") }
      landed.fulfill()
    }
    wait(for: [landed], timeout: 30)
  }
  func openWorkoutHoldsSet(weightKg: Double, note: String, kind: String) async throws {
    let identity = try XCTUnwrap(identities[kind])
    for _ in 0..<100 {
      let sessions = try await read("gym_list_sessions", as: identity)["sessions"] as? [[String: Any]] ?? []
      if let open = sessions.first(where: { !($0["finishedAt"] is NSNumber) }), let id = open["id"] as? String {
        let sets = try await read("gym_get_session", ["sessionId": id], as: identity)["sets"] as? [[String: Any]] ?? []
        if sets.contains(where: { ($0["weightKg"] as? Double) == weightKg && ($0["note"] as? String) == note }) { return }
      }
      try await Task.sleep(for: .milliseconds(200))
    }
    XCTFail("The server never held a set at \(weightKg) kg, noted '\(note)'")
  }
  func verifyServer(_ kind: String, edited: Bool) {
    let confirmed = expectation(description: "All UI changes confirmed by what the server holds")
    Task {
      do { try await verifyServerAsync(kind, edited: edited) }
      catch { XCTFail("Backend verification failed: \(error)") }
      confirmed.fulfill()
    }
    wait(for: [confirmed], timeout: 30)
  }
  func verifyServerAsync(_ kind: String, edited: Bool) async throws {
    let identity = try XCTUnwrap(identities[kind])
    for _ in 0..<100 {
      let listing = try await read("gym_list_sessions", as: identity)
      let sessions = listing["sessions"] as? [[String: Any]] ?? []
      if let session = sessions.first(where: { $0["finishedAt"] is NSNumber }), let id = session["id"] as? String {
        let detail = try await read("gym_get_session", ["sessionId": id], as: identity)
        let sets = detail["sets"] as? [[String: Any]] ?? []
        var confirmed = sets.count == 4 && sets.contains { ($0["weightKg"] as? Double) == (edited ? 70 : 62.5) }
        if edited {
          let frozen = (detail["session"] as? [String: Any])?["plan"] as? [String: Any] ?? [:]
          let entries = frozen["entries"] as? [[String: Any]] ?? []
          let targets = entries.first?["sets"] as? [[String: Any]] ?? []
          confirmed = confirmed && frozen["routine"] as? String == "Integration A" && targets.count == 4
          confirmed = confirmed && targets.allSatisfy { ($0["weightKg"] as? Double) == 60 && ($0["reps"] as? Int) == 8 }
          let routines = try await read("gym_list_routines", as: identity)
          let weights = try await read("gym_list_bodyweight", as: identity), notes = try await read("gym_list_notes", as: identity)
          confirmed = confirmed && (routines["routines"] as? [[String: Any]] ?? []).contains { $0["name"] as? String == "Integration B" }
          confirmed = confirmed && (weights["entries"] as? [[String: Any]] ?? []).contains { ($0["weightKg"] as? Double) == 82.4 }
          confirmed = confirmed && (notes["notes"] as? [[String: Any]] ?? []).contains {
            $0["title"] as? String == "Training focus" && $0["body"] as? String == "Keep the bench controlled."
          }
        }
        if confirmed { return }
      }
      try await Task.sleep(for: .milliseconds(200))
    }
    XCTFail("The UI changes did not all reach the real backend within 20 seconds.")
  }
}
