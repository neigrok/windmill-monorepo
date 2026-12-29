import UIKit
import XCTest

// The Roadmap room's own writes against tools/roadmap-e2e/drive_stack.py (Roadmap on iOS §3, §7.1, §7.2, §10): each case
// begins with accounts of its own, a browser of the account plants *Learn to sail*'s six steps where the case needs a
// roadmap, and the browser reads by sync what the phone wrote. A roadmap made signed out joins the account at sign-in;
// the phone and a browser edit one roadmap at once, and a step the phone edits while the browser deletes it comes back; a
// step's page holding words stays when the browser's delete of its step reaches the phone, and the check brings the step back;
// a shared link says it needs a connection while the server does not answer, and opens once it does; changes made away
// from the server to a roadmap a browser deletes are set aside, copied and discarded; a delete lands though the phone
// leaves at once; a pasted plan is planted, and pasted steps are added; Activity shows a browser's completion once it has
// synced; and folders made on either side reach the other with their roadmaps. Each case ends with what the stack saw.
@MainActor final class RoadmapSyncIntegrationFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // Roadmap · iOS 10.7: the phone, never signed in, makes a roadmap; Sign In asks whether to add it to an account that
  // holds one already, and Add joins it, so the browser reads both and the phone lists both.
  func testARoadmapMadeSignedOutJoinsTheAccountAtSignIn() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch(signedIn: nil)
    let new = app.buttons["roadmap-new"], name = app.textFields["roadmap-new-name"]
    XCTAssertTrue(new.waitForExistence(timeout: 60))
    new.tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    name.tap()
    name.typeText("E2E Signed out")
    app.buttons["roadmap-new-create"].tap()
    XCTAssertTrue(app.staticTexts["0 of 1 done"].waitForExistence(timeout: 10))

    try stack.signIn(app)
    let question = app.alerts["Add to your account?"]
    XCTAssertTrue(question.waitForExistence(timeout: 60))
    XCTAssertTrue(question.staticTexts[
      "This phone has 1 roadmap from before you signed in. Your account already has roadmaps. Add it, or discard it from this phone."].exists)
    question.buttons["Add"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 15))
    stack.wait("the roadmap made signed out reaches the account") { read in
      read.roadmap("E2E Signed out")?.steps.map(\.label) == ["E2E Signed out"] && read.roadmap("E2E Plan") != nil
    }

    stack.title("E2E", in: app).tap()
    app.buttons["All Roadmaps…"].tap()
    let rows = app.buttons.matching(identifier: "roadmap-listed")
    XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-listed", "E2E Plan, 1 of 6 done")).first
      .waitForExistence(timeout: 60))
    XCTAssertEqual(Set((0..<rows.count).map { rows.element(boundBy: $0).label }), ["E2E Plan, 1 of 6 done", "E2E Signed out, 0 of 1 done"])
    try stack.end(words: ["E2E Signed out", "E2E Plan"], events: ["roadmap_room_opened", "birth", "room_adoption_answered", "roadmap_sheet"])
  }

  // Roadmap on iOS §3 and Roadmap on the engine §6: a completion on the phone and a rename in a browser, made at once,
  // each land on the other. Then, away from the server, the phone makes Reefing basics after Read the wind and edits Tie
  // a reef knot while the browser deletes Read the wind and Tie a reef knot: once the phone is back, Reefing basics
  // follows Name the boat parts past the deleted step, which the band says once (10.2), and Tie a reef knot comes back
  // with the edit, which the phone never saw deleted and so does not tell.
  func testABrowserAndThePhoneEditOneRoadmapAtOnce() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    stack.page(of: "Name the boat parts", in: app)
    app.buttons["roadmap-complete"].tap()
    try stack.edit(tree, [["rename": "Tie a bowline", "to": "Tie a reef knot"]])
    app.navigationBars.buttons.element(boundBy: 0).tap()
    // The completed row holds the Board as it was drawn, here as long as a band stands; the Graph and back settles it.
    for view in ["Graph", "Board"] {
      XCTAssertTrue(app.roadmapView(view).waitForHittable())
      app.roadmapView(view).tap()
    }
    XCTAssertTrue(app.roadmapStep("Tie a reef knot").waitForExistence(timeout: 60), "the browser's rename reaches the phone")
    XCTAssertTrue(app.staticTexts["2 of 6 done"].exists)
    stack.wait("the phone's completion reaches the browser") { read in
      read.roadmap("E2E Plan")?.step("Name the boat parts")?.done == true && read.roadmap("E2E Plan")?.step("Tie a reef knot") != nil
    }

    try stack.away()
    try stack.edit(tree, [["delete": "Read the wind"], ["delete": "Tie a reef knot"]])
    let name = app.openNewStep()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Reefing basics")
    app.stepField("roadmap-new-step-line").tap()
    app.chooseStep("Read the wind", in: "Requires")
    app.buttons["roadmap-new-step-create"].tap()
    XCTAssertTrue(app.roadmapStep("Reefing basics").waitForExistence(timeout: 10))
    stack.page(of: "Tie a reef knot", in: app)
    app.describeStep("Practise it on the dock.")
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(app.buttons["roadmap-edit-save"].waitForNonExistence(timeout: 10))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable())
    try stack.back()
    stack.kick(app)

    XCTAssertTrue(app.roadmapBand.waitForLabel("Reefing basics synced, Now follows Name the boat parts", timeout: 90))
    stack.wait("both phones' changes stand for the browser") { read in
      guard let plan = read.roadmap("E2E Plan") else { return false }
      return plan.step("Read the wind") == nil && plan.step("Reefing basics")?.follows == ["Name the boat parts"] && plan.step("Tie a reef knot") != nil
    }
    XCTAssertTrue(app.roadmapStep("Tie a reef knot").exists && !app.roadmapStep("Read the wind").exists)
    XCTAssertFalse(app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Tie a reef knot is back")).first.exists)
    try stack.end(words: ["E2E Plan", "Tie a reef knot", "Reefing basics", "Name the boat parts", "Practise it on the dock"],
                  events: ["roadmap_board_step_action", "roadmap_board_create", "roadmap_step_edit", "roadmap_board_edit", "roadmap_landing"])
  }

  // Roadmap on the engine §6 and INV-1: the phone writes Tie a bowline's description while a browser deletes the step. The
  // delete reaches the phone with the page open, which stays with the words, says the step is gone and has no … menu; the
  // check brings the step back with them, the band says so once the phone reads it back, and the browser reads the step
  // again.
  func testAPageHoldingWordsStaysWhenABrowserDeletesItsStep() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    stack.page(of: "Tie a bowline", in: app)
    let description = app.stepField("roadmap-step-description"), gone = app.stepField("roadmap-step-gone")
    app.describeStep("Tied with eyes closed.")
    XCTAssertTrue(app.buttons["roadmap-step-more"].exists && !gone.exists)

    try stack.edit(tree, [["delete": "Tie a bowline"]])
    XCTAssertTrue(gone.waitForExistence(timeout: 60), "the browser's delete reaches the phone with the page open")
    XCTAssertTrue(gone.label == "The step was deleted elsewhere." && !app.buttons["roadmap-step-more"].exists)
    XCTAssertTrue((description.value as? String)?.contains("Tied with eyes closed.") == true, "the page keeps the words")
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(gone.waitForNonExistence(timeout: 10) && app.roadmapStepPage("Tie a bowline"))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.roadmapBand.waitForLabel("Tie a bowline is back, You edited it while it was removed elsewhere", timeout: 90))
    stack.wait("the browser reads Tie a bowline back") { $0.roadmap("E2E Plan")?.step("Tie a bowline") != nil }
    try stack.end(words: ["E2E Plan", "Tie a bowline", "Tied with eyes closed"],
                  events: ["roadmap_step_edit", "roadmap_board_edit", "roadmap_landing"])
  }

  // Roadmap on iOS §4: the phone's network is up and the server answers nothing. The room's bar says Offline, and a public
  // roadmap's link the phone does not hold opens a cover that says it needs a connection, with Try Again; once the server
  // answers again, the cover opens the roadmap with its owner's progress.
  func testASharedLinkSaysItNeedsAConnectionWhileTheServerDoesNotAnswer() throws {
    let stack = try RoadmapStack(self, accounts: 2)
    try stack.plant("E2E Plan")
    let shared = try stack.plant("E2E Shared", done: ["Choose a sailing course"], public: true, account: 1)
    var app = stack.launch()
    _ = stack.title("E2E Plan", in: app)
    XCTAssertTrue(app.staticTexts["0 of 6 done"].waitForExistence(timeout: 30))

    try stack.away()
    XCTAssertTrue(app.staticTexts["0 of 6 done · Offline"].waitForExistence(timeout: 90), "the bar says Offline")
    app = stack.launch(more: ["-restore-board", "-roadmap-link", stack.server + "/t/" + shared])
    XCTAssertTrue(app.staticTexts["Needs a connection"].waitForExistence(timeout: 90), "the cover says it needs a connection")
    XCTAssertTrue(app.buttons["roadmap-cover-try-again"].exists && !app.descendants(matching: .any)["roadmap-cover-reading"].exists)

    try stack.back()
    stack.kick(app)
    XCTAssertTrue(app.staticTexts["Shared roadmap · 1 of 6 done"].waitForExistence(timeout: 90), "the cover opens once the server answers")
    try stack.end(words: ["E2E Plan", "E2E Shared"], events: ["roadmap_link_opened", "roadmap_cover"])
  }

  // Roadmap · iOS 10.5a to 10.5c: away from the server, the phone adds a step to E2E Refit and writes a note on one of its
  // steps while a browser deletes the roadmap; once the phone is back neither can land. The title menu leads with *2 Set
  // Aside*, whose list names both under the roadmap with why; Copy keeps a change, a swipe's Discard takes one, and
  // Discard All takes the rest and closes the list.
  func testChangesMadeAwayToARoadmapDeletedElsewhereAreSetAside() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let refit = try stack.plant("E2E Refit")
    let app = stack.launch()
    stack.title("E2E", in: app).tap()
    app.buttons["All Roadmaps…"].tap()
    let row = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-listed", "E2E Refit, 0 of 6 done")).first
    XCTAssertTrue(row.waitForExistence(timeout: 60))
    row.tap()
    XCTAssertTrue(app.staticTexts["0 of 6 done"].waitForExistence(timeout: 30))

    try stack.away()
    try stack.deleteRoadmap(refit)
    let name = app.openNewStep()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Anchor at night")
    app.buttons["roadmap-new-step-create"].tap()
    XCTAssertTrue(app.roadmapStep("Anchor at night").waitForExistence(timeout: 10))
    stack.page(of: "Read the wind", in: app)
    app.stepField("roadmap-new-subtask").tap()
    XCTAssertTrue(app.buttons["roadmap-line-note"].waitForHittable())
    app.buttons["roadmap-line-note"].tap()
    let note = app.stepField("roadmap-note-field")
    XCTAssertTrue(note.waitForExistence(timeout: 10) && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    note.typeText("Two on, two off, from dusk.")
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(app.stepField("roadmap-note").waitForLabel("Two on, two off, from dusk."))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    try stack.back()
    stack.kick(app)

    _ = stack.title("E2E Plan", in: app)
    app.titleMenuLeadingWithSetAside("E2E Plan").tap()
    XCTAssertTrue(app.navigationBars["Set Aside"].waitForExistence(timeout: 10))
    let change = { (words: String) in
      app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-set-aside-row", words)).first
    }
    let anchor = change("Anchor at night, New step"), written = change("Read the wind, Note edited")
    XCTAssertTrue(anchor.waitForExistence(timeout: 10) && written.waitForExistence(timeout: 10), "each change is named by its step")
    XCTAssertTrue(app.staticTexts["E2E Refit"].exists, "the group is headed by the roadmap's name")
    XCTAssertTrue(app.staticTexts["The roadmap was deleted elsewhere."].exists)

    let more = app.buttons.matching(identifier: "roadmap-set-aside-more")
    XCTAssertEqual(more.count, 2)
    more.element(boundBy: 0).tap()
    XCTAssertTrue(app.buttons["Copy"].waitForExistence(timeout: 5))
    app.buttons["Copy"].tap()
    XCTAssertTrue(app.buttons["Copy"].waitForNonExistence(timeout: 5) && anchor.exists && written.exists)
    anchor.swipeLeft()
    XCTAssertTrue(app.buttons["Discard"].waitForHittable())
    app.buttons["Discard"].tap()
    XCTAssertTrue(anchor.waitForNonExistence(timeout: 10) && written.exists)
    app.buttons["roadmap-set-aside-discard-all"].tap()
    let answer = app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Discard All", "roadmap-set-aside-discard-all")).first
    XCTAssertTrue(answer.waitForHittable())
    answer.tap()
    XCTAssertTrue(app.navigationBars["Set Aside"].waitForNonExistence(timeout: 10))
    stack.wait("the browser holds E2E Plan alone") { $0.roadmaps.map(\.title) == ["E2E Plan"] }
    try stack.end(words: ["E2E Plan", "E2E Refit", "Anchor at night", "Read the wind", "Two on, two off"],
                  events: ["roadmap_sheet", "roadmap_board_create", "roadmap_board_workspace", "roadmap_write_cannot_land", "roadmap_kept"])
  }

  // Roadmap on iOS §3: a delete is written and released at once, so the browser reads the step gone though the phone goes to
  // the home screen right after it.
  func testADeleteLandsThoughTheAppLeavesAtOnce() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    XCTAssertTrue(app.roadmapStep("Tie a bowline").waitForHittable())
    app.roadmapStep("Tie a bowline").swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
    app.buttons["Delete"].tap()
    XCTAssertTrue(app.buttons["Delete Step"].waitForExistence(timeout: 5))
    app.buttons["Delete Step"].tap()
    XCTAssertTrue(app.staticTexts["1 of 5 done"].waitForExistence(timeout: 10))
    XCUIDevice.shared.press(.home)
    stack.wait("the delete lands while the app is away") { read in
      read.roadmap("E2E Plan")?.step("Tie a bowline") == nil && read.roadmap("E2E Plan")?.steps.count == 5
    }
    app.activate()
    XCTAssertTrue(app.staticTexts["1 of 5 done"].waitForExistence(timeout: 30))
    try stack.end(words: ["E2E Plan", "Tie a bowline"], events: ["roadmap_board_delete"])
  }

  // Roadmap · iOS 01.6 and 01.8, signed in to an account with no roadmap: a copied plan pasted into New Roadmap is read
  // back and planted with its done marks, and the browser reads every step of it.
  func testAPlanPastedIntoNewRoadmapIsPlanted() throws {
    let stack = try RoadmapStack(self)
    UIPasteboard.general.string = """
      E2E Cruise
      - [x] Pick the week
      - [x] Book the boat
        - Plan the route
          - Check the tides
          - Mark the harbours
      ## Galley
      - Provision for five days
      ## Crew
      - Brief the crew
      """
    let app = stack.launch()
    let new = app.buttons["roadmap-new"], name = app.textFields["roadmap-new-name"], create = app.buttons["roadmap-new-create"]
    XCTAssertTrue(new.waitForExistence(timeout: 60))
    new.tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    app.pastePlan()
    XCTAssertTrue(app.staticTexts["Pasted plan"].waitForExistence(timeout: 10))
    XCTAssertTrue(name.waitForValue("E2E Cruise") && create.isEnabled)
    create.tap()
    XCTAssertTrue(app.staticTexts["2 of 10 done"].waitForExistence(timeout: 10))
    stack.wait("the planted plan reaches the browser") { read in
      guard let cruise = read.roadmap("E2E Cruise") else { return false }
      return cruise.steps.count == 10 && Set(cruise.steps.filter(\.done).map(\.label)) == ["Pick the week", "Book the boat"]
    }
    try stack.end(words: ["E2E Cruise", "Pick the week", "Plan the route", "Provision for five days"],
                  events: ["roadmap_board_create", "birth"])
  }

  // Roadmap · iOS 02.16 to 02.18: a list the app copied is read back by Paste Steps under the roadmap's starting step and
  // added with its mark, which the browser reads.
  func testStepsPastedIntoARoadmapReachABrowser() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch(copying: "## Day sail\n- [x] Check the forecast\n- Plan the passage\n- Brief the crew\n- Pack the boat")
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    app.pasteSteps()
    XCTAssertTrue(app.buttons["roadmap-paste-add"].waitForExistence(timeout: 10))
    app.buttons["roadmap-paste-add"].tap()
    XCTAssertTrue(app.staticTexts["2 of 11 done"].waitForExistence(timeout: 10))
    stack.wait("the pasted steps reach the browser") { read in
      read.roadmap("E2E Plan")?.steps.count == 11 && read.roadmap("E2E Plan")?.step("Check the forecast")?.done == true
    }
    try stack.end(words: ["E2E Plan", "Day sail", "Check the forecast", "Plan the passage"], events: ["roadmap_board_create"])
  }

  // Roadmap · iOS 01.13b: a completion made in a browser reaches the phone by sync, and Activity, a read of the phone's
  // copy, shows it.
  func testActivityShowsACompletionMadeInABrowserOnceItHasSynced() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    try stack.edit(tree, [["complete": "Name the boat parts"]])
    XCTAssertTrue(app.staticTexts["2 of 6 done"].waitForExistence(timeout: 60), "the browser's completion reaches the phone")
    app.openRoadmapDetails("E2E Plan", page: "activity")
    XCTAssertTrue(app.navigationBars["Activity"].waitForExistence(timeout: 10))
    let row = { (words: String) in
      app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-activity-row", words)).first
    }
    XCTAssertTrue(row("Completed Name the boat parts, ").waitForExistence(timeout: 10))
    XCTAssertTrue(row("Completed Choose a sailing course, ").exists)
    try stack.end(words: ["E2E Plan", "Name the boat parts"], events: ["roadmap_activity"])
  }

  // Roadmap · iOS FI.1 to FI.4, FI.7 and FI.9: the phone makes a folder and moves a roadmap into it, and a browser reads the
  // folder with that roadmap. The browser makes a second folder and files another roadmap in it, and the phone shows it in All
  // Roadmaps with its count, and the roadmap on its page. The phone deletes that folder with its roadmap, and both are gone
  // from the browser.
  func testFoldersPassBetweenThePhoneAndABrowser() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    try stack.plant("E2E Refit")
    let cruise = try stack.plant("E2E Cruise")
    let app = stack.launch()
    let row = { (roadmap: String) in
      app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-listed", roadmap + ", 0 of 6 done")).first
    }
    let folder = { (name: String, holds: String) in
      app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@ AND value == %@", "roadmap-folder", name, holds)).first
    }
    let rows = { app.buttons.matching(identifier: "roadmap-listed").allElementsBoundByIndex.map(\.label) }
    let folders = { app.buttons.matching(identifier: "roadmap-folder").allElementsBoundByIndex.map { $0.label + ", " + $0.words } }

    stack.title("E2E", in: app).tap()
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(["E2E Plan", "E2E Refit", "E2E Cruise"].allSatisfy { row($0).waitForExistence(timeout: 60) })

    app.buttons["roadmap-list-new"].tap()
    XCTAssertTrue(app.buttons["roadmap-list-new-folder"].waitForExistence(timeout: 5))
    app.buttons["roadmap-list-new-folder"].tap()
    let name = app.alerts.textFields.firstMatch
    XCTAssertTrue(name.waitForExistence(timeout: 5))
    name.typeText("E2E Boats")
    app.alerts.buttons["Create"].tap()
    XCTAssertTrue(folder("E2E Boats", "0 roadmaps").waitForExistence(timeout: 10))

    row("E2E Refit").swipeLeft()
    XCTAssertTrue(app.buttons["Move"].waitForHittable(timeout: 5))
    app.buttons["Move"].tap()
    let boats = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-move-folder", "E2E Boats")).first
    XCTAssertTrue(boats.waitForHittable(timeout: 10))
    boats.tap()
    XCTAssertTrue(folder("E2E Boats", "1 roadmap").waitForExistence(timeout: 10))
    stack.wait("the browser reads the phone's folder with its roadmap") { read in
      read.folders == [.init(name: "E2E Boats", roadmaps: ["E2E Refit"])]
        && read.roadmaps.map(\.title).sorted() == ["E2E Cruise", "E2E Plan", "E2E Refit"]
    }

    try stack.makeFolder("E2E Trips", holding: cruise)
    XCTAssertTrue(folder("E2E Trips", "1 roadmap").waitForExistence(timeout: 60), "the browser's folder reaches the phone with its count")
    XCTAssertTrue(row("E2E Cruise").waitForNonExistence(timeout: 10))
    XCTAssertEqual(folders(), ["E2E Boats, 1 roadmap", "E2E Trips, 1 roadmap"])
    XCTAssertEqual(rows(), ["E2E Plan, 0 of 6 done"])
    folder("E2E Trips", "1 roadmap").tap()
    XCTAssertTrue(app.navigationBars["E2E Trips"].waitForExistence(timeout: 10) && row("E2E Cruise").waitForExistence(timeout: 10))
    XCTAssertEqual(rows(), ["E2E Cruise, 0 of 6 done"])

    app.buttons["roadmap-folder-more"].tap()
    XCTAssertTrue(app.buttons["Delete Folder"].waitForExistence(timeout: 5))
    app.buttons["Delete Folder"].tap()
    XCTAssertTrue(app.buttons["Delete 1 Roadmap Too"].waitForExistence(timeout: 5))
    app.buttons["Delete 1 Roadmap Too"].tap()
    XCTAssertTrue(app.navigationBars["All Roadmaps"].waitForExistence(timeout: 10))
    XCTAssertTrue(folder("E2E Trips", "1 roadmap").waitForNonExistence(timeout: 10))
    XCTAssertEqual(folders(), ["E2E Boats, 1 roadmap"])
    XCTAssertEqual(rows(), ["E2E Plan, 0 of 6 done"])
    stack.wait("the browser holds neither the folder nor its roadmap") { read in
      read.folders == [.init(name: "E2E Boats", roadmaps: ["E2E Refit"])] && read.roadmaps.map(\.title).sorted() == ["E2E Plan", "E2E Refit"]
    }
    try stack.end(words: ["E2E Plan", "E2E Refit", "E2E Cruise", "E2E Boats", "E2E Trips"], events: ["roadmap_sheet", "roadmap_folder"])
  }
}
