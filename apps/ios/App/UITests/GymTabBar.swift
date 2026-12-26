import XCTest

// Gym's tab bar, which a scroll in Routines or The log folds into one round button at the bottom left. iOS 26 keeps that button
// in the tree as the bar's own; iOS 27 names neither the button nor a bar.
extension XCUIApplication {
  // Brings back a folded bar the tree does not name, by a tap where its button stands. The list keeps its place.
  func bringBackTabBar(file: StaticString = #filePath, line: UInt = #line) {
    let bar = tabBars.firstMatch
    if bar.waitForExistence(timeout: 2) { return }

    coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 1)).withOffset(CGVector(dx: 48, dy: -52)).tap()
    XCTAssertTrue(bar.waitForExistence(timeout: 5), "A tap on the folded bar brings it back", file: file, line: line)
  }

  func openTab(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
    bringBackTabBar(file: file, line: line)

    let viewport = frame, bar = tabBars.firstMatch
    var folded = false
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
      guard let shown = try? bar.snapshot(), !shown.frame.isEmpty, viewport.contains(shown.frame) else { return false }
      @MainActor func buttons(_ element: any XCUIElementSnapshot) -> [any XCUIElementSnapshot] {
        (element.elementType == .button ? [element] : []) + element.children.flatMap(buttons)
      }
      let tabs = buttons(shown).filter { $0.isEnabled && !$0.frame.isEmpty && viewport.contains($0.frame) }
      folded = tabs.contains { $0.value as? String == "Collapsed" }
      return folded || tabs.contains { $0.identifier == name || $0.label == name }
    }, object: nil)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 30), .completed, "The tab bar shows \(name)", file: file, line: line)

    if folded { bar.buttons.firstMatch.tap() }
    let tab = bar.buttons[name]
    XCTAssertTrue(tab.wait(for: \.isHittable, toEqual: true, timeout: 10), "\(name) is in reach", file: file, line: line)
    tab.tap()
  }
}
