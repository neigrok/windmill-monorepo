import Foundation
import Testing
import DomainKit
import JournalDomain
import SyncCore
@testable import Windmill

// Every row of the design's three tables (docs/design/ios/journal-talk.md, When a take ends and When Talk cannot start),
// one test case a row, each asserting the whole band: its sentence and its one control, Undo among them. A refusal's lift
// is the one the driver publishes with it, from whether the room can open the store door.
@MainActor struct TalkBandTests {
  struct Row: CustomTestStringConvertible, Sendable {
    let name: String
    let refusal: TalkRefusal?
    let canBuyWindmillOne: Bool
    let ending: TalkBand.Ending?
    let endedWhy: TalkRefusal?
    let stop: CaptureStop?
    let offersUndo: Bool
    let undone: Bool?
    let band: (sentence: String, control: TalkBand.Control)?

    init(_ name: String, refusal: TalkRefusal? = nil, canBuyWindmillOne: Bool = false, ending: TalkBand.Ending? = nil, endedWhy: TalkRefusal? = nil,
         stop: CaptureStop? = nil, offersUndo: Bool = false, undone: Bool? = nil, _ band: (String, TalkBand.Control)?) {
      self.name = name; self.refusal = refusal; self.canBuyWindmillOne = canBuyWindmillOne; self.ending = ending; self.endedWhy = endedWhy
      self.stop = stop; self.offersUndo = offersUndo; self.undone = undone; self.band = band
    }

    var testDescription: String { name }
  }

  // 1 October, noon UTC: the day an allowance returns on, on any phone's calendar from UTC−11 to UTC+11.
  nonisolated static let october: Instant = Instant(ms: 1_790_856_000_000)
  // That day as the app's locale writes it: *October 1* in the United States, *1 October* in Britain.
  nonisolated static let octoberDay = Date(timeIntervalSince1970: 1_790_856_000).formatted(Date.FormatStyle(locale: .app).day().month(.wide))

  nonisolated static let cannotStart: [Row] = [
    Row("1 signed out opens the sign-in door and says nothing", refusal: .signedOut, nil),
    Row("2 offline", refusal: .offline, ("Talk needs a connection. Typing works offline.", .dismiss)),
    Row("3 this build is retired", refusal: .updateRequired, ("Update Windmill to use Talk.", .update)),
    Row("4 no Windmill One where this phone cannot sell it (R-13)", refusal: .noWindmillOne, ("Talk is part of Windmill One.", .dismiss)),
    Row("4 no Windmill One where the account may buy it opens the store door and says nothing", refusal: .noWindmillOne,
        canBuyWindmillOne: true, nil),
    Row("5 Windmill One with no funded period", refusal: .notFunded, ("Talk returns when your Windmill One period is paid.", .dismiss)),
    Row("6 allowance used, with its day", refusal: .allowanceUsed(returnsAt: october), ("Your AI allowance is used. Talk returns on \(octoberDay).", .dismiss)),
    Row("6 allowance used, with no day", refusal: .allowanceUsed(returnsAt: nil), ("Your AI allowance is used.", .dismiss)),
    Row("7 the microphone refused", refusal: .microphone, ("The microphone is off for Windmill.", .openSettings)),
    Row("8 another request running", refusal: .anotherRequest, ("Another AI request is still running. Nothing was recorded.", .dismiss)),
    Row("9 busy", refusal: .busy, ("Talk is busy. Try again in a moment.", .dismiss)),
    Row("10 Talk is off", refusal: .off, ("Talk is not available now.", .dismiss)),
    Row("11 a defect", refusal: .defect, ("Talk is not available now.", .dismiss)),
    Row("the page already full", ending: TalkBand.Ending(.pageFull, started: false), ("Today’s page is full.", .dismiss)),
    Row("the last 15 seconds of the day", ending: TalkBand.Ending(.dayEnd, started: false), ("Talk starts again after midnight.", .dismiss)),
  ]

