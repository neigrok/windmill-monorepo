import XCTest

// The phone's rooms against their three services, on tools/roadmap-e2e/drive_stack.py: a door from outside asks a changed form
// before it closes it; words typed to Roadmap's Coach and discarded at a sign-in stay out of the account; the workouts an
// account refuses stay on the phone through a second sign-in; and one service that asks for an update, or is gone, leaves the
// other two syncing.
@MainActor final class RoomsIntegrationFlowTests: XCTestCase {
  let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

  // An open icon menu never stops animating, so SpringBoard skips XCTest's 60 s wait for it.
  override func setUp() {
    continueAfterFailure = false
    guard springboard.responds(to: NSSelectorFromString("setIdleAnimationWaitEnabled:")) else { return }
    springboard.setValue(false, forKey: "idleAnimationWaitEnabled")
  }

  func open(_ room: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let menu = app.buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(timeout: 30), "the room menu", file: file, line: line)
    if menu.label == room { return }
    menu.tap()
    XCTAssertTrue(app.roomItem(room).waitForExistence(timeout: 5), room, file: file, line: line)
    app.roomItem(room).tap()
    XCTAssertTrue(app.roomItem(room).waitForNonExistence(timeout: 10), "the room menu closes", file: file, line: line)
  }

  // Write tonight, from the app's icon on the Home Screen.
  func writeTonight(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    XCUIDevice.shared.press(.home)
    let icon = springboard.icons["Windmill"], action = springboard.buttons["Write tonight"]
    XCTAssertTrue(icon.wait(for: \.isHittable, toEqual: true, timeout: 15), "the app's icon", file: file, line: line)
    icon.press(forDuration: 1.5)
    XCTAssertTrue(action.wait(for: \.isHittable, toEqual: true, timeout: 10), "the quick action", file: file, line: line)
    action.tap()
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 15), file: file, line: line)
  }

  func openWorkoutLink(_ app: XCUIApplication) {
    XCUIDevice.shared.system.open(URL(string: "windmill://workout")!)
    let open = springboard.buttons["Open"]
    if open.waitForExistence(timeout: 5) { open.tap() }
  }

  // The question a door raises over a changed form, answered. While the alert stands, a tap on the form's own Cancel behind
  // it answers nothing.
  func answer(_ title: String, _ answer: String, cancel: CGRect, in app: XCUIApplication, file: StaticString, line: UInt) {
    let question = app.alerts[title]
    XCTAssertTrue(question.waitForExistence(timeout: 15), "the form asks", file: file, line: line)
    XCTAssertTrue(question.buttons["Discard"].isHittable && question.buttons["Keep editing"].isHittable, "both answers stand", file: file, line: line)
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: cancel.midX, dy: cancel.midY)).tap()
    XCTAssertFalse(question.waitForNonExistence(timeout: 2), "a tap behind the question answers nothing", file: file, line: line)
    question.buttons[answer].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 10), file: file, line: line)
  }

  // The door taken twice over a changed form: Keep editing leaves the words and the door closed, and Discard opens it.
  func assertAsks(_ title: String, over form: XCUIElement, holding words: String, before door: () -> Void, opens place: XCUIElement,
                  in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let cancel = app.buttons["Cancel"].firstMatch.frame

    door()
    answer(title, "Keep editing", cancel: cancel, in: app, file: file, line: line)
    XCTAssertFalse(place.waitForExistence(timeout: 2) && place.isHittable, "the door stays closed", file: file, line: line)
    XCTAssertTrue(form.exists, "the form stands", file: file, line: line)
    XCTAssertEqual(form.words, words, "the words stand", file: file, line: line)

    door()
    answer(title, "Discard", cancel: cancel, in: app, file: file, line: line)
    XCTAssertTrue(place.waitForHittable(timeout: 15), "the door opens", file: file, line: line)
    XCTAssertFalse(form.exists, "the form is gone", file: file, line: line)
  }

  func testWriteTonightAsksEachChangedFormOfGymBeforeItClosesIt() throws {
    let stack = try RoadmapStack(self)
    let now = Date()
    try stack.train(from: now.addingTimeInterval(-7200), to: now.addingTimeInterval(-3600))
    let app = stack.launch(), page = app.buttons["done-writing"]

    open("Gym", in: app)
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.buttons["coach-notes"].waitForHittable(timeout: 30)); app.buttons["coach-notes"].tap()
    XCTAssertTrue(app.buttons["coach-add-note"].waitForHittable()); app.buttons["coach-add-note"].tap()
    let note = app.descendants(matching: .any)["coach-note-text"]
    XCTAssertTrue(note.waitForHittable()); note.tap(); note.typeText("Slow descents.")
    assertAsks("Discard Changes?", over: note, holding: "Slow descents.", before: { writeTonight(app) }, opens: page, in: app)

    page.tap()
    open("Gym", in: app)
    app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForHittable()); app.buttons["new-routine"].tap()
    let routine = app.textFields["routine-name"]
    XCTAssertTrue(routine.waitForHittable()); routine.tap(); routine.typeText("Morning plan")
    assertAsks("Discard Changes?", over: routine, holding: "Morning plan", before: { writeTonight(app) }, opens: page, in: app)

    page.tap()
    open("Gym", in: app)
    app.tabBars.buttons["The log"].tap()
    let workout = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-log-session-")).firstMatch
    XCTAssertTrue(workout.waitForHittable(timeout: 30)); workout.tap()
    let set = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "gym-finished-set-")).firstMatch
    XCTAssertTrue(set.waitForHittable()); set.tap()
    let words = app.descendants(matching: .any)["gym-fix-note"]
    XCTAssertTrue(app.buttons["gym-fix-save"].waitForExistence(timeout: 10)); app.reach(words).tap(); words.typeText("Left knee.")
    assertAsks("Discard Changes?", over: words, holding: "Left knee.", before: { writeTonight(app) }, opens: page, in: app)

    page.tap()
    open("Gym", in: app)
    app.tabBars.buttons["The log"].tap()
    if app.descendants(matching: .any)["gym-session-detail"].exists { app.navigationBars.buttons.element(boundBy: 0).tap() }
    XCTAssertTrue(app.buttons["gym-weigh-in"].waitForHittable()); app.buttons["gym-weigh-in"].tap()
    let weight = app.textFields["gym-weigh-in-weight"]
    XCTAssertTrue(weight.waitForHittable()); weight.typeText("82")
    assertAsks("Discard Changes?", over: weight, holding: "82", before: { writeTonight(app) }, opens: page, in: app)
    try stack.end(words: ["Slow descents.", "Morning plan", "Left knee."], events: ["quick_action"])
  }

  // A movement's form opened and not changed goes by itself, and the question rises from the changed routine under it.
  func testWriteTonightAsksAChangedRoutineUnderAMovementNotChanged() throws {
    let stack = try RoadmapStack(self)
    let app = stack.launch(), page = app.buttons["done-writing"]
    let routine = app.textFields["routine-name"], movement = app.textFields["gym-movement-name"], row = app.buttons["builder-movement-bench-press"]

    open("Gym", in: app)
    app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForHittable(timeout: 30)); app.buttons["new-routine"].tap()
    XCTAssertTrue(routine.waitForHittable()); routine.tap(); routine.typeText("Morning plan\n")
    app.buttons["add-movement"].tap()
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForHittable()); app.buttons["gym-movement-bench-press"].tap()
    let commit = app.buttons["gym-movement-editor-commit"]
    XCTAssertTrue(commit.waitForHittable())
    XCTAssertTrue(app.tap({ commit.tap() }, until: { commit.waitForNonExistence(timeout: 5) }))
    XCTAssertTrue(row.waitForHittable()); row.tap()
    XCTAssertTrue(movement.waitForExistence(timeout: 10))

    assertAsks("Discard Changes?", over: routine, holding: "Morning plan", before: { writeTonight(app) }, opens: page, in: app)
    XCTAssertFalse(movement.exists)
    try stack.end(words: ["Morning plan"], events: ["quick_action"])
  }

  // New Roadmap, a name typed: asked before Write tonight, and before the workout's link.
  func testADoorAsksANewRoadmapWithANameBeforeItClosesIt() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    let app = stack.launch(), page = app.buttons["done-writing"], name = app.textFields["roadmap-new-name"]
    _ = stack.title("E2E Plan", in: app)

    app.openRoadmapMenu("E2E Plan")
    app.buttons["All Roadmaps…"].tap()
    XCTAssertTrue(app.buttons["roadmap-list-new"].waitForHittable()); app.buttons["roadmap-list-new"].tap(); app.buttons["roadmap-list-new-roadmap"].tap()
    XCTAssertTrue(name.waitForHittable()); name.tap(); name.typeText("Row to the island")
    assertAsks("Discard draft?", over: name, holding: "Row to the island", before: { writeTonight(app) }, opens: page, in: app)

    page.tap()
    open("Roadmap", in: app)
    XCTAssertTrue(app.buttons["roadmap-list-new"].waitForHittable()); app.buttons["roadmap-list-new"].tap(); app.buttons["roadmap-list-new-roadmap"].tap()
    XCTAssertTrue(name.waitForHittable()); name.tap(); name.typeText("Row to the island")
    assertAsks("Discard draft?", over: name, holding: "Row to the island", before: { openWorkoutLink(app) }, opens: app.tabBars.buttons["Routines"],
               in: app)
    try stack.end(words: ["E2E Plan", "Row to the island"], events: ["quick_action"])
  }

  // The guide's own Cancel asks, by a popover whose Keep editing iOS 26 draws as a tap outside it: neither that tap nor
  // Cancel behind the question lets the words go.
  func testWriteTonightAsksAChangedGuideBeforeItClosesIt() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    let app = stack.launch(), page = app.buttons["done-writing"], discard = app.buttons["Discard"]
    let guide = app.textViews["roadmap-guide-field"], cancel = app.buttons["roadmap-guide-cancel"]
    _ = stack.title("E2E Plan", in: app)
    app.openRoadmapDetails("E2E Plan", page: "guide")
    XCTAssertTrue(app.buttons["roadmap-guide-add"].waitForHittable()); app.buttons["roadmap-guide-add"].tap()
    XCTAssertTrue(guide.waitForExistence(timeout: 10)); guide.typeText("Rig it alone.")
    let place = cancel.frame

    writeTonight(app)
    XCTAssertTrue(discard.waitForHittable(timeout: 15) && app.staticTexts["Discard draft?"].exists)
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: place.midX, dy: place.midY)).tap()
    XCTAssertFalse(page.waitForExistence(timeout: 3), "the door stays closed")
    if discard.exists { app.cancelConfirmation() }
    XCTAssertTrue(discard.waitForNonExistence(timeout: 10))
    XCTAssertTrue(guide.waitForValue("Rig it alone."), "the words stand")

    writeTonight(app)
    XCTAssertTrue(discard.waitForHittable(timeout: 15)); discard.tap()
    XCTAssertTrue(page.waitForHittable(timeout: 15), "the door opens")
    XCTAssertFalse(guide.exists)
    try stack.end(words: ["E2E Plan", "Rig it alone."], events: ["quick_action"])
  }

  func testWordsTypedToCoachAndDiscardedAtTheSignInStayOutOfTheAccount() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    let app = stack.launch(signedIn: nil)
    XCTAssertTrue(app.buttons["roadmap-new"].waitForHittable(timeout: 60)); app.buttons["roadmap-new"].tap()
    let name = app.textFields["roadmap-new-name"], field = app.descendants(matching: .any)["roadmap-coach-field"]
    XCTAssertTrue(name.waitForHittable()); name.tap(); name.typeText("E2E Shed")
    app.buttons["roadmap-new-create"].tap()
    XCTAssertTrue(app.staticTexts["0 of 1 done"].waitForExistence(timeout: 10))
    app.openRoadmapCoach()
    field.typeText("Before the frost?")
    XCTAssertTrue(field.waitForValue("Before the frost?"))
    app.closeRoadmapCoach()

    try stack.signIn(app)
    let question = app.alerts["Add to your account?"]
    XCTAssertTrue(question.waitForExistence(timeout: 60))
    question.buttons["Discard"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 10))
    let sure = app.alerts.firstMatch
    XCTAssertTrue(sure.buttons["Discard"].waitForExistence(timeout: 10)); sure.buttons["Discard"].tap()
    XCTAssertTrue(sure.waitForNonExistence(timeout: 30))

    let signOut = app.alerts["Sign out?"]
    app.openYou()
    app.openAccount()
    app.buttons["sign-out"].tap()
    XCTAssertTrue(signOut.waitForExistence(timeout: 10))
    XCTAssertTrue(signOut.staticTexts["Your pages and log stay in your account and leave this phone."].exists, "nothing waits for the account")
    signOut.buttons["Cancel"].tap()
    app.navigationBars["Account"].buttons.element(boundBy: 0).tap()
    app.closeYou()

    _ = stack.title("E2E Plan", in: app)
    app.openRoadmapCoach()
    XCTAssertNotEqual(field.value as? String, "Before the frost?", "the account's own chat holds no word of it")
    let held = try stack.held(by: "roadmap")
    XCTAssertTrue(held.contains("E2E Plan"))
    XCTAssertFalse(held.contains("Before the frost?") || held.contains("E2E Shed"), "the account holds nothing that was discarded")
    try stack.end(words: ["E2E Plan", "E2E Shed", "Before the frost?"], events: ["room_adoption_answered"])
  }

  // A workout of one set on this phone, trained from a routine made for it.
  func train(_ routine: String, in app: XCUIApplication) {
    app.tabBars.buttons["Routines"].tap()
    XCTAssertTrue(app.buttons["new-routine"].waitForHittable(timeout: 30)); app.buttons["new-routine"].tap()
    let name = app.textFields["routine-name"], search = app.searchFields.firstMatch
    XCTAssertTrue(name.waitForHittable()); name.tap(); name.typeText(routine + "\n")
    app.buttons["add-movement"].tap()
    XCTAssertTrue(search.waitForExistence(timeout: 5)); search.tap(); search.typeText("Bench")
    XCTAssertTrue(app.buttons["gym-movement-bench-press"].waitForExistence(timeout: 5)); app.buttons["gym-movement-bench-press"].tap()
    let commit = app.buttons["gym-movement-editor-commit"]
    XCTAssertTrue(commit.waitForHittable())
    XCTAssertTrue(app.tap({ commit.tap() }, until: { commit.waitForNonExistence(timeout: 5) }))
    app.buttons["save-routine"].tap()

    XCTAssertTrue(app.buttons["routine-start"].waitForHittable()); app.buttons["routine-start"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable()); app.buttons["workout-log"].tap()
    XCTAssertTrue(app.loggedSet(1).waitForExistence(timeout: 10))
    app.buttons["workout-finish"].tap()
    XCTAssertTrue(app.buttons["workout-done"].waitForHittable(timeout: 20)); app.buttons["workout-done"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["gym-session-detail"].waitForExistence(timeout: 10))
    app.navigationBars.buttons.element(boundBy: 0).tap()
  }

  func addAtSignIn(_ stack: RoadmapStack, in app: XCUIApplication) throws {
    try stack.signIn(app)
    let question = app.alerts["Add to your account?"]
    XCTAssertTrue(question.waitForExistence(timeout: 60)); question.buttons["Add"].tap()
    XCTAssertTrue(question.waitForNonExistence(timeout: 30))
    open("Gym", in: app)
    app.tabBars.buttons["The log"].tap()
  }

  func testTwoWorkoutsTheAccountRefusesStandOnThisPhoneAfterTheSecondSignIn() throws {
    let stack = try RoadmapStack(self)
    let app = stack.launch(signedIn: nil), waiting = app.staticTexts["On this phone"]
    let begun = Date().addingTimeInterval(-600)

    open("Gym", in: app)
    train("First day", in: app)
    let between = Date()
    try stack.train(from: begun, to: between)
    try addAtSignIn(stack, in: app)
    XCTAssertTrue(waiting.waitForExistence(timeout: 60), "the first workout stands on this phone")
    let first = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "recovery-row-")).firstMatch
    XCTAssertTrue(first.waitForExistence(timeout: 30) && first.label.contains("First day"), first.label)
    add(XCTAttachment(string: first.label))

    let signOut = app.alerts["Sign out?"]
    app.openYou()
    app.openAccount()
    app.buttons["sign-out"].tap()
    XCTAssertTrue(signOut.waitForExistence(timeout: 10)); signOut.buttons["Keep"].tap()
    XCTAssertTrue(app.buttons["Sign in"].waitForExistence(timeout: 30))

    app.buttons["open-gym"].tap()
    train("Second day", in: app)
    try stack.train(from: between.addingTimeInterval(1), to: Date())
    try addAtSignIn(stack, in: app)
    let summary = app.buttons["recovery-summary"]
    XCTAssertTrue(summary.waitForExistence(timeout: 60), "both workouts stand on this phone")
    XCTAssertTrue(summary.wait(for: \.label, toEqual: "2 workouts, 2 need you", timeout: 60), summary.label)
    summary.tap()
    let rows = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "recovery-row-"))
    XCTAssertTrue(rows.element(boundBy: 1).waitForExistence(timeout: 10))
    let titles = rows.allElementsBoundByIndex.map { $0.label.components(separatedBy: " · ")[0] }
    XCTAssertEqual(titles.sorted(), ["First day", "Second day"])
    try stack.end(words: ["First day", "Second day"], events: ["room_adoption_answered"])
  }

  // A sentence on today's page and a step taken on the roadmap, each heard of from its own service.
  func assertJournalAndRoadmapSync(_ sentence: String, completing step: String, on stack: RoadmapStack, in app: XCUIApplication) {
    open("Journal", in: app)
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 20)); app.buttons["write-today"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
    app.typeText(sentence)
    app.buttons["done-writing"].tap()
    let written = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in (try? stack.held(by: "journal").contains(sentence)) ?? false }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [written], timeout: 60), .completed, "the journal's service holds the sentence")

    open("Roadmap", in: app)
    XCTAssertTrue(app.roadmapRing(step).waitForHittable(timeout: 30)); app.roadmapRing(step).tap()
    stack.wait("the roadmap's service holds the step") { $0.roadmap("E2E Plan")?.step(step)?.done == true }
  }

  // What You says of the account, kept with the result.
  func said(_ name: String, in app: XCUIApplication) -> [String] {
    app.openYou()
    XCTAssertTrue(app.buttons["you-account"].waitForExistence(timeout: 10))
    let words = app.staticTexts.allElementsBoundByIndex.map(\.label).filter { !$0.isEmpty }
    let kept = XCTAttachment(string: words.joined(separator: "\n")), picture = XCTAttachment(screenshot: app.screenshot())
    (kept.name, picture.name) = (name, name)
    (kept.lifetime, picture.lifetime) = (.keepAlways, .keepAlways)
    add(kept); add(picture)
    app.closeYou()
    return words
  }

  func testJournalAndRoadmapSyncWhileGymAsksForAnUpdateAndWhileItIsGone() throws {
    let stack = try RoadmapStack(self)
    try stack.plant("E2E Plan")
    var app = stack.launch()
    _ = stack.title("E2E Plan", in: app)

    try stack.service("gym", "outdated")
    stack.kick(app)
    let update = app.alerts["Update required"]
    XCTAssertTrue(update.waitForExistence(timeout: 60))
    let alert = XCTAttachment(string: (update.staticTexts.allElementsBoundByIndex + update.buttons.allElementsBoundByIndex).map(\.label).joined(separator: "\n"))
    alert.name = "the update's alert"; alert.lifetime = .keepAlways; add(alert)
    XCTAssertTrue(update.staticTexts["Update Windmill to keep syncing. Your work is saved on this phone."].exists)
    update.buttons["Keep working on this phone"].tap()
    XCTAssertTrue(update.waitForNonExistence(timeout: 10))
    assertJournalAndRoadmapSync("Written while gym waits.", completing: "Choose a sailing course", on: stack, in: app)
    XCTAssertTrue(said("You while gym asks for an update", in: app).contains("Syncing paused"))
    app.terminate()

    try stack.service("gym", "stopped")
    app = stack.launch(more: ["-restore-board"])
    assertJournalAndRoadmapSync(" Written while gym is gone.", completing: "Name the boat parts", on: stack, in: app)
    XCTAssertTrue(said("You while gym is gone", in: app).contains("Backed up"))

    open("Gym", in: app)
    app.tabBars.buttons["The log"].tap()
    XCTAssertTrue(app.buttons["gym-weigh-in"].waitForHittable()); app.buttons["gym-weigh-in"].tap()
    let weight = app.textFields["gym-weigh-in-weight"]
    XCTAssertTrue(weight.waitForHittable()); weight.typeText("82")
    app.buttons["gym-weigh-in-save"].tap()
    XCTAssertTrue(said("You with a weigh-in gym has not taken", in: app).contains("Not backed up yet"))

    try stack.service("gym", "running")
    stack.kick(app)
    app.openYou()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 60), "gym's service takes what waited for it")
    XCTAssertTrue(try stack.held(by: "gym").contains("82"))
    try stack.end(words: ["E2E Plan", "Written while gym waits.", "Written while gym is gone."], events: ["client_update_required"])
  }
}
