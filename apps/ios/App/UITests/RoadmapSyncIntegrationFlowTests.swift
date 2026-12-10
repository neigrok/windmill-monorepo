import UIKit
import XCTest

// The Roadmap room's own writes against tools/roadmap-e2e/drive_stack.py (Roadmap on iOS §3, §7.1, §7.2, §10): each case
// begins with accounts of its own, a browser of the account plants *Learn to sail*'s six steps where the case needs a
// roadmap, and the browser reads by sync what the phone wrote. A roadmap made signed out joins the account at sign-in;
// the phone and a browser edit one roadmap at once, and a step the phone edits while the browser deletes it comes back;
// a step's form holding words stays when the browser's delete of its step reaches the phone, and Save brings the step back;
// a shared link says it needs a connection while the server does not answer, and opens once it does;
// changes made away from the server to a roadmap a browser deletes are set aside, copied and discarded; a delete the
// phone leaves behind lands, and its Undo goes with the app; a pasted plan is planted, pasted steps are added and taken
// back by Undo; and Activity shows a browser's completion once it has synced. Each case ends with what the stack saw.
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
    XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-listed", "E2E Plan, 1 of 6 done")).firstMatch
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
    XCTAssertTrue(app.roadmapStep("Tie a reef knot").waitForExistence(timeout: 60), "the browser's rename reaches the phone")
    XCTAssertTrue(app.staticTexts["2 of 6 done"].exists)
    stack.wait("the phone's completion reaches the browser") { read in
      read.roadmap("E2E Plan")?.step("Name the boat parts")?.done == true && read.roadmap("E2E Plan")?.step("Tie a reef knot") != nil
    }

    try stack.away()
    try stack.edit(tree, [["delete": "Read the wind"], ["delete": "Tie a reef knot"]])
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    app.buttons["roadmap-new-step"].tap()
    let name = app.textFields["roadmap-form-name"]
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    name.tap()
    name.typeText("Reefing basics")
    app.buttons["roadmap-form-requires"].tap()
    XCTAssertTrue(app.roadmapChoice("Read the wind").waitForExistence(timeout: 5))
    app.roadmapChoice("Read the wind").tap()
    app.leaveRoadmapList("Requires")
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.roadmapStep("Reefing basics").waitForExistence(timeout: 10))
    stack.page(of: "Tie a reef knot", in: app)
    app.buttons["roadmap-step-edit"].tap()
    XCTAssertTrue(app.navigationBars["Edit Step"].waitForExistence(timeout: 10))
    let description = app.descendants(matching: .any)["roadmap-form-description"]
    XCTAssertTrue(description.waitForHittable(timeout: 10))
    description.tap()
    description.typeText(" Practise it on the dock.")
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.staticTexts["Tie a reef knot saved"].waitForExistence(timeout: 10))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForHittable(timeout: 10))
    try stack.back()
    stack.kick(app)

    XCTAssertTrue(app.staticTexts["Reefing basics synced · it now follows Name the boat parts"].waitForExistence(timeout: 90))
    stack.wait("both phones' changes stand for the browser") { read in
      guard let plan = read.roadmap("E2E Plan") else { return false }
      return plan.step("Read the wind") == nil && plan.step("Reefing basics")?.follows == ["Name the boat parts"] && plan.step("Tie a reef knot") != nil
    }
    XCTAssertTrue(app.roadmapStep("Tie a reef knot").exists && !app.roadmapStep("Read the wind").exists)
    XCTAssertFalse(app.staticTexts["Tie a reef knot is back · you edited it while it was removed elsewhere"].exists)
    try stack.end(words: ["E2E Plan", "Tie a reef knot", "Reefing basics", "Name the boat parts", "Practise it on the dock"],
                  events: ["roadmap_board_step_action", "roadmap_board_create", "roadmap_step_edit", "roadmap_board_edit", "roadmap_landing"])
  }

  // Roadmap on the engine §6 and INV-1: the phone types in Tie a bowline's form while a browser deletes the step. The delete
  // reaches the phone with the form open, which stays with the words and offers Delete Step no more; Save brings the step
  // back with them, the band says so once the phone reads it back, and the browser reads the step again.
  func testAStepFormHoldingWordsStaysWhenABrowserDeletesItsStep() throws {
    let stack = try RoadmapStack(self)
    let tree = try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    stack.page(of: "Tie a bowline", in: app)
    app.buttons["roadmap-step-edit"].tap()
    XCTAssertTrue(app.navigationBars["Edit Step"].waitForExistence(timeout: 10))
    let description = app.descendants(matching: .any)["roadmap-form-description"]
    let deleteStep = app.descendants(matching: .any)["roadmap-form-delete"]
    XCTAssertTrue(description.waitForHittable(timeout: 10))
    description.tap()
    description.typeText(" Tied with eyes closed.")
    XCTAssertTrue(deleteStep.exists, "the form offers Delete Step while its step stands")

    try stack.edit(tree, [["delete": "Tie a bowline"]])
    XCTAssertTrue(deleteStep.waitForNonExistence(timeout: 60), "the browser's delete reaches the phone with the form open")
    XCTAssertTrue(app.navigationBars["Edit Step"].exists)
    XCTAssertTrue((description.value as? String)?.contains("Tied with eyes closed.") == true, "the form keeps the words")
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.staticTexts["Tie a bowline saved"].waitForExistence(timeout: 10))
    stack.kick(app)
    XCTAssertTrue(app.staticTexts["Tie a bowline is back · you edited it while it was removed elsewhere"].waitForExistence(timeout: 90))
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
    let row = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-listed", "E2E Refit, 0 of 6 done")).firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 60))
    row.tap()
    XCTAssertTrue(app.staticTexts["0 of 6 done"].waitForExistence(timeout: 30))

    try stack.away()
    try stack.deleteRoadmap(refit)
    app.buttons["roadmap-new-step"].tap()
    let name = app.descendants(matching: .any)["roadmap-form-name"]
    XCTAssertTrue(name.waitForHittable(timeout: 10))
    name.tap()
    name.typeText("Anchor at night")
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.roadmapStep("Anchor at night").waitForExistence(timeout: 10))
    stack.page(of: "Read the wind", in: app)
    app.buttons["roadmap-add-note"].tap()
    let note = app.textViews["roadmap-note-field"]
    XCTAssertTrue(note.waitForExistence(timeout: 10) && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    note.typeText("Two on, two off, from dusk.")
    app.buttons["roadmap-note-done"].tap()
    XCTAssertTrue(app.buttons["roadmap-note"].waitForLabel("Two on, two off, from dusk."))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    try stack.back()
    stack.kick(app)

    _ = stack.title("E2E Plan", in: app)
    app.titleMenuLeadingWithSetAside("E2E Plan").tap()
    XCTAssertTrue(app.navigationBars["Set Aside"].waitForExistence(timeout: 10))
    let change = { (words: String) in
      app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-set-aside-row", words)).firstMatch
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
    XCTAssertTrue(app.buttons["Discard"].waitForHittable(timeout: 5))
    app.buttons["Discard"].tap()
    XCTAssertTrue(anchor.waitForNonExistence(timeout: 10) && written.exists)
    app.buttons["roadmap-set-aside-discard-all"].tap()
    let answer = app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Discard All", "roadmap-set-aside-discard-all")).firstMatch
    XCTAssertTrue(answer.waitForHittable())
    answer.tap()
    XCTAssertTrue(app.navigationBars["Set Aside"].waitForNonExistence(timeout: 10))
    stack.wait("the browser holds E2E Plan alone") { $0.roadmaps.map(\.title) == ["E2E Plan"] }
    try stack.end(words: ["E2E Plan", "E2E Refit", "Anchor at night", "Read the wind", "Two on, two off"],
                  events: ["roadmap_sheet", "roadmap_board_create", "roadmap_board_workspace", "roadmap_write_cannot_land", "roadmap_kept"])
  }

  // Roadmap on iOS §3: a delete is held with Undo, and Undo inside the hold keeps the step for the browser too; a delete
  // held when the phone goes to the home screen lands at once, the browser reads it gone, and back at the front the band
  // has gone with its Undo.
  func testADeleteHeldWhenTheAppLeavesLandsAndItsUndoGoesWithIt() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch()
    let undo = app.buttons["roadmap-undo"]
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    let delete = { (step: String) in
      XCTAssertTrue(app.roadmapStep(step).waitForHittable(timeout: 10))
      app.roadmapStep(step).swipeLeft()
      XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
      app.buttons["Delete"].tap()
      XCTAssertTrue(app.buttons["Delete Step"].waitForExistence(timeout: 5))
      app.buttons["Delete Step"].tap()
      XCTAssertTrue(app.staticTexts["\(step) deleted"].waitForExistence(timeout: 10) && undo.exists)
    }
    delete("Read the wind")
    undo.tap()
    XCTAssertTrue(app.roadmapStep("Read the wind").waitForExistence(timeout: 10) && app.staticTexts["1 of 6 done"].exists)
    stack.wait("the delete taken back inside its hold leaves the step for the browser") { $0.roadmap("E2E Plan")?.steps.count == 6 }

    delete("Tie a bowline")
    XCUIDevice.shared.press(.home)
    stack.wait("the delete left behind lands while the app is away") { read in
      read.roadmap("E2E Plan")?.step("Tie a bowline") == nil && read.roadmap("E2E Plan")?.steps.count == 5
    }
    app.activate()
    XCTAssertTrue(app.staticTexts["1 of 5 done"].waitForExistence(timeout: 30))
    XCTAssertFalse(undo.exists || app.roadmapStep("Tie a bowline").exists)
    try stack.end(words: ["E2E Plan", "Read the wind", "Tie a bowline"], events: ["roadmap_board_delete", "roadmap_board_undo"])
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
    XCTAssertTrue(app.staticTexts["Roadmap planted · 10 steps · 2 already done"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["2 of 10 done"].waitForExistence(timeout: 10))
    stack.wait("the planted plan reaches the browser") { read in
      guard let cruise = read.roadmap("E2E Cruise") else { return false }
      return cruise.steps.count == 10 && Set(cruise.steps.filter(\.done).map(\.label)) == ["Pick the week", "Book the boat"]
    }
    try stack.end(words: ["E2E Cruise", "Pick the week", "Plan the route", "Provision for five days"],
                  events: ["roadmap_board_create", "birth"])
  }

  // Roadmap · iOS 02.16 to 02.18: a list the app copied is read back by Paste Steps under the roadmap's starting step and
  // added with its mark, which the browser reads; Undo takes the paste back whole, for the browser too.
  func testStepsPastedIntoARoadmapAreTakenBackByUndo() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan", done: ["Choose a sailing course"])
    let app = stack.launch(copying: "## Day sail\n- [x] Check the forecast\n- Plan the passage\n- Brief the crew\n- Pack the boat")
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 90))
    app.pasteSteps()
    XCTAssertTrue(app.buttons["roadmap-paste-add"].waitForExistence(timeout: 10))
    app.buttons["roadmap-paste-add"].tap()
    XCTAssertTrue(app.staticTexts["Added 5 steps"].waitForExistence(timeout: 10) && app.buttons["roadmap-undo"].exists)
    XCTAssertTrue(app.staticTexts["2 of 11 done"].waitForExistence(timeout: 5))
    stack.wait("the pasted steps reach the browser") { read in
      read.roadmap("E2E Plan")?.steps.count == 11 && read.roadmap("E2E Plan")?.step("Check the forecast")?.done == true
    }
    app.buttons["roadmap-undo"].tap()
    XCTAssertTrue(app.staticTexts["1 of 6 done"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.roadmapStep("Day sail").exists)
    stack.wait("their Undo reaches the browser") { read in
      read.roadmap("E2E Plan")?.steps.count == 6 && read.roadmap("E2E Plan")?.step("Day sail") == nil
    }
    try stack.end(words: ["E2E Plan", "Day sail", "Check the forecast", "Plan the passage"], events: ["roadmap_board_create", "roadmap_board_undo"])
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
    stack.title("E2E Plan", in: app).tap()
    XCTAssertTrue(app.buttons["Activity"].waitForExistence(timeout: 5))
    app.buttons["Activity"].tap()
    XCTAssertTrue(app.navigationBars["Activity"].waitForExistence(timeout: 10))
    let row = { (words: String) in
      app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-activity-row", words)).firstMatch
    }
    XCTAssertTrue(row("Completed Name the boat parts, ").waitForExistence(timeout: 10))
    XCTAssertTrue(row("Completed Choose a sailing course, ").exists)
    try stack.end(words: ["E2E Plan", "Name the boat parts"], events: ["roadmap_activity"])
  }
}