  nonisolated static let takeEnds: [Row] = [
    Row("the person pressed Stop", ending: TalkBand.Ending(.person), offersUndo: true, ("Added to today", .undo)),
    Row("ten minutes", ending: TalkBand.Ending(.limit), offersUndo: true, ("Talk stops at ten minutes. Tap Talk to go on.", .undo)),
    Row("15 seconds before midnight", ending: TalkBand.Ending(.dayEnd), offersUndo: true, ("Talk stops just before midnight.", .undo)),
    Row("the app left the foreground", ending: TalkBand.Ending(.background), offersUndo: true, ("Talk stopped when you left Windmill.", .undo)),
    Row("a call, an alarm or the assistant took the microphone", ending: TalkBand.Ending(.microphone), stop: .interrupted, offersUndo: true,
        ("Something else took the microphone, so Talk stopped.", .undo)),
    Row("the microphone's device went", ending: TalkBand.Ending(.microphone), stop: .deviceGone, offersUndo: true,
        ("The microphone disconnected, so Talk stopped.", .undo)),
    Row("capture failed", ending: TalkBand.Ending(.capture), stop: .failed(CaptureFailure(kind: .engine)), offersUndo: true,
        ("Talk lost the microphone and stopped.", .undo)),
    Row("the service stopped listening, idle", ending: TalkBand.Ending(.service, code: "idle"), offersUndo: true,
        ("Talk heard no words for a while, so it stopped.", .undo)),
    Row("the allowance ran out", ending: TalkBand.Ending(.service, code: "subject_exhausted"), endedWhy: .allowanceUsed(returnsAt: october),
        offersUndo: true, ("Your AI allowance is used. Talk returns on \(octoberDay).", .undo)),
    Row("the period is not funded", ending: TalkBand.Ending(.service, code: "funding_required"), endedWhy: .notFunded, offersUndo: true,
        ("Talk returns when your Windmill One period is paid.", .undo)),
    Row("paused, restarting or the provider unavailable", ending: TalkBand.Ending(.service, code: "paused"), endedWhy: .off, offersUndo: true,
        ("Talk is not available now.", .undo)),
    Row("a defect", ending: TalkBand.Ending(.defect), offersUndo: true, ("Talk is not available now.", .undo)),
    Row("busy, rate_limited or accounting_unavailable", ending: TalkBand.Ending(.service, code: "busy"), endedWhy: .busy, offersUndo: true,
        ("Talk is busy. Try again in a moment.", .undo)),
    Row("a connection lost and not bridged, whatever its code", ending: TalkBand.Ending(.bridge, code: "concurrency_exhausted"),
        endedWhy: .anotherRequest, offersUndo: true, ("Talk lost the connection. The last words may be missing.", .undo)),
    Row("a cut Talk has no sentence for", ending: TalkBand.Ending(.service, code: "went_away"), offersUndo: true,
        ("Talk stopped. Your words are on the page.", .undo)),
    Row("the page is full", ending: TalkBand.Ending(.pageFull), offersUndo: true, ("Today’s page is full. The last words did not fit.", .undo)),
    Row("a take the person ended before it wrote a word", ending: TalkBand.Ending(.person), nil),
    Row("Stop while connecting", ending: TalkBand.Ending(.person, started: false), nil),
    Row("Stop before a quick open's session, over an earlier take's Undo", ending: TalkBand.Ending(.person, started: false), offersUndo: true, nil),
    Row("a quick open the app left before its session, over an earlier take's Undo", ending: TalkBand.Ending(.background, started: false),
        offersUndo: true, ("Talk stopped when you left Windmill.", .dismiss)),
    Row("a take that ended by itself and wrote nothing", ending: TalkBand.Ending(.service, code: "idle"),
        ("Talk heard no words for a while, so it stopped.", .dismiss)),
    Row("a take the door refused, told by the refusal it published", refusal: .busy,
        ending: TalkBand.Ending(.refused, code: "busy", started: false), endedWhy: .busy, ("Talk is busy. Try again in a moment.", .dismiss)),
    Row("a refusal at the press over an earlier take that still offers Undo", refusal: .offline, ending: TalkBand.Ending(.person),
        offersUndo: true, ("Talk needs a connection. Typing works offline.", .dismiss)),
    Row("03.34P an Undo a change made elsewhere refused", ending: TalkBand.Ending(.person), undone: false,
        ("Couldn’t undo. The page changed.", .dismiss)),
    Row("an Undo the store did not take, offered again", ending: TalkBand.Ending(.limit), offersUndo: true, undone: false,
        ("Talk stops at ten minutes. Tap Talk to go on.", .undo)),
    Row("an Undo that wrote takes the band with it", ending: TalkBand.Ending(.limit), undone: true, nil),
  ]

  @Test(arguments: cannotStart) func whenTalkCannotStart(_ row: Row) { expect(row) }

  @Test(arguments: takeEnds) func whenATakeEnds(_ row: Row) { expect(row) }

