import XCTest

final class LogCaptures: DesignCapture {
  // An open iOS 26 menu can drop the first tap on an item; the item is tapped again until it leaves.
  func choose(_ item: String, from menu: String, _ app: XCUIApplication, capturing screen: String, _ look: Look) {
    let button = app.buttons[menu]
    XCTAssertTrue(button.wait(for: \.isHittable, toEqual: true, timeout: 10)); button.tap()
    let choice = app.buttons[item]
    XCTAssertTrue(choice.wait(for: \.isHittable, toEqual: true, timeout: 10))
    capture(screen, look, app, settle: 0.6)
    for _ in 0..<3 where choice.exists {
      choice.tap()
      if choice.waitForNonExistence(timeout: 3) { break }
    }
  }

  func screens(_ look: Look) {
    let app = launch("shell-anonymous", look, arguments: ["-gym-log-fixture"])
    openGymFromWelcome(app, opensOn: .coach)
    open(.log, app)
    let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch
    XCTAssertTrue(session.waitForExistence(timeout: 20))
    capture("05.1-log", look, app)
    let moment = app.buttons.matching(identifier: "gym-best-moment").firstMatch
    revealInLog(moment, app)
    capture("gym-log-moment", look, app)
    moment.tap()
    XCTAssertTrue(app.staticTexts["gym-chart-holding"].waitForExistence(timeout: 5))
    capture("gym-movement-record-from-moment", look, app, settle: 1.5)
    back(app)
    XCTAssertTrue(app.descendants(matching: .any)["gym-log"].waitForExistence(timeout: 5))
    let end = app.staticTexts["gym-log-end"]
    for _ in 0..<30 where !onScreen(end, app) { app.swipeUp(velocity: .fast) }
    revealInLog(end, app)
    capture("gym-log-end", look, app)
    for _ in 0..<30 where !onScreen(app.buttons["gym-weight-moment"].firstMatch, app) { app.swipeDown(velocity: .fast) }
    RunLoop.current.run(until: Date().addingTimeInterval(0.6))
    app.buttons["gym-weigh-in"].tap()
    XCTAssertTrue(app.textFields["gym-weigh-in-weight"].waitForExistence(timeout: 5))
    app.buttons["gym-weigh-in-cancel"].tap()
    XCTAssertTrue(app.textFields["gym-weigh-in-weight"].waitForNonExistence(timeout: 5))
    openBodyweightFromLog(app)
    XCTAssertTrue(app.descendants(matching: .any)["gym-bodyweight"].waitForExistence(timeout: 5))
    let weighIn = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-weigh-in-2026-")).firstMatch
    revealInLog(weighIn, app)
    capture("gym-bodyweight-rows", look, app)
    XCTAssertTrue(weighIn.waitForExistence(timeout: 5)); weighIn.tap()
    XCTAssertTrue(app.textFields["gym-weigh-in-weight"].waitForExistence(timeout: 5))
    capture("gym-weigh-in-edit-sheet", look, app)
    app.buttons["gym-weigh-in-cancel"].tap()
    XCTAssertTrue(app.textFields["gym-weigh-in-weight"].waitForNonExistence(timeout: 5)); back(app)
    revealInLog(session, app)
    session.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 5))
    choose("gym-session-discard", from: "gym-session-more", app, capturing: "gym-session-detail-menu", look)
    XCTAssertTrue(app.alerts["Discard this workout?"].buttons["Discard"].waitForExistence(timeout: 5))
    capture("gym-log-discard-confirmation", look, app)
    app.cancelConfirmation()
    XCTAssertTrue(app.alerts["Discard this workout?"].buttons["Discard"].waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 5))
    let set = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-finished-set-")).firstMatch
    XCTAssertTrue(set.waitForExistence(timeout: 5)); set.tap()
    XCTAssertTrue(app.buttons["gym-fix-save"].waitForExistence(timeout: 5))
    capture("gym-finished-set-fix-sheet", look, app)
    app.buttons["gym-fix-cancel"].tap()
    XCTAssertTrue(app.buttons["gym-fix-save"].waitForNonExistence(timeout: 5))
    app.buttons["gym-session-movement"].firstMatch.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-movement-record"].waitForExistence(timeout: 5))
    app.buttons["gym-record-rename"].tap()
    XCTAssertTrue(app.textFields["gym-rename-movement-name"].waitForExistence(timeout: 5))
    app.buttons["Cancel"].tap()
    XCTAssertTrue(app.textFields["gym-rename-movement-name"].waitForNonExistence(timeout: 5)); back(app)
    app.buttons["gym-session-share"].tap()
    XCTAssertTrue(app.buttons["gym-share-sign-in"].waitForExistence(timeout: 5))
    capture("gym-session-share-sheet", look, app)
  }
  func testScreens() { for look in Look.both { screens(look) } }

  func openLog(_ look: Look) -> XCUIApplication {
    let app = launch("shell-anonymous", look, arguments: ["-gym-log-fixture"])
    openGymFromWelcome(app, opensOn: .coach)
    open(.log, app)
    XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch.waitForExistence(timeout: 20))
    return app
  }
  func openBodyweightFromLog(_ app: XCUIApplication) {
    let weight = app.buttons["gym-weight-moment"].firstMatch
    revealInLog(weight, app)
    weight.press(forDuration: 1)
    let door = app.buttons["gym-bodyweight-door"]
    XCTAssertTrue(door.wait(for: \.isHittable, toEqual: true, timeout: 5)); door.tap()
  }

  // A weigh-in swiped left uncovers its delete; the same swipe over a best lift uncovers nothing and opens nothing.
  func testLogEntryActions() {
    for look in Look.both {
      let app = openLog(look)
      // The finger lifts well below the row, where a button no longer takes it for a tap.
      let below: CGFloat = 80
      let swipeLeft = { (row: CGRect) in
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let start = origin.withOffset(CGVector(dx: row.minX + row.width * 0.85, dy: row.midY))
        let end = origin.withOffset(CGVector(dx: row.minX + row.width * 0.08, dy: row.maxY + below))
        start.press(forDuration: 0.01, thenDragTo: end, withVelocity: .default, thenHoldForDuration: 0)
      }
      let weight = app.buttons["gym-weight-moment"].firstMatch
      revealInLog(weight, app)
      XCTAssertTrue(weight.label.contains("Weigh-in"))
      weight.tap()
      XCTAssertTrue(app.staticTexts["gym-weigh-in-fixed-date"].waitForExistence(timeout: 5))
      app.buttons["gym-weigh-in-cancel"].tap()
      XCTAssertTrue(app.textFields["gym-weigh-in-weight"].waitForNonExistence(timeout: 5))
      swipeLeft(weight.frame)
      XCTAssertTrue(app.buttons["trash-swipe"].wait(for: \.isHittable, toEqual: true, timeout: 5))
      capture("05.2-log-weigh-in-swipe", look, app)
      weight.swipeRight()
      let best = app.buttons["gym-best-moment"].firstMatch
      revealInLog(best, app)
      XCTAssertTrue(app.navigationBars["The log"].exists)
      capture("05.1-log-separated-entries", look, app)
      let row = best.frame
      XCTAssertTrue(app.frame.contains(row))
      XCTAssertGreaterThan(row.minY, app.navigationBars["The log"].frame.maxY)
      XCTAssertLessThan(row.maxY + below, app.tabBars.firstMatch.frame.minY)
      swipeLeft(row)
      XCTAssertFalse(app.buttons["trash-swipe"].exists)
      XCTAssertTrue(app.navigationBars["The log"].exists)
      best.tap()
      XCTAssertTrue(app.descendants(matching: .any)["gym-movement-record"].waitForExistence(timeout: 5))
      app.terminate()
    }
  }

  func openWorkout(_ look: Look) -> XCUIApplication {
    let app = openLog(look)
    let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch
    revealInLog(session, app); session.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 5))
    return app
  }

  func testWorkoutDetail() {
    captureBoard("05.3-workout-detail") { look in openWorkout(look) }
  }

  // The weight field rises focused over the system decimal pad, the day a compact Today.
  func testWeighIn() {
    captureBoard("06.1-weigh-in") { look in
      let app = openLog(look)
      app.buttons["gym-weigh-in"].tap()
      let field = app.textFields["gym-weigh-in-weight"]
      XCTAssertTrue(field.waitForExistence(timeout: 5))
      XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
      field.typeText("82.4")
      return app
    }
  }

  func testWeighInCalendarPreservesWeightAndStagesItsDate() {
    for look in Look.both {
      let app = openLog(look)
      app.buttons["gym-weigh-in"].tap()
      let field = app.textFields["gym-weigh-in-weight"]
      XCTAssertTrue(field.waitForExistence(timeout: 5)); field.typeText("82.45")
      let date = app.buttons["gym-weigh-in-date"], original = date.value as? String
      XCTAssertGreaterThanOrEqual(date.frame.height, 44)
      date.tap()
      let calendar = app.descendants(matching: .any)["gym-weigh-in-calendar"]
      XCTAssertTrue(calendar.waitForExistence(timeout: 5))
      XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
      XCTAssertTrue(app.frame.contains(calendar.frame), "The calendar is cut at \(calendar.frame)")
      XCTAssertGreaterThan(calendar.frame.height, 250)
      // The system can draw a sheet smaller than the screen, so the calendar fills its sheet, not the screen.
      XCTAssertGreaterThan(calendar.frame.width, app.navigationBars["Date"].frame.width * 0.8)
      capture("06.3-weigh-in-calendar", look, app)
      let day = calendar.buttons["Tuesday, September 15"]
      XCTAssertTrue(day.wait(for: \.isHittable, toEqual: true, timeout: 5)); day.tap()
      app.buttons["gym-weigh-in-date-back"].tap()
      XCTAssertTrue(field.waitForExistence(timeout: 5))
      XCTAssertEqual(field.value as? String, "82.45")
      XCTAssertEqual(date.value as? String, original)
      date.tap()
      XCTAssertTrue(calendar.waitForExistence(timeout: 5)); day.tap()
      app.buttons["gym-weigh-in-date-accept"].tap()
      XCTAssertTrue(field.waitForExistence(timeout: 5))
      XCTAssertEqual(field.value as? String, "82.45")
      XCTAssertNotEqual(date.value as? String, original)
      XCTAssertTrue(app.buttons["gym-weigh-in-save"].isEnabled)
      capture("06.1-weigh-in-date-retained", look, app)
      app.buttons["gym-weigh-in-save"].tap()
      XCTAssertTrue(field.waitForNonExistence(timeout: 5))
      app.terminate()
    }
  }

  func testWeighInValidationAndKeyboardClearance() {
    for look in Look.both + Look.bothAtAX3 {
      let app = openLog(look)
      app.buttons["gym-weigh-in"].tap()
      let field = app.textFields["gym-weigh-in-weight"]
      XCTAssertTrue(field.waitForExistence(timeout: 5)); field.typeText("19")
      XCTAssertFalse(app.staticTexts["gym-weigh-in-refusal"].exists, "Typing an incomplete number does not announce a refusal")
      XCTAssertFalse(app.buttons["gym-weigh-in-save"].isEnabled)
      let date = app.buttons["gym-weigh-in-date"]
      let form = app.collectionViews.containing(.textField, identifier: "gym-weigh-in-weight").firstMatch
      for _ in 0..<3 where !date.isHittable { form.swipeUp() }
      date.tap()
      XCTAssertTrue(app.buttons["gym-weigh-in-date-back"].waitForExistence(timeout: 5))
      app.buttons["gym-weigh-in-date-back"].tap()
      XCTAssertTrue(app.staticTexts["gym-weigh-in-refusal"].waitForExistence(timeout: 5))
      XCTAssertEqual(app.staticTexts["gym-weigh-in-refusal"].label, "Between 20 and 400 kg")
      XCTAssertFalse(app.buttons["gym-weigh-in-save"].isEnabled)
      for _ in 0..<3 where !date.isHittable { form.swipeUp() }
      XCTAssertTrue(date.isHittable)
      XCTAssertLessThanOrEqual(date.frame.maxY, app.keyboards.firstMatch.frame.minY)
      XCTAssertTrue(app.buttons["gym-weigh-in-cancel"].isHittable)
      capture("06.4-weigh-in-invalid", look, app)
      field.tap(); field.typeText(XCUIKeyboardKey.delete.rawValue + XCUIKeyboardKey.delete.rawValue + "82.4")
      XCTAssertTrue(app.staticTexts["gym-weigh-in-refusal"].waitForNonExistence(timeout: 5))
      XCTAssertTrue(app.buttons["gym-weigh-in-save"].isEnabled)
      app.buttons["gym-weigh-in-cancel"].tap()
      XCTAssertTrue(field.waitForNonExistence(timeout: 5))
      app.terminate()
    }
  }

  // Bodyweight scrubs like the Record; its rows open the Weigh in sheet.
  func testBodyweight() {
    captureBoard("R.12-bodyweight", in: Look.both + Look.bothAtAX5, settle: 1.5) { look in
      let app = openLog(look)
      openBodyweightFromLog(app)
      XCTAssertTrue(app.descendants(matching: .any)["gym-bodyweight-chart"].waitForExistence(timeout: 5))
      return app
    }
  }

  func openRecord(_ look: Look) -> XCUIApplication {
    let app = openWorkout(look)
    app.buttons["gym-session-movement"].firstMatch.tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-record-chart"].waitForExistence(timeout: 5))
    return app
  }
  func testRecord() {
    captureBoard("R.11-record", in: Look.both + Look.bothAtAX5, settle: 1.5) { look in openRecord(look) }
  }
  // A finger held on the plot rules the point under it and reads it in the place of what the window holds.
  func testRecordScrub() {
    captureBoard("05.7-record-scrub", settle: 0.2) { look in
      let app = openRecord(look)
      let viewport = app.descendants(matching: .any)["gym-chart-viewport"]
      let start = viewport.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.5))
      start.press(forDuration: 0.6, thenDragTo: start.withOffset(CGVector(dx: -12, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.1)
      XCTAssertTrue(app.staticTexts["gym-chart-reading"].exists)
      return app
    }
  }
  func openEditMovement(_ look: Look) -> XCUIApplication {
    let app = openRecord(look)
    app.buttons["gym-record-rename"].tap()
    XCTAssertTrue(app.textFields["gym-rename-movement-name"].waitForExistence(timeout: 5))
    return app
  }
  // Switched to Dumbbells, the sheet asks how many are lifted and says what the weight means.
  func testEditMovement() {
    captureBoard("05.9-edit-movement") { look in
      let app = openEditMovement(look)
      app.buttons["gym-rename-movement-equipment"].tap()
      let dumbbells = app.buttons["Dumbbells"]
      XCTAssertTrue(dumbbells.waitForExistence(timeout: 5)); dumbbells.tap()
      XCTAssertTrue(app.segmentedControls["gym-rename-movement-equipment-count"].waitForExistence(timeout: 5))
      return app
    }
  }
  func testEditMovementEquipment() {
    captureBoard("05.10-edit-movement-equipment", settle: 0.6) { look in
      let app = openEditMovement(look)
      app.buttons["gym-rename-movement-equipment"].tap()
      XCTAssertTrue(app.buttons["Kettlebell"].waitForExistence(timeout: 5))
      return app
    }
  }

  // Everything logged, panned back to its earliest workouts.
  func testRecordPanned() {
    captureBoard("05.8-record-panned", settle: 1.0) { look in
      let app = openRecord(look)
      let window = app.buttons["gym-record-window"]
      XCTAssertTrue(app.tap({ window.tap() }, until: { app.buttons["All"].waitForExistence(timeout: 3) }))
      app.buttons["All"].tap()
      XCTAssertTrue(window.waitForValue("All"))
      let viewport = app.descendants(matching: .any)["gym-chart-viewport"]
      let left = viewport.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5))
      left.press(forDuration: 0.01, thenDragTo: viewport.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)), withVelocity: .fast, thenHoldForDuration: 0)
      left.press(forDuration: 0.01, thenDragTo: viewport.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)), withVelocity: .fast, thenHoldForDuration: 0)
      return app
    }
  }
  func testScreensAtAX3() { for look in Look.bothAtAX3 { screens(look) } }

  // Swipe deletes reveal the round red trash circle: a workout on The log, a set in the workout's detail.
  func testSwipeDeletes() {
    for look in Look.both {
      let app = launch("shell-anonymous", look, arguments: ["-gym-log-fixture"])
      openGymFromWelcome(app, opensOn: .coach)
      open(.log, app)
      let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch
      XCTAssertTrue(session.waitForExistence(timeout: 20))
      revealInLog(session, app)
      session.swipeLeft()
      XCTAssertTrue(app.buttons["trash-swipe"].wait(for: \.isHittable, toEqual: true, timeout: 5))
      capture("05.2-log-discard-by-swipe", look, app)
      session.swipeRight()
      XCTAssertTrue(app.buttons["trash-swipe"].waitForNonExistence(timeout: 5)); session.tap()
      XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 5))
      let set = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-finished-set-")).element(boundBy: 1)
      XCTAssertTrue(set.waitForExistence(timeout: 5)); set.swipeLeft()
      XCTAssertTrue(app.buttons["trash-swipe"].wait(for: \.isHittable, toEqual: true, timeout: 5))
      capture("05.4-workout-detail-delete-set-by-swipe", look, app)
      app.terminate()
    }
  }

  // At AX3 the log's end scrolls clear above the floating Weigh in.
  func testWeighInClearsTheEndAtAX3() {
    for look in Look.bothAtAX3 {
      let app = launch("shell-anonymous", look, arguments: ["-gym-log-fixture"])
      openGymFromWelcome(app, opensOn: .coach)
      open(.log, app)
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch.waitForExistence(timeout: 20))
      let end = app.staticTexts["gym-log-end"]
      for _ in 0..<40 where !onScreen(end, app) { app.swipeUp(velocity: .fast) }
      for _ in 0..<3 { app.swipeUp(velocity: .fast) }
      RunLoop.current.run(until: Date().addingTimeInterval(1.5))
      XCTAssertLessThanOrEqual(end.frame.maxY, app.buttons["gym-weigh-in"].frame.minY)
      capture("gym-log-end-weigh-in", look, app)
      app.terminate()
    }
  }

  func testOneSessionSignedIn() {
    for look in Look.both {
      let app = launchSignedInCoach(look)
      open(.log, app)
      XCTAssertTrue(app.buttons["gym-log-session-coach-fixture-session"].waitForExistence(timeout: 10))
      capture("gym-log-one-session-signed-in", look, app, settle: 1.5)
    }
  }

  // Signed in and offline, the log's sessions wait on the phone: the rows carry the phone symbol and the detail says so once.
  func testUnsent() {
    for look in Look.both {
      let app = XCUIApplication()
      app.launchArguments = ["-model-server", "-scenario", "capture-log-unsent", "-offline-fixture", "seed-signed-in"]
      app.launch()
      XCTAssertTrue(app.textViews["journal-editor"].waitForExistence(timeout: 15))
      app.terminate()
      app.launchArguments = ["-scenario", "capture-log-unsent", "-restore-board", "-server", "http://127.0.0.1:9",
                             "-offline-fixture", "no-network", "-gym-log-fixture"] + look.launchArguments
      app.launch()
      openGymFromJournal(app, opensOn: .coach)
      open(.log, app)
      let session = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch
      XCTAssertTrue(session.waitForExistence(timeout: 20))
      XCTAssertTrue(session.images["iphone"].exists || session.label.contains("On this phone"))
      capture("gym-log-signed-in-unsent", look, app, settle: 1.5)
      revealInLog(session, app)
      session.tap()
      XCTAssertTrue(app.staticTexts["gym-session-footer"].waitForExistence(timeout: 5))
      capture("gym-session-detail-unsent", look, app)
    }
  }
}
