import XCTest

// The workout's pager end to end: the wheel, a logged set, a swipe to the next movement, a movement added by search from
// This workout, and a swipe back; the rack's load on the decimal pad and the ways it lands.
@MainActor final class GymWorkoutFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func testPagerAndAssembly() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["workout-pages"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.descendants(matching: .any)["Workout time"].exists)
    XCTAssertTrue(app.descendants(matching: .any)["Since last set"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["workout-set-progress"].exists)
    let ledger = app.collectionViews["workout-ledger"]
    XCTAssertTrue(ledger.waitForExistence(timeout: 5))
    XCTAssertEqual(ledger.frame.height, 176, accuracy: 1)
    let load = app.textFields["workout-load"]
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in load.exists && load.isEnabled && load.isHittable }, object: load)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 5), .completed)
    app.typeLoad("105"); app.buttons["workout-log"].tap()
    app.descendants(matching: .any)["workout-current-set"].swipeLeft()
    XCTAssertTrue(app.movementHeader("Romanian Deadlift").waitForExistence(timeout: 5))
    XCTAssertEqual(app.alerts.count, 0, "A set above the plan is just logged")
    XCTAssertFalse(app.staticTexts["plan 3 × 6 · 82.5"].exists, "The planned rows already say the plan")
    app.buttons["workout-assembly"].tap()
    XCTAssertTrue(app.buttons["workout-assembly-add"].waitForExistence(timeout: 5))
    app.buttons["workout-assembly-add"].tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 5))
    app.searchFields.firstMatch.tap(); app.searchFields.firstMatch.typeText("Bench")
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["workout-load-done"].exists, "The search's keyboard takes no ✓")
    app.buttons["gym-movement-bench-press"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.movementHeader("Bench Press").waitForExistence(timeout: 5))
    XCTAssertEqual(app.textFields["workout-load"].label, "Weight, 20 kg total")
    XCTAssertEqual(app.collectionViews["workout-ledger"].frame.height, 44, accuracy: 1)
    app.buttons["workout-log"].tap()
    let chosenSet = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).first
    XCTAssertTrue(chosenSet.waitForExistence(timeout: 5))
    XCTAssertEqual(chosenSet.label, "Set 1, logged, 20 kilograms, 5 reps")
    app.descendants(matching: .any)["workout-current-set"].swipeRight()
    XCTAssertTrue(app.movementHeader("Romanian Deadlift").waitForExistence(timeout: 5))
    XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).count, 0)
  }

  func testMovementPickerCanCancelReopenAndCreateWithoutLosingTheRack() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "light"]
    app.launch()
    XCTAssertTrue(app.textFields["workout-load"].waitForExistence(timeout: 10))
    app.typeLoad("105")
    for _ in 0..<2 {
      app.buttons["workout-assembly"].tap()
      XCTAssertTrue(app.buttons["workout-assembly-add"].waitForExistence(timeout: 5))
      app.buttons["workout-assembly-add"].tap()
      XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 5))
      let selected = app.buttons["gym-movement-back-squat"]
      XCTAssertTrue(selected.waitForExistence(timeout: 5))
      XCTAssertFalse(selected.isEnabled)
      app.navigationBars.buttons["Cancel"].tap()
      XCTAssertTrue(app.searchFields.firstMatch.waitForNonExistence(timeout: 5))
      XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 5))
      XCTAssertEqual(app.textFields["workout-load"].label, "Weight, 105 kg total")
      XCTAssertFalse(app.buttons["workout-assembly-add"].exists)
    }
    app.buttons["workout-assembly"].tap()
    XCTAssertTrue(app.buttons["workout-assembly-add"].waitForExistence(timeout: 5))
    app.buttons["workout-assembly-add"].tap()
    XCTAssertTrue(app.buttons["gym-new-movement"].waitForExistence(timeout: 5))
    app.buttons["gym-new-movement"].tap()
    let name = app.textFields["gym-movement-name"]
    XCTAssertTrue(name.waitForExistence(timeout: 5)); name.tap(); name.typeText("Incline press UI")
    app.buttons["gym-movement-create-commit"].tap()
    XCTAssertTrue(app.movementHeader("Incline press UI").waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["workout-log"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["gym-movement-creation"].exists)
    XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workout-set-")).count, 0)
    app.descendants(matching: .any)["workout-current-set"].swipeRight()
    XCTAssertTrue(app.movementHeader("Romanian Deadlift").waitForExistence(timeout: 5))
    app.descendants(matching: .any)["workout-current-set"].swipeRight()
    XCTAssertTrue(app.movementHeader("Back Squat").waitForExistence(timeout: 5))
    XCTAssertEqual(app.textFields["workout-load"].label, "Weight, 105 kg total")
  }

  // A search with no match offers Create “name” from the movement menu's Add movement, and Create movement opens over
  // the workout with that name; Add puts the new movement on the rack.
  func testCreateFromASearchOpensWithTheSearchedName() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    let menu = app.buttons["workout-movement-menu"]
    XCTAssertTrue(menu.waitForExistence(timeout: 10)); menu.tap()
    XCTAssertTrue(app.buttons["Add movement"].waitForExistence(timeout: 5)); app.buttons["Add movement"].tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 5))
    app.searchFields.firstMatch.tap(); app.searchFields.firstMatch.typeText("Zercher squat")
    let create = app.buttons["gym-create-movement"]
    XCTAssertTrue(create.waitForExistence(timeout: 5)); create.tap()
    let name = app.textFields["gym-movement-name"]
    XCTAssertTrue(name.waitForExistence(timeout: 5))
    XCTAssertEqual(name.value as? String, "Zercher squat")
    app.buttons["gym-movement-create-commit"].tap()
    XCTAssertTrue(app.movementHeader("Zercher squat").waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["workout-log"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["gym-movement-creation"].exists)
  }

  // The receipt tells a full, an early and a phone's first workout: one line of facts, a line per movement, and Coach beside
  // Done in thumb reach. Nothing on it discards.
  func testReceiptTellsAFullAnEarlyAndAFirstWorkout() {
    for (board, extraSets, title, keep) in [
      ("workout-planned", 2, "Well done.", false),
      ("workout-planned", 0, "Ended early.", false),
      ("workout-planned-first", 2, "Well done.", true),
    ] {
      let app = XCUIApplication()
      app.launchArguments = ["-model-server", "-board", board, "-onboarding-appearance", keep ? "light" : "dark"]
      app.launch()
      XCTAssertTrue(app.buttons["workout-log"].waitForExistence(timeout: 10))
      for _ in 0..<extraSets { app.buttons["workout-log"].tap() }
      app.buttons["workout-finish"].tap()

      XCTAssertTrue(app.staticTexts[title].waitForExistence(timeout: 10))
      XCTAssertTrue(app.staticTexts["workout-receipt-facts"].label.contains("\(extraSets + 2) sets"))
      XCTAssertEqual(app.descendants(matching: .any)["workout-receipt-movement-romanian-deadlift"].label, "Romanian Deadlift, Not started")
      XCTAssertEqual(app.buttons["workout-keep"].exists, keep)
      XCTAssertFalse(app.buttons["Discard workout"].exists)

      let coach = app.buttons["workout-share-coach"], done = app.buttons["workout-done"]
      XCTAssertEqual(coach.label, "Coach")
      XCTAssertEqual(coach.frame.height, 52, accuracy: 1)
      XCTAssertEqual(done.frame.height, 52, accuracy: 1)
      XCTAssertEqual(coach.frame.midY, done.frame.midY, accuracy: 1)
      XCTAssertEqual(coach.frame.minX, 16, accuracy: 1)
      XCTAssertEqual(done.frame.minX - coach.frame.maxX, 12, accuracy: 1)
      XCTAssertEqual(done.frame.maxX, app.frame.width - 16, accuracy: 1)

      done.tap()
      XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 5))
      app.terminate()
    }
  }

  // This workout's plan end to end (Gym · iOS 03.26–03.32): Pull-up's menu opens Edit sets, its first set takes 12.5 kg and
  // the ledger shows it; Face Pull joins from the menu and takes two sets of 15 × 15; a logged movement's menu holds no plan
  // item; the receipt says each change under its movement and its switch saves them to Upper A.
  func testPlanEditsFromTheMenuReachTheLedgerTheReceiptAndTheRoutine() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-inflight", "-onboarding-appearance", "dark"]
    app.launch()
    let menu = app.buttons["workout-movement-menu"]
    XCTAssertTrue(menu.waitForExistence(timeout: 60) && menu.waitForValue("Pull-up"))
    XCTAssertEqual(menu.label, "Movement options")
    menu.tap()
    XCTAssertTrue(app.buttons["Edit sets"].waitForExistence(timeout: 5) && app.buttons["Swap movement"].exists)
    app.buttons["Edit sets"].tap()
    XCTAssertTrue(app.staticTexts["Pull-up · this workout"].waitForExistence(timeout: 5))
    app.buttons["edit-sets-set-1"].tap()
    app.typeLoad("12.5", into: "edit-sets-load")
    app.buttons["edit-sets-save"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["workout-current-set"].waitForLabel("Set 1, current, 12.5 kilograms, 8 reps"))

    menu.tap()
    XCTAssertTrue(app.buttons["Add movement"].waitForExistence(timeout: 5)); app.buttons["Add movement"].tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 5))
    app.searchFields.firstMatch.tap(); app.searchFields.firstMatch.typeText("Face")
    XCTAssertTrue(app.buttons["gym-movement-face-pull"].waitForExistence(timeout: 5)); app.buttons["gym-movement-face-pull"].tap()
    XCTAssertTrue(menu.waitForValue("Face Pull"))
    let open = app.descendants(matching: .any)["workout-current-set"]
    XCTAssertTrue(open.waitForLabel("Set 1, current, open target")); open.tap()
    XCTAssertTrue(app.staticTexts["Face Pull · this workout"].waitForExistence(timeout: 5))
    app.buttons["edit-sets-add"].tap()
    app.typeLoad("15", into: "edit-sets-load")
    app.pickerWheels.element(boundBy: 0).adjust(toPickerWheelValue: "15 reps")
    app.buttons["edit-sets-add"].tap()
    app.buttons["edit-sets-save"].tap()
    XCTAssertTrue(open.waitForLabel("Set 1, current, 15 kilograms, 15 reps"))

    for _ in 0..<4 where menu.value as? String != "Dumbbell Bench Press" {
      app.descendants(matching: .any)["workout-current-set"].swipeRight(); _ = menu.waitForValue("Dumbbell Bench Press", timeout: 2)
    }
    XCTAssertTrue(menu.waitForValue("Dumbbell Bench Press")); menu.tap()
    XCTAssertTrue(app.buttons["Add movement"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["Edit sets"].exists || app.buttons["Swap movement"].exists, "A logged movement keeps its plan")
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    XCTAssertTrue(app.buttons["Add movement"].waitForNonExistence(timeout: 5))

    app.buttons["workout-finish"].tap()
    let changed = app.descendants(matching: .any)["workout-receipt-movement-pull-up"]
    XCTAssertTrue(changed.waitForExistence(timeout: 15))
    XCTAssertEqual(changed.label, "Pull-up, Not started, Set 1, 10 kilograms to 12.5 kilograms")
    XCTAssertEqual(app.reach(app.descendants(matching: .any)["workout-receipt-movement-face-pull"]).label, "Face Pull, Not started, Added")
    let save = app.switches["workout-receipt-save-plan"]
    XCTAssertTrue(save.waitForExistence(timeout: 5)); XCTAssertEqual(save.value as? String, "0")
    save.switches.firstMatch.tap()
    XCTAssertTrue(save.waitForValue("1"))
    app.buttons["workout-done"].tap()
    XCTAssertTrue(app.buttons["workout-done"].waitForNonExistence(timeout: 10))

    back(app)
    let routines = app.tabBars.buttons["Routines"]
    XCTAssertTrue(routines.waitForExistence(timeout: 10)); routines.tap()
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Upper A,")).first
    XCTAssertTrue(routine.waitForExistence(timeout: 10)); routine.tap()
    XCTAssertTrue(app.descendants(matching: .any)["routine-detail-movement-face-pull"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@",
                                                                       "routine-detail-movement-pull-up", "12.5")).first.exists)
  }

  // Edit sets over Pull-up (03.29), opened from its menu; `-log-set-on-signal` lets the test land a set on it from outside.
  func openEditSets(signal: Bool = false) -> (XCUIApplication, current: XCUIElement) {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-inflight", "-onboarding-appearance", "dark"] + (signal ? ["-log-set-on-signal"] : [])
    app.launch()
    let menu = app.buttons["workout-movement-menu"]
    XCTAssertTrue(menu.waitForExistence(timeout: 60) && menu.waitForValue("Pull-up"))
    let current = app.descendants(matching: .any)["workout-current-set"]
    XCTAssertTrue(current.waitForExistence(timeout: 10))
    menu.tap()
    XCTAssertTrue(app.buttons["Edit sets"].waitForExistence(timeout: 5)); app.buttons["Edit sets"].tap()
    XCTAssertTrue(app.staticTexts["Pull-up · this workout"].waitForExistence(timeout: 5))
    return (app, current)
  }

  // A set that lands on the movement while its sheet is open closes the sheet, the plan as it was, and the room says why.
  func testASetLandingOnTheMovementClosesEditSetsAndChangesNothing() {
    let (app, current) = openEditSets(signal: true)
    let planned = current.label
    app.buttons["edit-sets-set-1"].tap()
    app.typeLoad("12.5", into: "edit-sets-load")
    CFNotificationCenterPostNotification(CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName("works.windmill.fixture.log-set" as CFString), nil, nil, true)
    XCTAssertTrue(app.staticTexts["Pull-up · this workout"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.otherElements["workout-refusal"].staticTexts["Pull-up has a logged set now. Nothing changed."].waitForExistence(timeout: 5))
    XCTAssertTrue(current.waitForLabel(planned.replacingOccurrences(of: "Set 1,", with: "Set 2,")))
    app.buttons["workout-movement-menu"].tap()
    XCTAssertTrue(app.buttons["Add movement"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["Edit sets"].exists, "A logged movement keeps its plan")
  }

  // Cancel leaves the plan as it was, whatever the sheet drafted.
  func testCancelLeavesThePlanAsItWas() {
    let (app, current) = openEditSets()
    let planned = current.label
    app.buttons["edit-sets-set-1"].tap()
    app.typeLoad("12.5", into: "edit-sets-load")
    app.buttons["edit-sets-add"].tap()
    app.buttons["edit-sets-cancel"].tap()
    XCTAssertTrue(app.staticTexts["Pull-up · this workout"].waitForNonExistence(timeout: 5))
    XCTAssertTrue(current.waitForLabel(planned))
    app.buttons["workout-movement-menu"].tap()
    XCTAssertTrue(app.buttons["Edit sets"].waitForExistence(timeout: 5)); app.buttons["Edit sets"].tap()
    XCTAssertTrue(app.buttons["edit-sets-set-3"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["edit-sets-set-4"].exists)
    XCTAssertEqual(app.buttons["edit-sets-set-1"].label, planned.replacingOccurrences(of: ", current, ", with: ", planned, "))
  }

  // ✓ tapped twice saves the sheet once: one set added, no refusal said.
  func testSavingTwiceSavesOnce() {
    let (app, current) = openEditSets()
    app.buttons["edit-sets-add"].tap()
    app.typeLoad("12.5", into: "edit-sets-load")
    app.buttons["edit-sets-save"].doubleTap()
    XCTAssertTrue(app.staticTexts["Pull-up · this workout"].waitForNonExistence(timeout: 5))
    XCTAssertTrue(current.waitForExistence(timeout: 5))
    XCTAssertFalse(app.otherElements["workout-refusal"].exists)
    app.buttons["workout-movement-menu"].tap()
    XCTAssertTrue(app.buttons["Edit sets"].waitForExistence(timeout: 5)); app.buttons["Edit sets"].tap()
    XCTAssertTrue(app.buttons["edit-sets-set-4"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["edit-sets-set-5"].exists)
    XCTAssertEqual(app.buttons["edit-sets-set-4"].label, "Set 4, planned, 12.5 kilograms, 8 reps")
  }

  func back(_ app: XCUIApplication) {
    let button = app.navigationBars.firstMatch.buttons.element(boundBy: 0)
    XCTAssertTrue(button.wait(for: \.isHittable, toEqual: true, timeout: 10)); button.tap()
  }

  // Discard Workout, in the menu under the workout's name, asks first; taken, it closes the workout with no receipt and leaves
  // nothing running or logged.
  func testDiscardingFromTheWorkoutsNameLeavesNothingBehind() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    let question = app.alerts["Discard this workout?"]

    app.chooseFromWorkoutTitle("Discard Workout")
    XCTAssertTrue(question.waitForExistence(timeout: 5))
    XCTAssertTrue(question.staticTexts["This deletes the workout and its 2 sets. You can’t undo this."].exists)
    question.buttons["Cancel"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["workout-log"].isHittable)

    app.chooseFromWorkoutTitle("Discard Workout")
    XCTAssertTrue(question.waitForExistence(timeout: 5)); question.buttons["Discard"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForNonExistence(timeout: 10))
    XCTAssertFalse(app.buttons["workout-done"].exists || app.buttons["gym-hidden-workout"].exists)
  }

  func launchTypingTheRack() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    let load = app.textFields["workout-load"]
    XCTAssertTrue(load.waitForHittable(timeout: 25))
    XCTAssertEqual(load.label, "Weight, 100 kg total")
    load.tap()
    XCTAssertTrue(load.waitForValue("100"))
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    return app
  }

  // The rack's load is its field: a tap into it raises the pad with the text selected, so the first key replaces it, and
  // the rack rides up as one block, the ladder, reps and Log set where they were and the page where it was, the keyboard
  // row holding the ✓. Log set logs what the field shows, drops the keyboard and leaves the rack on the plan's next set, a
  // heavier triple here, not on the field's text; a tap outside lands the load where it is.
  func testTheRackLoadOpensSelectedAndLandsByLogSetOrATapOutside() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned-varied", "-onboarding-appearance", "dark"]
    app.launch()
    let load = app.textFields["workout-load"], log = app.buttons["workout-log"]
    XCTAssertTrue(load.waitForExistence(timeout: 15) && log.waitForExistence(timeout: 5))
    let rackFrames = { [load, app.buttons["workout-weight-step-0"], app.buttons["workout-reps"], log].map(\.frame) }
    let rack = rackFrames()
    let head = [app.buttons["workout-movement-menu"], app.pageIndicators.firstMatch].map(\.frame)
    let ledger = app.collectionViews["workout-ledger"], ledgerAtRest = ledger.frame
    load.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertTrue(load.waitForValue("100"))
    XCTAssertTrue(app.buttons["workout-load-done"].exists, "The keyboard row holds the ✓")
    XCTAssertEqual(ledger.frame, ledgerAtRest, "The pad leaves the ledger as it was")
    XCTAssertFalse(app.buttons["workout-load-sign"].exists, "A barbell has no sign to flip")
    XCTAssertEqual([app.buttons["workout-movement-menu"], app.pageIndicators.firstMatch].map(\.frame), head, "The page stays where it was")
    let raised = rackFrames()
    XCTAssertTrue(log.isHittable && app.buttons["workout-weight-step-0"].isHittable, "The rack stays above the keyboard")
    XCTAssertEqual(Set(zip(rack, raised).map { ($0.minY - $1.minY).rounded() }).count, 1, "The rack rises as one: \(rack) \(raised)")
    XCTAssertEqual(zip(rack, raised).map { $0.size == $1.size }, [true, true, true, true], "Nothing in the rack resizes: \(rack) \(raised)")
    load.typeText("105")
    XCTAssertTrue(load.waitForValue("105") && load.waitForLabel("Weight, 105 kg total"))
    log.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "Log set drops the keyboard")
    let logged = app.loggedSet(3)
    XCTAssertTrue(logged.waitForExistence(timeout: 5))
    XCTAssertEqual(logged.label, "Set 3, logged, 105 kilograms, 5 reps")
    XCTAssertTrue(load.waitForLabel("Weight, 120 kg total"), "The plan's next set takes the rack, not the field's text")
    XCTAssertEqual(app.buttons["workout-reps"].label, "3 reps")
    XCTAssertEqual(rackFrames(), rack, "The rack settles where it was")
    load.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    load.typeText("110")
    XCTAssertTrue(load.waitForValue("110"))
    app.landTypedLoad()
    XCTAssertTrue(load.waitForLabel("Weight, 110 kg total"))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    app.buttons["workout-weight-step-3"].tap()
    XCTAssertTrue(load.waitForValue("120") && load.waitForLabel("Weight, 120 kg total"))
  }

  // The keyboard row's ✓, read *Done*, shows only with the pad up, the rack clear of the row from the tap, before any key; it
  // lands a typed load or gives back the one before an emptied field, logging nothing. Fix set's ± row takes no ✓.
  func testTheKeyboardRowsCheckLandsTheTypedLoadAndLogsNothing() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-upper-other", "-onboarding-appearance", "dark"]
    app.launch()
    let load = app.textFields["workout-load"], log = app.buttons["workout-log"], done = app.buttons["workout-load-done"]
    XCTAssertTrue(load.waitForLabel("Weight, −5 kg", timeout: 30) && log.waitForExistence(timeout: 5))
    let rest = log.frame
    XCTAssertFalse(done.exists, "No ✓ at rest")
    load.tap()
    XCTAssertTrue(done.waitForHittable(timeout: 5))
    XCTAssertEqual(done.label, "Done")
    let row = app.toolbars.containing(.button, identifier: "workout-load-done").firstMatch
    XCTAssertLessThanOrEqual(log.frame.maxY, row.frame.minY, "Log set stands clear of the row before the first key: \(log.frame) \(row.frame)")
    let raised = log.frame
    load.typeText("12.5")
    XCTAssertTrue(load.waitForValue("12.5"))
    XCTAssertEqual(log.frame, raised, "The first key moves nothing")
    done.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(load.waitForLabel("Weight, 12.5 kg"))
    XCTAssertFalse(done.exists)
    XCTAssertEqual(log.frame, rest, "The rack is back at rest")
    XCTAssertFalse(app.loggedSet(3).exists, "The ✓ logs nothing")
    load.tap()
    XCTAssertTrue(done.waitForHittable(timeout: 5))
    load.typeText(XCUIKeyboardKey.delete.rawValue)
    XCTAssertTrue(load.waitForValue("Load"), "An empty field reads its placeholder")
    done.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(load.waitForValue("12.5") && load.waitForLabel("Weight, 12.5 kg"), "An emptied field gives back the load before it")
    XCTAssertFalse(app.loggedSet(3).exists)
    let set = app.loggedSet(2)
    XCTAssertTrue(set.waitForHittable()); set.tap()
    app.typeLoad("4", into: "workout-fix-load")
    XCTAssertTrue(app.buttons["workout-fix-load-sign"].waitForHittable(timeout: 5))
    XCTAssertFalse(done.exists, "Fix set's row keeps its ± and takes no ✓")
  }

  // The rack's keyboard row leaves no keyboard layout behind it: after a ✓ landing, Fix set's load, Coach's composer and
  // Edit sets' load each stand clear of their own keyboard.
  func testSheetsAvoidTheirKeyboardAfterTheRacksCheck() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-upper-other", "-onboarding-appearance", "dark"]
    app.launch()
    let keyboard = app.keyboards.firstMatch
    XCTAssertTrue(app.textFields["workout-load"].waitForLabel("Weight, −5 kg", timeout: 30))
    let clear = { (field: XCUIElement, name: String) in
      XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
      XCTAssertLessThanOrEqual(field.frame.maxY, keyboard.frame.minY, "\(name) stands clear of its keyboard: \(field.frame) \(keyboard.frame)")
    }
    app.typeLoad("12.5"); app.buttons["workout-load-done"].tap()
    XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
    let set = app.loggedSet(2)
    XCTAssertTrue(set.waitForHittable()); set.tap()
    app.typeLoad("4", into: "workout-fix-load")
    clear(app.textFields["workout-fix-load"], "Fix set's load")
    app.buttons["workout-fix-cancel"].tap()
    XCTAssertTrue(app.buttons["workout-fix-save"].waitForNonExistence(timeout: 5))
    app.buttons["workout-coach"].tap()
    let question = app.descendants(matching: .any)["coach-question"]
    XCTAssertTrue(question.waitForExistence(timeout: 10)); question.tap(); question.typeText("Hi")
    clear(question, "Coach's composer")
    XCTAssertFalse(app.buttons["workout-load-done"].exists, "The rack's ✓ stays with the rack's keyboard")
    app.leaveWorkoutCoach()
    app.descendants(matching: .any)["workout-current-set"].swipeLeft()
    let menu = app.movementHeader("Overhead Press")
    XCTAssertTrue(menu.waitForExistence(timeout: 5)); menu.tap()
    XCTAssertTrue(app.buttons["Edit sets"].waitForExistence(timeout: 5)); app.buttons["Edit sets"].tap()
    XCTAssertTrue(app.buttons["edit-sets-set-1"].waitForExistence(timeout: 5)); app.buttons["edit-sets-set-1"].tap()
    app.typeLoad("45", into: "edit-sets-load")
    clear(app.textFields["edit-sets-load"], "Edit sets' load")
    app.buttons["edit-sets-cancel"].tap()
  }

  // Bodyweight and Other lead the ladder with ±, at rest and with the pad up alike; it flips the load the field shows and
  // the unit stays. A barbell's ladder has four keys.
  func testTheSignKeyLeadsTheLadderForASignedLoadAndFlipsIt() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-upper-other", "-onboarding-appearance", "dark"]
    app.launch()
    let load = app.textFields["workout-load"], sign = app.buttons["workout-load-sign"]
    XCTAssertTrue(load.waitForLabel("Weight, −5 kg", timeout: 15))
    XCTAssertTrue(sign.waitForExistence(timeout: 5))
    XCTAssertLessThan(sign.frame.maxX, app.buttons["workout-weight-step-0"].frame.minX, "± leads the ladder")
    XCTAssertEqual(sign.frame.minY, app.buttons["workout-weight-step-0"].frame.minY, accuracy: 1)
    sign.tap()
    XCTAssertTrue(load.waitForLabel("Weight, 5 kg") && load.waitForValue("5"))
    load.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    XCTAssertTrue(sign.isHittable)
    load.typeText("7")
    XCTAssertTrue(load.waitForValue("7"))
    sign.tap()
    XCTAssertTrue(load.waitForValue("−7") && load.waitForLabel("Weight, −7 kg"))
    app.buttons["workout-log"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    let logged = app.loggedSet(3)
    XCTAssertTrue(logged.waitForExistence(timeout: 5))
    XCTAssertEqual(logged.label, "Set 3, logged, −7 kilograms, 7 reps")
  }

  // A typed load is the rack's as it is typed: the ladder steps it in the field, Log set logs it, and moving on by This
  // workout lands it on its movement and opens the next on its own rack with the keyboard down; while a load is typed the
  // page dots are outside the field, so a tap there lands it where it is.
  func testATypedLoadIsTheRacksAndLandsOnItsMovementWhenTheLifterMovesOn() {
    let app = launchTypingTheRack()
    let load = app.textFields["workout-load"]
    load.typeText("120")
    XCTAssertTrue(load.waitForValue("120"))
    app.buttons["workout-weight-step-3"].tap()
    XCTAssertTrue(load.waitForValue("130"), "The ladder steps the typed load")
    XCTAssertTrue(load.waitForLabel("Weight, 130 kg total"))
    XCTAssertEqual(app.buttons["workout-log"].label, "Log set, 130 kilograms, 5 reps")
    app.buttons["workout-log"].tap()
    let logged = app.loggedSet(3)
    XCTAssertTrue(logged.waitForExistence(timeout: 5))
    XCTAssertEqual(logged.label, "Set 3, logged, 130 kilograms, 5 reps")
    app.buttons["workout-assembly"].tap()
    let deadlift = app.buttons["workout-movement-romanian-deadlift"]
    XCTAssertTrue(deadlift.waitForExistence(timeout: 5)); deadlift.tap()
    XCTAssertTrue(app.movementHeader("Romanian Deadlift").waitForExistence(timeout: 5))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertNotEqual(load.label, "Weight, 130 kg total")
    load.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    load.typeText("77")
    let dots = app.pageIndicators.firstMatch
    XCTAssertTrue(dots.exists)
    dots.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5)).tap()
    XCTAssertTrue(load.waitForLabel("Weight, 77 kg total"))
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.movementHeader("Romanian Deadlift").exists && app.buttons["workout-log"].exists)
    RunLoop.current.run(until: Date().addingTimeInterval(0.6))
    app.descendants(matching: .any)["workout-current-set"].swipeRight()
    XCTAssertTrue(app.movementHeader("Back Squat").waitForExistence(timeout: 5))
    XCTAssertTrue(load.waitForLabel("Weight, 130 kg total"))
  }

  // Coach over a typed load takes the set that waits for its title, and going back finds the rack as it was, the load in the
  // field: by the back button, then by a swipe from the edge.
  func testCoachOverATypedLoadGoesBackToTheFieldAsItWas() {
    let app = launchTypingTheRack()
    let load = app.textFields["workout-load"]
    load.typeText("123")
    XCTAssertTrue(load.waitForValue("123"))
    app.buttons["workout-coach"].tap()
    let title = app.descendants(matching: .any).matching(identifier: "coach-waiting-set").first
    XCTAssertTrue(title.waitForExistence(timeout: 10))
    XCTAssertTrue(title.label.hasPrefix("Set 3, current, "), title.label)
    app.leaveWorkoutCoach()
    XCTAssertTrue(load.waitForValue("123") && load.waitForLabel("Weight, 123 kg total"))
    XCTAssertTrue(app.buttons["workout-log"].isHittable && !app.keyboards.firstMatch.exists)

    let swipeBack = {
      app.buttons["workout-coach"].tap()
      XCTAssertTrue(title.waitForExistence(timeout: 10))
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.002, dy: 0.5)).press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)))
      XCTAssertTrue(title.waitForNonExistence(timeout: 5))
      XCTAssertTrue(load.waitForValue("123") && app.buttons["workout-log"].isHittable && !app.keyboards.firstMatch.exists)
    }
    swipeBack()

    // Brought back from where a hidden workout waits, the screen zooms, and the swipe is still Coach's alone.
    app.chooseFromWorkoutTitle("Hide Workout")
    if #unavailable(iOS 26.0) { app.tabBars.buttons["The log"].tap() }
    let hidden = app.buttons["gym-hidden-workout"]
    XCTAssertTrue(hidden.waitForHittable(timeout: 5)); hidden.tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 5))
    swipeBack()
  }

  // A door from outside never closes a changed form unasked: the workout's link over a weigh-in being typed asks first. Keep
  // editing keeps the weight, the form's own Cancel is out of reach while the question stands, and the hidden workout rises
  // once the weigh-in is discarded.
  func testTheWorkoutsLinkAsksBeforeItClosesAWeighInBeingTyped() {
    let app = launchHidingTheWorkout()
    let log = app.tabBars.buttons["The log"]
    XCTAssertTrue(log.waitForHittable(timeout: 10)); log.tap()
    let weighIn = app.buttons["gym-weigh-in"]
    XCTAssertTrue(weighIn.waitForHittable(timeout: 10)); weighIn.tap()
    let weight = app.textFields["gym-weigh-in-weight"]
    XCTAssertTrue(weight.waitForExistence(timeout: 5)); weight.typeText("82")
    XCTAssertTrue(weight.waitForValue("82"))
    let cancel = app.buttons["gym-weigh-in-cancel"].frame

    let question = openTheWorkoutsLink(app)
    XCTAssertTrue(question.buttons["Discard"].exists && question.buttons["Keep editing"].isHittable)
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: cancel.midX, dy: cancel.midY)).tap()
    XCTAssertFalse(question.waitForNonExistence(timeout: 2), "A tap behind the question answers nothing")
    question.buttons["Keep editing"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 5) && weight.waitForValue("82"))
    XCTAssertFalse(app.buttons["workout-log"].exists)

    openTheWorkoutsLink(app).buttons["Discard"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 10))
    XCTAssertFalse(weight.exists)
  }

  // A movement's form opened and not changed goes first, and the question rises from the routine under it, whose words stand
  // after Keep editing.
  func testTheWorkoutsLinkAsksARoutineUnderAMovementNotChanged() {
    let app = launchHidingTheWorkout()
    let routines = app.tabBars.buttons["Routines"]
    XCTAssertTrue(routines.waitForHittable(timeout: 10)); routines.tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForHittable(timeout: 10)); app.buttons["new-routine"].tap()
    let name = app.textFields["routine-name"], movement = app.textFields["gym-movement-name"]
    XCTAssertTrue(name.waitForExistence(timeout: 5)); name.tap(); name.typeText("Big day\n")
    app.buttons["add-movement"].tap()
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForHittable()); app.buttons["gym-movement-bench-press"].tap()
    XCTAssertTrue(app.buttons["gym-movement-editor-commit"].waitForHittable()); app.buttons["gym-movement-editor-commit"].tap()
    XCTAssertTrue(app.buttons["builder-movement-bench-press"].waitForHittable()); app.buttons["builder-movement-bench-press"].tap()
    XCTAssertTrue(movement.waitForExistence(timeout: 10))

    openTheWorkoutsLink(app).buttons["Keep editing"].tap()
    XCTAssertTrue(name.waitForValue("Big day") && !movement.exists)
    XCTAssertTrue(app.buttons["builder-movement-bench-press"].exists)

    openTheWorkoutsLink(app).buttons["Discard"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 10))
    XCTAssertFalse(name.exists)
  }

  private func launchHidingTheWorkout() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "workout-planned", "-onboarding-appearance", "dark"]
    app.launch()
    app.chooseFromWorkoutTitle("Hide Workout")
    return app
  }

  // The Live Activity's link opened over the form in front, and the question it raises.
  private func openTheWorkoutsLink(_ app: XCUIApplication) -> XCUIElement {
    XCUIDevice.shared.system.open(URL(string: "windmill://workout")!)
    let open = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Open"]
    if open.waitForExistence(timeout: 3) { open.tap() }
    let question = app.alerts["Discard Changes?"]
    XCTAssertTrue(question.waitForExistence(timeout: 10))
    return question
  }

  // A note typed on a set stays while the sheet is swiped down on it, and saved it stands on that set's row and no other, and
  // in Fix set as it opens again.
  func testANoteWrittenOnASetOutlivesASwipeAndStandsOnItsRow() {
    let app = launchTypingTheRack()
    app.buttons["workout-log"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    let set = app.loggedSet(2)
    XCTAssertTrue(set.waitForExistence(timeout: 5)); set.tap()
    let note = app.descendants(matching: .any)["workout-fix-note"]
    XCTAssertTrue(note.waitForExistence(timeout: 5)); note.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    note.typeText("Smooth last rep")
    XCTAssertTrue(note.waitForValue("Smooth last rep"))

    let title = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.midX, dy: app.buttons["workout-fix-save"].frame.midY))
    title.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
    XCTAssertFalse(note.waitForNonExistence(timeout: 2), "A set's words are not swiped away")
    XCTAssertTrue(note.waitForValue("Smooth last rep"))

    app.buttons["workout-fix-save"].tap()
    XCTAssertTrue(note.waitForNonExistence(timeout: 5))
    XCTAssertTrue(set.waitForLabel("Set 2, logged, 100 kilograms, 5 reps, Smooth last rep"))
    XCTAssertEqual(app.loggedSet(1).label, "Set 1, logged, 100 kilograms, 5 reps")
    set.tap()
    XCTAssertTrue(note.waitForExistence(timeout: 5) && note.waitForValue("Smooth last rep"))
  }

  // Fix set's load emptied and saved keeps the set's load: only a readable value replaces it.
  func testFixSetSavesTheOpeningLoadWhenTheFieldIsEmptied() {
    let app = launchTypingTheRack()
    app.buttons["workout-log"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    let set = app.loggedSet(2)
    XCTAssertTrue(set.waitForExistence(timeout: 5))
    XCTAssertEqual(set.label, "Set 2, logged, 100 kilograms, 5 reps")
    set.tap()
    let field = app.textFields["workout-fix-load"]
    XCTAssertTrue(field.waitForExistence(timeout: 5)); field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    field.typeText("1")
    XCTAssertTrue(field.waitForValue("1"))
    field.typeText(XCUIKeyboardKey.delete.rawValue)
    XCTAssertTrue(field.waitForValue("Load"), "An empty field reads its placeholder")
    app.buttons["workout-fix-save"].tap()
    XCTAssertTrue(field.waitForNonExistence(timeout: 5))
    XCTAssertTrue(set.waitForLabel("Set 2, logged, 100 kilograms, 5 reps"))
  }

  // Fix set's load opens selected each time it is tapped into, so the first key replaces the load it shows.
  func testFixSetLoadOpensSelectedSoTheFirstKeyReplacesIt() {
    let app = launchTypingTheRack()
    app.buttons["workout-log"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    let set = app.loggedSet(2)
    XCTAssertTrue(set.waitForExistence(timeout: 5)); set.tap()
    let field = app.textFields["workout-fix-load"]
    XCTAssertTrue(field.waitForExistence(timeout: 5) && field.waitForValue("100")); field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    field.typeText("95")
    XCTAssertTrue(field.waitForValue("95"))
    let note = app.descendants(matching: .any)["workout-fix-note"]
    XCTAssertTrue(note.waitForExistence(timeout: 5)); note.tap()
    XCTAssertTrue(field.waitForValue("95"))
    field.tap()
    field.typeText("90")
    XCTAssertTrue(field.waitForValue("90"))
    app.buttons["workout-fix-save"].tap()
    XCTAssertTrue(field.waitForNonExistence(timeout: 5))
    XCTAssertTrue(set.waitForLabel("Set 2, logged, 90 kilograms, 5 reps"))
  }
}
