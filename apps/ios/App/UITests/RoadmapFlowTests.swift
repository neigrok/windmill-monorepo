import UIKit
import XCTest

// The Roadmap room's flows on the simulator's boards: a step's workspace (Roadmap · iOS 03.2, 03.3, 03.10, 03.11, 03.14),
// the step form's links (05.1, 05.8), the Board's Find and several steps selected (F.21 to F.24, F.29 to F.32), Kinds in
// Roadmap Details and over the form (F.20, 06.1 to 06.5b), the Graph's (F.2 to F.4, 04.4, 04.7), then Activity and a step's
// History (01.13, 01.13b, 03.12), the room's first read (01.5b), and plans: New Roadmap from a copied plan or a file (01.6,
// 01.8 to 01.8c) and Paste Steps (02.16 to 02.18). The canvas is one element, as VoiceOver hears it, so a step is tapped
// where the layout seats it: *Learn to sail* opens at the phone's working zoom with the middle of its seats' box at the
// centre of what the bars leave, and each step stands a known way from that centre
// (`packages/api-contract/roadmap/layout/learn-to-sail.json` pins the seats). The zoom floor is half the opening zoom, and
// the pinch ceiling 2.94 times it.
@MainActor final class RoadmapFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  // A flow that reads what the band says launches with it standing ten minutes (`-band-stands`), so a slow runner cannot
  // outlast it. Text `copying` names, the app copies itself at launch (`WM_COPIED_STEPS`).
  func launch(_ board: String, standing: Bool = false, asking more: [String] = [], copying copied: String? = nil) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", board] + (standing ? ["-band-stands", "600"] : []) + more
    app.launchEnvironment["WM_COPIED_STEPS"] = copied
    app.launch()
    return app
  }

  // A step's page, opened from its Board row.
  func page(of step: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(app.roadmapStep(step).waitForExistence(timeout: 30), file: file, line: line)
    app.roadmapStep(step).tap()
    XCTAssertTrue(app.roadmapStepPage(step), file: file, line: line)
  }

  // A subtask's row, the switch VoiceOver hears, and the Subtasks header with its count.
  func subtask(_ words: String, in app: XCUIApplication) -> XCUIElement {
    app.switches.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-subtask", words)).firstMatch
  }

  func subtasks(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["roadmap-step-subtasks"] }

  // A link's row on a step's page, or in its form, by what it says.
  func link(_ label: String, in app: XCUIApplication, form: Bool = false) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label == %@", form ? "roadmap-form-link" : "roadmap-step-link", label))
      .firstMatch
  }

  // New Link, raised by a button, filled and added: return in Title goes on to URL, and Add waits for an address.
  func addLink(_ title: String, _ address: String, raisedBy button: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let add = app.buttons["roadmap-link-add"], name = app.textFields["roadmap-link-title"]
    XCTAssertTrue(app.buttons[button].waitForHittable(timeout: 10), file: file, line: line)
    app.buttons[button].tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10) && app.navigationBars["New Link"].exists && !add.isEnabled, file: file, line: line)
    XCTAssertEqual([name.label, app.textFields["roadmap-link-url"].label], ["Title", "URL"], file: file, line: line)
    name.tap()
    name.typeText(title + "\n")
    XCTAssertFalse(add.isEnabled, file: file, line: line)
    app.textFields["roadmap-link-url"].tap()
    app.textFields["roadmap-link-url"].typeText(address)
    XCTAssertTrue(add.wait(for: \.isEnabled, toEqual: true, timeout: 5), file: file, line: line)
    add.tap()
    XCTAssertTrue(name.waitForNonExistence(timeout: 10), file: file, line: line)
  }

  // Roadmap · iOS 03.2, 03.3, 03.5, 03.10, 03.11 and 03.14, on a phone never signed in and on its copy alone: a step's
  // workspace starts as its three add rows; Add Subtask takes a subtask at each return and keeps the field, with the foot
  // away while it has the keyboard; a tap checks one; the note is written on its own screen and Done returns to the step;
  // Add Link raises the two-field form, whose Add waits for an address; and after a relaunch the page holds all of it.
  func testAStepsWorkspaceIsWrittenSignedOutAndFoundAfterARelaunch() {
    let app = launch("roadmap-empty")
    let roadmapName = app.textFields["roadmap-new-name"], field = app.textFields["roadmap-add-subtask"], complete = app.buttons["roadmap-complete"]
    XCTAssertTrue(app.buttons["roadmap-new"].waitForExistence(timeout: 30))
    app.buttons["roadmap-new"].tap()
    XCTAssertTrue(roadmapName.waitForExistence(timeout: 10))
    roadmapName.tap()
    roadmapName.typeText("Learn to cook")
    XCTAssertTrue(app.buttons["roadmap-new-create"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    app.buttons["roadmap-new-create"].tap()
    page(of: "Learn to cook", in: app)

    XCTAssertEqual(subtasks(app).label, "Subtasks, Only you")
    XCTAssertTrue(field.exists && app.buttons["roadmap-add-note"].exists && app.buttons["roadmap-add-link"].exists && complete.exists)
    XCTAssertEqual([field.label, field.placeholderValue], ["Add Subtask", "Add Subtask"])
    field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5) && complete.waitForNonExistence(timeout: 5))
    field.typeText("Buy onions\n")
    XCTAssertTrue(subtask("Buy onions", in: app).waitForExistence(timeout: 10))
    field.typeText("Sharpen the knife\n")
    XCTAssertTrue(subtask("Sharpen the knife", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(subtasks(app).waitForLabel("Subtasks, 0 of 2, Only you"))
    // Return on the empty field adds nothing and lets go of the keyboard, and the foot is back.
    field.typeText("\n")
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5) && complete.waitForExistence(timeout: 5))

    XCTAssertEqual(subtask("Buy onions", in: app).value as? String, "0")
    subtask("Buy onions", in: app).tap()
    XCTAssertTrue(subtask("Buy onions", in: app).waitForValue("1") && subtasks(app).waitForLabel("Subtasks, 1 of 2, Only you"))
    XCTAssertTrue(complete.exists && !app.staticTexts["roadmap-subtasks-done"].exists)

    app.buttons["roadmap-add-note"].tap()
    let note = app.textViews["roadmap-note-field"]
    XCTAssertTrue(note.waitForExistence(timeout: 10) && app.navigationBars["Note"].exists && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    XCTAssertEqual(note.label, "Note")
    note.typeText("Dice, do not mash.")
    app.buttons["roadmap-note-done"].tap()
    XCTAssertTrue(app.roadmapStepPage("Learn to cook"))
    XCTAssertTrue(app.buttons["roadmap-note"].waitForLabel("Dice, do not mash.") && !app.buttons["roadmap-add-note"].exists)

    addLink("Knife skills", "example.com/knives", raisedBy: "roadmap-add-link", in: app)
    XCTAssertTrue(link("Knife skills, example.com", in: app).waitForExistence(timeout: 10))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.navigationBars["Learn to cook"].waitForExistence(timeout: 30))
    page(of: "Learn to cook", in: app)
    XCTAssertEqual(subtasks(app).label, "Subtasks, 1 of 2, Only you")
    XCTAssertEqual([subtask("Buy onions", in: app).value as? String, subtask("Sharpen the knife", in: app).value as? String], ["1", "0"])
    XCTAssertEqual(app.buttons["roadmap-note"].label, "Dice, do not mash.")
    XCTAssertTrue(link("Knife skills, example.com", in: app).exists && app.buttons["roadmap-add-link"].exists)
  }

  // Roadmap · iOS 03.2 and 03.3: a workspace that arrived with its account; the last subtask checked says All subtasks
  // done and leaves the step Up next, and a second tap takes the check back; a subtask and a link slide left for Delete.
  func testEverySubtaskDoneCompletesNothingAndASubtaskOrLinkSlidesToDelete() {
    let app = launch("roadmap-workspace")
    let done = app.staticTexts["roadmap-subtasks-done"]
    page(of: "Read the wind", in: app)
    XCTAssertEqual(subtasks(app).label, "Subtasks, 1 of 2, Only you")
    XCTAssertEqual([subtask("Watch the telltales for ten minutes", in: app).value as? String, subtask("Check the harbour flag", in: app).value as? String], ["1", "0"])
    XCTAssertFalse(done.exists)

    subtask("Check the harbour flag", in: app).tap()
    XCTAssertTrue(done.waitForExistence(timeout: 10) && subtasks(app).waitForLabel("Subtasks, 2 of 2, Only you"))
    XCTAssertEqual(done.label, "All subtasks done")
    XCTAssertTrue(app.buttons["roadmap-complete"].exists && !app.buttons["roadmap-reset"].exists)
    subtask("Check the harbour flag", in: app).tap()
    XCTAssertTrue(subtasks(app).waitForLabel("Subtasks, 1 of 2, Only you") && done.waitForNonExistence(timeout: 5))

    subtask("Check the harbour flag", in: app).swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
    app.buttons["Delete"].tap()
    XCTAssertTrue(subtasks(app).waitForLabel("Subtasks, 1 of 1, Only you") && !subtask("Check the harbour flag", in: app).exists)

    app.swipeUp()
    let guide = link("Telltale guide, rya.org.uk", in: app)
    XCTAssertTrue(guide.waitForExistence(timeout: 5) && app.buttons["roadmap-note"].label == "Gusts show as dark patches on the water. Look upwind before leaving the dock.")
    guide.swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
    app.buttons["Delete"].tap()
    XCTAssertTrue(guide.waitForNonExistence(timeout: 10))
  }

  // A second phone of the account adds a subtask to the step whose page this phone has open, and the page shows it.
  func testASecondPhonesSubtaskArrivesOnAnOpenPage() {
    let app = launch("roadmap-two-phones")
    page(of: "Read the wind", in: app)
    XCTAssertTrue(subtask("Ask about the tide table", in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.roadmapStepPage("Read the wind") && subtasks(app).waitForLabel("Subtasks, 0 of 1, Only you"))
  }

  // Roadmap · iOS 05.1, 05.8 and 03.11: the form lists the links its step shares; one slides left for Delete and Add
  // Link takes another through the same two fields, both part of the draft, which Save writes in its one gesture.
  func testTheFormsLinksAreRemovedAndAddedInItsDraftAndSaved() {
    let app = launch("roadmap-learn-to-sail")
    let commit = app.buttons["roadmap-form-commit"], beaufort = link("Beaufort wind scale, metoffice.gov.uk", in: app)
    let held = link("Beaufort wind scale, metoffice.gov.uk", in: app, form: true)
    page(of: "Read the wind", in: app)
    XCTAssertTrue(beaufort.exists)
    app.buttons["roadmap-step-edit"].tap()
    XCTAssertTrue(app.navigationBars["Edit Step"].waitForExistence(timeout: 10) && !commit.isEnabled)
    XCTAssertTrue(held.waitForExistence(timeout: 5))

    held.swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForExistence(timeout: 5))
    app.buttons["Delete"].tap()
    XCTAssertTrue(held.waitForNonExistence(timeout: 5) && commit.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    addLink("Telltale guide", "rya.org.uk/telltales", raisedBy: "roadmap-form-add-link", in: app)
    XCTAssertTrue(link("Telltale guide, rya.org.uk", in: app, form: true).waitForExistence(timeout: 5))
    commit.tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind") && link("Telltale guide, rya.org.uk", in: app).waitForExistence(timeout: 10) && !beaufort.exists)
  }

  // Find, up from the title's menu with its field ready to type in.
  func find(_ roadmap: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    app.openRoadmapMenu(roadmap, file: file, line: line)
    app.buttons["Find a Step"].tap()
    let field = app.searchFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5) && app.keyboards.firstMatch.waitForExistence(timeout: 10), file: file, line: line)
    return field
  }

  // Several steps selected, from the title's menu.
  func selectSteps(_ roadmap: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    app.openRoadmapMenu(roadmap, file: file, line: line)
    app.buttons["Select Steps"].tap()
    XCTAssertTrue(app.buttons["roadmap-select-done"].waitForExistence(timeout: 5) && app.navigationBars["0 Selected"].exists, file: file, line: line)
  }

  func closeFind(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let close = app.buttons.matching(NSPredicate(format: "label ==[c] %@", "close")).firstMatch
    XCTAssertTrue(close.waitForExistence(timeout: 5), file: file, line: line)
    close.tap()
    XCTAssertTrue(app.searchFields.firstMatch.waitForNonExistence(timeout: 5) && app.buttons["roadmap-new-step"].waitForExistence(timeout: 5),
                  file: file, line: line)
  }

  // The steps the Board lists on screen, by what each row says.
  func rows(_ app: XCUIApplication) -> [String] {
    let rows = app.descendants(matching: .any).matching(identifier: "roadmap-step")
    return (0..<rows.count).map { rows.element(boundBy: $0).label }
  }

  // Roadmap · iOS F.20 to F.22, F.29 and F.31, 06.1 and 06.3, on a phone never signed in and on its copy alone: Kinds in
  // Roadmap Details adds a kind on the next free hue and names it; two steps selected are recolored to it in one gesture;
  // Find narrows by the new kind and then by words, and closes; and after a relaunch the kind and the steps' colour are
  // there, with nothing narrowed.
  func testAKindAddedStepsRecoloredAndFindByKindAndWordsAreFoundAfterARelaunch() {
    let app = launch("roadmap-many")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 60))
    let practice = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-kinds-row", "Practice")).firstMatch
    let worn = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-find-kind", "Practice")).firstMatch
    app.openRoadmapDetails("Learn to sail", page: "kinds")
    XCTAssertTrue(app.buttons["roadmap-kinds-add"].waitForExistence(timeout: 10))
    let listed = app.buttons.matching(identifier: "roadmap-kinds-row")
    XCTAssertEqual((0..<listed.count).map { listed.element(boundBy: $0).label },
                   ["Build, Things you make, 3", "Learn, Things you figure out, 2", "Milestone, Moments that matter, 1", "Sky, 2"])
    app.buttons["roadmap-kinds-add"].tap()
    let name = app.textFields["roadmap-kind-name"]
    XCTAssertTrue(app.navigationBars["Brick"].waitForExistence(timeout: 5) && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    name.typeText("Practice")
    app.textFields["roadmap-kind-description"].tap()
    app.textFields["roadmap-kind-description"].typeText("Hours on the water")
    XCTAssertTrue(app.navigationBars["Practice"].waitForExistence(timeout: 5))
    app.navigationBars["Practice"].buttons.element(boundBy: 0).tap()
    XCTAssertTrue(practice.waitForLabel("Practice, Hours on the water, 0"))
    app.navigationBars["Kinds"].buttons.element(boundBy: 0).tap()
    app.closeRoadmapDetails()

    selectSteps("Learn to sail", in: app)
    XCTAssertFalse(app.buttons["roadmap-view"].exists || app.buttons["roadmap-new-step"].exists || app.buttons["roadmap-ask-coach"].exists)
    app.roadmapStep("Tie a bowline").tap()
    app.roadmapStep("Sail a triangle").tap()
    XCTAssertTrue(app.navigationBars["2 Selected"].waitForExistence(timeout: 5))
    app.buttons["roadmap-recolor"].tap()
    XCTAssertTrue(app.buttons["Practice"].waitForExistence(timeout: 5) && app.staticTexts["2 steps · Learn"].exists)
    app.buttons["Practice"].tap()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForExistence(timeout: 10) && app.navigationBars["Learn to sail"].exists)

    let field = find("Learn to sail", in: app)
    XCTAssertTrue(worn.waitForExistence(timeout: 5))
    worn.tap()
    XCTAssertTrue(app.roadmapStep("Sail a triangle").waitForExistence(timeout: 5))
    XCTAssertEqual(rows(app), ["Tie a bowline", "Sail a triangle, 2 to go"])
    XCTAssertEqual([app.roadmapGroup("upNext").label, app.roadmapGroup("locked").label], ["Up next, 1", "Locked, 1"])
    field.typeText("bowline")
    XCTAssertTrue(app.roadmapStep("Sail a triangle").waitForNonExistence(timeout: 5))
    XCTAssertEqual(rows(app), ["Tie a bowline"])
    XCTAssertTrue(app.staticTexts["3 of 8 done"].exists)
    closeFind(app)
    XCTAssertTrue(app.roadmapGroup("upNext").waitForLabel("Up next, 2"))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30) && app.roadmapGroup("upNext").label == "Up next, 2")
    _ = find("Learn to sail", in: app)
    XCTAssertTrue(worn.waitForExistence(timeout: 5))
    worn.tap()
    XCTAssertTrue(app.roadmapGroup("upNext").waitForLabel("Up next, 1"))
    XCTAssertEqual(rows(app), ["Tie a bowline", "Sail a triangle, 2 to go"])
  }

  // Roadmap · iOS F.8, F.28 to F.32: Open in Graph from a row's menu shows the step selected on the Graph; two steps
  // selected are deleted after one question that says it is final; and with every step chosen, the starting one with them,
  // Delete says on itself why it cannot while Recolor still can.
  func testAStepOpensInTheGraphAndSeveralAreDeletedAfterOneQuestion() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    app.roadmapStep("Sail solo").press(forDuration: 1)
    XCTAssertTrue(app.buttons["Open in Graph"].waitForExistence(timeout: 5))
    app.buttons["Open in Graph"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-graph"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["roadmap-graph-step"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.buttons["roadmap-graph-step"].label, "Milestone, Sail solo")
    app.roadmapView("Board").tap()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 10))

    let delete = app.buttons["roadmap-delete-steps"]
    selectSteps("Learn to sail", in: app)
    XCTAssertTrue(delete.waitForExistence(timeout: 5) && !delete.isEnabled)
    app.roadmapStep("Tie a bowline").tap()
    app.roadmapStep("Sail a triangle").tap()
    XCTAssertTrue(delete.waitForLabel("Delete 2 Steps") && delete.isEnabled)
    delete.tap()
    XCTAssertTrue(app.staticTexts["Delete 2 steps?"].waitForExistence(timeout: 5) && app.staticTexts["You can’t undo this."].exists)
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete 2 Steps", "roadmap-delete-steps")).firstMatch.tap()
    XCTAssertTrue(app.staticTexts["3 of 6 done"].waitForExistence(timeout: 10) && app.buttons["roadmap-new-step"].waitForExistence(timeout: 5))
    XCTAssertFalse(delete.exists || app.roadmapStep("Tie a bowline").exists)

    app.roadmapStep("Read the wind").press(forDuration: 1)
    XCTAssertTrue(app.buttons["Select"].waitForExistence(timeout: 5))
    app.buttons["Select"].tap()
    XCTAssertTrue(app.navigationBars["1 Selected"].waitForExistence(timeout: 5))
    app.buttons["roadmap-select-all"].tap()
    XCTAssertTrue(app.navigationBars["6 Selected"].waitForExistence(timeout: 5) && app.buttons["Deselect All"].exists)
    XCTAssertTrue(app.buttons["roadmap-recolor"].isEnabled && delete.isEnabled)
    let top = delete.frame.minY
    delete.tap()
    XCTAssertTrue(app.staticTexts["A roadmap keeps one starting step"].waitForExistence(timeout: 5))
    XCTAssertLessThan(app.staticTexts["A roadmap keeps one starting step"].frame.maxY, top)
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
    XCTAssertTrue(app.staticTexts["A roadmap keeps one starting step"].waitForNonExistence(timeout: 5))
    app.buttons["roadmap-select-done"].tap()
    XCTAssertTrue(app.buttons["roadmap-new-step"].waitForExistence(timeout: 5) && app.buttons["roadmap-view"].exists)
  }

  // Roadmap · iOS F.22, 02.6, 05.2, 06.2, 06.5 and 06.5b: words that match nothing offer a new step of that name, whose form
  // opens named so; Edit Kinds in the form's Kind list raises Kinds over the form, where a hue another kind wears is dimmed
  // and cannot be chosen; a kind no step wears is removed in edit mode once its question is answered; and the step created
  // stands on the Board under Find's words.
  func testFindOffersANewStepOfItsWordsAndAKindNoStepWearsIsRemoved() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    find("Learn to sail", in: app).typeText("reef")
    XCTAssertTrue(app.staticTexts["No steps match “reef”"].waitForExistence(timeout: 5))
    app.buttons["roadmap-find-new-step"].tap()
    XCTAssertTrue(app.textFields["roadmap-form-name"].waitForValue("reef"))
    app.buttons["roadmap-form-kind"].tap()
    XCTAssertTrue(app.buttons["roadmap-edit-kinds"].waitForExistence(timeout: 5))
    app.buttons["roadmap-edit-kinds"].tap()
    XCTAssertTrue(app.buttons["roadmap-kinds-add"].waitForExistence(timeout: 10))

    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-kinds-row", "Build")).firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Build"].waitForExistence(timeout: 5))
    let olive = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Olive")).firstMatch
    XCTAssertTrue(olive.exists)
    XCTAssertEqual(olive.label, "Olive, In use by Learn")
    olive.tap()
    XCTAssertTrue(app.navigationBars["Build"].exists)
    XCTAssertFalse(olive.isSelected || olive.isEnabled)
    app.navigationBars["Build"].buttons.element(boundBy: 0).tap()

    app.buttons["roadmap-kinds-add"].tap()
    XCTAssertTrue(app.navigationBars["Brick"].waitForExistence(timeout: 5))
    app.navigationBars["Brick"].buttons.element(boundBy: 0).tap()
    // In edit mode a row says its delete control first: *Remove, Brick, 0*.
    let brick = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-kinds-row", "Brick")).firstMatch
    XCTAssertTrue(brick.waitForExistence(timeout: 5))
    app.buttons["roadmap-kinds-edit"].tap()
    XCTAssertTrue(app.staticTexts["A kind that steps wear can’t be removed."].waitForExistence(timeout: 5) && brick.waitForLabel("Remove, Brick, 0"))
    let build = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-kinds-row", "Build")).firstMatch
    XCTAssertEqual(build.label, "Build, Things you make, 3")
    brick.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)).tap()
    let remove = app.buttons["Delete"]
    XCTAssertTrue(remove.waitForExistence(timeout: 5))
    remove.tap()
    XCTAssertTrue(app.staticTexts["Delete Brick?"].waitForExistence(timeout: 5) && app.staticTexts["You can’t undo this."].exists)
    XCTAssertTrue(brick.exists)
    app.buttons["Delete Kind"].tap()
    XCTAssertTrue(brick.waitForNonExistence(timeout: 10))

    app.buttons["roadmap-kinds-close"].tap()
    XCTAssertTrue(app.buttons["roadmap-kinds-add"].waitForNonExistence(timeout: 5))
    app.roadmapKind("Sky").tap()
    XCTAssertTrue(app.buttons["roadmap-form-kind"].waitForLabel("Kind, Sky", timeout: 5))
    app.buttons["roadmap-form-commit"].tap()
    XCTAssertTrue(app.staticTexts["3 of 9 done"].waitForExistence(timeout: 10) && app.roadmapStep("reef").waitForExistence(timeout: 5))
    XCTAssertEqual(rows(app), ["reef"])
    XCTAssertEqual(app.searchFields.firstMatch.value as? String, "reef")
  }

  // The canvas of the open roadmap, once the bar's button has shown the Graph, and the centre of what the bars leave of it.
  func graph(of app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) -> (canvas: XCUIElement, centre: CGPoint) {
    XCTAssertTrue(app.roadmapView("Graph").waitForExistence(timeout: 30), file: file, line: line)
    app.roadmapView("Graph").tap()
    let canvas = app.descendants(matching: .any)["roadmap-graph"]
    XCTAssertTrue(canvas.waitForExistence(timeout: 10), file: file, line: line)
    return (canvas, CGPoint(x: canvas.frame.midX, y: canvas.frame.midY))
  }

  // The selected step at the foot, by what it says: the step's colour and its name.
  func bar(_ label: String, in app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-graph-step", label)).firstMatch
  }

  // The canvas once it says so much of the roadmap is done.
  func graph(saying progress: String, in app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND value == %@", "roadmap-graph", progress)).firstMatch
  }

  // A point of the screen so many points right of and under that centre.
  func point(_ app: XCUIApplication, from centre: CGPoint, right: Double, down: Double) -> XCUICoordinate {
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: centre.x + right, dy: centre.y + down))
  }

  // F.2 and F.3: the bar's button shows the Graph in place of the Board; a tap rings a step, which takes the foot's row with
  // Coach a circle beside it, a tap on empty canvas gives the row back, and the row opens the step's page. The Graph follows
  // a step completed there, and the roadmap opens on its Graph again at the next launch.
  func testTheBarShowsTheGraphATapSelectsAStepAndItsRowOpensItsPage() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    let (canvas, centre) = graph(of: app)
    XCTAssertEqual("\(canvas.label) · \(canvas.value as? String ?? "")", "Graph · 3 of 8 done")
    let selected = app.buttons["roadmap-graph-step"], add = app.buttons["roadmap-new-step"]
    XCTAssertFalse(app.roadmapGroup("locked").exists || selected.exists)
    XCTAssertTrue(add.exists && app.buttons["roadmap-ask-coach"].exists)

    point(app, from: centre, right: 92, down: 62).tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
    XCTAssertTrue(add.waitForNonExistence(timeout: 5) && app.buttons["roadmap-ask-coach"].exists)
    point(app, from: centre, right: -100, down: -150).tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5) && add.waitForExistence(timeout: 5))
    point(app, from: centre, right: 4, down: 101).tap()
    XCTAssertTrue(bar("Learn, Tie a bowline", in: app).waitForExistence(timeout: 5))

    selected.tap()
    XCTAssertTrue(app.roadmapStepPage("Tie a bowline"))
    app.buttons["roadmap-complete"].tap()
    XCTAssertTrue(app.buttons["roadmap-reset"].waitForExistence(timeout: 10))
    app.navigationBars.buttons.element(boundBy: 0).tap()
    XCTAssertTrue(graph(saying: "4 of 8 done", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["4 of 8 done"].exists)

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(graph(saying: "4 of 8 done", in: app).waitForExistence(timeout: 30))
    XCTAssertFalse(app.roadmapGroup("locked").exists)
    app.roadmapView("Board").tap()
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 10))
    XCTAssertFalse(canvas.exists)
  }

  // 04.4: a pinch zooms about the fingers, between the layout's floor and the pinch ceiling, and one finger pans. The
  // same point of the canvas holds another step once the picture has grown or moved under it.
  func testAPinchZoomsAndADragPansThePictureInsideItsFraming() {
    let app = launch("roadmap-learn-to-sail")
    let (canvas, centre) = graph(of: app)
    let selected = app.buttons["roadmap-graph-step"]
    let empty = point(app, from: centre, right: -100, down: -150)
    point(app, from: centre, right: -6, down: 93).tap()
    XCTAssertTrue(bar("Learn, Tie a bowline", in: app).waitForExistence(timeout: 5))
    empty.tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))

    // Pinched in to the ceiling, *Name the boat parts* has come under that point from 32 points under the centre.
    canvas.pinch(withScale: 6, velocity: 3)
    point(app, from: centre, right: -6, down: 93).tap()
    XCTAssertTrue(bar("Sky, Name the boat parts", in: app).waitForExistence(timeout: 5))
    empty.tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))

    // Pinched out to the floor, *Read the wind* stands half as far from the centre as it opened, and its opening place
    // is empty canvas.
    canvas.pinch(withScale: 0.1, velocity: -3)
    point(app, from: centre, right: 92, down: 62).tap()
    XCTAssertFalse(selected.waitForExistence(timeout: 2))
    point(app, from: centre, right: 46, down: 31).tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
    empty.tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))

    // One finger drags the picture down, and the step with it.
    let middle = point(app, from: centre, right: 0, down: 0)
    middle.press(forDuration: 0.1, thenDragTo: point(app, from: centre, right: 0, down: 80))
    point(app, from: centre, right: 46, down: 105).tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
  }

  // Roadmap on iOS §5: once a pinch that held its picture rests, the picture is the camera's. The launch has a pinch
  // hold on a roadmap of any size; after a pinch in to the ceiling and one out to the floor, a tap finds the step that
  // stands under the finger.
  func testAHeldPinchLeavesEachStepUnderTheFinger() {
    let app = launch("roadmap-learn-to-sail", asking: ["-graph-crowd", "0"])
    let (canvas, centre) = graph(of: app)
    let selected = app.buttons["roadmap-graph-step"]
    canvas.pinch(withScale: 6, velocity: 3)
    point(app, from: centre, right: -6, down: 93).tap()
    XCTAssertTrue(bar("Sky, Name the boat parts", in: app).waitForExistence(timeout: 5))
    point(app, from: centre, right: -100, down: -150).tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))
    canvas.pinch(withScale: 0.1, velocity: -3)
    point(app, from: centre, right: 46, down: 31).tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
  }

  // F.4: with no Up next step in view the foot offers the way to one. A tap selects the first and glides it to the centre of
  // what the bars leave; a long press lists them all in Roadmap Order under their count, and one picked there is brought the
  // same way.
  func testNextGoesToTheFirstUpNextStepAndItsLongPressListsThemAll() {
    let app = launch("roadmap-learn-to-sail")
    let (canvas, centre) = graph(of: app)
    let next = app.buttons["roadmap-graph-next"], selected = app.buttons["roadmap-graph-step"]
    let middle = point(app, from: centre, right: 0, down: 0)
    XCTAssertFalse(next.exists)
    canvas.pinch(withScale: 6, velocity: 3)
    middle.press(forDuration: 0.1, thenDragTo: point(app, from: centre, right: 0, down: 220))
    XCTAssertTrue(next.waitForExistence(timeout: 5))
    XCTAssertEqual(next.label, "Next")
    next.tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5) && next.waitForNonExistence(timeout: 5))
    point(app, from: centre, right: -150, down: 180).tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))
    middle.tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
    point(app, from: centre, right: -150, down: 180).tap()
    XCTAssertTrue(selected.waitForNonExistence(timeout: 5))

    canvas.pinch(withScale: 6, velocity: 3)
    point(app, from: centre, right: 0, down: -200).press(forDuration: 0.1, thenDragTo: point(app, from: centre, right: 0, down: 280))
    XCTAssertTrue(next.waitForExistence(timeout: 5))
    next.press(forDuration: 1)
    XCTAssertTrue(app.staticTexts["2 up next"].waitForExistence(timeout: 5))
    let listed = app.buttons.matching(NSPredicate(format: "label IN %@", ["Read the wind", "Tie a bowline"])).allElementsBoundByIndex
    XCTAssertEqual(listed.map(\.label), ["Read the wind", "Tie a bowline"])
    listed[1].tap()
    XCTAssertTrue(bar("Learn, Tie a bowline", in: app).waitForExistence(timeout: 5))
  }

  // F.4: Fit stands at the foot while part of the roadmap is out of view and shows it whole, each step where the roadmap
  // opened it, with the bars where they are.
  func testFitShowsTheWholeRoadmapUnderItsBarsAndThenLeaves() {
    let app = launch("roadmap-learn-to-sail")
    let (canvas, centre) = graph(of: app)
    let fit = app.buttons["roadmap-fit"], barred = canvas.frame
    XCTAssertFalse(fit.exists)
    canvas.pinch(withScale: 6, velocity: 3)
    XCTAssertTrue(fit.waitForExistence(timeout: 5))
    fit.tap()
    XCTAssertTrue(fit.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["room-menu"].exists && app.buttons["roadmap-view"].exists && app.buttons["roadmap-new-step"].exists)
    XCTAssertEqual(canvas.frame, barred)
    point(app, from: centre, right: 92, down: 62).tap()
    XCTAssertTrue(bar("Sky, Read the wind", in: app).waitForExistence(timeout: 5))
  }

  // 02.15 and 04.7: a roadmap with no step asks for the first, and there is no Graph to show of it yet.
  func testARoadmapWithNoStepAsksForItsFirstAndShowsNoGraph() {
    let app = launch("roadmap-no-steps")
    XCTAssertTrue(app.staticTexts["Your first step"].waitForExistence(timeout: 30))
    XCTAssertTrue(app.staticTexts["Give your roadmap a place to start."].exists && app.roadmapView("Graph").exists)
    XCTAssertFalse(app.roadmapView("Graph").isEnabled)
    app.buttons["roadmap-first-step"].tap()
    XCTAssertTrue(app.textFields["roadmap-form-name"].waitForExistence(timeout: 10))
  }

  // A row of Activity, or of a step's History, whose label begins with the words given.
  func activityRow(_ words: String, in app: XCUIApplication, history: Bool = false) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@",
                                                         history ? "roadmap-history-row" : "roadmap-activity-row", words)).firstMatch
  }

  // Roadmap · iOS 01.13b and 03.12, on a phone never signed in and with no server: Activity in Roadmap Details reads the
  // phone's copy, its completions newest first and the eight steps planted at once folded into one row a tap opens; a
  // row closes the sheet on its step's page, whose last row opens its History, the step's completion over its creation.
  func testActivityAndAStepsHistoryReadThePhonesCopySignedOut() {
    let app = launch("roadmap-many")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    app.openRoadmapDetails("Learn to sail", page: "activity")
    XCTAssertTrue(app.navigationBars["Activity"].waitForExistence(timeout: 10))
    let folded = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-activity-added", "Added 8 steps, ")).firstMatch
    XCTAssertTrue(activityRow("Completed Rig the boat, ", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(activityRow("Completed Name the boat parts, ", in: app).exists && activityRow("Completed Choose a sailing course, ", in: app).exists)
    XCTAssertTrue(folded.exists && !activityRow("Added Sail solo, ", in: app).exists)
    folded.tap()
    XCTAssertTrue(activityRow("Added Sail solo, ", in: app).waitForExistence(timeout: 5))

    activityRow("Completed Rig the boat, ", in: app).tap()
    XCTAssertTrue(app.roadmapStepPage("Rig the boat"))
    // The page's last row, drawn up until it stands clear of the foot.
    let history = app.buttons["roadmap-step-history"]
    for _ in 0..<8 where !(history.exists && history.isHittable && history.frame.maxY < app.frame.maxY - 120) { app.swipeUp(velocity: .slow) }
    XCTAssertTrue(history.waitForHittable(timeout: 5))
    history.tap()
    XCTAssertTrue(app.navigationBars["History"].waitForExistence(timeout: 10))
    XCTAssertTrue(activityRow("Completed, ", in: app, history: true).waitForExistence(timeout: 10))
    XCTAssertTrue(activityRow("Added, ", in: app, history: true).exists)
    XCTAssertEqual(app.descendants(matching: .any).matching(identifier: "roadmap-history-row").count, 2)
  }

  // 01.5b: while the signed-in phone's first read of its roadmaps runs, the room is its bar alone with a spinner, and the
  // Board takes its place once the copy is read.
  func testTheRoomsFirstReadShowsItsBarAndASpinnerUntilTheBoard() {
    let app = launch("roadmap-first-read")
    let spinner = app.descendants(matching: .any)["roadmap-first-read"]
    XCTAssertTrue(spinner.waitForExistence(timeout: 30))
    XCTAssertTrue(app.buttons["room-menu"].exists && !app.buttons["roadmap-view"].exists && !app.buttons["roadmap-new-step"].exists)
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 60))
    XCTAssertFalse(spinner.exists)
  }

  // The boards' copied plan, *Summer cruise* (RoadmapFixture.summerCruise), as a person copies it in another app.
  static let summerCruise = """
    Summer cruise
    - [x] Pick the week
    - [x] Book the boat
      - Plan the route
        Out by the north channel, back along the coast.
        Two nights at anchor.
        - Check the tides
        - Mark the harbours
    ## Galley
    - Provision for five days
      Water, fuel and food for four.
    ## Crew
    - Brief the crew
      Watches, knots and the man-overboard drill.
    ## Deck
    - Cast off
    """

  // The counts a plan read back shows, each as VoiceOver hears its row: its words and its number.
  func counts(_ app: XCUIApplication) -> [String] {
    ["roadmap-plan-steps", "roadmap-plan-branches", "roadmap-plan-done", "roadmap-plan-notes"].compactMap { (identifier: String) -> String? in
      let row = app.descendants(matching: .any)[identifier]
      return row.exists ? row.label : nil
    }
  }

  // The labels of the plan's steps New Roadmap or Paste Steps reads back, in order.
  func planned(_ app: XCUIApplication) -> [String] {
    let rows = app.descendants(matching: .any).matching(identifier: "roadmap-planned-step")
    return (0..<rows.count).map { rows.element(boundBy: $0).label }
  }

  // Roadmap · iOS 01.6, 01.8, 01.8b and 01.8c, signed out: Start from offers a copied plan and a file; a file the phone
  // cannot read is said in Start from's footer and plants nothing; a plan pasted through the system's Paste button is read
  // back, named by its first line, with its counts and its first steps in the states they will land in; Create plants it
  // with its done marks and opens it.
  func testACopiedPlanIsReadBackAndPlantedAndAFileThatCannotBeReadIsSaid() {
    UIPasteboard.general.string = Self.summerCruise
    let app = launch("roadmap-empty", asking: ["-roadmap-file", "Sailing plan.md"])
    let new = app.buttons["roadmap-new"], name = app.textFields["roadmap-new-name"], create = app.buttons["roadmap-new-create"]
    XCTAssertTrue(new.waitForExistence(timeout: 30))
    new.tap()
    XCTAssertTrue(name.waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Start from"].exists && app.staticTexts["A Copied Plan"].exists && app.buttons["roadmap-new-file"].exists)
    XCTAssertTrue(app.staticTexts["Create alone plants one step, named as the roadmap."].exists && !create.isEnabled)

    app.buttons["roadmap-new-file"].tap()
    XCTAssertTrue(app.staticTexts["Couldn’t read “Sailing plan.md”."].waitForExistence(timeout: 5))
    XCTAssertFalse(create.isEnabled || app.staticTexts["Pasted plan"].exists)

    app.pastePlan()
    XCTAssertTrue(app.staticTexts["Pasted plan"].waitForExistence(timeout: 10))
    XCTAssertTrue(name.waitForValue("Summer cruise") && create.isEnabled)
    XCTAssertEqual(counts(app), ["Steps, 12", "Branches, 3", "Already done, 2", "Lines kept as notes, 4"])
    XCTAssertEqual(planned(app), ["Up next, Summer cruise", "Done, Pick the week", "Done, Book the boat", "Up next, Plan the route",
                                  "Locked, Check the tides", "Locked, Mark the harbours"])
    XCTAssertTrue(app.staticTexts["And 6 more."].exists)

    create.tap()
    XCTAssertTrue(app.navigationBars["Summer cruise"].waitForExistence(timeout: 10) && app.staticTexts["2 of 12 done"].waitForExistence(timeout: 5))
    XCTAssertFalse(name.exists)
    XCTAssertTrue(app.roadmapStep("Plan the route").exists && app.roadmapGroup("locked").exists)
  }

  // Roadmap · iOS 02.16 to 02.18, 02.16b and 02.16c, R-15: Paste Steps in the +'s long press says when the clipboard
  // holds no text and when the system was not allowed to hand it over; allowed, it reads the copied list back under the
  // roadmap's starting step in the states its steps will land in; Cancel writes nothing, and Add writes them with the
  // mark the list brings done. The band's Settings leads to Windmill's page in Settings. Another
  // app's list is refused; the list the app copied itself is read without the system's question.
  func testPasteStepsReadsACopiedListBackAndAddsItWithItsMark() {
    let daySail = "## Day sail\n- [x] Check the forecast\n- Plan the passage\n- Brief the crew\n- Pack the boat"
    UIPasteboard.general.items = []
    var app = launch("roadmap-learn-to-sail", standing: true)
    XCTAssertTrue(app.staticTexts["3 of 8 done"].waitForExistence(timeout: 30))
    app.pasteSteps()
    XCTAssertTrue(app.roadmapBand.waitForLabel("No text to paste"))
    XCTAssertFalse(app.navigationBars["Paste Steps"].exists)

    // The line stands in place of + until its time is over or a tap sends it away.
    app.roadmapBand.tap()
    UIPasteboard.general.string = daySail
    app.pasteSteps(refusing: true)
    XCTAssertTrue(app.roadmapBand.waitForLabel("Paste not allowed, Settings"))
    XCTAssertFalse(app.navigationBars["Paste Steps"].exists)

    app = launch("roadmap-learn-to-sail", standing: true, copying: daySail)
    XCTAssertTrue(app.staticTexts["3 of 8 done"].waitForExistence(timeout: 30))
    app.pasteSteps()
    XCTAssertTrue(app.navigationBars["Paste Steps"].waitForExistence(timeout: 10))
    // The medium sheet's list draws the rows on screen alone.
    XCTAssertEqual(Array(planned(app).prefix(4)), ["Up next, Day sail", "Done, Check the forecast", "Locked, Plan the passage", "Locked, Brief the crew"])
    XCTAssertEqual(counts(app), ["Steps, 5", "Branches, 1", "Already done, 1"])
    app.buttons["roadmap-paste-cancel"].tap()
    XCTAssertTrue(app.navigationBars["Paste Steps"].waitForNonExistence(timeout: 5) && app.staticTexts["3 of 8 done"].exists)

    app.pasteSteps()
    XCTAssertTrue(app.buttons["roadmap-paste-add"].waitForExistence(timeout: 10))
    app.buttons["roadmap-paste-add"].tap()
    XCTAssertTrue(app.staticTexts["4 of 13 done"].waitForExistence(timeout: 10) && app.roadmapStep("Day sail").exists)

    UIPasteboard.general.string = "- Rig the boat"
    app.pasteSteps(refusing: true)
    XCTAssertTrue(app.roadmapBand.waitForLabel("Paste not allowed, Settings"))
    app.roadmapBand.tap()
    XCTAssertTrue(XCUIApplication(bundleIdentifier: "com.apple.Preferences").wait(for: .runningForeground, timeout: 10))
  }
}
