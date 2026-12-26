import UIKit
import XCTest

// The Roadmap room's flows on the simulator's boards: a step's own card and its words edited where they stand (Roadmap ·
// iOS S.1, S.2, S.9, S.10, S.16), its links in Details (S.12), the Board's Find and several steps selected (F.21 to F.24,
// F.29 to F.32), Kinds in Roadmap Details and over New Step (F.20, 06.1 to 06.5b), the Graph's (F.2 to F.4, 04.4, 04.7), then Activity and a step's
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

  // A subtask's row, the switch VoiceOver hears.
  func subtask(_ words: String, in app: XCUIApplication) -> XCUIElement {
    app.switches.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-subtask", words)).first
  }

  // The subtasks on screen, in order, each with its check.
  func subtasks(_ app: XCUIApplication) -> [String] {
    let rows = app.switches.matching(identifier: "roadmap-subtask")
    return (0..<rows.count).map { rows.element(boundBy: $0) }.map { "\($0.label) \($0.value as? String ?? "")" }
  }

  // A link's row on a step's page, or in its Details, by its title.
  func link(_ title: String, in app: XCUIApplication, details: Bool = false) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label == %@", details ? "roadmap-place-link" : "roadmap-step-link", title))
      .first
  }

  // Roadmap · iOS S.1, S.2 and S.9, on a phone never signed in and on its copy alone: a bare step's card is one row, New
  // Subtask; a tap makes it the field, with the foot's place taken by the cross and the check; Return adds a line and starts
  // the next, and the check adds the last and lets the keyboard go; a tap checks one; the bar's note symbol makes the line
  // the step's note, which the check writes; a pasted address makes the line a link; and after a relaunch the page holds
  // all of it.
  func testAStepsCardIsWrittenSignedOutAndFoundAfterARelaunch() {
    let app = launch("roadmap-empty")
    let roadmapName = app.textFields["roadmap-new-name"], line = app.stepField("roadmap-new-subtask"), complete = app.buttons["roadmap-complete"]
    let save = app.buttons["roadmap-edit-save"]
    XCTAssertTrue(app.buttons["roadmap-new"].waitForExistence(timeout: 30))
    app.buttons["roadmap-new"].tap()
    XCTAssertTrue(roadmapName.waitForExistence(timeout: 10))
    roadmapName.tap()
    roadmapName.typeText("Learn to cook")
    XCTAssertTrue(app.buttons["roadmap-new-create"].wait(for: \.isEnabled, toEqual: true, timeout: 5))
    app.buttons["roadmap-new-create"].tap()
    page(of: "Learn to cook", in: app)

    XCTAssertTrue(line.exists && complete.exists && !save.exists)
    XCTAssertFalse(app.stepField("roadmap-step-description").exists || app.stepField("roadmap-note").exists)
    XCTAssertEqual([line.label, line.placeholderValue], ["New Subtask", "New Subtask"])
    line.tap()
    XCTAssertTrue(save.waitForExistence(timeout: 5) && complete.waitForNonExistence(timeout: 5))
    XCTAssertTrue(app.buttons["roadmap-line-note"].exists && app.buttons["roadmap-line-link"].exists)
    line.typeText("Buy onions\n")
    XCTAssertTrue(subtask("Buy onions", in: app).waitForExistence(timeout: 10) && app.keyboards.firstMatch.exists)
    line.typeText("Sharpen the knife")
    XCTAssertTrue(save.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    save.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5) && complete.waitForExistence(timeout: 5))
    XCTAssertEqual(subtasks(app), ["Buy onions 0", "Sharpen the knife 0"])

    subtask("Buy onions", in: app).tap()
    XCTAssertTrue(subtask("Buy onions", in: app).waitForValue("1") && complete.exists)

    line.tap()
    XCTAssertTrue(app.buttons["roadmap-line-note"].waitForHittable())
    app.buttons["roadmap-line-note"].tap()
    let note = app.stepField("roadmap-note-field")
    XCTAssertTrue(note.waitForExistence(timeout: 10) && app.keyboards.firstMatch.waitForExistence(timeout: 10))
    note.typeText("Dice, do not mash.")
    save.tap()
    XCTAssertTrue(app.stepField("roadmap-note").waitForLabel("Dice, do not mash.") && complete.waitForExistence(timeout: 5))

    line.tap()
    XCTAssertTrue(app.buttons["roadmap-line-link"].waitForHittable() && !app.buttons["roadmap-line-note"].exists)
    app.buttons["roadmap-line-link"].tap()
    line.typeText("example.com/knives\n\n")
    XCTAssertTrue(link("example.com", in: app).waitForExistence(timeout: 10) && app.keyboards.firstMatch.waitForNonExistence(timeout: 5))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    XCTAssertTrue(app.navigationBars["Learn to cook"].waitForExistence(timeout: 30))
    page(of: "Learn to cook", in: app)
    XCTAssertEqual(subtasks(app), ["Buy onions 1", "Sharpen the knife 0"])
    XCTAssertEqual(app.stepField("roadmap-note").label, "Dice, do not mash.")
    XCTAssertTrue(link("example.com", in: app).exists)
  }

  // Roadmap · iOS S.1, S.9 and S.16: a card that arrived with its account; its last subtask checked completes nothing; a
  // subtask and a link slide left for a Delete that asks nothing, and a long press renames a line in its place; a note emptied
  // asks once under its check, and stays where the answer is no; and its own Delete asks once.
  func testALineSlidesToDeleteOrIsRenamedAndTheNotesDeleteAsksOnce() {
    let app = launch("roadmap-workspace")
    let guide = link("Telltale guide", in: app), note = app.stepField("roadmap-note")
    page(of: "Read the wind", in: app)
    XCTAssertEqual(subtasks(app), ["Watch the telltales for ten minutes 1", "Check the harbour flag 0"])
    XCTAssertTrue(guide.exists && note.label == "Gusts show as dark patches on the water. Look upwind before leaving the dock.")
    XCTAssertFalse(app.stepField("roadmap-step-private").exists, "Only the person sees the roadmap, so nothing says so")

    subtask("Check the harbour flag", in: app).tap()
    XCTAssertTrue(subtask("Check the harbour flag", in: app).waitForValue("1"))
    XCTAssertTrue(app.buttons["roadmap-complete"].exists && !app.buttons["roadmap-take-back"].exists)

    subtask("Check the harbour flag", in: app).press(forDuration: 1)
    XCTAssertTrue(app.buttons["Rename"].waitForHittable())
    app.buttons["Rename"].tap()
    let line = app.stepField("roadmap-new-subtask")
    XCTAssertTrue(line.waitForValue("Check the harbour flag") && app.keyboards.firstMatch.waitForExistence(timeout: 5))
    line.typeText(" twice\n")
    XCTAssertTrue(subtask("Check the harbour flag twice", in: app).waitForValue("1"))
    XCTAssertEqual(subtasks(app), ["Watch the telltales for ten minutes 1", "Check the harbour flag twice 1"])

    subtask("Check the harbour flag twice", in: app).swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForHittable())
    app.buttons["Delete"].tap()
    XCTAssertTrue(subtask("Check the harbour flag twice", in: app).waitForNonExistence(timeout: 10))
    guide.swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForHittable())
    app.buttons["Delete"].tap()
    XCTAssertTrue(guide.waitForNonExistence(timeout: 10))

    let written = note.label
    note.tapPastItsWords()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    let field = app.stepField("roadmap-note-field")
    field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: written.count + 5))
    // On a slow Mac a tap overtakes the keys typed before it.
    XCTAssertTrue(field.waitForValue("", timeout: 30))
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(app.buttons["Delete Note"].waitForHittable())
    app.cancelConfirmation()
    XCTAssertTrue(app.buttons["Delete Note"].waitForNonExistence(timeout: 5) && note.waitForLabel(written))

    note.press(forDuration: 1)
    XCTAssertTrue(app.buttons["Delete"].waitForHittable() && !app.buttons["Rename"].exists)
    app.buttons["Delete"].tap()
    XCTAssertTrue(app.staticTexts["Delete this note?"].waitForExistence(timeout: 5))
    app.buttons["Delete Note"].tap()
    XCTAssertTrue(note.waitForNonExistence(timeout: 10))
    XCTAssertEqual(subtasks(app), ["Watch the telltales for ten minutes 1"])
  }

  // Roadmap · iOS S.10, on a phone never signed in: a tap on the description edits it where it stands, from where the tap
  // was; the words come back on the same step after the app is closed under them, nothing of them written; the cross asks
  // once before they go; Back asks the same, once; and the check writes them.
  func testADescriptionTypedOnItsPageOutlivesTheAppAndGoesOnlyOnceAsked() {
    let app = launch("roadmap-learn-to-sail")
    let text = app.stepField("roadmap-step-description"), cancel = app.buttons["roadmap-edit-cancel"], discard = app.buttons["roadmap-discard"].firstMatch
    let written = "Learn to spot shifts in wind direction from the water, the telltales and the flag."
    page(of: "Read the wind", in: app)
    XCTAssertEqual(text.words, written)
    text.tapPastItsWords()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5) && cancel.waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["roadmap-line-note"].exists || app.buttons["roadmap-complete"].exists)
    text.typeText(" Then name them.")
    XCTAssertTrue(app.buttons["roadmap-step-back"].waitForExistence(timeout: 5), "Back asks while the description is changed")
    XCUIDevice.shared.press(.home)
    XCTAssertTrue(app.wait(for: .runningBackgroundSuspended, timeout: 15) || app.wait(for: .runningBackground, timeout: 5))

    app.terminate()
    app.launchArguments.append("-restore-board")
    app.launch()
    page(of: "Read the wind", in: app)
    XCTAssertTrue(text.waitForValue(written + " Then name them.") && app.buttons["roadmap-edit-save"].isEnabled)

    cancel.tap()
    XCTAssertTrue(app.staticTexts["Discard Changes?"].waitForExistence(timeout: 5) && discard.exists)
    app.cancelConfirmation()
    XCTAssertTrue(discard.waitForNonExistence(timeout: 5) && cancel.exists)
    app.buttons["roadmap-step-back"].tap()
    XCTAssertTrue(discard.waitForHittable())
    discard.tap()
    XCTAssertTrue(app.roadmapGroup("upNext").waitForExistence(timeout: 10))
    page(of: "Read the wind", in: app)
    XCTAssertTrue(text.words == written && !cancel.exists && app.buttons["roadmap-complete"].exists)

    // On *wind*, in the middle of the first line.
    text.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 160, dy: 12)).tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    text.typeText("the ")
    app.buttons["roadmap-edit-save"].tap()
    XCTAssertTrue(app.buttons["roadmap-complete"].waitForExistence(timeout: 10))
    XCTAssertEqual(text.words, "Learn to spot shifts in the wind direction from the water, the telltales and the flag.")
  }

  // Two pages of one step may stand on the stack, one over the other, and they hold the same words: the cross on the one
  // shown asks once, and once they are let go neither page has them.
  func testTheCrossOnAPageOverAnotherOfItsStepAsksOnce() {
    let app = launch("roadmap-learn-to-sail")
    let text = app.stepField("roadmap-step-description"), cancel = app.buttons["roadmap-edit-cancel"], discard = app.buttons["roadmap-discard"].firstMatch
    page(of: "Read the wind", in: app)
    let written = text.words
    app.stepField("roadmap-step-status").tap()
    app.roadmapStep("Leave the dock").tap()
    XCTAssertTrue(app.roadmapStepPage("Leave the dock"))
    app.roadmapStep("Read the wind").tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    text.tapPastItsWords()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    text.typeText(" Then name them.")
    cancel.tap()
    XCTAssertTrue(discard.waitForHittable())
    discard.tap()
    XCTAssertTrue(cancel.waitForNonExistence(timeout: 10) && discard.waitForNonExistence(timeout: 5))
    XCTAssertEqual(text.words, written)

    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(app.roadmapStepPage("Leave the dock"))
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertTrue(text.words == written && !cancel.exists && !discard.exists)
  }

  // A second phone of the account adds a subtask to the step whose page this phone has open, and the page shows it.
  func testASecondPhonesSubtaskArrivesOnAnOpenPage() {
    let app = launch("roadmap-two-phones")
    page(of: "Read the wind", in: app)
    XCTAssertTrue(subtask("Ask about the tide table", in: app).waitForExistence(timeout: 30))
    XCTAssertTrue(app.roadmapStepPage("Read the wind"))
    XCTAssertEqual(subtasks(app), ["Ask about the tide table 0"])
  }

  // Roadmap · iOS S.4: an item of a step's … menu opens under a finger that rests on it while the phone's copy changes and
  // the page is drawn anew. *Leave the dock*, which the step opens, is renamed all that time, and its name in the page's line
  // and in Details counts the readings that reached the screen. XCTest finds no item on a page drawn so often, so the places
  // are taken on the first page, which nothing changes.
  func testAnItemOfAStepsMenuOpensUnderAFingerWhileTheRoadmapChanges() {
    let app = launch("roadmap-busy"), item = app.buttons["roadmap-step-details"], back = app.navigationBars.firstMatch.buttons.element(boundBy: 0)
    let place = { (element: XCUIElement) -> XCUICoordinate in
      XCTAssertTrue(element.waitForHittable())
      return app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: element.frame.midX, dy: element.frame.midY))
    }
    let renamed = { (words: String) -> Int in Int(words.split(separator: " ").last ?? "") ?? 0 }
    page(of: "Read the wind", in: app)
    let more = place(app.buttons["roadmap-step-more"])
    more.tap()
    let finger = place(item)
    finger.tap()
    XCTAssertTrue(app.stepPlace("opens").waitForExistence(timeout: 10))
    XCTAssertEqual(app.stepPlace("opens").label, "Opens, Leave the dock")

    for opening in 1...3 {
      app.closeStepDetails()
      XCTAssertTrue(back.waitForHittable())
      back.tap()
      page(of: "Read the wind", in: app)
      more.tap()
      XCTAssertTrue(item.waitForExistence(timeout: 10))
      let before = renamed(app.stepField("roadmap-step-status").label)
      finger.press(forDuration: 1)
      XCTAssertTrue(app.stepPlace("opens").waitForExistence(timeout: 10), "Edit Details let the press go at opening \(opening)")
      XCTAssertGreaterThan(renamed(app.stepPlace("opens").label), before, "Nothing changed under the finger")
    }
  }

  // Roadmap · iOS S.12: Details lists the links its step shares; one slides left for Delete and New Link takes an address,
  // each written at once, so the page under the sheet reads the same. An address left unfinished there waits on the page, as
  // a link and nothing else, and a subtask being written on the page is no link there.
  func testTheLinksAStepSharesAreRemovedAndAddedInItsDetails() {
    let app = launch("roadmap-learn-to-sail")
    let beaufort = link("Beaufort wind scale", in: app), held = link("Beaufort wind scale", in: app, details: true)
    page(of: "Read the wind", in: app)
    XCTAssertTrue(beaufort.exists)
    app.openStepDetails()
    XCTAssertEqual(app.stepPlace("links").label, "Links, 1")
    app.stepPlace("links").tap()
    XCTAssertTrue(held.waitForExistence(timeout: 5))

    held.swipeLeft()
    XCTAssertTrue(app.buttons["Delete"].waitForHittable())
    app.buttons["Delete"].tap()
    XCTAssertTrue(held.waitForNonExistence(timeout: 5))
    let line = app.stepField("roadmap-new-link")
    XCTAssertEqual(line.label, "New Link")
    line.tap()
    // The page under the sheet draws the same line, so the words go where the keyboard is.
    app.typeText("rya.org.uk/telltales\n\n")
    XCTAssertTrue(link("rya.org.uk", in: app, details: true).waitForExistence(timeout: 5) && app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    app.leaveStepList("Links")
    XCTAssertTrue(app.stepPlace("links").waitForLabel("Links, 1"))
    app.closeStepDetails()
    XCTAssertTrue(app.roadmapStepPage("Read the wind") && link("rya.org.uk", in: app).waitForExistence(timeout: 10) && !beaufort.exists)

    app.openStepDetails()
    app.stepPlace("links").tap()
    XCTAssertTrue(line.waitForHittable())
    line.tap()
    app.typeText("harbour")
    app.leaveStepList("Links")
    app.closeStepDetails()
    XCTAssertTrue(line.waitForValue("harbour"))
    line.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5) && app.buttons["roadmap-edit-cancel"].exists)
    XCTAssertFalse(app.buttons["roadmap-line-link"].exists || app.buttons["roadmap-line-note"].exists)
    app.buttons["roadmap-edit-cancel"].tap()
    XCTAssertTrue(line.waitForNonExistence(timeout: 5))

    let written = app.stepField("roadmap-new-subtask")
    app.reach(written).tap()
    XCTAssertTrue(app.buttons["roadmap-line-link"].waitForExistence(timeout: 5))
    written.typeText("Watch the flag")
    app.openStepDetails()
    app.stepPlace("links").tap()
    XCTAssertTrue(link("rya.org.uk", in: app, details: true).waitForExistence(timeout: 5))
    XCTAssertFalse(line.exists || app.buttons["roadmap-edit-cancel"].isReadyForTap)
    app.leaveStepList("Links")
    app.closeStepDetails()
    XCTAssertTrue(written.waitForValue("Watch the flag"))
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
    // The system's own button: a cross called Close since iOS 26, and the word Cancel before it.
    let close = app.buttons.matching(NSPredicate(format: "label ==[c] %@ OR label == %@", "close", "Cancel")).first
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
    let practice = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-kinds-row", "Practice")).first
    let worn = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-find-kind", "Practice")).first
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
    app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Delete 2 Steps", "roadmap-delete-steps")).first.tap()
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

  // Roadmap · iOS F.22, 02.6, S.13, S.14, 06.2, 06.5 and 06.5b: words that match nothing offer a new step of that name, whose
  // sheet opens named so; Edit Kinds in the Kind row's menu raises Kinds over New Step, where a hue another kind wears is dimmed
  // and cannot be chosen; a kind no step wears is removed in edit mode once its question is answered; and the step created
  // stands on the Board under Find's words.
  func testFindOffersANewStepOfItsWordsAndAKindNoStepWearsIsRemoved() {
    let app = launch("roadmap-learn-to-sail")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    find("Learn to sail", in: app).typeText("reef")
    XCTAssertTrue(app.staticTexts["No steps match “reef”"].waitForExistence(timeout: 5))
    app.buttons["roadmap-find-new-step"].tap()
    XCTAssertTrue(app.stepField("roadmap-new-step-name").waitForValue("reef"))
    app.stepField("roadmap-new-step-line").tap()
    XCTAssertTrue(app.stepPlace("kind").waitForHittable())
    app.stepPlace("kind").tap()
    XCTAssertTrue(app.buttons["roadmap-edit-kinds"].waitForHittable())
    app.buttons["roadmap-edit-kinds"].tap()
    XCTAssertTrue(app.buttons["roadmap-kinds-add"].waitForExistence(timeout: 10))

    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-kinds-row", "Build")).first.tap()
    XCTAssertTrue(app.navigationBars["Build"].waitForExistence(timeout: 5))
    let olive = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Olive")).first
    XCTAssertTrue(olive.exists)
    XCTAssertEqual(olive.label, "Olive, In use by Learn")
    olive.tap()
    XCTAssertTrue(app.navigationBars["Build"].exists)
    XCTAssertFalse(olive.isSelected || olive.isEnabled)
    app.navigationBars["Build"].buttons.element(boundBy: 0).tap()

    app.buttons["roadmap-kinds-add"].tap()
    XCTAssertTrue(app.navigationBars["Brick"].waitForExistence(timeout: 5))
    app.navigationBars["Brick"].buttons.element(boundBy: 0).tap()
    // In edit mode a row says its delete control first since iOS 26: *Remove, Brick, 0*.
    let brick = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-kinds-row", "Brick")).first
    XCTAssertTrue(brick.waitForExistence(timeout: 5))
    app.buttons["roadmap-kinds-edit"].tap()
    XCTAssertTrue(app.staticTexts["A kind that steps wear can’t be removed."].waitForExistence(timeout: 5))
    if #available(iOS 26.0, *) { XCTAssertTrue(brick.waitForLabel("Remove, Brick, 0")) }
    let build = app.buttons.matching(NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "roadmap-kinds-row", "Build")).first
    XCTAssertEqual(build.label, "Build, Things you make, 3")
    brick.coordinate(withNormalizedOffset: CGVector(dx: 0.08, dy: 0.5)).tap()
    let remove = app.buttons["Delete"]
    XCTAssertTrue(remove.waitForExistence(timeout: 5))
    remove.tap()
    XCTAssertTrue(app.staticTexts["Delete Brick?"].waitForExistence(timeout: 5) && app.staticTexts["You can’t undo this."].exists)
    XCTAssertTrue(brick.exists)
    app.buttons["Delete Kind"].tap()
    XCTAssertTrue(brick.waitForNonExistence(timeout: 10))

    app.buttons["roadmap-kinds-close"].tap()
    XCTAssertTrue(app.buttons["roadmap-kinds-add"].waitForNonExistence(timeout: 5))
    XCTAssertEqual(app.stepPlace("kind").value as? String, "Sky")
    app.buttons["roadmap-new-step-create"].tap()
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
    app.buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-graph-step", label)).first
  }

  // The canvas once it says so much of the roadmap is done.
  func graph(saying progress: String, in app: XCUIApplication) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND value == %@", "roadmap-graph", progress)).first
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
    XCTAssertTrue(app.buttons["roadmap-complete"].waitForNonExistence(timeout: 10))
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
    XCTAssertTrue(app.stepField("roadmap-new-step-name").waitForExistence(timeout: 10))
  }

  // A row of Activity, or of a step's History, whose label begins with the words given.
  func activityRow(_ words: String, in app: XCUIApplication, history: Bool = false) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@",
                                                         history ? "roadmap-history-row" : "roadmap-activity-row", words)).first
  }

  // Roadmap · iOS 01.13b and 03.12, on a phone never signed in and with no server: Activity in Roadmap Details reads the
  // phone's copy, its completions newest first and the eight steps planted at once folded into one row a tap opens; a
  // row closes the sheet on its step's page, whose last row opens its History, the step's completion over its creation.
  func testActivityAndAStepsHistoryReadThePhonesCopySignedOut() {
    let app = launch("roadmap-many")
    XCTAssertTrue(app.roadmapGroup("locked").waitForExistence(timeout: 30))
    app.openRoadmapDetails("Learn to sail", page: "activity")
    XCTAssertTrue(app.navigationBars["Activity"].waitForExistence(timeout: 10))
    let folded = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-activity-added", "Added 8 steps, ")).first
    XCTAssertTrue(activityRow("Completed Rig the boat, ", in: app).waitForExistence(timeout: 10))
    XCTAssertTrue(activityRow("Completed Name the boat parts, ", in: app).exists && activityRow("Completed Choose a sailing course, ", in: app).exists)
    XCTAssertTrue(folded.exists && !activityRow("Added Sail solo, ", in: app).exists)
    folded.tap()
    XCTAssertTrue(activityRow("Added Sail solo, ", in: app).waitForExistence(timeout: 5))

    activityRow("Completed Rig the boat, ", in: app).tap()
    XCTAssertTrue(app.roadmapStepPage("Rig the boat"))
    app.buttons["roadmap-step-more"].tap()
    XCTAssertTrue(app.buttons["roadmap-step-history"].waitForHittable())
    app.buttons["roadmap-step-history"].tap()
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
