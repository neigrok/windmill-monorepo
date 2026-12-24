import Foundation
import Testing
@testable import Windmill

@Suite struct TranscriptMotionTests {
  @Test func growthNeverPassesItsTargetAcrossRetargets() {
    var growth = RowGrowth(from: 0, to: 26, scale: 3)
    var heights = [growth.height]

    for frame in 1...120 {
      if frame == 5 { growth.retarget(52) }
      if frame == 12 { growth.retarget(78) }
      growth.advance(by: 1 / 120)
      heights.append(growth.height)
    }

    #expect(zip(heights, heights.dropFirst()).allSatisfy { $0 <= $1 + 0.001 })
    #expect(heights.max() == 78)
    #expect(growth.isFinished)
  }

  @Test func growthTakesBetweenItsShortestAndLongestTime() {
    let frames = [4.0, 26, 200].map { height in
      var growth = RowGrowth(from: 0, to: height, scale: 3)
      var count = 0
      while !growth.isFinished {
        growth.advance(by: 1 / 100)
        count += 1
      }
      return count
    }

    #expect(frames[0] == 22)
    #expect((22...55).contains(frames[1]))
    #expect(frames[2] == 48 || frames[2] <= 55)
  }

  @Test func jumpLandsOnAnEndThatMovedOnTheWay() {
    var glide = JumpGlide(curve: .fromRest, from: 0)
    var end: CGFloat = 900
    var offsets = [glide.position]

    while !glide.isFinished {
      if offsets.count == 20 { end = 960 }
      glide.advance(by: 1 / 60, toward: end)
      offsets.append(glide.position)
    }

    #expect(offsets.last == 960)
    #expect(zip(offsets, offsets.dropFirst()).allSatisfy { $0 <= $1 })
  }

  // The place a question flies to moves while it is on its way: its row opens and the answer's first line comes.
  @Test func sentQuestionSlowsIntoItsPlaceAndNeverPassesIt() {
    var flight = SendFlight(row: "question", from: 700)
    var positions = [flight.position(toward: 400)]

    while !flight.isFinished {
      flight.advance(by: 1 / 60)
      positions.append(flight.position(toward: 400))
    }

    #expect(positions.first == 700)
    #expect(positions.last == 400)
    #expect(zip(positions, positions.dropFirst()).allSatisfy { $0 >= $1 && $0 - $1 < 30 })
    #expect(flight.opacity == 1)
  }

  @Test func shortDragKeepsFollowingWhileALongOneBrowses() {
    var place = ReaderPlace()

    place.beganDrag(at: 1_000)
    place.dragged(to: 1_000, end: 1_200)
    place.settled(at: 1_000, end: 1_200)
    #expect(place == ReaderPlace())

    place.beganDrag(at: 1_200)
    place.dragged(to: 1_070, end: 1_200)
    #expect(place.mode == .browsing)
    #expect(place.showsJump)

    place.settled(at: 1_070, end: 1_300)
    #expect(place.mode == .browsing)

    place.beganDrag(at: 1_070)
    place.dragged(to: 1_290, end: 1_300)
    place.settled(at: 1_290, end: 1_300)
    #expect(place == ReaderPlace())
  }

  // Scrolled back from far up, the coast ends short of an end that a new paragraph has just put farther off.
  @Test func readerWhoReachesTheEndFollowsThoughMoreTextComesBeforeTheListRests() {
    var place = ReaderPlace()
    place.beganDrag(at: 1_000)
    place.dragged(to: 600, end: 1_000)
    place.settled(at: 600, end: 1_000)
    #expect(place.mode == .browsing)

    place.beganDrag(at: 600)
    place.dragged(to: 1_000, end: 1_000)
    #expect(place.mode == .following)
    #expect(!place.showsJump)

    place.dragged(to: 1_000, end: 1_200)
    place.settled(at: 1_000, end: 1_200)
    #expect(place == ReaderPlace())
  }

  @Test func coastBackLandsOnTheEndFromAsFarAsLeavingTakes() {
    var returning = ReaderPlace()
    returning.left()
    returning.beganDrag(at: 500)
    returning.dragged(to: 700, end: 1_000)
    let short = returning.released(toward: 870, end: 1_000)
    let near = returning.released(toward: 890, end: 1_000)
    returning.settled(at: 1_000, end: 1_060)

    #expect([short, near] == [870, 1_000])
    #expect(returning == ReaderPlace())
  }

  // Reading up a little by the end is left alone past the return distance, and a nudge is taken back.
  @Test func releaseHeadingUpStaysUnlessItWasANudge() {
    let rests = [970.0, 940].map { offset in
      var place = ReaderPlace()
      place.beganDrag(at: 1_000)
      place.dragged(to: offset, end: 1_000)
      return place.released(toward: offset, end: 1_000)
    }

    #expect(rests == [1_000, 940])
  }

  // The keyboard leaves as a drag begins: the list rides down with it, which is not the reader leaving the end.
  @Test func readerCarriedByTheKeyboardHasNotLeftTheEnd() {
    var place = ReaderPlace()
    place.beganDrag(at: 1_000)
    place.carried(by: -300)
    place.dragged(to: 690, end: 700)
    #expect(place.mode == .following)
  }

