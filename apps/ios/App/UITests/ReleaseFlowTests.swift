import XCTest

// The build that ships, optimised and without a fixture in it, over an account that holds a year of work
// (tools/release-e2e): it signs in from a fresh install, opens again after an end, signs out and signs in again, and each
// time takes a line on today's page and shows the three rooms and a roadmap's Graph. And it takes the update a phone takes:
// an older app fills its store through its own screens, most of it away from the server, and this one is installed over it.
@MainActor final class ReleaseFlowTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  func testAGrownAccountSignsInOpensAgainSignsOutAndSignsInAgain() throws {
    let told = try stackVariables("WM_RELEASE_SERVER", "WM_RELEASE_EMAIL", "WM_RELEASE_CODE", from: "tools/release-e2e/drive_stack.py")
    let app = XCUIApplication()
    app.launchArguments = ["-server", told[0]]
    app.launch()
    leaveIntroduction(app)
    signIn(app, email: told[1], code: told[2])
    visitEveryRoom(app, writing: "Written after the sign-in. ")

    app.terminate()
    app.launch()
    visitEveryRoom(app, writing: "Written after the end. ")
    app.buttons["sign-out"].tap()
    app.alerts["Sign out?"].buttons["Sign out"].tap()

    signIn(app, email: told[1], code: told[2])
    visitEveryRoom(app, writing: "Written after the second sign-in. ")
  }

  // The older app is the one the drive is given (`--older`). It keeps another account's page, written away from the server and
  // left at its sign-out; and in the grown account a photo Coach has seen and, away again, a line on today's page, a question
  // with a photo in each Coach's field and an open workout of two sets. The app under test shows all of it before it has a
  // connection, and past an end; with one, each thing reaches the server once. A line stands on the page of the day it was
  // written, which midnight may have made an earlier one by the time it is looked for.
  func testAnUpdateKeepsWhatTheOlderAppHeldAndSendsItOnce() throws {
    let told = try stackVariables("WM_RELEASE_SERVER", "WM_RELEASE_EMAIL", "WM_RELEASE_CODE", "WM_RELEASE_NEIGHBOUR", "WM_RELEASE_CONTROL",
                                  from: "tools/release-e2e/drive_stack.py --older")
    let grown = told[1], code = told[2], neighbour = told[3], drive = Drive(control: try XCTUnwrap(URL(string: told[4])))
    let app = XCUIApplication()
    app.launchArguments = ["-server", told[0]]

    // Xcode installs the app under test at its first launch; the drive keeps a copy of it and puts the older one in its place.
    app.launch()
    app.terminate()
    try drive.ask("older")
    app.launch()
    leaveIntroduction(app)
    signIn(app, email: neighbour, code: code)
    openJournal(app)
    try drive.ask("away")
    let beside = write(Held.besideLine, in: app)
    signOut(app, "Keep")
    try drive.ask("back")

    signIn(app, email: grown, code: code)
    openJournal(app)
    showCoachAPhoto(app)
    assertBackedUp(app)
    let logged = try drive.count("\"sessionId\"", in: "gym", of: grown)
    try drive.ask("away")
    let written = fillAway(app)
    app.terminate()

    XCTAssertGreaterThan(try drive.update(), 12, "three photos of about 4 MB lie on the phone")
    for _ in 0..<2 {
      app.launch()
      leaveWorkout(app)
      assertAllStands(app, written)
      returnToWorkout(app)
      app.terminate()
    }

    try drive.ask("back")
    app.launch()
    leaveWorkout(app)
    assertBackedUp(app)
    let keptPhoto = askBothCoaches(app)
    returnToWorkout(app)
    app.terminate()
    app.launch()
    leaveWorkout(app)
    assertSentStands(app, written, keptPhoto: keptPhoto)
    assertBackedUp(app)
    XCTAssertEqual(try drive.count(Held.line, in: "journal", of: grown), 1, "the line went up once")
    XCTAssertEqual(try drive.count("\"sessionId\"", in: "gym", of: grown), logged + 2, "each set went up once")
    XCTAssertEqual(try drive.asked(), [.init(question: Held.shown, pictures: 1), .init(question: Held.gymQuestion, pictures: keptPhoto ? 1 : 0),
                                       .init(question: Held.roadmapQuestion, pictures: 1)], "each question was asked once")

    signOut(app, "Sign out")
    signIn(app, email: neighbour, code: code)
    openJournal(app)
    assertStands(beside, app, "the other account's line waited beside the grown one")
    assertBackedUp(app)
    XCTAssertEqual(try drive.count(Held.besideLine, in: "journal", of: neighbour), 1, "the line kept beside went up once")
  }

  private func signIn(_ app: XCUIApplication, email address: String, code typed: String) {
    let email = app.textFields["email-address"], code = app.textFields["email-code"]
    XCTAssertTrue(app.buttons["Sign in"].waitForHittable(timeout: 30))
    app.buttons["Sign in"].tap()
    XCTAssertTrue(app.buttons["email-sign-in"].waitForHittable(timeout: 10))
    app.buttons["email-sign-in"].tap()
    XCTAssertTrue(email.waitForExistence(timeout: 10))
    email.tap()
    email.typeText(address)
    XCTAssertTrue(email.waitForValue(address))
    app.buttons["Send code"].tap()
    XCTAssertTrue(code.waitForExistence(timeout: 30))
    code.tap()
    code.typeText(typed)
  }

  // The introduction, which a fresh install opens on.
  private func leaveIntroduction(_ app: XCUIApplication) {
    if app.buttons["onboarding-exit"].waitForHittable(timeout: 60) { app.buttons["onboarding-exit"].tap() }
  }

  // Sign out, from the page of You it stands on or from the room in front.
  private func signOut(_ app: XCUIApplication, _ answer: String) {
    if !app.buttons["sign-out"].exists {
      app.openYou()
      app.openAccount()
    }
    XCTAssertTrue(app.buttons["sign-out"].waitForHittable(timeout: 10))
    app.buttons["sign-out"].tap()
    let question = app.alerts["Sign out?"]
    XCTAssertTrue(question.buttons[answer].waitForHittable(timeout: 30), "Sign out? offers \(answer)")
    question.buttons[answer].tap()
    XCTAssertTrue(app.buttons["Sign in"].waitForHittable(timeout: 30), "the phone is signed out")
  }

  // The room that stands after a sign-in, and Journal from there: a new account lands in it.
  private func openJournal(_ app: XCUIApplication) {
    let menu = app.buttons["room-menu"], refuse = app.buttons["ai-consent-refuse"]
    XCTAssertTrue(menu.wait(timeout: 90) { menu.isReadyForTap || refuse.isReadyForTap }, "a room stands")
    if !refuse.exists { open("Journal", in: app) }
    // Asked of an account once, over the page.
    if refuse.waitForHittable(timeout: 15) { refuse.tap() }
  }

  // A line written in Journal, Gym, and Roadmap with its Graph; then Account, once the account holds all of it.
  private func visitEveryRoom(_ app: XCUIApplication, writing line: String) {
    openJournal(app)
    write(line, in: app)

    open("Gym", in: app)
    XCTAssertTrue(app.tabBars.buttons["Routines"].waitForHittable(timeout: 30), "Gym stands")

    open("Roadmap", in: app)
    XCTAssertTrue(app.roadmapView("Graph").waitForHittable(timeout: 60), "the Board stands")
    app.roadmapView("Graph").tap()
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-graph"].waitForExistence(timeout: 30), "the Graph stands")
    app.roadmapView("Board").tap()
    XCTAssertTrue(app.roadmapView("Graph").waitForHittable(timeout: 30), "the Board stands again")

    app.openYou()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 120), "the account holds everything")
    app.openAccount()
    XCTAssertTrue(app.buttons["sign-out"].waitForHittable(timeout: 10))
  }

  private func open(_ room: String, in app: XCUIApplication) {
    let menu = app.buttons["room-menu"]
    if menu.label == room { return }
    menu.tap()
    XCTAssertTrue(app.roomItem(room).waitForHittable(timeout: 30), room)
    app.roomItem(room).tap()
    XCTAssertTrue(menu.waitForLabel(room, timeout: 30), room)
  }

  // A line in the journal and the date over the page that took it, as the app shows it.
  private struct Written {
    let line: String, date: String
  }

  // A tap into today's page itself, where the keyboard's coming once stopped the app.
  @discardableResult private func write(_ line: String, in app: XCUIApplication) -> Written {
    let page = app.textViews["journal-editor"]
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 60) && page.exists, "today's page stands")
    // A finger taps the page where it shows, between the bars. The page may be many screens high, and XCTest's own tap on it
    // lands anywhere.
    let shown = page.frame.intersection(XCUIElement.screen)
    app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: shown.midX, dy: shown.midY)).tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 30), "the keyboard comes")
    app.typeText(line)
    XCTAssertTrue(page.wait(timeout: 30) { page.words.contains(line) }, "the page takes the line")
    let written = Written(line: line, date: app.staticTexts["journal-date"].label)
    app.buttons["done-writing"].tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 30), "the keyboard goes")
    return written
  }

  // The page is found by the date it was written under: today's while that is still the day, and an earlier one after.
  private func assertStands(_ written: Written, _ app: XCUIApplication, _ told: String) {
    let today = app.staticTexts["journal-date"]
    let earlier = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", "journal-day-"))
      .containing(NSPredicate(format: "label == %@", written.date))
    XCTAssertTrue(app.wait(timeout: 30) {
      let page = (try? today.snapshot())?.label == written.date ? app.textViews["journal-editor"] : earlier.textViews.firstMatch
      return ((try? page.snapshot())?.value as? String)?.contains(written.line) == true
    }, told + ", on the page of " + written.date)
  }

  // MARK: - The update

  // What the older app is left holding.
  private enum Held {
    static let besideLine = "Kept beside the grown account. ", line = "Written before the update. "
    static let shown = "What is in this photo?", gymQuestion = "Is this a good week?", roadmapQuestion = "Does this plan fit the photo?"
  }

  // The drive's doors: the older app put on the phone and this one over it, the phone's connection, what a service holds for
  // an account and what Coach's provider was asked.
  @MainActor private struct Drive {
    struct Question: Decodable, Equatable {
      let question: String
      let pictures: Int
    }

    let control: URL

    @discardableResult func ask(_ door: String, _ body: [String: String] = [:]) throws -> Data { try RoadmapStack.call(control, "POST", door, body) }

    // The app under test over the older one: how much the older one kept on the phone, in megabytes.
    func update() throws -> Double {
      struct Kept: Decodable { let megabytes: Double }
      return try JSONDecoder().decode(Kept.self, from: ask("newer")).megabytes
    }

    // How often the words stand in all that a product's service holds for the account.
    func count(_ words: String, in product: String, of email: String) throws -> Int {
      struct Records: Decodable { let records: [String] }
      let held = try JSONDecoder().decode(Records.self, from: ask("held", ["product": product, "email": email])).records
      return held.reduce(0) { $0 + $1.components(separatedBy: words).count - 1 }
    }

    func asked() throws -> [Question] {
      struct Asked: Decodable { let questions: [Question] }
      return try JSONDecoder().decode(Asked.self, from: ask("asked")).questions
    }
  }

  private func assertBackedUp(_ app: XCUIApplication) {
    app.openYou()
    XCTAssertTrue(app.staticTexts["Backed up"].waitForExistence(timeout: 120), "the account holds everything")
    app.closeYou()
  }

  private func openCoach(_ app: XCUIApplication) {
    open("Gym", in: app)
    XCTAssertTrue(app.tabBars.buttons["Coach"].waitForHittable(timeout: 30), "Gym stands")
    app.tabBars.buttons["Coach"].tap()
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForHittable(timeout: 30), "Gym's Coach stands")
  }

  // A chat of Gym's Coach by the question it holds, out of History: its tab opens on a new one.
  private func openChat(_ question: String, _ app: XCUIApplication) {
    openCoach(app)
    app.buttons["coach-history"].tap()
    let chat = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", question)).first
    XCTAssertTrue(chat.waitForHittable(timeout: 30), "History holds \(question)")
    chat.tap()
    XCTAssertTrue(app.navigationBars["History"].waitForNonExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["coach-question"].waitForHittable(timeout: 30), "the chat stands")
  }

  // A question typed into Gym's Coach under the newest photo of the phone's library, which the drive put there.
  private func draftInGym(_ question: String, _ app: XCUIApplication) {
    app.buttons["Add photo"].tap()
    let newest = app.images.matching(NSPredicate(format: "label BEGINSWITH %@", "Photo, ")).first
    XCTAssertTrue(newest.waitForHittable(timeout: 30), "the phone's library")
    newest.tap()
    XCTAssertTrue(app.buttons["Remove photo"].waitForHittable(timeout: 30), "the photo stands in the field")
    let field = app.descendants(matching: .any)["coach-question"]
    field.tap()
    field.typeText(question)
    XCTAssertTrue(field.waitForValue(question))
  }

  private func showCoachAPhoto(_ app: XCUIApplication) {
    openCoach(app)
    draftInGym(Held.shown, app)
    app.buttons["coach-send"].tap()
    XCTAssertTrue(app.buttons["ai-consent-turn-on"].waitForHittable(timeout: 30), "Coach asks before its first question")
    app.buttons["ai-consent-turn-on"].tap()
    XCTAssertTrue(answered(app), "Coach answers")
  }

  private func answered(_ app: XCUIApplication) -> Bool {
    let answer = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "One small task a day")).first
    let stop = app.buttons.matching(NSPredicate(format: "identifier IN %@", ["coach-stop", "roadmap-coach-stop"])).first
    return answer.waitForExistence(timeout: 60) && stop.waitForNonExistence(timeout: 30)
  }

  // The photo among the phone's files, which the drive laid there. Build 72 opens no library from Roadmap's Coach.
  private func chooseFile(_ app: XCUIApplication) {
    let browse = app.tabBars.buttons["Browse"], photo = app.cells.matching(identifier: "photo, png").first
    XCTAssertTrue(browse.waitForHittable(timeout: 30), "the phone's files")
    browse.tap()
    if !photo.waitForHittable(timeout: 10) { app.staticTexts["On My iPhone"].tap() }
    XCTAssertTrue(photo.waitForHittable(timeout: 30), "the photo among them")
    photo.tap()
  }

  private func fillAway(_ app: XCUIApplication) -> Written {
    open("Journal", in: app)
    let written = write(Held.line, in: app)

    openCoach(app)
    draftInGym(Held.gymQuestion, app)

    open("Roadmap", in: app)
    app.openRoadmapCoach()
    app.buttons["roadmap-coach-attach"].tap()
    app.buttons["Choose File"].tap()
    chooseFile(app)
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-photo"].waitForExistence(timeout: 30), "the photo stands in the field")
    let field = app.descendants(matching: .any)["roadmap-coach-field"]
    field.tap()
    field.typeText(Held.roadmapQuestion)
    XCTAssertTrue(field.waitForValue(Held.roadmapQuestion))
    app.closeRoadmapCoach()

    open("Gym", in: app)
    app.tabBars.buttons["Routines"].tap()
    let routine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "routine-", "Routine 1")).first
    XCTAssertTrue(routine.waitForHittable(timeout: 30))
    routine.tap()
    XCTAssertTrue(app.buttons["routine-start"].waitForHittable())
    app.buttons["routine-start"].tap()
    for set in 1...2 {
      XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 30))
      app.buttons["workout-log"].tap()
      XCTAssertTrue(app.loggedSet(set).waitForExistence(timeout: 10), "set \(set) is logged")
    }
    return written
  }

  // The open workout stands in front, as the app was ended, with its two sets; it goes behind the room.
  private func leaveWorkout(_ app: XCUIApplication) {
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 90), "the workout stands")
    XCTAssertTrue(app.loggedSet(1).exists && app.loggedSet(2).exists && !app.loggedSet(3).exists, "with its two sets")
    app.chooseFromWorkoutTitle("Hide Workout")
    XCTAssertTrue(app.buttons["gym-hidden-workout"].waitForHittable(timeout: 30), "the workout is behind the room")
  }

  private func returnToWorkout(_ app: XCUIApplication) {
    open("Gym", in: app)
    XCTAssertTrue(app.buttons["gym-hidden-workout"].waitForHittable(timeout: 30))
    app.buttons["gym-hidden-workout"].tap()
    XCTAssertTrue(app.buttons["workout-log"].waitForHittable(timeout: 30), "the workout is in front again")
  }

  private func assertAllStands(_ app: XCUIApplication, _ written: Written) {
    openChat(Held.gymQuestion, app)
    XCTAssertEqual(app.descendants(matching: .any)["coach-question"].words, Held.gymQuestion, "Gym's question waits in its field")
    XCTAssertTrue(app.buttons["Remove photo"].exists, "its photo has its place")
    XCTAssertTrue(app.buttons["Enlarge photo"].exists || app.images["Photo unavailable"].exists, "which draws it or says that it is gone")

    assertCoachSawThePhoto(app)

    open("Roadmap", in: app)
    app.openRoadmapCoach()
    XCTAssertEqual(app.descendants(matching: .any)["roadmap-coach-field"].words, Held.roadmapQuestion, "Roadmap's question waits in its field")
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-photo"].exists, "with its photo")
    app.closeRoadmapCoach()

    open("Journal", in: app)
    assertStands(written, app, "the line stands")
  }

  private func assertCoachSawThePhoto(_ app: XCUIApplication) {
    openChat(Held.shown, app)
    XCTAssertTrue(answered(app) && app.buttons["Enlarge photo"].exists, "the photo Coach has seen is drawn")
  }

  // Each question that waited goes with its photo. An update may lose the one in Gym's field: then Send asks nothing and says
  // so, and the question goes once the photo is removed. The answer is whether that one was kept.
  private func askBothCoaches(_ app: XCUIApplication) -> Bool {
    openChat(Held.gymQuestion, app)
    let kept = app.buttons["Enlarge photo"].exists
    app.buttons["coach-send"].tap()
    if !kept {
      let refusal = NSPredicate(format: "label CONTAINS %@", "That photo is unavailable. Remove it and choose it again.")
      XCTAssertTrue(app.descendants(matching: .any).matching(refusal).first.waitForExistence(timeout: 10), "Send says that the photo is gone")
      app.buttons["Remove photo"].tap()
      XCTAssertTrue(app.buttons["Remove photo"].waitForNonExistence(timeout: 10))
      app.buttons["coach-send"].tap()
    }
    XCTAssertTrue(answered(app), "Coach answers the question that waited")

    open("Roadmap", in: app)
    app.openRoadmapCoach()
    app.buttons["roadmap-coach-send"].tap()
    XCTAssertTrue(answered(app), "Roadmap's Coach answers the question that waited")
    app.closeRoadmapCoach()
    return kept
  }

  private func assertSentStands(_ app: XCUIApplication, _ written: Written, keptPhoto: Bool) {
    open("Journal", in: app)
    assertStands(written, app, "the line stands")

    assertCoachSawThePhoto(app)
    openChat(Held.gymQuestion, app)
    XCTAssertTrue(answered(app) && app.buttons["Enlarge photo"].exists == keptPhoto, "Gym's question stands with its answer")

    open("Roadmap", in: app)
    app.openRoadmapCoach()
    app.buttons["roadmap-coach-history"].tap()
    let conversation = app.descendants(matching: .any).matching(identifier: "roadmap-coach-history-row").first
    XCTAssertTrue(conversation.waitForHittable(timeout: 30), "the conversation is in History")
    conversation.tap()
    XCTAssertTrue(answered(app), "with its answer")
    XCTAssertTrue(app.descendants(matching: .any)["roadmap-coach-question-photo"].exists && !app.images["Photo unavailable"].exists, "and its photo")
    app.closeRoadmapCoach()
  }
}
