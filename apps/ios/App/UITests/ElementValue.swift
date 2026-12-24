import XCTest

extension XCUIElement {
  // XCTest returns once it has sent the keys; the app may still be inserting them when the next tap lands.
  func waitForValue(_ expected: String, timeout: TimeInterval = 10) -> Bool {
    let held = expected.isEmpty ? NSPredicate { _, _ in self.holdsNothing } : NSPredicate(format: "value == %@", expected)
    let shown = XCTNSPredicateExpectation(predicate: held, object: self)
    return XCTWaiter.wait(for: [shown], timeout: timeout) == .completed
  }

  // Whether a field is empty: its snapshot then has no value, and on iOS 18 its placeholder for one. Both come from one
  // snapshot: each reading of an element holds the app, which on a slow Mac still has keys to take.
  var holdsNothing: Bool {
    guard let shot = try? snapshot() else { return false }
    let held = shot.value as? String ?? ""
    return held.isEmpty || held == shot.placeholderValue
  }

  func waitForLabel(_ expected: String, timeout: TimeInterval = 10) -> Bool {
    let shown = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", expected), object: self)
    return XCTWaiter.wait(for: [shown], timeout: timeout) == .completed
  }

  // The words an element shows: what a field holds, or what a text says.
  var words: String {
    guard let held = value as? String, !held.isEmpty else { return label }
    return held
  }

  // Whether a text is drawn, and not only held in the tree: iOS 18's bar holds a title that is taken away and draws nothing
  // in its place, which leaves its frame of one shade.
  var isDrawn: Bool {
    guard let frame = try? snapshot().frame, !frame.isEmpty, let screen = XCUIScreen.main.screenshot().image.cgImage else { return false }
    let scale = CGFloat(screen.width) / Self.screen.width
    guard let drawn = screen.cropping(to: frame.applying(CGAffineTransform(scaleX: scale, y: scale))),
          let context = CGContext(data: nil, width: drawn.width, height: drawn.height, bitsPerComponent: 8, bytesPerRow: drawn.width,
                                  space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return false }
    context.draw(drawn, in: CGRect(x: 0, y: 0, width: drawn.width, height: drawn.height))
    guard let shades = context.data else { return false }
    let shown = UnsafeRawBufferPointer(start: shades, count: drawn.width * drawn.height)
    return Int(shown.max() ?? 0) - Int(shown.min() ?? 0) > 64
  }

  // Whether a menu inside a page can be opened. Before iOS 26 XCTest finds no hit point for one, though a tap opens it and
  // VoiceOver's own hit test finds it, so there it is asked for its place on the screen.
  func waitForPageMenu(timeout: TimeInterval = 15) -> Bool {
    if #available(iOS 26.0, *) { return waitForHittable(timeout: timeout) }
    let placed = NSPredicate { _, _ in (try? self.snapshot()).map { $0.isEnabled && !$0.frame.isEmpty && Self.screen.contains($0.frame) } ?? false }
    return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: placed, object: self)], timeout: timeout) == .completed
  }

  // A tap past the last word of a text whose last line leaves room there, which puts the caret after it.
  func tapPastItsWords() { coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.8)).tap() }

  // Exists, enabled and hittable: a screen whose first launch in a session is slow settles before a tap lands on it.
  func waitForHittable(timeout: TimeInterval = 15) -> Bool {
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in self.isReadyForTap }, object: self)
    return XCTWaiter.wait(for: [ready], timeout: timeout) == .completed
  }

  // XCTest fails the test, rather than answering, when it is asked the hittability of an element whose activation point
  // lies off the screen: one the app is rebuilding, which stands in the tree for a moment without a frame, or one a sheet
  // still carries in from below. So it is asked only of one whose snapshot has its frame's centre on the screen.
  var isReadyForTap: Bool {
    guard let shot = try? snapshot(), shot.isEnabled, !shot.frame.isEmpty,
          XCUIElement.screen.contains(CGPoint(x: shot.frame.midX, y: shot.frame.midY)) else { return false }
    return isHittable
  }

  // The screen, as the frame of SpringBoard, which covers it whatever app is in front; read once a run.
  static let screen = XCUIApplication(bundleIdentifier: "com.apple.springboard").frame
}