  @Test func heldRoomDrainsSmoothlyAndGoesWhereTheReaderNoLongerStands() {
    var room = HeldRoom()
    room.footFell(by: 300, standing: 300)
    var rides: [CGFloat] = []
    while room.height > 0 { rides.append(room.advance(by: 1 / 60, standing: room.height)) }

    #expect(abs(rides.reduce(0, +) - 300) < 0.001)
    #expect(rides.allSatisfy { $0 >= 0 && $0 < 34 })
    #expect((20...40).contains(rides.count))

    room.footFell(by: 300, standing: 300)
    let ride = room.advance(by: 1 / 60, standing: 0)
    #expect(ride == 0)
    #expect(room == HeldRoom())
  }

  // The list moves by whole pixels, so a height between two would shake every row under it.
  @Test func rowsOnTheMoveStandOnWholePixels() {
    var stack = RowStack(margin: 12, scale: 3)
    stack.arrange(["answer", "working"], eased: true)
    stack.measured("answer", height: 61, eased: true)
    stack.measured("working", height: 44, eased: true)

    var places: [CGFloat] = []
    for _ in 1...30 {
      stack.advance(by: 1 / 120)
      places += stack.rows.map { $0.y * 3 }
    }

    #expect(places.allSatisfy { abs($0 - $0.rounded()) < 0.001 })
  }

  // A line landing in the last row, and the working line leaving, move the end by no more than a line's glide a frame.
  @Test func endNeverJumpsAsRowsComeAndGo() {
    var stack = RowStack(margin: 12, scale: 3)
    stack.arrange(["question"], eased: false)
    stack.measured("question", height: 40, eased: false)
    var heights = [stack.height]

    stack.arrange(["question", "answer", "working"], eased: true)
    stack.measured("answer", height: 26, eased: true)
    stack.measured("working", height: 44, eased: true)
    for frame in 1...240 {
      if frame == 40 { stack.measured("answer", height: 52, eased: true) }
      if frame == 90 { stack.arrange(["question", "answer"], eased: true) }
      stack.advance(by: 1 / 60)
      heights.append(stack.height)
    }

    #expect(zip(heights, heights.dropFirst()).allSatisfy { abs($0 - $1) <= 18 })
    #expect(heights.first == 64)
    #expect(heights.last == 116)
    #expect(!stack.isMoving)
  }

  // An answer that grows out of sight, and every row at a new text size, stands at its last height until it is measured.
  @Test func aRowOutdatedKeepsItsHeightUntilItIsMeasuredAgain() {
    var stack = RowStack(margin: 10, scale: 3)
    stack.arrange(["question", "answer"], eased: false)
    stack.measured("question", height: 50, eased: false)
    stack.measured("answer", height: 300, eased: false)

    stack.outdate("answer")
    let outdated = stack
    stack.measured("answer", height: 900, eased: false)

    #expect(outdated.rows.map(\.isMeasured) == [true, false])
    #expect(outdated.rows.map { [$0.y, $0.height] } == [[10, 50], [60, 300]])
    #expect(stack.rows.map { [$0.y, $0.height] } == [[10, 50], [60, 900]])
  }

  @Test func theRowsOfAStretchAreFoundWhereverTheRowsMove() {
    var stack = RowStack(margin: 10, scale: 3)
    let ids = (0..<40).map { "row-\($0)" }
    var stacks: [RowStack] = []

    stack.arrange(Array(ids.dropLast(2)), eased: false)
    for (index, id) in ids.dropLast(2).enumerated() { stack.measured(id, height: CGFloat(20 + index % 7 * 30), eased: false) }
    stacks.append(stack)
    stack.arrange(ids, eased: true)
    stack.measured("row-5", height: 400, eased: true)
    stacks.append(stack)
    stack.advance(by: 0.1)
    stacks.append(stack)
    stack.outdate("row-5")
    stacks.append(stack)
    stack.land()
    stacks.append(stack)

    for stack in stacks {
      let begins = stack.rows.indices.map { stack.rows[..<$0].reduce(10) { $0 + $1.height } }
      #expect(stack.rows.map(\.y) == begins)

      for top in stride(from: -100, through: stack.height + 100, by: 35) {
        let seen = stack.rows.indices.filter { stack.rows[$0].end > top && stack.rows[$0].y < top + 300 }
        #expect(Array(stack.rows(from: top, to: top + 300)) == seen)
      }
    }
    #expect(RowStack(margin: 10, scale: 3).rows(from: 0, to: 300).isEmpty)
  }

  @Test func aLongRowIsSizedOnceItIsSeenOrItsEndIsNear() {
    var stack = RowStack(margin: 10, scale: 3)
    stack.arrange(["card", "question", "answer", "footer"], eased: false)
    for (id, height) in [("card", 900), ("question", 60), ("answer", 6_000), ("footer", 40)] as [(String, CGFloat)] {
      stack.measured(id, height: height, eased: false)
    }

    let reached = [0, 100, 200, 1_800, 5_500, 6_300].map { (top: CGFloat) in
      "\(Int(top)): " + stack.rows[stack.rowsInReach(from: top, to: top + 800)].map(\.id).joined(separator: " ")
    }

    #expect(reached == [
      "0: card question",
      "100: card question",
      "200: card question answer",
      "1800: answer",
      "5500: answer footer",
      "6300: answer footer",
    ])
  }
}
