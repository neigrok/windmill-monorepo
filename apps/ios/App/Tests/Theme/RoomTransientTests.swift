import SwiftUI
import UIKit
import Testing
@testable import Windmill

@Suite @MainActor struct RoomTransientTests {
  func band(_ message: String) -> RoomTransient {
    RoomTransient(message: message, room: .gym, actionTitle: "Dismiss", actionSymbol: "xmark", action: {}, dismiss: {})
  }

  func bandHeight(_ message: String, limit: CGFloat, typeSize: DynamicTypeSize, offered: CGFloat = 2000) -> CGFloat {
    let host = UIHostingController(rootView: band(message).environment(\.bandLimit, limit).environment(\.dynamicTypeSize, typeSize))
    return host.sizeThatFits(in: CGSize(width: 375, height: offered)).height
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

  @Test func atTheUsualSizesABandKeepsItsHeightInAnyRoom() {
    let message = "The plan changed on another phone. Read it again before you save."
    let whole = bandHeight(message, limit: .infinity, typeSize: .xxxLarge)
    let heights = [100, 60, 20].map { bandHeight(message, limit: .infinity, typeSize: .xxxLarge, offered: $0) }
    #expect(heights == [whole, whole, whole])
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

  // What the page is told, in the order it is told, and with which of it the band's ask comes due.
  @Test func aBandAsksForTheFieldOnceTheListHasItsRoomWhicheverIsToldFirst() {
    enum Told { case band(CGFloat, keyboard: CGFloat), room(CGFloat) }
    let told: [String: [Told]] = [
      "the band first": [.room(300), .band(60, keyboard: 300), .room(300), .room(360), .room(360)],
      "the list's room first": [.room(300), .room(360), .band(60, keyboard: 300), .room(360)],
      "a keyboard that comes under it": [.band(60, keyboard: 0), .room(60), .band(60, keyboard: 300), .room(360)],
      "a band that grows as it stands": [.band(60, keyboard: 300), .room(360), .band(80, keyboard: 300), .room(380)],
      "a band that shrinks before the room": [.band(80, keyboard: 300), .band(60, keyboard: 300), .room(360)],
      "a band that goes before the room": [.room(300), .band(60, keyboard: 300), .band(0, keyboard: 300), .room(360)],
    ]

    let due = told.mapValues { told in
      var ask = BandAsk()
      return told.map {
        switch $0 {
        case .band(let height, let keyboard): ask.comesDue(band: BandAsk.Band(height: height, below: keyboard))
        case .room(let room): ask.comesDue(room: room)
        }
      }
    }

    #expect(due == [
      "the band first": [false, false, false, true, false],
      "the list's room first": [false, false, true, false],
      "a keyboard that comes under it": [false, true, false, false],
      "a band that grows as it stands": [false, true, false, true],
      "a band that shrinks before the room": [false, false, true],
      "a band that goes before the room": [false, false, false, false],
    ])
  }
}