  @Test func noTakeAndNoRefusalSaysNothing() {
    #expect(TalkBand(refusal: nil, lift: nil, ending: nil, endedWhy: nil, stop: nil, offersUndo: false) == nil)
  }

  func expect(_ row: Row) {
    let lift = TalkLift(row.refusal, canBuyWindmillOne: row.canBuyWindmillOne)
    let band = TalkBand(refusal: row.refusal, lift: lift, ending: row.ending, endedWhy: row.endedWhy, stop: row.stop, offersUndo: row.offersUndo,
                        undone: row.undone)
    #expect(band == row.band.map { TalkBand($0.sentence, $0.control) })
  }
}

// The take's time in the capsule: elapsed since the press, and from the last minute's first instant the time left, each
// second as the capsule and VoiceOver say it.
@MainActor struct TakeTimeTests {
  static let pressedAt: Int64 = 1_790_856_000_000
  static let mustEndBy = pressedAt + 600_000

  @Test func beforeTheLastMinuteItIsTheTimeSinceThePress() {
    let shown = [0, 999, 1_000, 42_000, 187_500, 539_999].map { TakeTime(now: Self.pressedAt + Int64($0), since: Self.pressedAt, mustEndBy: Self.mustEndBy) }
    #expect(shown.map(\.shown) == ["0:00", "0:00", "0:01", "0:42", "3:07", "8:59"])
    #expect(shown.map(\.spoken) == ["0 seconds", "0 seconds", "1 second", "42 seconds", "3 minutes, 7 seconds", "8 minutes, 59 seconds"])
    #expect(shown.allSatisfy { !$0.left })
  }

  @Test(arguments: 0...60) func eachSecondOfTheLastMinuteIsTheTimeLeft(_ left: Int) {
    let time = TakeTime(now: Self.mustEndBy - Int64(left) * 1_000, since: Self.pressedAt, mustEndBy: Self.mustEndBy)
    let clock = left == 60 ? "1:00" : "0:" + (left < 10 ? "0" : "") + String(left)
    let spoken = left == 60 ? "1 minute" : left == 1 ? "1 second" : String(left) + " seconds"
    #expect(time.seconds == left && time.left)
    #expect(time.shown == clock + " left")
    #expect(time.spoken == spoken + " left")
  }

  @Test func aSecondPartlyGoneStillShowsItsWholeSecond() {
    let time = TakeTime(now: Self.mustEndBy - 41_200, since: Self.pressedAt, mustEndBy: Self.mustEndBy)
    #expect(time.shown == "0:42 left")
  }

  // At every tenth of a second of takes of each length, the time never goes below zero, counts up until the last minute,
  // then down, and never up again (a reviewer's).
  @Test(arguments: [45_000, 60_000, 75_000, 600_000] as [Int64]) func theTimeNeverGoesBackOrBelowZero(_ length: Int64) {
    let mustEndBy = Self.pressedAt + length
    var last: TakeTime?
    var problems: [String] = []
    for tenth in stride(from: Int64(-5), through: (length + 20_000) / 100, by: 1) {
      let time = TakeTime(now: Self.pressedAt + tenth * 100, since: Self.pressedAt, mustEndBy: mustEndBy)
      if time.seconds < 0 { problems.append("negative at \(tenth)") }
      if let last {
        if last.left && !time.left { problems.append("left turned back to elapsed at \(tenth)") }
        if last.left == time.left && (time.left ? time.seconds > last.seconds : time.seconds < last.seconds) { problems.append("went back at \(tenth)") }
      }
      last = time
    }
    #expect(problems.isEmpty, "\(problems.prefix(5))")
  }

  // The limit or the day's end has fired and the take is still ending: what is left stays at zero and never counts up.
  @Test func pastTheInstantATakeMustEndByTheTimeLeftStaysAtZero() {
    let shown = [1, 999, 1_000, 15_000, 600_000].map { TakeTime(now: Self.mustEndBy + Int64($0), since: Self.pressedAt, mustEndBy: Self.mustEndBy) }
    #expect(shown.map(\.shown) == Array(repeating: "0:00 left", count: 5))
    #expect(shown.map(\.spoken) == Array(repeating: "0 seconds left", count: 5))
  }

  @Test func aTakeThatMustEndWithinAMinuteOfItsPressCountsDownFromThePress() {
    let time = TakeTime(now: Self.pressedAt, since: Self.pressedAt, mustEndBy: Self.pressedAt + 45_000)
    #expect(time.seconds == 45 && time.left)
  }
}
