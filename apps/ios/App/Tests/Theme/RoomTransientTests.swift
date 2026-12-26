import SwiftUI
import UIKit
import Testing
@testable import Windmill

@Suite @MainActor struct RoomTransientTests {
  func band(_ message: String) -> RoomTransient {
    RoomTransient(message: message, room: .gym, actionTitle: "Dismiss", actionSymbol: "xmark", action: {}, dismiss: {})
  }

  func bandHeight(_ message: String, limit: CGFloat, typeSize: DynamicTypeSize) -> CGFloat {
    let host = UIHostingController(rootView: band(message).environment(\.bandLimit, limit).environment(\.dynamicTypeSize, typeSize))
    return host.sizeThatFits(in: CGSize(width: 375, height: 2000)).height
  }

  // The screen as it stands after a moment on a phone 375 points wide.
  func stood<Answer>(_ screen: some View, height: CGFloat, answer: (UIView) throws -> Answer) async throws -> Answer {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = CGRect(x: 0, y: 0, width: 375, height: height)
    window.rootViewController = UIHostingController(rootView: screen.ignoresSafeArea())
    defer { window.isHidden = true; window.rootViewController = nil }
    window.isHidden = false
    try await Task.sleep(for: .milliseconds(500))
    return try answer(window)
  }

  func scrollView(in view: UIView) -> UIScrollView? {
    view as? UIScrollView ?? view.subviews.lazy.compactMap { scrollView(in: $0) }.first
  }

  // What the band takes at the foot of a page 600 points high.
  func footHeight(_ message: String, typeSize: DynamicTypeSize) async throws -> CGFloat {
    var height: CGFloat = 0
    let page = Color.clear.reachBand {
      band(message).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
    }.environment(\.dynamicTypeSize, typeSize)
    return try await stood(page, height: 600) { _ in height }
  }

  // How much of the sentence is in sight in a band held to `limit`.
  func reading(_ message: String, limit: CGFloat) async throws -> RoomTransient.Reading {
    let screen = band(message).environment(\.bandLimit, limit).environment(\.dynamicTypeSize, .accessibility5)
    return try await stood(screen, height: 1200) { window in
      let sentence = try #require(scrollView(in: window))
      return RoomTransient.Reading(ScrollGeometry(contentOffset: sentence.contentOffset, contentSize: sentence.contentSize,
                                                  contentInsets: EdgeInsets(), containerSize: sentence.bounds.size))
    }
  }

  @Test func atAccessibilitySizesABandStandsWholeUpToItsLimitAndTakesNoMoreThanTheLimit() {
    let message = "The plan changed on another phone. Read it again before you save."
    let whole = bandHeight(message, limit: .infinity, typeSize: .accessibility5)
    let heights = [whole + 100, whole, whole - 1, 200].map { bandHeight(message, limit: $0, typeSize: .accessibility5) }
    #expect(heights == [whole, whole, whole - 1, 200])

    let usual = bandHeight(message, limit: .infinity, typeSize: .xxxLarge)
    #expect(bandHeight(message, limit: 20, typeSize: .xxxLarge) == usual)
  }

  @Test func inAColumnABandTakesWhatItsNeighbourLeaves() async throws {
    var heights: [CGFloat] = []
    for message in [nil, "The plan changed on another phone. Read it again before you save, or keep the plan this phone holds."] {
      var height: CGFloat = 0
      let column = VStack(spacing: 0) {
        if let message { band(message) }
        Color.clear.frame(minHeight: 40, maxHeight: 300)
          .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
      }.environment(\.dynamicTypeSize, .accessibility5)
      heights.append(try await stood(column, height: 400) { _ in height })
    }
    #expect(heights == [300, 300])
  }

  @Test func aSentenceThatFitsToThePointNeitherScrollsNorFades() async throws {
    let message = "The plan changed on another phone. Read it again before you save."
    let whole = bandHeight(message, limit: .infinity, typeSize: .accessibility5)
    var cut = RoomTransient.Reading()
    cut.scrolls = true
    cut.follows = true

    #expect(try await reading(message, limit: whole) == RoomTransient.Reading())
    #expect(try await reading(message, limit: whole - 10) == cut)
  }

  @Test func atAccessibilitySizesABandTakesTwoThirdsOfThePagesHeightAtMost() async throws {
    let long = Array(repeating: "The plan changed on another phone.", count: 8).joined(separator: " ")
    let short = "Saved."
    #expect(try await footHeight(long, typeSize: .accessibility5) == 400)
    #expect(try await footHeight(short, typeSize: .accessibility5) == bandHeight(short, limit: .infinity, typeSize: .accessibility5))
    #expect(try await footHeight(long, typeSize: .xxxLarge) == bandHeight(long, limit: .infinity, typeSize: .xxxLarge))
  }
}
