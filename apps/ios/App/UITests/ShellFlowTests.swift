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
    let menu = app.buttons.matching(NSPredicate(format: "identifier == %@ AND enabled == true", "room-menu")).firstMatch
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
    let selected = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "room-menu", room)).firstMatch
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
      XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "room-menu", room)).firstMatch.waitForExistence(timeout: 15))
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
    if app.staticTexts["roadmap-step-name"].exists { app.navigationBars.buttons.element(boundBy: 0).tap() }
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

  // Roadmap · iOS 01.1, 03.1 and 03.5: a Board row opens its step's page, read whole from the phone's copy, whose rows
  // open their steps on the same stack, with the person's workspace under them. What waits for its own screen is not
  // drawn.
  func testABoardRowOpensItsStepsPageAndItsRowsOpenTheirSteps() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let status = app.descendants(matching: .any)["roadmap-step-status"]
    let requires = app.descendants(matching: .any)["roadmap-step-requires"], opens = app.descendants(matching: .any)["roadmap-step-opens"]
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertEqual(status.label, "Up next, Sky · Unlocks Leave the dock")
    XCTAssertTrue(app.staticTexts["Learn to spot shifts in wind direction from the water, the telltales and the flag."].exists)
    XCTAssertEqual(app.descendants(matching: .any)["roadmap-step-link"].label, "Beaufort wind scale, metoffice.gov.uk")
    XCTAssertEqual([requires.label, opens.label], ["Requires, 1 of 1 done", "Opens, 1 step"])
    XCTAssertEqual(stepRows(app), ["Sky, Name the boat parts", "Build, Leave the dock, Locked · 1 to go"])
    XCTAssertTrue(app.buttons["roadmap-complete"].isEnabled && app.buttons["roadmap-step-more"].exists && app.buttons["roadmap-step-edit"].isEnabled)
    XCTAssertFalse(app.navigationBars.staticTexts["Read the wind"].exists, "The bar carries no title while the name is on the page")
    XCTAssertEqual(app.descendants(matching: .any)["roadmap-step-subtasks"].label, "Subtasks, Only you")
    for absent in [app.buttons["roadmap-new-step"], app.staticTexts["History"], app.buttons["Open Roadmap"]] {
      XCTAssertFalse(absent.exists)
    }
    XCTAssertFalse(app.tabBars.firstMatch.exists)

    app.roadmapStep("Leave the dock").tap()
    XCTAssertTrue(app.roadmapStepPage("Leave the dock"))
    XCTAssertEqual(status.label, "Locked, Build · Needs Read the wind · 1 to go")
    XCTAssertEqual([requires.label, opens.label], ["Requires, 1 of 2 done", "Opens, 1 step"])
    XCTAssertEqual(stepRows(app), ["Build, Rig the boat", "Sky, Read the wind, Up next", "Learn, Sail a triangle, Locked · 2 to go"])
    XCTAssertFalse(app.buttons["roadmap-complete"].exists || app.buttons["roadmap-reset"].exists, "A Locked step has no Complete and no Reset")

    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    assertLearnToSailBoard(app)
  }

  // Roadmap · iOS 03.4, 03.6 and 03.6b: Complete on a step's page keeps the page and says what opened; a Done step
  // says what Reset would lock before it is pressed, and Reset asks nothing.
  func testCompletingAndResettingAStepOnItsPageKeepThePage() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let status = app.descendants(matching: .any)["roadmap-step-status"]
    let complete = app.buttons["roadmap-complete"], reset = app.buttons["roadmap-reset"]
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertFalse(reset.exists)
    complete.tap()
    XCTAssertTrue(status.waitForLabel("Done, Sky · Reset returns 1 step to Locked", timeout: 10))
    XCTAssertEqual(stepRows(app), ["Sky, Name the boat parts", "Build, Leave the dock, Up next"])
    XCTAssertTrue(reset.exists && !complete.exists && app.roadmapStepPage("Read the wind"))
    reset.tap()
    XCTAssertTrue(status.waitForLabel("Up next, Sky · Unlocks Leave the dock", timeout: 10))
    XCTAssertTrue(complete.exists && !reset.exists)

    app.roadmapStep("Name the boat parts").tap()
    XCTAssertTrue(app.roadmapStepPage("Name the boat parts"))
    XCTAssertEqual(status.label, "Done, Sky · Reset returns 2 steps to Locked")
    XCTAssertEqual(stepRows(app), ["Build, Choose a sailing course", "Build, Rig the boat", "Sky, Read the wind, Up next", "Learn, Tie a bowline, Up next"])
    XCTAssertFalse(complete.exists)
    reset.tap()
    XCTAssertTrue(status.waitForLabel("Up next, Sky · Unlocks Read the wind +1", timeout: 10))
    XCTAssertEqual(stepRows(app), ["Build, Choose a sailing course", "Build, Rig the boat", "Sky, Read the wind, Locked · 1 to go",
                                   "Learn, Tie a bowline, Locked · 1 to go"])
    XCTAssertTrue(complete.exists && !reset.exists)
  }

  // Roadmap · iOS 03.7 to 03.9: the … menu holds Open in Graph, Attach a Roadmap and Delete Step, which asks on the … button
  // and says it is final; answered, the room stands on the Board without the step. The roadmap's one starting step's menu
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
    XCTAssertTrue(app.buttons["Open in Graph"].exists && app.buttons["Attach a Roadmap"].exists)
    XCTAssertFalse(app.buttons["Copy Link"].exists)
    confirm.tap()
    XCTAssertTrue(app.staticTexts["Delete Read the wind?"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["You can’t undo this."].exists)
    // The question closed unanswered deletes nothing and leaves the page.
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.75)).tap()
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
      app.roadmapStep(step).tap()
      XCTAssertTrue(app.roadmapStepPage(step))
    }
    more.tap()
    XCTAssertTrue(app.buttons["Open in Graph"].waitForExistence(timeout: 5))
    XCTAssertFalse(confirm.exists, "The roadmap's one starting step offers no Delete")
    // The menu closes on a tap beside it on the step's name, which does nothing: a tap there reaches the page too, so one
    // lower would open the Note row, and the bar's middle is under the menu.
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.15)).tap()
    XCTAssertTrue(app.buttons["Open in Graph"].waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["roadmap-reset"].exists)
  }

  // Roadmap · iOS 03.1, at AX3, where the page is longer than the screen: the bar takes the step's name
  // once the name has scrolled away, and gives it back.
  func testAStepsNameTakesTheBarOnceItHasScrolledAway() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "roadmap-learn-to-sail", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"]
    app.launch()
    XCTAssertTrue(app.roadmapGroup("upNext").waitForExistence(timeout: 30))
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    let inBar = app.navigationBars.staticTexts["Read the wind"]
    XCTAssertFalse(inBar.exists)
    app.swipeUp()
    XCTAssertTrue(inBar.waitForExistence(timeout: 5))
    // A swipe's reach depends on its speed, so one swipe down can leave the name still under the bar.
    XCTAssertTrue(app.tap({ app.swipeDown() }, until: { inBar.waitForNonExistence(timeout: 5) }), "The page must come back to its top")
  }

  // The step form, raised and on screen: its name field.
  func stepForm(_ app: XCUIApplication, raisedBy button: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    let name = app.textFields["roadmap-form-name"]
    XCTAssertTrue(app.buttons[button].waitForHittable(timeout: 10), file: file, line: line)
    app.buttons[button].tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10), file: file, line: line)
    return name
  }

  // One step taken or dropped in the form's Requires or Opens list, and back on the form.
  func choose(_ step: String, in list: String, of app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(app.buttons["roadmap-form-" + list.lowercased()].waitForHittable(timeout: 5), file: file, line: line)
    app.buttons["roadmap-form-" + list.lowercased()].tap()
    XCTAssertTrue(app.roadmapChoice(step).waitForExistence(timeout: 5), file: file, line: line)
    app.roadmapChoice(step).tap()
    app.leaveRoadmapList(list)
  }

  // Roadmap · iOS 05.1, 05.3, 05.7, 05.8 and 02.2, on a phone never signed in and on its copy alone: a roadmap is made;
  // New Step adds a step and then a second that requires the first, each shown on the Board; Edit renames the second from
  // its page; the first is completed; and a relaunch finds all of it.
  func testStepsAreMadeLinkedEditedAndCompletedSignedOutAndFoundAfterARelaunch() {
    let app = launch("roadmap-empty")
    let roadmapName = app.textFields["roadmap-new-name"], commit = app.buttons["roadmap-form-commit"]
    XCTAssertTrue(app.buttons["roadmap-new"].waitForExistence(timeout: 30))
    app.buttons["roadmap-new"].tap()
    XCTAssertTrue(roadmapName.waitForExistence(timeout: 10))
    roadmapName.tap()
    roadmapName.typeText("Learn to cook")
    XCTAssertTrue(app.buttons["roadmap-new-create"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    app.buttons["roadmap-new-create"].tap()
    XCTAssertTrue(app.staticTexts["0 of 1 done"].waitForExistence(timeout: 10))

    var name = stepForm(app, raisedBy: "roadmap-new-step")
    XCTAssertTrue(app.navigationBars["New Step"].exists && !commit.isEnabled)
    XCTAssertEqual(name.placeholderValue, "Name this step")
    XCTAssertEqual(app.buttons["roadmap-form-kind"].label, "Kind, Sky")
    name.tap()
    name.typeText("Buy a knife")
    XCTAssertTrue(commit.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    commit.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5) && app.staticTexts["0 of 2 done"].waitForExistence(timeout: 5))

    name = stepForm(app, raisedBy: "roadmap-new-step")
    name.tap()
    name.typeText("Chop an onion\n")
    choose("Buy a knife", in: "Requires", of: app)
    XCTAssertEqual(app.buttons["roadmap-form-requires"].label, "Requires, Buy a knife")
    XCTAssertTrue(app.staticTexts["Lands in Locked · Buy a knife isn’t done"].exists)
    commit.tap()
    XCTAssertTrue(app.staticTexts["0 of 3 done"].waitForExistence(timeout: 10))
    XCTAssertEqual([app.roadmapGroup("upNext").label, app.roadmapGroup("locked").label], ["Up next, 2", "Locked, 1"])
    XCTAssertEqual(app.roadmapStep("Chop an onion").label, "Chop an onion, 1 to go")

    app.roadmapStep("Chop an onion").tap()
    XCTAssertTrue(app.roadmapStepPage("Chop an onion"))
    name = stepForm(app, raisedBy: "roadmap-step-edit")
    XCTAssertTrue(app.navigationBars["Edit Step"].exists && !commit.isEnabled)
    XCTAssertTrue(name.waitForValue("Chop an onion"))
    XCTAssertEqual(app.buttons["roadmap-form-requires"].label, "Requires, Buy a knife")
    name.tap()
    name.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "two onions")
    XCTAssertTrue(commit.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    commit.tap()
    XCTAssertTrue(app.roadmapStepPage("Chop two onions"))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 5))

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
    XCTAssertEqual(app.descendants(matching: .any)["roadmap-step-requires"].label, "Requires, 1 of 1 done")
    XCTAssertEqual(stepRows(app), ["Sky, Buy a knife"])
  }

  // Roadmap · iOS 05.1 to 05.7: the form opens on no refusal with Create disabled; a name typed and cleared is refused
  // in its footer; Kind lists six kinds and returns with the one chosen; Requires and Opens take a step in place and, opened
  // again, head with what was chosen; a tap on a dimmed step changes nothing and names it; Cancel on the changed draft
  // asks once, a tap outside keeps editing and Discard writes nothing; and Create shows the step on the Board.
  func testTheStepFormRefusesWhereItStandsAsksBeforeDiscardingAndCreates() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let commit = app.buttons["roadmap-form-commit"], cancel = app.buttons["roadmap-form-cancel"]
    let refusal = app.staticTexts["roadmap-form-refusal"]
    let name = stepForm(app, raisedBy: "roadmap-new-step")
    XCTAssertFalse(commit.isEnabled || refusal.exists)
    XCTAssertTrue(app.staticTexts["Lands in Up next"].exists)
    // A new step's form has no Delete Step; its Roadmap row is driven in RoadmapNestedFlowTests.
    XCTAssertTrue(app.staticTexts["Links"].exists && app.buttons["roadmap-form-add-link"].exists)
    XCTAssertFalse(app.staticTexts["Delete Step"].exists || app.buttons["Delete Step"].exists)
    name.tap()
    name.typeText("Reef")
    XCTAssertTrue(commit.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    name.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 4))
    XCTAssertTrue(refusal.waitForExistence(timeout: 5))
    XCTAssertEqual(refusal.label, "Enter a name for this step.")
    XCTAssertFalse(commit.isEnabled)
    name.typeText("Reefing basics\n")
    XCTAssertTrue(refusal.waitForNonExistence(timeout: 5) && commit.isEnabled)

    app.buttons["roadmap-form-kind"].tap()
    XCTAssertTrue(app.roadmapKind("Learn").waitForExistence(timeout: 5))
    let kinds = app.buttons.matching(identifier: "roadmap-kind")
    XCTAssertEqual((0..<kinds.count).map { kinds.element(boundBy: $0).label },
                   ["Build, Things you make", "Learn, Things you figure out", "Milestone, Moments that matter", "Brick", "Sky", "Plum"])
    XCTAssertTrue(app.roadmapKind("Sky").isSelected && !app.roadmapKind("Learn").isSelected)
    app.roadmapKind("Learn").tap()
    XCTAssertTrue(app.buttons["roadmap-form-kind"].waitForLabel("Kind, Learn", timeout: 5))

    choose("Read the wind", in: "Requires", of: app)
    choose("Leave the dock", in: "Opens", of: app)
    XCTAssertEqual([app.buttons["roadmap-form-requires"].label, app.buttons["roadmap-form-opens"].label], ["Requires, Read the wind", "Opens, Leave the dock"])
    XCTAssertTrue(app.staticTexts["Lands in Locked · Read the wind isn’t done"].exists)

    app.buttons["roadmap-form-requires"].tap()
    XCTAssertTrue(app.staticTexts["Selected"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["All steps"].exists && app.staticTexts["Can’t be prerequisites"].exists && app.staticTexts["These come after this step."].exists)
    XCTAssertTrue(app.searchFields["Find a step"].exists && app.roadmapChoice("Read the wind").isSelected)
    app.roadmapChoice("Leave the dock").tap()
    XCTAssertTrue(refusal.waitForExistence(timeout: 5))
    XCTAssertEqual(refusal.label, "Leave the dock comes after this step.")
    XCTAssertFalse(app.roadmapChoice("Leave the dock").isSelected || app.staticTexts["These come after this step."].exists)
    app.leaveRoadmapList("Requires")
    XCTAssertEqual(app.buttons["roadmap-form-requires"].label, "Requires, Read the wind")
    XCTAssertTrue(refusal.waitForNonExistence(timeout: 5), "The list's refusal leaves with the list")

    cancel.tap()
    XCTAssertTrue(app.buttons["Discard"].waitForExistence(timeout: 5) && app.staticTexts["Discard draft?"].exists)
    app.dismissPopover()
    XCTAssertTrue(app.buttons["Discard"].waitForNonExistence(timeout: 5) && name.exists)
    cancel.tap()
    XCTAssertTrue(app.buttons["Discard"].waitForExistence(timeout: 5))
    app.buttons["Discard"].tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["3 of 8 done"].exists)

    // An unchanged draft closes at once.
    _ = stepForm(app, raisedBy: "roadmap-new-step")
    cancel.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 5))

    let again = stepForm(app, raisedBy: "roadmap-new-step")
    again.tap()
    again.typeText("Reefing basics\n")
    choose("Read the wind", in: "Requires", of: app)
    commit.tap()
    XCTAssertTrue(app.roadmapStep("Reefing basics").waitForExistence(timeout: 10))
    XCTAssertEqual(app.roadmapStep("Reefing basics").label, "Reefing basics, 1 to go")
    XCTAssertTrue(app.staticTexts["3 of 9 done"].exists)
  }

  // Roadmap · iOS 05.8 and 03.8: Edit raises the form over the step's page on what the step holds, Save disabled until
  // something changes; a change of kind is saved as one gesture, the page staying; Delete Step in the form asks there and
  // leaves the room on the Board; and the roadmap's one starting step has no Delete Step.
  func testEditSavesAStepsChangeAndDeleteStepAsksInTheForm() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let commit = app.buttons["roadmap-form-commit"], delete = app.buttons["roadmap-form-delete"]
    let status = app.descendants(matching: .any)["roadmap-step-status"]
    app.roadmapStep("Tie a bowline").tap()
    XCTAssertTrue(app.roadmapStepPage("Tie a bowline"))
    XCTAssertEqual(status.label, "Up next, Learn")
    var name = stepForm(app, raisedBy: "roadmap-step-edit")
    XCTAssertTrue(app.navigationBars["Edit Step"].exists && !commit.isEnabled && delete.exists)
    XCTAssertEqual(commit.label, "Save")
    XCTAssertTrue(name.waitForValue("Tie a bowline"))
    XCTAssertEqual([app.buttons["roadmap-form-kind"].label, app.buttons["roadmap-form-requires"].label, app.buttons["roadmap-form-opens"].label],
                   ["Kind, Learn", "Requires, Name the boat parts", "Opens, Sail solo"])
    XCTAssertFalse(app.staticTexts["roadmap-form-placement"].exists, "A step that stays in its group says nothing of where it lands")
    app.buttons["roadmap-form-kind"].tap()
    XCTAssertTrue(app.roadmapKind("Plum").waitForExistence(timeout: 5))
    app.roadmapKind("Plum").tap()
    XCTAssertTrue(commit.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    commit.tap()
    XCTAssertTrue(status.waitForLabel("Up next, Plum", timeout: 10) && app.roadmapStepPage("Tie a bowline"))

    name = stepForm(app, raisedBy: "roadmap-step-edit")
    XCTAssertTrue(delete.waitForHittable(timeout: 5))
    delete.tap()
    XCTAssertTrue(app.staticTexts["Delete Tie a bowline?"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["You can’t undo this."].exists)
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete Step", "roadmap-form-delete")).firstMatch.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 10) && app.roadmapGroup("locked").waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["3 of 7 done"].waitForExistence(timeout: 5) && !app.roadmapStep("Tie a bowline").exists)

    for step in ["Read the wind", "Name the boat parts", "Choose a sailing course"] {
      app.roadmapStep(step).tap()
      XCTAssertTrue(app.roadmapStepPage(step))
    }
    _ = stepForm(app, raisedBy: "roadmap-step-edit")
    XCTAssertTrue(app.navigationBars["Edit Step"].exists)
    XCTAssertFalse(delete.exists, "The roadmap's one starting step offers no Delete")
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
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete Roadmap", "roadmap-details-delete")).firstMatch.tap()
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
    let spanish = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-listed", "Spanish B1")).firstMatch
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
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete Roadmap", "roadmap-details-delete")).firstMatch.tap()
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
    XCTAssertTrue(app.buttons.matching(identifier: "roadmap-listed").firstMatch.waitForLabel("Run a 10k, 1 of 2 done", timeout: 5))
    XCTAssertEqual(listedRoadmaps(app), ["Run a 10k, 1 of 2 done"])
    app.buttons.matching(identifier: "roadmap-listed").firstMatch.tap()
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
    // 02.15: New Step opens the form, where a roadmap with no step offers none to require or to open.
    let name = empty.textFields["roadmap-form-name"], lists = [empty.buttons["roadmap-form-requires"], empty.buttons["roadmap-form-opens"]]
    empty.buttons["roadmap-first-step"].tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    XCTAssertEqual(lists.map(\.label), ["Requires, None", "Opens, None"])
    XCTAssertFalse(lists[0].isEnabled || lists[1].isEnabled)
    XCTAssertTrue(empty.staticTexts["Lands in Up next"].exists)
    name.tap()
    name.typeText("Sail after dark")
    XCTAssertTrue(empty.buttons["roadmap-form-commit"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    empty.buttons["roadmap-form-commit"].tap()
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
    XCTAssertTrue(app.navigationBars["You"].waitForExistence(timeout: 30))
    app.reach(app.buttons["delete-account"]).tap()
    let field = app.textFields["delete-account-email"], confirm = app.buttons["delete-account-confirm"]
    XCTAssertTrue(field.waitForExistence(timeout: 10))
    XCTAssertFalse(confirm.isEnabled)
    field.tap(); field.typeText(" SAM@example.com ")
    XCTAssertTrue(confirm.wait(for: \.isEnabled, toEqual: true, timeout: 5)); confirm.tap()
    XCTAssertTrue(app.staticTexts["Your account is deleted"].waitForExistence(timeout: 20))
    app.buttons["delete-account-done"].tap()
    XCTAssertTrue(app.buttons["email-sign-in"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Not signed in"].exists)
    app.reach(app.buttons["about-windmill"])
    XCTAssertFalse(app.buttons["sign-out"].exists || app.buttons["delete-account"].exists, "You signed out ends at About Windmill")
    app.buttons["Done"].tap()
    XCTAssertTrue(app.buttons["open-journal"].waitForExistence(timeout: 10))
  }
}
