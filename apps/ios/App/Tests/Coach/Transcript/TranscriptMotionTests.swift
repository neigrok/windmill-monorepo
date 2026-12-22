import Foundation
import Testing
@testable import Windmill

@Suite struct TranscriptMotionTests {
  @Test func growthNeverPassesItsTargetAcrossRetargets() {
    var growth = RowGrowth(from: 0, to: 26)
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
      var growth = RowGrowth(from: 0, to: height)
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
    var glide = JumpGlide(curve: .fromRest)
    var offset: CGFloat = 0
    var end: CGFloat = 900
    var offsets = [offset]

    while !glide.isFinished {
      if offsets.count == 20 { end = 960 }
      offset += (end - offset) * glide.advance(by: 1 / 60)
      offsets.append(offset)
    }

    #expect(offset == 960)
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

  // A line landing in the last row, and the working line leaving, move the end by no more than a line's glide a frame.
  @Test func endNeverJumpsAsRowsComeAndGo() {
    var stack = RowStack(margin: 12)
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
    var stack = RowStack(margin: 10)
    stack.arrange(["question", "answer"], eased: false)
    stack.measured("question", height: 50, eased: false)
    stack.measured("answer", height: 300, eased: false)

    stack.outdate("answer")
    let outdated = stack
    stack.measured("answer", height: 900, eased: false)

    #expect(outdated.rows.map(\.isMeasured) == [true, false])
    #expect(outdated.places == [.init(y: 10, height: 50), .init(y: 60, height: 300)])
    #expect(stack.places == [.init(y: 10, height: 50), .init(y: 60, height: 900)])
  }
}