extension XCUIElementQuery {
  // The first element found, taken from one snapshot. `firstMatch` walks the tree on the app's main thread instead: over every
  // element that is two to five seconds a look, in which the app does nothing else and a wait of five seconds ends unanswered.
  var first: XCUIElement { element(boundBy: 0) }
}

extension XCUIApplication {
  // Coach's conversation in Gym.
  var coachTranscript: XCUIElement { collectionViews["coach-transcript"] }
  // Coach, asked from a foot of the roadmap: the chat's page, with its field ready to type in.
  func openRoadmapCoach(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(buttons["roadmap-ask-coach"].waitForHittable(timeout: 30), file: file, line: line)
    buttons["roadmap-ask-coach"].tap()
    XCTAssertTrue(descendants(matching: .any)["roadmap-coach-field"].waitForHittable(timeout: 30), file: file, line: line)
  }

  // Back from the chat to the screen it was opened from.
  func closeRoadmapCoach(file: StaticString = #filePath, line: UInt = #line) {
    let chat = navigationBars["Coach"]
    XCTAssertTrue(chat.buttons.firstMatch.waitForHittable(), file: file, line: line)
    chat.buttons.firstMatch.tap()
    XCTAssertTrue(chat.waitForNonExistence(timeout: 10), "the chat closed", file: file, line: line)
  }

  // Coach's conversation in Roadmap.
  var roadmapCoachTranscript: XCUIElement { collectionViews["roadmap-coach-transcript"] }
  // The conversation builds only the rows near the screen, so an earlier one is scrolled back to before it is read.
  func scrollBack(to element: XCUIElement, in transcript: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
    for _ in 0..<6 where !(element.exists && element.isHittable) { transcript.swipeDown(velocity: .slow) }
    XCTAssertTrue(element.exists && element.isHittable, "\(element) is out of reach", file: file, line: line)
  }

  // Coach over the open workout goes back to its rack.
  func leaveWorkoutCoach(file: StaticString = #filePath, line: UInt = #line) {
    navigationBars["Coach"].buttons.element(boundBy: 0).tap()
    XCTAssertTrue(descendants(matching: .any)["coach-question"].waitForNonExistence(timeout: 5), file: file, line: line)
  }

