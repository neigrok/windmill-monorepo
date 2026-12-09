import Foundation
import Testing
import UIKit
@testable import Windmill

@Suite @MainActor struct WhereToStartTests {
  // On an iPhone 17 the windows stand whole, 520 pt with the tag in the row and 503 pt without, under a one-line and a two-line line and over the kept-work note; the largest phone draws them wider and whole.
  @Test func theWindowsStandWholeWhereTheScreenLeavesTheirPicturesRoom() {
    typealias Windows = WhereToStart.Windows
    let whole: [AppModel.Room: CGFloat] = [.roadmap: 0, .journal: 0, .gym: 0]
    #expect(Windows(width: 402, height: 778, head: 71, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 122, height: 520), picture: CGSize(width: 116, height: 452), plate: 59, wordScale: 1,
                       topCuts: whole, above: 45.5, below: 45.5))
    #expect(Windows(width: 402, height: 778, head: 93, name: 20, tag: nil, plateWords: 67, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 122, height: 503), picture: CGSize(width: 116, height: 452), plate: 42, wordScale: 1,
                       topCuts: whole, above: 43, below: 43))
    #expect(Windows(width: 402, height: 778, head: 71, name: 20, tag: 16, plateWords: 67, foot: 100, accessible: false)
            == Windows(window: CGSize(width: 122, height: 520), picture: CGSize(width: 116, height: 452), plate: 59, wordScale: 1,
                       topCuts: whole, above: 21.5, below: 21.5))
    #expect(Windows(width: 440, height: 860, head: 71, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 404.0 / 3, height: 569), picture: CGSize(width: 404.0 / 3 - 6, height: 501), plate: 59,
                       wordScale: 1, topCuts: whole, above: 62, below: 62))
  }

  // Where the words leave less, the picture box gives up height down to three fifths of the picture, and of what it cuts the Roadmap picture loses 70 % at its top, the Journal's 45 % and the Gym's half: on the smallest phone, and there at the largest ordinary text size.
  @Test func theWindowsGiveUpPictureHeightToTheWordsAndEachPictureKeepsItsFigure() {
    typealias Windows = WhereToStart.Windows
    #expect(Windows(width: 375, height: 647, head: 93, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 113, height: 422), picture: CGSize(width: 107, height: 354), plate: 59, wordScale: 1,
                       topCuts: [.roadmap: 44, .journal: 28, .gym: 32], above: 16, below: 20))
    #expect(Windows(width: 375, height: 647, head: 140.5, name: 28, tag: 22, plateWords: 100, foot: 60, accessible: false)
            == Windows(window: CGSize(width: 113, height: 366), picture: CGSize(width: 107, height: 286), plate: 71, wordScale: 0.95,
                       topCuts: [.roadmap: 92, .journal: 59, .gym: 66], above: 16.5, below: 20))
    #expect(Windows(width: 375, height: 544, head: 93, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 113, height: 319), picture: CGSize(width: 107, height: 251), plate: 59, wordScale: 1,
                       topCuts: [.roadmap: 116, .journal: 75, .gym: 83], above: 16, below: 20))
  }

  // Every plate's words take one scale, the one that stands the widest in a plate's 95 pt, down to four fifths, and the plate closes on them; past it, at the accessibility sizes and where a picture would keep under three fifths of its height, rows take the windows' place.
  @Test func thePlatesWordsShrinkTogetherAndRowsTakeTheWindowsPlaceWhereTheyCannotStand() {
    typealias Windows = WhereToStart.Windows
    #expect(Windows(width: 375, height: 647, head: 93, name: 20, tag: 16, plateWords: 118.75, foot: 52, accessible: false)
            == Windows(window: CGSize(width: 113, height: 422), picture: CGSize(width: 107, height: 361), plate: 52, wordScale: 0.8,
                       topCuts: [.roadmap: 39, .journal: 25, .gym: 28], above: 16, below: 20))
    #expect(Windows(width: 375, height: 647, head: 93, name: 20, tag: 16, plateWords: 119, foot: 52, accessible: false) == nil)
    #expect(Windows(width: 402, height: 778, head: 71, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: true) == nil)
    #expect(Windows(width: 375, height: 543, head: 93, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false) == nil)
    #expect(Windows(width: 0, height: 0, head: 0, name: 20, tag: nil, plateWords: 0, foot: 0, accessible: false) == nil)
  }

  // The windows stand in the rooms' order, 12 pt from the screen's sides and 6 pt apart, each as wide as the others.
  @Test func theWindowsStandTwelveFromTheSidesAndSixApart() throws {
    typealias Windows = WhereToStart.Windows
    let seventeen = try #require(Windows(width: 402, height: 778, head: 71, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false))
    #expect(seventeen.lefts == [.roadmap: 12, .journal: 140, .gym: 268] && seventeen.window.width == 122)
    let small = try #require(Windows(width: 375, height: 647, head: 93, name: 20, tag: 16, plateWords: 67, foot: 52, accessible: false))
    #expect(small.lefts == [.roadmap: 12, .journal: 131, .gym: 250] && small.window.width == 113)
  }

  // The rows' words take one scale: their own size where the widest stands in the room beside the picture, 223 pt of a 375 pt screen and 250 pt of a 402 pt one, else the share of it that stands the widest there whole.
  @Test func theRowsWordsShrinkTogetherUntilTheWidestStandsWhole() {
    typealias Rows = WhereToStart.Rows
    #expect(Rows(width: 375, words: 120) == Rows(width: 375, words: 223) && Rows(width: 375, words: 223).wordScale == 1)
    #expect(Rows(width: 375, words: 446).wordScale == 0.5)
    #expect(Rows(width: 402, words: 250).wordScale == 1 && Rows(width: 402, words: 312.5).wordScale == 0.8)
    #expect(Rows(width: 0, words: 100).wordScale == 1)
  }

  // A name without an imageset draws an empty window and reports nothing, so each room's 390 × 1521 picture is asked of the app's catalog.
  @Test func theAppCarriesEveryRoomsWindowPicture() {
    #expect(WhereToStart.Windows.rooms.map { UIImage(named: WhereToStart.Windows.picture($0))?.size }
            == [CGSize(width: 390, height: 1521), CGSize(width: 390, height: 1521), CGSize(width: 390, height: 1521)])
  }
}
