import XCTest

@MainActor final class ShellFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // A flow that taps what the room shows for a time, a band or a completed row in its place, launches with each standing ten
  // minutes (`-band-stands`), so a slow runner cannot outlast it; a flow that watches one leave launches without it.
  func launch(_ board: String, standing: Bool = false) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board] + (standing ? ["-band-stands", "600"] : [])
    app.launch()
    return app
  }

  // The room menu holds the rooms, then You.
  func switchRoom(_ room: String, in app: XCUIApplication) {
    let viewport = app.frame
    let menu = app.buttons.matching(NSPredicate(format: "identifier == %@ AND enabled == true", "room-menu")).first
    XCTAssertTrue(menu.waitForExistence(timeout: 10))
    XCTAssertTrue(menu.wait(for: \.isHittable, toEqual: true, timeout: 5))
    menu.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.1)
    let item = app.roomItem(room)
    XCTAssertTrue(item.waitForExistence(timeout: 5))
    XCTAssertTrue(app.roomItem("Journal").exists && app.roomItem("Gym").exists && app.roomItem("Roadmap").exists && app.youItem.exists)
    let visibleItem = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
      guard let snapshot = try? item.snapshot() else { return false }
      return snapshot.isEnabled && !snapshot.frame.isEmpty && viewport.contains(snapshot.frame)
    }, object: item)
    // A loaded runner takes up to five seconds for one snapshot of a menu still presenting, so the wait allows two.
    XCTAssertEqual(XCTWaiter.wait(for: [visibleItem], timeout: 10), .completed)
    item.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.1)
    let selected = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "room-menu", room)).first
    XCTAssertTrue(selected.waitForExistence(timeout: 10))
    XCTAssertEqual(menu.label, room)
  }

  func assertGym(_ app: XCUIApplication) {
    XCTAssertTrue(app.descendants(matching: .any)["gym-coach"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["coach-setup-screenshot"].waitForExistence(timeout: 5))
    XCTAssertEqual(app.buttons["room-menu"].label, "Gym")
    XCTAssertTrue(app.tabBars.buttons["Routines"].exists)
    XCTAssertTrue(app.tabBars.buttons["The log"].exists)
    XCTAssertTrue(app.tabBars.buttons["Coach"].exists)
    XCTAssertTrue(app.tabBars.buttons["Coach"].isSelected)
  }

  // Each room keeps what it holds while the other is open, and the room last opened is the one a relaunch opens.
  func testRoomsSwitchAndTheLastRoomPersistsAcrossRelaunch() {
    let app = launch("shell-last-room")
    let editor = app.textViews["journal-editor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    let page = editor.value as? String
    switchRoom("Gym", in: app)
    assertGym(app)
    let log = app.descendants(matching: .any)["gym-log"]
    XCTAssertTrue(app.tap({ app.tabBars.buttons["The log"].tap() }, until: { log.waitForExistence(timeout: 5) }))
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-coach"].waitForExistence(timeout: 5))
    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    assertGym(app)
    switchRoom("Journal", in: app)
    XCTAssertTrue(editor.waitForExistence(timeout: 5))
    XCTAssertEqual(editor.value as? String, page)
    XCTAssertFalse(app.tabBars.firstMatch.exists)
    app.terminate()
    app.launch()
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    XCTAssertEqual(app.buttons["room-menu"].label, "Journal")
    XCTAssertEqual(editor.value as? String, page)
  }

  // The room menu (Shell · iOS S.11, S.12): Journal, Gym, Roadmap, then You, which says that syncing is paused only while
  // it waits on the person, and opens its sheet.
  func testTheRoomMenuEndsInYouWhichSaysWhenSyncingIsPaused() {
    for (board, pauses) in [("shell-last-room", false), ("update-required", true)] {
      let app = launch(board)
      if pauses {
        let keepWorking = app.alerts["Update required"].buttons["Keep working on this phone"]
        XCTAssertTrue(keepWorking.waitForExistence(timeout: 20))
        keepWorking.tap()
      }
      let menu = app.buttons["room-menu"]
      XCTAssertTrue(menu.waitForHittable())
      XCTAssertEqual(menu.label, "Journal")
      menu.tap()

      let items = [app.roomItem("Journal"), app.roomItem("Gym"), app.roomItem("Roadmap"), app.youItem]
      XCTAssertTrue(items[3].waitForHittable(timeout: 10))
      XCTAssertEqual(items.map(\.frame.minY), items.map(\.frame.minY).sorted(), "the rooms stand in their order, You after them")
      XCTAssertEqual(items[3].label, pauses ? "You, Syncing paused" : "You")
      items[3].tap()
      XCTAssertTrue(app.navigationBars["You"].waitForExistence(timeout: 10))
      app.terminate()
    }
  }

  // Shell · iOS S.4, S.5: a paused account signs in again on a step over You, which stays: its status turns and the act goes.
  func testAPausedAccountSignsInAgainOverYou() {
    let app = launch("auth-paused")
    app.openYou()
    let again = app.buttons["sign-in-again"]
    XCTAssertTrue(app.staticTexts["Syncing paused"].waitForExistence(timeout: 30))
    XCTAssertFalse(app.buttons["account-plan"].exists, "Windmill One waits until the account is back")
    XCTAssertTrue(again.waitForHittable(timeout: 10)); again.tap()

    XCTAssertTrue(app.buttons["email-sign-in"].waitForHittable(timeout: 10))
    XCTAssertTrue(app.staticTexts["sam@example.com"].exists, "the step names the account it is for")
    app.buttons["email-sign-in"].tap()
    let email = app.textFields["email-address"], code = app.textFields["email-code"]
    XCTAssertTrue(email.waitForExistence(timeout: 5)); email.tap(); email.typeText("sam@example.com")
    XCTAssertTrue(email.waitForValue("sam@example.com"))
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 10)); code.tap(); code.typeText("482913")

    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.navigationBars["You"].exists && !again.exists && !code.exists)
    XCTAssertTrue(app.buttons["account-plan"].waitForExistence(timeout: 10))
    app.closeYou()
  }

  // Where to start? draws a window a room on one line, Roadmap, Journal and Gym from the left, each one element named by its room, and each opens its room.
  func testEachWindowOnWhereToStartOpensItsRoom() {
    for room in ["Roadmap", "Journal", "Gym"] {
      let app = launch("shell-anonymous")
      let windows = ["open-roadmap", "open-journal", "open-gym"].map { app.buttons[$0] }
      XCTAssertTrue(windows[0].waitForExistence(timeout: 30))
      XCTAssertEqual(windows.map(\.label), ["Roadmap", "Journal", "Gym"])
      let frames = windows.map(\.frame)
      XCTAssertTrue(frames[0].maxX < frames[1].minX && frames[1].maxX < frames[2].minX)
      XCTAssertEqual(frames.map(\.minY), [frames[0].minY, frames[0].minY, frames[0].minY])
      XCTAssertEqual(frames.map(\.size), [frames[0].size, frames[0].size, frames[0].size])
      app.buttons["open-" + room.lowercased()].tap()
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "room-menu", room)).first.waitForExistence(timeout: 15))
      XCTAssertFalse(app.staticTexts["Where to start?"].exists)
      app.terminate()
    }
  }

  // Sign in stands under the windows, as wide as the screen less its 24 pt margins, and opens the account sheet; at an accessibility text size the rooms are rows in a column that scrolls, and Sign in stands whole at the foot of the screen, where the column's end comes to rest above it.
  func testSignInStandsUnderTheWindowsAndAtTheFootOfTheScreenUnderTheRows() {
    let app = launch("shell-anonymous")
    let rooms = ["open-roadmap", "open-journal", "open-gym"].map { app.buttons[$0] }
    let signIn = app.buttons["Sign in"]
    XCTAssertTrue(signIn.waitForExistence(timeout: 30))
    XCTAssertTrue(rooms[0].frame.maxY < signIn.frame.minY)
    XCTAssertEqual(signIn.frame.minX, 24, accuracy: 0.5)
    XCTAssertEqual(signIn.frame.width, app.frame.width - 48, accuracy: 0.5)
    signIn.tap()
    XCTAssertTrue(app.staticTexts["Pick up where you left off"].waitForExistence(timeout: 10))
    app.terminate()
    app.launchArguments += ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
    app.launch()
    XCTAssertTrue(rooms[0].waitForExistence(timeout: 30))
    XCTAssertEqual(rooms.map(\.label), ["Roadmap", "Journal", "Gym"])
    let frames = rooms.map(\.frame)
    XCTAssertTrue(frames[0].maxY < frames[1].minY && frames[1].maxY < frames[2].minY)
    XCTAssertEqual(frames.map(\.minX), [16, 16, 16])
    XCTAssertEqual(frames.map(\.width), [app.frame.width - 32, app.frame.width - 32, app.frame.width - 32])
    let pinned = signIn.frame
    XCTAssertEqual(pinned.minX, 24, accuracy: 0.5)
    XCTAssertEqual(pinned.width, app.frame.width - 48, accuracy: 0.5)
    XCTAssertTrue(pinned.maxY < app.frame.maxY - 16 && signIn.isHittable)
    XCTAssertTrue(frames[2].maxY > pinned.minY)
    app.swipeUp()
    app.swipeUp()
    XCTAssertEqual(signIn.frame, pinned)
    XCTAssertTrue(rooms[2].frame.maxY < pinned.minY)
    signIn.tap()
    XCTAssertTrue(app.staticTexts["Pick up where you left off"].waitForExistence(timeout: 10))
  }

  // Where to start? and Roadmap · iOS 01.2 and 01.5: the Roadmap window, the empty room with New Roadmap, three rooms, and a relaunch.
  func testTheRoadmapWindowOpensTheRoomOnAPhoneWithNoRoadmap() {
    let app = launch("shell-anonymous")
    let window = app.buttons["open-roadmap"]
    XCTAssertTrue(window.waitForExistence(timeout: 30))
    XCTAssertTrue(app.buttons["open-journal"].exists && app.buttons["open-gym"].exists)
    XCTAssertTrue(app.staticTexts["Your roadmap, journal and training, no account needed."].exists)
    XCTAssertEqual(window.label, "Roadmap")
    window.tap()
    XCTAssertTrue(app.staticTexts["No roadmaps yet"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Plan a goal as steps that unlock each other."].exists)
    XCTAssertEqual(app.buttons["room-menu"].label, "Roadmap")
    XCTAssertTrue(app.buttons["roadmap-new"].isEnabled)
    XCTAssertFalse(app.buttons["roadmap-new-step"].exists || app.tabBars.firstMatch.exists)
    switchRoom("Gym", in: app)
    assertGym(app)
    switchRoom("Roadmap", in: app)
    XCTAssertTrue(app.staticTexts["No roadmaps yet"].waitForExistence(timeout: 10))
    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.staticTexts["No roadmaps yet"].waitForExistence(timeout: 30))
    XCTAssertEqual(app.buttons["room-menu"].label, "Roadmap")
  }

  // Roadmap · iOS F.1: the account's roadmap on its Board: Up next with a ring to each step, Locked quiet under it, Done
  // one line, the Graph's button in the bar, and Ask Coach and New Step at the foot, with no Find until past thirty steps.
  func assertLearnToSailBoard(_ app: XCUIApplication, subtitle: String = "3 of 8 done", file: StaticString = #filePath,
                              line: UInt = #line) {
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30), file: file, line: line)
    XCTAssertEqual(app.buttons["room-menu"].label, "Roadmap", file: file, line: line)
    XCTAssertTrue(app.navigationBars["Learn to sail"].exists, file: file, line: line)
    XCTAssertTrue(app.staticTexts[subtitle].waitForExistence(timeout: 5), file: file, line: line)
    XCTAssertEqual([app.roadmapGroup("upNext").label, app.roadmapGroup("locked").label], ["Up next, 2", "Locked, 3"], file: file, line: line)
    XCTAssertEqual(stepRows(app), ["Read the wind, Unlocks Leave the dock", "Tie a bowline", "Leave the dock, 1 to go", "Sail a triangle, 2 to go",
                                   "Sail solo, 4 to go"], file: file, line: line)
    let rings = app.buttons.matching(identifier: "roadmap-ring")
    XCTAssertEqual((0..<rings.count).map { rings.element(boundBy: $0).label }, ["Read the wind", "Tie a bowline"], file: file, line: line)
    for control in [app.roadmapView("Graph"), app.buttons["roadmap-ask-coach"], app.buttons["roadmap-new-step"], app.buttons["roadmap-done"]] {
      XCTAssertTrue(control.exists && control.isEnabled, "\(control)", file: file, line: line)
    }
    XCTAssertFalse(app.buttons["roadmap-find"].exists || app.tabBars.firstMatch.exists, file: file, line: line)
  }

  // The Board is the phone's copy: with no network at the next launch it stands as it did. Done's line opens its list (F.7).
  func testAPhoneHoldingLearnToSailShowsItsBoardAndAgainWithNoNetwork() {
    let app = launch("roadmap-learn-to-sail")
    assertLearnToSailBoard(app)
    app.assertTheViewButtonTakesATapAcrossItsCircle()
    app.reach(app.buttons["roadmap-done"]).tap()
    XCTAssertTrue(app.navigationBars["Done"].waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app).map { $0.components(separatedBy: ", ")[0] }, ["Rig the boat", "Name the boat parts", "Choose a sailing course"])
    app.terminate()
    app.launchArguments = ["-board", "roadmap-learn-to-sail", "-restore-board", "-server", "http://127.0.0.1:9", "-offline-fixture", "no-network"]
    app.launch()
    // Roadmap · iOS 10.1: with no connection the subtitle joins Offline to the progress.
    assertLearnToSailBoard(app, subtitle: "3 of 8 done · Offline")
  }

  // Roadmap · iOS F.5 and F.6: a tap on an Up next step's ring completes it, and the row stays in its place with its ring
  // filled, where a second tap takes the mark back.
  func testARingCompletesItsStepWhereItStandsAndASecondTapTakesTheMarkBack() {
    let app = launch("roadmap-learn-to-sail", standing: true)
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let ring = app.roadmapRing("Read the wind"), atRest = stepRows(app)
    XCTAssertEqual(ring.value as? String, "Up next")
    ring.tap()
    XCTAssertTrue(app.staticTexts["4 of 8 done"].waitForExistence(timeout: 10) && ring.waitForValue("Done"))
    XCTAssertEqual(stepRows(app).map { $0.components(separatedBy: ", ")[0] }, atRest.map { $0.components(separatedBy: ", ")[0] })
    ring.tap()
    XCTAssertTrue(app.staticTexts["3 of 8 done"].waitForExistence(timeout: 10) && ring.waitForValue("Up next"))
    XCTAssertEqual(stepRows(app), atRest)
  }

  // Roadmap · iOS F.5 and F.8: only an Up next row slides right to Complete, a full swipe stops at the button, and once its
  // two seconds are over the completed row leaves and what it unlocked stands Up next.
  func testOnlyAnUpNextRowSlidesToCompleteAndTheBoardThenRegroups() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let complete = app.buttons["Complete"]
    // A Locked row has no leading action; where the system takes its slide for a tap, the step's page opens.
    app.roadmapStep("Leave the dock").swipeRight()
    XCTAssertFalse(complete.waitForExistence(timeout: 2), "A Locked step has no leading action")
    if app.stepField("roadmap-step-name").exists { app.navigationBars.buttons.element(boundBy: 0).tap() }
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 5))
    app.roadmapStep("Read the wind").swipeRight()
    XCTAssertTrue(complete.waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["3 of 8 done"].exists, "A full swipe stops at the button and completes nothing")
    complete.tap()
    XCTAssertTrue(app.staticTexts["4 of 8 done"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.roadmapStep("Read the wind").waitForNonExistence(timeout: 10), "The completed row leaves once its two seconds are over")
    XCTAssertTrue(app.roadmapRing("Leave the dock").waitForExistence(timeout: 5))
    XCTAssertEqual(app.roadmapStep("Leave the dock").label, "Leave the dock, Unlocks Sail a triangle")
    XCTAssertEqual([app.roadmapGroup("upNext").label, app.roadmapGroup("locked").label], ["Up next, 2", "Locked, 2"])
  }

  // Roadmap · iOS F.8 and F.9: Delete, from the row's slide or its long press, asks once on the row and says it is final;
  // closed unanswered it deletes nothing, and answered the step is gone, at the next launch too.
  func testDeletingAStepAsksOnceOnItsRowAndIsFinal() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let tie = app.roadmapStep("Tie a bowline")
    let delete = app.buttons["Delete"], confirm = app.buttons["Delete Step"]
    tie.swipeLeft()
    XCTAssertTrue(delete.waitForExistence(timeout: 5))
    XCTAssertTrue(tie.exists, "A full swipe stops at the button and deletes nothing")
    delete.tap()
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["Delete Tie a bowline?"].exists && app.staticTexts["You can’t undo this."].exists)
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
    XCTAssertTrue(confirm.waitForNonExistence(timeout: 5))
    XCTAssertTrue(tie.exists && app.staticTexts["3 of 8 done"].exists)

    // The menu lists what this build can do to the step: a Locked step has no Complete.
    app.roadmapStep("Leave the dock").press(forDuration: 1)
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    XCTAssertTrue(["Add Next Step", "Ask Coach", "Edit", "Open in Graph", "Select"].allSatisfy { app.buttons[$0].exists } && !app.buttons["Complete"].exists)
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
    XCTAssertTrue(confirm.waitForNonExistence(timeout: 5))
    tie.press(forDuration: 1)
    XCTAssertTrue(app.buttons["Complete"].waitForExistence(timeout: 5))
    confirm.tap()
    XCTAssertTrue(app.staticTexts["Delete Tie a bowline?"].waitForExistence(timeout: 5))
    confirm.tap()
    XCTAssertTrue(app.staticTexts["3 of 7 done"].waitForExistence(timeout: 10) && tie.waitForNonExistence(timeout: 5))
    XCTAssertFalse(app.buttons["roadmap-band"].exists)

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.staticTexts["3 of 7 done"].waitForExistence(timeout: 30))
    XCTAssertFalse(tie.exists)
  }

  // The labels of the step rows on screen, in order.
  // Read from one snapshot of the screen, not one query a row: a slow runner spent three seconds on two rows queried one
  // by one.
  func stepRows(_ app: XCUIApplication) -> [String] {
    func rows(_ element: any XCUIElementSnapshot) -> [String] {
      (element.identifier == "roadmap-step" ? [element.label] : []) + element.children.flatMap(rows)
    }
    guard let screen = try? app.snapshot() else { return [] }
    return rows(screen)
  }

  // Roadmap · iOS 01.1, S.1, S.3 and S.7: a Board row opens its step's page, read whole from the phone's copy: its line says
  // what finishing it unlocks and unfolds in place into the steps it requires and opens, whose rows open their steps on the
  // same stack; a Locked step keeps the ones it waits for in view, and has nothing at its foot but Coach.
  func testABoardRowOpensItsStepsPageAndItsRowsOpenTheirSteps() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let status = app.stepField("roadmap-step-status")
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertEqual(status.label, "Up next, Sky · Unlocks Leave the dock")
    XCTAssertEqual(app.stepField("roadmap-step-description").words, "Learn to spot shifts in wind direction from the water, the telltales and the flag.")
    XCTAssertEqual(app.stepField("roadmap-step-link").label, "Beaufort wind scale")
    XCTAssertEqual(stepRows(app), [])
    XCTAssertTrue(app.buttons["roadmap-complete"].isEnabled && app.buttons["roadmap-ask-coach"].exists && app.buttons["roadmap-step-more"].exists)
    XCTAssertFalse(app.navigationBars.staticTexts["Read the wind"].firstMatch.isDrawn, "The bar carries no title while the name is on the page")
    XCTAssertTrue(app.stepField("roadmap-new-subtask").exists && !app.stepField("roadmap-note").exists)
    for absent in [app.buttons["roadmap-new-step"], app.buttons["History"], app.buttons["Open Roadmap"], app.buttons["roadmap-edit-save"]] {
      XCTAssertFalse(absent.exists)
    }
    XCTAssertFalse(app.tabBars.firstMatch.exists)

    status.tap()
    XCTAssertTrue(app.stepField("roadmap-step-opens").waitForExistence(timeout: 5))
    XCTAssertEqual([app.stepField("roadmap-step-requires").label, app.stepField("roadmap-step-opens").label], ["Requires", "Opens"])
    XCTAssertEqual(stepRows(app), ["Sky, Name the boat parts, Done", "Build, Leave the dock, 1 to go"])
    app.roadmapStep("Leave the dock").tap()
    XCTAssertTrue(app.roadmapStepPage("Leave the dock"))
    XCTAssertEqual(status.label, "Locked, Build · Needs Read the wind")
    XCTAssertEqual(stepRows(app), ["Sky, Read the wind, Up next"])
    XCTAssertFalse(app.buttons["roadmap-complete"].exists, "A Locked step has no Complete")
    status.tap()
    XCTAssertTrue(app.stepField("roadmap-step-opens").waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app), ["Sky, Read the wind, Up next", "Build, Rig the boat, Done", "Learn, Sail a triangle, 2 to go"])

    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    assertLearnToSailBoard(app)
  }

  // Roadmap · iOS S.4 and S.5: Complete on a step's page keeps the page, says what opened, and stands for a moment as the
  // Reset that takes it back; then the foot is Coach's. A Done step's Reset is in its … menu, which says what it locks, and
  // asks nothing.
  func testCompletingAndResettingAStepOnItsPageKeepThePage() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let status = app.stepField("roadmap-step-status"), more = app.buttons["roadmap-step-more"]
    let complete = app.buttons["roadmap-complete"], back = app.buttons["roadmap-take-back"], reset = app.buttons["roadmap-reset"]
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    complete.tap()
    XCTAssertTrue(status.waitForLabel("Done, Sky · Opened Leave the dock", timeout: 10))
    XCTAssertTrue(back.waitForNonExistence(timeout: 10) && !complete.exists && app.buttons["roadmap-ask-coach"].exists)
    more.tap()
    XCTAssertTrue(reset.waitForExistence(timeout: 5))
    XCTAssertEqual(reset.label, "Reset, Returns 1 step to Locked")
    reset.tap()
    XCTAssertTrue(status.waitForLabel("Up next, Sky · Unlocks Leave the dock", timeout: 10) && complete.waitForExistence(timeout: 5))

    status.tap()
    XCTAssertTrue(app.roadmapStep("Name the boat parts").waitForHittable())
    app.roadmapStep("Name the boat parts").tap()
    XCTAssertTrue(app.roadmapStepPage("Name the boat parts"))
    XCTAssertEqual(status.label, "Done, Sky · Opened 3 steps")
    status.tap()
    XCTAssertTrue(app.stepField("roadmap-step-opens").waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app), ["Build, Choose a sailing course, Done", "Build, Rig the boat, Done", "Sky, Read the wind, Up next", "Learn, Tie a bowline, Up next"])
    XCTAssertFalse(complete.exists || back.exists)
  }

  // Roadmap · iOS S.11 and 03.9: the … menu holds what a person does once in a while and ends in Delete Step, which asks on
  // the … button and says it is final; answered, the room stands on the Board without the step. The roadmap's one starting step's menu
  // has no Delete Step.
  func testDeletingAStepFromItsPageAsksThereAndReturnsToTheBoard() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let more = app.buttons["roadmap-step-more"], confirm = app.buttons["Delete Step"]
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertEqual(more.label, "More")
    more.tap()
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    XCTAssertTrue(["Add Next Step", "Edit Details", "Open in Graph", "History"].allSatisfy { app.buttons[$0].exists })
    XCTAssertFalse(app.buttons["Copy Link"].exists || app.buttons["Reset"].exists)
    confirm.tap()
    XCTAssertTrue(app.staticTexts["Delete Read the wind?"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["You can’t undo this."].exists)
    // The question closed unanswered deletes nothing and leaves the page.
    app.cancelConfirmation()
    XCTAssertTrue(confirm.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))

    more.tap()
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    confirm.tap()
    XCTAssertTrue(app.staticTexts["Delete Read the wind?"].waitForExistence(timeout: 5))
    confirm.tap()
    XCTAssertTrue(app.staticTexts["3 of 7 done"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.roadmapStep("Read the wind").exists)

    for step in ["Tie a bowline", "Name the boat parts", "Choose a sailing course"] {
      XCTAssertTrue(app.roadmapStep(step).waitForHittable(timeout: 5))
      app.roadmapStep(step).tap()
      XCTAssertTrue(app.roadmapStepPage(step))
      app.stepField("roadmap-step-status").tap()
    }
    more.tap()
    XCTAssertTrue(app.buttons["Open in Graph"].waitForExistence(timeout: 5))
    XCTAssertFalse(confirm.exists, "The roadmap's one starting step offers no Delete")
    XCTAssertTrue(app.buttons["roadmap-reset"].exists)
  }

  // Roadmap · iOS S.1, at AX3, where a page with a note, links and subtasks is longer than the screen: the bar takes the
  // step's name once the name has scrolled away, and gives it back.
  func testAStepsNameTakesTheBarOnceItHasScrolledAway() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "roadmap-workspace", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"]
    app.launch()
    XCTAssertTrue(app.roadmapGroup("upNext").waitForExistence(timeout: 30))
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    let inBar = app.navigationBars.staticTexts["Read the wind"].firstMatch
    XCTAssertFalse(inBar.isDrawn)
    app.swipeUp()
    XCTAssertTrue(inBar.wait(for: \.isDrawn, toEqual: true, timeout: 5))
    // A swipe's reach depends on its speed, so one swipe down can leave the name still under the bar.
    XCTAssertTrue(app.tap({ app.swipeDown() }, until: { inBar.wait(for: \.isDrawn, toEqual: false, timeout: 5) }), "The page must come back to its top")
  }

  // Roadmap · iOS S.13, S.14, S.10 and 02.2, on a phone never signed in and on its copy alone: a roadmap is made; New Step
  // adds a step and then a second that requires the first, each shown on the Board; the second is renamed where its name
  // stands on its page; the first is completed; and a relaunch finds all of it.
  func testStepsAreMadeLinkedRenamedAndCompletedSignedOutAndFoundAfterARelaunch() {
    let app = launch("roadmap-empty")
    let roadmapName = app.textFields["roadmap-new-name"], create = app.buttons["roadmap-new-step-create"], line = app.stepField("roadmap-new-step-line")
    XCTAssertTrue(app.buttons["roadmap-new"].waitForExistence(timeout: 30))
    app.buttons["roadmap-new"].tap()
    XCTAssertTrue(roadmapName.waitForExistence(timeout: 10))
    roadmapName.tap()
    roadmapName.typeText("Learn to cook")
    XCTAssertTrue(app.buttons["roadmap-new-create"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    app.buttons["roadmap-new-create"].tap()
    XCTAssertTrue(app.staticTexts["0 of 1 done"].waitForExistence(timeout: 10))

    var name = app.openNewStep()
    XCTAssertTrue(app.navigationBars["New Step"].exists && !create.isEnabled && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    XCTAssertEqual([name.placeholderValue, line.label], ["Name this step", "Up next, Lands in Up next"])
    name.typeText("Buy a knife")
    XCTAssertTrue(create.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    create.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5) && app.staticTexts["0 of 2 done"].waitForExistence(timeout: 5))

    name = app.openNewStep()
    name.typeText("Chop an onion")
    line.tap()
    app.chooseStep("Buy a knife", in: "Requires")
    XCTAssertEqual(app.stepPlace("requires").label, "Requires, Buy a knife")
    XCTAssertEqual(line.label, "Locked, Lands in Locked · Needs Buy a knife")
    create.tap()
    XCTAssertTrue(app.staticTexts["0 of 3 done"].waitForExistence(timeout: 10))
    XCTAssertEqual([app.roadmapGroup("upNext").label, app.roadmapGroup("locked").label], ["Up next, 2", "Locked, 1"])
    XCTAssertEqual(app.roadmapStep("Chop an onion").label, "Chop an onion, 1 to go")

    app.roadmapStep("Chop an onion").tap()
    XCTAssertTrue(app.roadmapStepPage("Chop an onion"))
    name = app.stepField("roadmap-step-name")
    name.tapPastItsWords()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    name.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "two onions")
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(app.buttons["roadmap-edit-save"].waitForNonExistence(timeout: 5) && app.roadmapStepPage("Chop two onions"))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.roadmapStep("Chop two onions").waitForExistence(timeout: 5))

    app.roadmapStep("Buy a knife").swipeRight()
    XCTAssertTrue(app.buttons["Complete"].waitForExistence(timeout: 5))
    app.buttons["Complete"].tap()
    XCTAssertTrue(app.staticTexts["1 of 3 done"].waitForExistence(timeout: 10))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.navigationBars["Learn to cook"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["1 of 3 done"].exists)
    XCTAssertTrue(app.roadmapGroup("upNext").label == "Up next, 2" && app.buttons["roadmap-done"].exists)
    app.roadmapStep("Chop two onions").tap()
    XCTAssertTrue(app.roadmapStepPage("Chop two onions"))
    app.stepField("roadmap-step-status").tap()
    XCTAssertTrue(app.stepField("roadmap-step-requires").waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app), ["Sky, Buy a knife, Done"])
  }

  // Roadmap · iOS S.13 to S.15, as the sheet comes up over the keyboard and at the largest text: the line that says where
  // the step lands stands clear of Create, and a tap on it unfolds the rows, whose Requires opens its list. No step is
  // created on the way.
  func testATapOnNewStepsLineOpensItsRowsAndCreatesNothing() {
    for size in ["UICTContentSizeCategoryL", "UICTContentSizeCategoryAccessibilityXXXL"] {
      let app = XCUIApplication()
      app.launchArguments = ["-model-server", "-board", "roadmap-learn-to-sail", "-UIPreferredContentSizeCategoryName", size]
      app.launch()
      XCTAssertTrue(app.staticTexts["3 of 8 done"].waitForExistence(timeout: 30))

      let name = app.openNewStep(), line = app.stepField("roadmap-new-step-line")
      XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
      name.typeText("Reefing basics")
      XCTAssertFalse(line.frame.intersects(app.buttons["roadmap-new-step-create"].frame), size)
      line.tap()
      app.reach(app.stepPlace("requires")).tap()
      XCTAssertTrue(app.roadmapChoice("Read the wind").waitForExistence(timeout: 5), size)
      app.leaveStepList("Requires")

      app.buttons["roadmap-new-step-close"].tap()
      XCTAssertTrue(name.waitForNonExistence(timeout: 5), size)
      XCTAssertTrue(app.staticTexts["3 of 8 done"].exists && !app.roadmapStep("Reefing basics").exists, size)
    }
  }

  // Roadmap · iOS S.13 to S.15: New Step is a name, a description and one line, and Create waits for a name; the line
  // unfolds the five rows that place the step and answers each choice; a step that would close a loop is not offered, and
  // the list's last line says why; the close asks once a description is typed, and a tap outside keeps it; words left
  // under a closed app come back with the sheet; and Create shows the step on the Board.
  func testNewStepUnfoldsFromItsLineKeepsItsWordsAndAsksBeforeTheyGo() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let create = app.buttons["roadmap-new-step-create"], close = app.buttons["roadmap-new-step-close"], discard = app.buttons.matching(identifier: "roadmap-discard").first
    let line = app.stepField("roadmap-new-step-line"), description = app.stepField("roadmap-new-step-description")
    var name = app.openNewStep()
    XCTAssertFalse(create.isEnabled || app.stepPlace("kind").exists || app.buttons["Delete Step"].exists)
    close.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5), "A sheet with nothing on it closes at once")

    name = app.openNewStep()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Reefing basics\n")
    description.typeText("Reduce sail early.")
    XCTAssertTrue(description.waitForValue("Reduce sail early.") && name.value as? String == "Reefing basics")
    line.tap()
    XCTAssertTrue(app.stepPlace("kind").waitForHittable(timeout: 5))
    XCTAssertEqual(["requires", "opens", "roadmap", "links"].map { app.stepPlace($0).label }, ["Requires, None", "Opens, None", "Roadmap, None", "Links, None"])
    app.chooseStepKind("Learn")
    app.chooseStep("Read the wind", in: "Requires")
    app.chooseStep("Leave the dock", in: "Opens")
    XCTAssertEqual([app.stepPlace("requires").label, app.stepPlace("opens").label], ["Requires, Read the wind", "Opens, Leave the dock"])
    XCTAssertEqual(line.label, "Locked, Lands in Locked · Needs Read the wind")

    app.stepPlace("requires").tap()
    XCTAssertTrue(app.roadmapChoice("Read the wind").waitForExistence(timeout: 5) && app.roadmapChoice("Read the wind").isSelected)
    XCTAssertFalse(app.roadmapChoice("Leave the dock").exists)
    XCTAssertTrue(app.stepField("roadmap-choices-blocked").label.contains("3 come after this"))
    app.leaveStepList("Requires")

    close.tap()
    XCTAssertTrue(discard.waitForExistence(timeout: 5) && app.staticTexts["Discard Step?"].exists)
    app.cancelConfirmation()
    XCTAssertTrue(discard.waitForNonExistence(timeout: 5) && name.exists)
    XCUIDevice.shared.press(.home)
    XCTAssertTrue(app.wait(for: .runningBackgroundSuspended, timeout: 15) || app.wait(for: .runningBackground, timeout: 5))
    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.staticTexts["3 of 8 done"].waitForExistence(timeout: 30))
    name = app.openNewStep()
    XCTAssertTrue(name.waitForValue("Reefing basics") && description.value as? String == "Reduce sail early.")
    XCTAssertEqual(line.label, "Locked, Lands in Locked · Needs Read the wind")
    create.tap()
    XCTAssertTrue(app.roadmapStep("Reefing basics").waitForExistence(timeout: 10))
    XCTAssertEqual(app.roadmapStep("Reefing basics").label, "Reefing basics, 1 to go")
    XCTAssertTrue(app.staticTexts["3 of 9 done"].exists)

    name = app.openNewStep()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Tack\n")
    description.typeText("Turn through the wind.")
    close.tap()
    XCTAssertTrue(discard.waitForHittable(timeout: 5))
    discard.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5) && app.staticTexts["3 of 9 done"].exists)
  }

  // Roadmap · iOS S.11 and S.12: Edit Details raises a step's name and where it sits over its page; a pick is written at
  // once, the page under it reading the same, and a new name with the check.
  func testDetailsWriteAPickAtOnceAndANameOnTheCheck() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let status = app.stepField("roadmap-step-status"), name = app.stepField("roadmap-step-details-name")
    app.roadmapStep("Tie a bowline").tap()
    XCTAssertTrue(app.roadmapStepPage("Tie a bowline"))
    app.openStepDetails()
    XCTAssertEqual([name.value as? String, app.stepPlace("kind").value as? String], ["Tie a bowline", "Learn"])
    XCTAssertEqual(["requires", "opens", "roadmap", "links"].map { app.stepPlace($0).label },
                   ["Requires, Name the boat parts", "Opens, Sail solo", "Roadmap, None", "Links, None"])
    XCTAssertTrue(app.stepPlace("links").isHittable, "The sheet stands as tall as its rows")
    app.chooseStepKind("Plum")
    app.chooseStep("Read the wind", in: "Requires")
    XCTAssertEqual(app.stepPlace("requires").label, "Requires, Name the boat parts, Read the wind")
    name.tapPastItsWords()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    name.typeText(" fast")
    app.closeStepDetails()
    XCTAssertTrue(app.roadmapStepPage("Tie a bowline fast") && status.waitForLabel("Locked, Plum · Needs Read the wind", timeout: 10))
    status.tap()
    XCTAssertTrue(app.roadmapStep("Name the boat parts").waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app), ["Sky, Read the wind, Up next", "Sky, Name the boat parts, Done", "Milestone, Sail solo, 4 to go"])
  }

  // The labels of the roadmaps' rows on screen in All Roadmaps, in order.
  func listedRoadmaps(_ app: XCUIApplication) -> [String] {
    let rows = app.buttons.matching(identifier: "roadmap-listed")
    return (0..<rows.count).map { rows.element(boundBy: $0).label }
  }

  // Roadmap · iOS 01.5, 01.6 and 01.9 to 01.11, signed out and on the phone's copy alone: New Roadmap names one beside
  // Start from's copied plan and file, with no quest, Cancel writes nothing and Create plants it with its one step and
  // opens it; Roadmap Details holds its name, whose return commits (F.20); a relaunch opens the roadmap again; and Delete
  // Roadmap there asks once, and leaves the room with no roadmap.
  func testARoadmapIsMadeRenamedReopenedAndDeletedSignedOut() {
    let app = launch("roadmap-empty")
    let new = app.buttons["roadmap-new"], name = app.textFields["roadmap-new-name"], create = app.buttons["roadmap-new-create"]
    XCTAssertTrue(new.waitForExistence(timeout: 30))
    new.tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    XCTAssertEqual(name.placeholderValue, "Name your roadmap")
    XCTAssertTrue(app.navigationBars["New Roadmap"].exists && !create.isEnabled)
    XCTAssertTrue(app.staticTexts["Start from"].exists && app.staticTexts["A Copied Plan"].exists && app.buttons["roadmap-new-file"].exists)
    XCTAssertFalse(app.staticTexts["A Quest"].exists || app.buttons["A Quest"].exists, "The iPhone offers no quest (R-13)")
    app.buttons["roadmap-new-cancel"].tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["No roadmaps yet"].exists)

    new.tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    name.tap()
    name.typeText("Learn to cook")
    XCTAssertTrue(create.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    create.tap()
    XCTAssertTrue(app.navigationBars["Learn to cook"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["0 of 1 done"].waitForExistence(timeout: 5))
    XCTAssertEqual(stepRows(app), ["Learn to cook"])
    XCTAssertEqual(app.roadmapGroup("upNext").label, "Up next, 1")

    let field = app.textFields["roadmap-details-name"]
    app.openRoadmapDetails("Learn to cook")
    XCTAssertTrue(["guide", "kinds", "activity", "order", "paste", "export", "delete"].allSatisfy { app.buttons["roadmap-details-" + $0].exists })
    XCTAssertTrue(field.waitForValue("Learn to cook"))
    field.tap()
    field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 13) + "Cook at home\n")
    XCTAssertTrue(field.waitForValue("Cook at home"))
    app.closeRoadmapDetails()
    XCTAssertTrue(app.navigationBars["Cook at home"].waitForExistence(timeout: 10))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.navigationBars["Cook at home"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["0 of 1 done"].exists)
    XCTAssertEqual(stepRows(app), ["Learn to cook"])

    app.openRoadmapDetails("Cook at home", page: "delete")
    XCTAssertTrue(app.staticTexts["Delete Cook at home?"].waitForExistence(timeout: 5) && app.staticTexts["You can’t undo this."].exists)
    // The question closed unanswered deletes nothing.
    app.cancelConfirmation()
    XCTAssertTrue(app.staticTexts["Delete Cook at home?"].waitForNonExistence(timeout: 5))
    app.buttons["roadmap-details-delete"].tap()
    XCTAssertTrue(app.staticTexts["Delete Cook at home?"].waitForExistence(timeout: 5))
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete Roadmap", "roadmap-details-delete")).first.tap()
    XCTAssertTrue(app.staticTexts["No roadmaps yet"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.navigationBars["Roadmap Details"].waitForNonExistence(timeout: 5))
  }

  // Roadmap · iOS F.18 and 01.4: the title menu leads with the two roadmaps opened last before this one and holds seven
  // items; a roadmap chosen there opens on its Board and is the one a relaunch opens;
  // All Roadmaps lists them in the same order, a row opens its roadmap, and + opens New Roadmap.
  func testTheTitleMenuAndAllRoadmapsOpenARoadmapAndARelaunchOpensItAgain() {
    let app = launch("roadmap-several")
    assertLearnToSailBoard(app)
    app.openRoadmapMenu("Learn to sail")
    // The menu's items, in order, outside the bar, whose title the system may report as a button of the same name.
    let listed = ["Spanish B1", "Become a day skipper", "All Roadmaps…", "Find a Step", "Select Steps", "Share", "Roadmap Details"]
    let named = NSPredicate(format: "label IN %@", listed)
    let items = app.buttons.matching(named)
    let inBar = app.navigationBars.buttons.matching(named).count
    XCTAssertEqual((inBar..<items.count).map { items.element(boundBy: $0).label }, listed)
    app.buttons["Spanish B1"].tap()
    XCTAssertTrue(app.navigationBars["Spanish B1"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["2 of 7 done"].waitForExistence(timeout: 5))
    XCTAssertEqual(Array(stepRows(app).prefix(2)), ["Talk about last weekend, Unlocks Tell a story", "Meet the subjunctive, Unlocks Give advice"])

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.navigationBars["Spanish B1"].waitForExistence(timeout: 30))

    app.openRoadmapMenu("Spanish B1")
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.navigationBars["All Roadmaps"].waitForExistence(timeout: 5))
    XCTAssertEqual(listedRoadmaps(app), ["Learn to sail, 3 of 8 done", "Spanish B1, 2 of 7 done", "Become a day skipper, 1 of 3 done"])
    let rows = app.buttons.matching(identifier: "roadmap-listed")
    XCTAssertEqual((0..<rows.count).map { rows.element(boundBy: $0).isSelected }, [false, true, false])
    XCTAssertFalse(app.searchFields.firstMatch.exists, "The search field stands only past eight roadmaps")
    XCTAssertFalse(app.descendants(matching: .any)["Planted in Public"].exists, "All Roadmaps lists the person's own roadmaps alone")
    XCTAssertFalse(app.buttons["roadmap-new-step"].exists)
    app.buttons["roadmap-list-new"].tap()
    app.buttons["roadmap-list-new-roadmap"].tap()
    XCTAssertTrue(app.textFields["roadmap-new-name"].waitForExistence(timeout: 10))
    app.buttons["roadmap-new-cancel"].tap()
    XCTAssertTrue(app.textFields["roadmap-new-name"].waitForNonExistence(timeout: 5))
    rows.element(boundBy: 2).tap()
    XCTAssertTrue(app.navigationBars["Become a day skipper"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["1 of 3 done"].exists && app.roadmapGroup("upNext").exists)
  }

  // Roadmap · iOS 01.10 and 01.11: Delete Roadmap in Roadmap Details asks once, naming the step of another roadmap that
  // opens this one; answered, the room moves to the next most recent roadmap. A row of All Roadmaps slides to Delete and
  // stops there, asks on the row, and the list stays without it.
  func testDeletingARoadmapAsksOnceAndMovesTheRoomOn() {
    let app = launch("roadmap-several")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let spanish = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-listed", "Spanish B1")).first
    let delete = app.buttons["Delete"]
    app.openRoadmapMenu("Learn to sail")
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.navigationBars["All Roadmaps"].waitForExistence(timeout: 5))
    spanish.swipeLeft()
    XCTAssertTrue(delete.waitForExistence(timeout: 5))
    XCTAssertTrue(spanish.exists, "A full swipe stops at the button and deletes nothing")
    delete.tap()
    XCTAssertTrue(app.staticTexts["Delete Spanish B1?"].waitForExistence(timeout: 5) && app.staticTexts["You can’t undo this."].exists)
    app.buttons["Delete Roadmap"].tap()
    XCTAssertTrue(spanish.waitForNonExistence(timeout: 10) && app.navigationBars["All Roadmaps"].exists)
    XCTAssertEqual(listedRoadmaps(app), ["Learn to sail, 3 of 8 done", "Become a day skipper, 1 of 3 done"])
    app.navigationBars["All Roadmaps"].buttons.element(boundBy: 0).tap()

    app.openRoadmapDetails("Learn to sail", page: "delete")
    XCTAssertTrue(app.staticTexts["Delete Learn to sail?"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["Also removes the step that opens it in Become a day skipper. You can’t undo this."].waitForExistence(timeout: 10))
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete Roadmap", "roadmap-details-delete")).first.tap()
    XCTAssertTrue(app.navigationBars["Become a day skipper"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.navigationBars["Roadmap Details"].waitForNonExistence(timeout: 5))
  }

  // Roadmap · iOS 01.3 and 01.4, on a phone never signed in that holds nine roadmaps: the title menu lists two of
  // them, and past eight All Roadmaps finds a roadmap by its name.
  func testAllRoadmapsFindsARoadmapByNamePastEight() {
    let app = launch("roadmap-many")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let rows = ["Become a day skipper, 1 of 3 done", "Coastal navigation handbook, 3 of 4 done", "Learn to sail, 3 of 8 done", "Learn watercolor, 1 of 2 done",
                "Personal finance reset, 1 of 1 done", "Room makeover, 0 of 1 done", "Run a 10k, 1 of 2 done", "Ship v1, 1 of 2 done", "Spanish B1, 2 of 7 done"]
    app.openRoadmapMenu("Learn to sail")
    // The menu's roadmaps are the buttons of those names outside the bar, whose title the system may report as one.
    let named = NSPredicate(format: "label IN %@", rows.map { $0.components(separatedBy: ", ")[0] })
    XCTAssertEqual(app.buttons.matching(named).count - app.navigationBars.buttons.matching(named).count, 2)
    app.buttons["All Roadmaps…"].tap()
    let search = app.searchFields["Find a roadmap"]
    XCTAssertTrue(search.waitForExistence(timeout: 5))
    XCTAssertEqual(listedRoadmaps(app).sorted(), rows)
    search.tap()
    search.typeText("run ")
    XCTAssertTrue(search.waitForValue("run "))
    XCTAssertTrue(app.buttons.matching(identifier: "roadmap-listed").first.waitForLabel("Run a 10k, 1 of 2 done", timeout: 5))
    XCTAssertEqual(listedRoadmaps(app), ["Run a 10k, 1 of 2 done"])
    app.buttons.matching(identifier: "roadmap-listed").first.tap()
    XCTAssertTrue(app.navigationBars["Run a 10k"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["1 of 2 done"].exists)
  }

  // Roadmap · iOS 02.15 and 01.12: a roadmap with no step asks for the first, and one with every step done shows
  // Done on the Board, under its Share.
  func testTheBoardAtItsEndsAsksForAFirstStepOrShowsDone() {
    let empty = launch("roadmap-no-steps")
    XCTAssertTrue(empty.staticTexts["Your first step"].waitForExistence(timeout: 30))
    XCTAssertTrue(empty.navigationBars["Night sailing"].exists && empty.staticTexts["No steps yet"].exists)
    XCTAssertTrue(empty.staticTexts["Give your roadmap a place to start."].exists)
    XCTAssertTrue(empty.buttons["roadmap-new-step"].isEnabled)
    // 02.15: New Step opens on a roadmap with no step, which has none to require or to open.
    let name = empty.stepField("roadmap-new-step-name")
    empty.buttons["roadmap-first-step"].tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    XCTAssertEqual(empty.stepField("roadmap-new-step-line").label, "Up next, Lands in Up next")
    name.typeText("Sail after dark")
    empty.stepField("roadmap-new-step-line").tap()
    XCTAssertTrue(empty.stepPlace("links").waitForExistence(timeout: 5))
    XCTAssertFalse(empty.stepPlace("requires").isEnabled || empty.stepPlace("opens").isEnabled)
    XCTAssertTrue(empty.buttons["roadmap-new-step-create"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    empty.buttons["roadmap-new-step-create"].tap()
    XCTAssertTrue(empty.staticTexts["0 of 1 done"].waitForExistence(timeout: 10))
    XCTAssertEqual(stepRows(empty), ["Sail after dark"])
    empty.terminate()

    let done = launch("roadmap-all-done")
    XCTAssertTrue(done.staticTexts["All 8 steps done"].waitForExistence(timeout: 30))
    XCTAssertTrue(done.staticTexts["8 of 8 done"].exists && done.staticTexts["Add a step whenever you’re ready."].exists)
    XCTAssertEqual(done.roadmapGroup("done").label, "Done, 8")
    XCTAssertFalse(done.roadmapGroup("upNext").exists || done.roadmapGroup("locked").exists || done.buttons["roadmap-done"].exists)
    XCTAssertTrue(done.roadmapStep("Sail solo").exists)
    done.buttons["roadmap-share"].tap()
    XCTAssertTrue(done.switches["roadmap-share-public"].waitForExistence(timeout: 10))
  }

  // Roadmap · iOS 01.5c, for a read of the phone's copy the room cannot make: it says so, naming the phone, and offers to
  // try again.
  func testARoadmapThePhoneCannotReadSaysSoAndOffersToTryAgain() {
    let app = launch("roadmap-unreadable")
    XCTAssertTrue(app.staticTexts["Couldn’t load this roadmap"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["The copy on this iPhone couldn’t be read."].exists)
    XCTAssertEqual(app.buttons["room-menu"].label, "Roadmap")
    XCTAssertFalse(app.buttons["roadmap-new-step"].exists || app.buttons["roadmap-view"].exists)
    app.buttons["roadmap-try-again"].tap()
    XCTAssertTrue(app.staticTexts["Couldn’t load this roadmap"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["roadmap-try-again"].isEnabled)
  }

  // A write the phone's store cannot commit changes nothing and says nothing: the Board stands as the copy holds it.
  func testAWriteThePhoneCannotCommitLeavesTheBoardAsItWas() {
    let app = launch("roadmap-unwritable")
    XCTAssertTrue(app.roadmapStep("Read the wind").waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["3 of 8 done"].exists)
    app.roadmapStep("Read the wind").swipeRight()
    XCTAssertTrue(app.buttons["Complete"].waitForExistence(timeout: 5))
    app.buttons["Complete"].tap()
    XCTAssertTrue(app.buttons["Complete"].waitForNonExistence(timeout: 5))
    XCTAssertFalse(app.staticTexts["4 of 8 done"].waitForExistence(timeout: 3) || app.buttons["roadmap-band"].exists)
    XCTAssertTrue(app.staticTexts["3 of 8 done"].exists && app.roadmapRing("Read the wind").value as? String == "Up next")
  }

  // 27a–27d: the typed email confirms, the account closes, and Done returns to You signed out over Where to start?.
  func testDeleteAccountLeavesThePhoneSignedOut() {
    let app = launch("24a")
    app.openAccount()
    app.buttons["delete-account"].tap()
    let field = app.textFields["delete-account-email"], confirm = app.buttons["delete-account-confirm"]
    XCTAssertTrue(field.waitForExistence(timeout: 10))
    XCTAssertFalse(confirm.isEnabled)
    field.tap(); field.typeText(" SAM@example.com ")
    XCTAssertTrue(confirm.wait(for: \.isEnabled, toEqual: true, timeout: 5)); confirm.tap()
    XCTAssertTrue(app.staticTexts["Your account is deleted"].waitForExistence(timeout: 20))
    app.buttons["delete-account-done"].tap()
    XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Not signed in"].exists)
    XCTAssertFalse(app.buttons["you-account"].exists, "Signed out there is no account to open")
    app.closeYou()
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 10))
  }
}