  // A tap on the conversation, in the margin beside its words, puts the keyboard away.
  func putCoachKeyboardAway(file: StaticString = #filePath, line: UInt = #line) {
    coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 6, dy: navigationBars["Coach"].frame.maxY + 30)).tap()
    XCTAssertTrue(keyboards.firstMatch.waitForNonExistence(timeout: 5), "the keyboard is away", file: file, line: line)
  }
  // A row below the fold, which a lazy list has not built yet, scrolls into reach: on a narrow phone, at an accessibility
  // text size, under a floating band, or at the foot of a list that grew.
  @discardableResult
  func reach(_ element: XCUIElement, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    _ = element.waitForExistence(timeout: 5)
    for _ in 0..<12 {
      if isInReach(element) { break }
      swipeUp(velocity: .slow)
    }
    XCTAssertTrue(isInReach(element), "\(element) is out of reach", file: file, line: line)
    return element
  }

  // XCTest calls a row hittable that shows at the edge of Roadmap's foot, where Ask Coach takes its tap: the row is in reach
  // once its middle stands above that button. A sheet over the foot leaves it out of the question.
  func isInReach(_ element: XCUIElement) -> Bool {
    guard element.exists, element.isHittable else { return false }
    let foot = buttons["roadmap-ask-coach"]
    return !foot.exists || !foot.isHittable || element.frame.midY < foot.frame.minY
  }

  // A room in the open room menu, found by its `room-…` identifier or by its room's title; the menu's own button, which
  // carries the current room's title, never is one.
  func roomItem(_ room: String) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ OR (label == %@ AND identifier != %@)",
                                 "room-" + room.lowercased(), room, "room-menu")).firstMatch
  }

  // You, the last item of the open room menu, by its `you` identifier or its title, which *Syncing paused* may follow.
  var youItem: XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ OR label == %@ OR label BEGINSWITH %@", "you", "You", "You, ")).firstMatch
  }

  // You, opened from the room in front through its room menu.
  func openYou(file: StaticString = #filePath, line: UInt = #line) {
    let menu = buttons["room-menu"]
    XCTAssertTrue(menu.waitForHittable(), "the room menu is out of reach", file: file, line: line)
    menu.tap()
    XCTAssertTrue(youItem.waitForHittable(), "You is out of reach in the room menu", file: file, line: line)
    youItem.tap()
    XCTAssertTrue(youItem.waitForNonExistence(timeout: 10), "the room menu stays open", file: file, line: line)
  }

  // Account, behind the name You shows first: how the account signs in, Sign out and Delete account.
  func openAccount(file: StaticString = #filePath, line: UInt = #line) {
    let name = buttons["you-account"]
    XCTAssertTrue(name.waitForHittable(timeout: 30), "the account's name is out of reach in You", file: file, line: line)
    name.tap()
    XCTAssertTrue(navigationBars["Account"].waitForExistence(timeout: 10), file: file, line: line)
  }

  // You closed from its bar, by the system's close button or, before iOS 26, the word.
  func closeYou(file: StaticString = #filePath, line: UInt = #line) {
    let you = navigationBars["You"]
    XCTAssertTrue(you.buttons["Close"].waitForHittable(), "You has no way to close", file: file, line: line)
    you.buttons["Close"].tap()
    XCTAssertTrue(you.waitForNonExistence(timeout: 10), "You stays open", file: file, line: line)
  }

  // A step's row in the Roadmap room, on the Board or on a step's page, by the step's name: its label is the name or leads
  // with it, or on a page leads with its colour and then the name; another row's reason may hold the name too.
  func roadmapStep(_ name: String) -> XCUIElement {
    descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND (label == %@ OR label BEGINSWITH %@ OR label CONTAINS %@)",
                                                     "roadmap-step", name, name + ", ", ", " + name + ", ")).first
  }

  // The ring that leads an Up next step's row on the Board, by the step's name: its value says whether it is filled.
  func roadmapRing(_ name: String) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-ring", name)).firstMatch
  }

  // The header of a group on the Board, by the group's name in the domain. Done has one only once it is all that stands.
  func roadmapGroup(_ name: String) -> XCUIElement { descendants(matching: .any).matching(identifier: "roadmap-group-" + name).first }

  // The line the room's foot tells once: what a sync changed, or why nothing was pasted.
  var roadmapBand: XCUIElement { descendants(matching: .any).matching(identifier: "roadmap-band").first }

  // The Talk line, in the journal's bar or over it. iOS 18's bar gives the line's identifier to the view it stands the line in too.
  var talkLine: XCUIElement { descendants(matching: .any).matching(identifier: "talk-line").first }

  // The bar's one button, once it offers the view named: the Board or the Graph.
  func roadmapView(_ name: String) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ AND label == %@", "roadmap-view", "Show " + name)).firstMatch
  }

  // That button takes a tap over the whole of the 44 pt circle the bar draws, while the frame it reports is its symbol's:
  // from the Board, a tap at each of the circle's four edges turns the view, and the last one turns it back.
  func assertTheViewButtonTakesATapAcrossItsCircle(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(roadmapView("Graph").waitForHittable(), file: file, line: line)
    let symbol = roadmapView("Graph").frame
    for (edge, next) in [(CGVector(dx: -21, dy: 0), "Board"), (CGVector(dx: 21, dy: 0), "Graph"), (CGVector(dx: 0, dy: -21), "Board"), (CGVector(dx: 0, dy: 21), "Graph")] {
      coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: symbol.midX + edge.dx, dy: symbol.midY + edge.dy)).tap()
      XCTAssertTrue(roadmapView(next).waitForExistence(timeout: 5), "\(edge)", file: file, line: line)
    }
  }

  // The title's menu, opened from the bar's title, whose label the open roadmap's name leads: the system reports the title
  // as a button or as a text, and adds words of its own to the label. Before iOS 26 it is a text, and the back button, which
  // has no identifier there, is named after the page behind: a step's page is often called what its roadmap is.
  func openRoadmapMenu(_ roadmap: String, file: StaticString = #filePath, line: UInt = #line) {
    var kind = XCUIElement.ElementType.any
    if #unavailable(iOS 26.0) { kind = .staticText }
    let title = navigationBars.descendants(matching: kind)
      .matching(NSPredicate(format: "label BEGINSWITH %@ AND identifier != %@", roadmap, "BackButton")).firstMatch
    XCTAssertTrue(title.waitForHittable(), file: file, line: line)
    title.tap()
    XCTAssertTrue(buttons["Find a Step"].waitForExistence(timeout: 5), file: file, line: line)
  }

  // Roadmap Details, raised from the title's menu, and the page of it whose row is named.
  func openRoadmapDetails(_ roadmap: String, page: String? = nil, file: StaticString = #filePath, line: UInt = #line) {
    openRoadmapMenu(roadmap, file: file, line: line)
    buttons["Roadmap Details"].tap()
    XCTAssertTrue(navigationBars["Roadmap Details"].waitForExistence(timeout: 10), file: file, line: line)
    guard let page else { return }
    XCTAssertTrue(buttons["roadmap-details-" + page].waitForHittable(), file: file, line: line)
    buttons["roadmap-details-" + page].tap()
  }

  // Roadmap Details, closed from its first page.
  func closeRoadmapDetails(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(buttons["roadmap-details-close"].waitForHittable(), file: file, line: line)
    buttons["roadmap-details-close"].tap()
    XCTAssertTrue(navigationBars["Roadmap Details"].waitForNonExistence(timeout: 5), file: file, line: line)
  }

  // The Roadmap room's title menu, open once it leads with *2 Set Aside*, which it answers. Nothing else in the room says a
  // change is set aside, so until the phone has heard the server refuse them the menu closes through All Roadmaps and
  // back, and opens again.
  func titleMenuLeadingWithSetAside(_ roadmap: String = "Learn to sail", file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    let row = buttons["2 Set Aside"]
    for _ in 0..<10 {
      openRoadmapMenu(roadmap, file: file, line: line)
      if row.waitForExistence(timeout: 3) { return row }
      buttons["All Roadmaps…"].tap()
      XCTAssertTrue(navigationBars["All Roadmaps"].waitForExistence(timeout: 10), file: file, line: line)
      navigationBars["All Roadmaps"].buttons.element(boundBy: 0).tap()
      XCTAssertTrue(navigationBars["All Roadmaps"].waitForNonExistence(timeout: 10), file: file, line: line)
    }
    XCTFail("the title menu never led with Set Aside", file: file, line: line)
    return row
  }

  // New Step, raised from the Board or from a Find that matched nothing: its name field.
  func openNewStep(from button: String = "roadmap-new-step", file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
    XCTAssertTrue(buttons[button].waitForHittable(), file: file, line: line)
    buttons[button].tap()
    let name = stepField("roadmap-new-step-name")
    XCTAssertTrue(name.waitForExistence(timeout: 10), file: file, line: line)
    return name
  }

  // One of a step's fields, on its page, in New Step or in Details: a field that grows with its text is a text view on some
  // systems and a text field on others. iOS 18 gives its identifier to the hidden copy that measures it too, which comes
  // first and says nothing.
  func stepField(_ identifier: String) -> XCUIElement {
    descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND NOT (elementType == %d AND label == '')",
                                                     identifier, XCUIElement.ElementType.other.rawValue)).first
  }

  // Words typed as the description of a step that has none, on its page: the page has a place for one only while the
  // keyboard is up, so the tap on the name raises it first.
  func describeStep(_ words: String, file: StaticString = #filePath, line: UInt = #line) {
    let description = stepField("roadmap-step-description")
    XCTAssertFalse(description.exists, file: file, line: line)
    stepField("roadmap-step-name").tap()
    XCTAssertTrue(description.waitForHittable(), file: file, line: line)
    description.tap()
    description.typeText(words)
  }

  // A step's Details, raised from its page's … menu.
  func openStepDetails(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(buttons["roadmap-step-more"].waitForHittable(), file: file, line: line)
    buttons["roadmap-step-more"].tap()
    XCTAssertTrue(buttons["roadmap-step-details"].waitForHittable(), file: file, line: line)
    buttons["roadmap-step-details"].tap()
    XCTAssertTrue(navigationBars["Details"].waitForExistence(timeout: 10), file: file, line: line)
  }

  func closeStepDetails(file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(buttons["roadmap-step-details-done"].waitForHittable(), file: file, line: line)
    buttons["roadmap-step-details-done"].tap()
    XCTAssertTrue(navigationBars["Details"].waitForNonExistence(timeout: 5), file: file, line: line)
  }

  // A row that says where a step sits, in its Details or under New Step's line: kind, requires, opens, roadmap or links.
  func stepPlace(_ place: String) -> XCUIElement { buttons["roadmap-place-" + place] }

  // A kind picked in the Kind row's own menu.
  func chooseStepKind(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(stepPlace("kind").waitForHittable(), file: file, line: line)
    stepPlace("kind").tap()
    XCTAssertTrue(buttons[name].waitForHittable(), file: file, line: line)
    buttons[name].tap()
    XCTAssertTrue(stepPlace("kind").waitForValue(name), file: file, line: line)
  }

  // A step in the Requires or Opens list, by its name, which its state's word leads.
  func roadmapChoice(_ name: String) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ AND label ENDSWITH %@", "roadmap-choice", ", " + name)).firstMatch
  }

  // One step taken or dropped in the list a row pushes, and back.
  func chooseStep(_ step: String, in list: String, file: StaticString = #filePath, line: UInt = #line) {
    reach(stepPlace(list.lowercased()), file: file, line: line).tap()
    reach(roadmapChoice(step), file: file, line: line).tap()
    leaveStepList(list, file: file, line: line)
  }

  // The list on screen goes back to the rows that pushed it.
  func leaveStepList(_ title: String, file: StaticString = #filePath, line: UInt = #line) {
    let back = navigationBars[title].buttons.element(boundBy: 0)
    XCTAssertTrue(back.waitForHittable(), file: file, line: line)
    back.tap()
    XCTAssertTrue(navigationBars[title].waitForNonExistence(timeout: 5), file: file, line: line)
  }

  // A step's page in the Roadmap room, on screen once its name is the one page name there: a page going away keeps its
  // own for a moment. A name its person may edit is a field, whose value it is. The names are counted, which asks the app
  // for no element that may just have gone; this page's first, since once it has come only another page's name can leave.
  func roadmapStepPage(_ name: String, timeout: TimeInterval = 10) -> Bool {
    let names = descendants(matching: .any).matching(identifier: "roadmap-step-name")
    let named = names.matching(NSPredicate(format: "label == %@ OR value == %@", name, name))
    let alone = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in named.count == 1 && names.count == 1 }, object: nil)
    return XCTWaiter.wait(for: [alone], timeout: timeout) == .completed
  }

  // The ledger's logged row for a set number, its label *Set N, logged, …*.
  func loggedSet(_ number: Int) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label BEGINSWITH %@", "workout-set-", "Set \(number),")).firstMatch
  }

  // Lands a load typed on the rack where it is: a tap on the page dots, outside the field and the rack.
  func landTypedLoad() { pageIndicators.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }

  // The workout's movement header: a menu VoiceOver hears as Movement options, its value the movement it stands on.
  func movementHeader(_ movement: String) -> XCUIElement {
    buttons.matching(NSPredicate(format: "identifier == %@ AND value == %@", "workout-movement-menu", movement)).firstMatch
  }

  // Types a load on the decimal pad into a load field, the rack's, Fix set's or Edit sets', focusing it first if it is not;
  // the field's text is cleared before the keys. The keyboard stays up: the load lands as the field lets go, on the rack by
  // the keyboard row's ✓, Log set, a tap outside or a sheet opening, in a sheet by its bar's ✓ or its next row.
  func typeLoad(_ load: String, into identifier: String = "workout-load") {
    let field = textFields[identifier]
    XCTAssertTrue(field.waitForExistence(timeout: 5))
    if !(field.value(forKey: "hasKeyboardFocus") as? Bool ?? false) { field.tap() }
    let typed = field.value as? String ?? ""
    field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: max(1, typed.count)) + load)
    XCTAssertTrue(field.waitForValue(load))
  }

  // The open workout's name opens its menu, and one of its items is taken by its name: a title's menu carries no identifier
  // of its items.
  func chooseFromWorkoutTitle(_ item: String, within seconds: TimeInterval = 15, file: StaticString = #filePath, line: UInt = #line) {
    let bar = navigationBars.containing(.button, identifier: "workout-assembly").firstMatch
    XCTAssertTrue(bar.waitForExistence(timeout: seconds), "the workout's bar", file: file, line: line)
    let name = bar.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", bar.identifier)).first
    XCTAssertTrue(tap({ name.tap() }, until: { buttons[item].waitForExistence(timeout: 3) }), "the workout's menu", file: file, line: line)
    buttons[item].tap()
  }

  // A tap can go unanswered and leave the screen as it was: a control redrawn under it is rebuilt and drops it
  // (GymModel.publish), and a sheet's list lets one go while it settles. A tap whose answer has not come is sent once more,
  // which asks the same of the screen again.
  func tap(_ send: () -> Void, until answered: () -> Bool) -> Bool {
    for _ in 0..<2 {
      send()
      if answered() { return true }
    }
    return false
  }

  // Paste Steps, from the long press of the room's +. Text the app copied itself (`WM_COPIED_STEPS`) is read without a
  // question; text another app copied is the system's to hand over. `refusing` it, the paste ends refused either way:
  // SpringBoard's alert answered Don't Allow, or the system refusing unasked where it cannot ask (the iOS 27.0
  // simulator's pasteboard daemon may not raise the alert), so the band says Paste not allowed.
  func pasteSteps(refusing: Bool = false, file: StaticString = #filePath, line: UInt = #line) {
    let plus = buttons["roadmap-new-step"]
    XCTAssertTrue(plus.waitForHittable(), file: file, line: line)
    plus.press(forDuration: 1.0)
    let item = buttons["Paste Steps"]
    XCTAssertTrue(item.waitForExistence(timeout: 5), file: file, line: line)
    item.tap()
    guard refusing else { return }
    let answer = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Don’t Allow Paste"]
    let refusedUnasked = descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "roadmap-band", "Paste not allowed"))
    let ended = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in answer.exists || refusedUnasked.count > 0 }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [ended], timeout: 30), .completed, "the system asks, or refuses unasked", file: file, line: line)
    if answer.exists { answer.tap() }
  }

  // The system's Paste button in New Roadmap's *A Copied Plan* row, which takes the row's label and frame: its capsule
  // stands at the row's trailing end, where a tap reaches it.
  func pastePlan() {
    let row = buttons["roadmap-new-paste"]
    XCTAssertTrue(row.waitForHittable())
    row.coordinate(withNormalizedOffset: CGVector(dx: 0.88, dy: 0.5)).tap()
  }

  // A question closed unanswered: by the Cancel of an alert, or of the sheet at the screen's foot that asks before iOS 26;
  // since then it is asked in a popover, which has no Cancel and closes by a tap outside it. Over a sheet each presentation
  // keeps a dismiss region; the question's is the last, on top.
  func cancelConfirmation() {
    for question in [alerts, sheets] {
      let cancel = question.buttons["Cancel"]
      if cancel.exists { cancel.tap(); return }
    }
    let regions = otherElements.matching(identifier: "PopoverDismissRegion")
    XCTAssertTrue(regions.firstMatch.waitForExistence(timeout: 5))
    regions.element(boundBy: regions.count - 1).coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.5)).tap()
  }
}
