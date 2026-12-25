import XCTest

// THROWAWAY, for a probe: the way up to the first of 90 unequal pages by real swipes. At rest the first page's top stands 50
// points under the bar, the canvas's own padding, and stays there.
@MainActor final class WayUpTests: XCTestCase {
  func testTheWayUpEndsAtTheFirstPage() {
    let app = XCUIApplication()
    app.launchArguments = ["-model-server", "-board", "journal-history-long"]
    app.launch()
    XCTAssertTrue(app.buttons["write-today"].waitForHittable(timeout: 60), "The board opens at today")
    let scroll = app.scrollViews["journal-canvas"], bar = app.navigationBars.firstMatch
    let first = app.descendants(matching: .any)["journal-day-\(EchoCanvas.day(offset: -90))"]
    let gap = { first.frame.minY - bar.frame.maxY }

    var met = 0
    for swipe in 1...70 where met < 3 {
      scroll.swipeDown(velocity: .fast)
      print("WAYUP after swipe \(swipe): the bar ends at \(bar.frame.maxY), the first page \(first.exists ? "stands at \(first.frame.minY)" : "is not mounted")")
      if first.exists, first.frame.minY >= bar.frame.maxY { met += 1 }
    }
    XCTAssertEqual(met, 3, "The first page was met within 50 swipes")

    var gaps: [CGFloat] = []
    for _ in 1...5 { Thread.sleep(forTimeInterval: 0.3); gaps.append(gap()) }
    print("WAYUP at rest: \(gaps)")
    let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    picture.name = "way-up"; picture.lifetime = .keepAlways
    add(picture)
    XCTAssertTrue(gaps.allSatisfy { abs($0 - 50) < 1 }, "The first page stands \(gaps) points under the bar at rest, not 50")
  }
}
