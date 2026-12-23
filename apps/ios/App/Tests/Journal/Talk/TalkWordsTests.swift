import Foundation
import Testing
import DomainKit
import JournalDomain
import SyncCore
@testable import Windmill

// Every row of the design's three tables (docs/design/ios/journal-talk.md, When a take ends and When Talk cannot start),
// one test case a row, each asserting the whole answer: the words lit with nothing said, or the band's sentence, its one
// control and whether the words are lit under it. A refusal's lift is the one the driver publishes with it, from whether the
// room can open the store door.
@MainActor struct TalkAnswerTests {
  struct Row: CustomTestStringConvertible, Sendable {
    let name: String
    let refusal: TalkRefusal?
    let canBuyWindmillOne: Bool
    let ending: TalkAnswer.Ending?
    let endedWhy: TalkRefusal?
    let stop: CaptureStop?
    let addedWords: Bool
    let answer: TalkAnswer?

    init(_ name: String, refusal: TalkRefusal? = nil, canBuyWindmillOne: Bool = false, ending: TalkAnswer.Ending? = nil, endedWhy: TalkRefusal? = nil,
         stop: CaptureStop? = nil, addedWords: Bool = false, _ answer: TalkAnswer?) {
      self.name = name; self.refusal = refusal; self.canBuyWindmillOne = canBuyWindmillOne; self.ending = ending; self.endedWhy = endedWhy
      self.stop = stop; self.addedWords = addedWords; self.answer = answer
    }

    var testDescription: String { name }
  }

  // 1 October, noon UTC: the day an allowance returns on, on any phone's calendar from UTC−11 to UTC+11.
  nonisolated static let october: Instant = Instant(ms: 1_790_856_000_000)
  // That day as the app's locale writes it: *October 1* in the United States, *1 October* in Britain.
  nonisolated static let octoberDay = Date(timeIntervalSince1970: 1_790_856_000).formatted(Date.FormatStyle(locale: .app).day().month(.wide))

  nonisolated static let cannotStart: [Row] = [
    Row("1 signed out opens the sign-in door and says nothing", refusal: .signedOut, nil),
    Row("2 offline", refusal: .offline, .band("Talk needs a connection. Typing works offline.", .dismiss)),
    Row("3 this build is retired", refusal: .updateRequired, .band("Update Windmill to use Talk.", .update)),
    Row("4 no Windmill One where this phone cannot sell it (R-13)", refusal: .noWindmillOne, .band("Talk is part of Windmill One.", .dismiss)),
    Row("4 no Windmill One where the account may buy it opens the store door and says nothing", refusal: .noWindmillOne,
        canBuyWindmillOne: true, nil),
    Row("5 Windmill One with no funded period", refusal: .notFunded, .band("Talk returns when your Windmill One period is paid.", .dismiss)),
    Row("6 allowance used, with its day", refusal: .allowanceUsed(returnsAt: october), .band("Your AI allowance is used. Talk returns on \(octoberDay).", .dismiss)),
    Row("6 allowance used, with no day", refusal: .allowanceUsed(returnsAt: nil), .band("Your AI allowance is used.", .dismiss)),
    Row("7 the microphone refused", refusal: .microphone, .band("The microphone is off for Windmill.", .openSettings)),
    Row("8 another request running", refusal: .anotherRequest, .band("Another AI request is still running. Nothing was recorded.", .dismiss)),
    Row("9 busy", refusal: .busy, .band("Talk is busy. Try again in a moment.", .dismiss)),
    Row("10 Talk is off", refusal: .off, .band("Talk is not available now.", .dismiss)),
    Row("11 a defect", refusal: .defect, .band("Talk is not available now.", .dismiss)),
    Row("the page already full", ending: TalkAnswer.Ending(.pageFull, started: false), .band("Today’s page is full.", .dismiss)),
    Row("the last 15 seconds of the day", ending: TalkAnswer.Ending(.dayEnd, started: false), .band("Talk starts again after midnight.", .dismiss)),
  ]

  nonisolated static let takeEnds: [Row] = [
    Row("the person pressed Stop", ending: TalkAnswer.Ending(.person), addedWords: true, .added),
    Row("ten minutes", ending: TalkAnswer.Ending(.limit), addedWords: true, .band("Talk stops at ten minutes. Tap Talk to go on.", .dismiss, lit: true)),
    Row("15 seconds before midnight", ending: TalkAnswer.Ending(.dayEnd), addedWords: true, .band("Talk stops just before midnight.", .dismiss, lit: true)),
    Row("the app left the foreground", ending: TalkAnswer.Ending(.background), addedWords: true, .band("Talk stopped when you left Windmill.", .dismiss, lit: true)),
    Row("a call, an alarm or the assistant took the microphone", ending: TalkAnswer.Ending(.microphone), stop: .interrupted, addedWords: true,
        .band("Something else took the microphone, so Talk stopped.", .dismiss, lit: true)),
    Row("the microphone's device went", ending: TalkAnswer.Ending(.microphone), stop: .deviceGone, addedWords: true,
        .band("The microphone disconnected, so Talk stopped.", .dismiss, lit: true)),
    Row("capture failed", ending: TalkAnswer.Ending(.capture), stop: .failed(CaptureFailure(kind: .engine)), addedWords: true,
        .band("Talk lost the microphone and stopped.", .dismiss, lit: true)),
    Row("the service stopped listening, idle", ending: TalkAnswer.Ending(.service, code: "idle"), addedWords: true,
        .band("Talk heard no words for a while, so it stopped.", .dismiss, lit: true)),
    Row("the allowance ran out", ending: TalkAnswer.Ending(.service, code: "subject_exhausted"), endedWhy: .allowanceUsed(returnsAt: october),
        addedWords: true, .band("Your AI allowance is used. Talk returns on \(octoberDay).", .dismiss, lit: true)),
    Row("the period is not funded", ending: TalkAnswer.Ending(.service, code: "funding_required"), endedWhy: .notFunded, addedWords: true,
        .band("Talk returns when your Windmill One period is paid.", .dismiss, lit: true)),
    Row("paused, restarting or the provider unavailable", ending: TalkAnswer.Ending(.service, code: "paused"), endedWhy: .off, addedWords: true,
        .band("Talk is not available now.", .dismiss, lit: true)),
    Row("a defect", ending: TalkAnswer.Ending(.defect), addedWords: true, .band("Talk is not available now.", .dismiss, lit: true)),
    Row("busy, rate_limited or accounting_unavailable", ending: TalkAnswer.Ending(.service, code: "busy"), endedWhy: .busy, addedWords: true,
        .band("Talk is busy. Try again in a moment.", .dismiss, lit: true)),
    Row("a connection lost and not bridged, whatever its code", ending: TalkAnswer.Ending(.bridge, code: "concurrency_exhausted"),
        endedWhy: .anotherRequest, addedWords: true, .band("Talk lost the connection. The last words may be missing.", .dismiss, lit: true)),
    Row("a cut Talk has no sentence for", ending: TalkAnswer.Ending(.service, code: "went_away"), addedWords: true,
        .band("Talk stopped. Your words are on the page.", .dismiss, lit: true)),
    Row("the page is full", ending: TalkAnswer.Ending(.pageFull), addedWords: true, .band("Today’s page is full. The last words did not fit.", .dismiss, lit: true)),
    Row("a take the person ended before it wrote a word", ending: TalkAnswer.Ending(.person), nil),
    Row("Stop while connecting", ending: TalkAnswer.Ending(.person, started: false), nil),
    Row("Stop before a quick open's session, over an earlier take's words", ending: TalkAnswer.Ending(.person, started: false), addedWords: true, nil),
    Row("a quick open the app left before its session, over an earlier take's words", ending: TalkAnswer.Ending(.background, started: false),
        addedWords: true, .band("Talk stopped when you left Windmill.", .dismiss)),
    Row("a take that ended by itself and wrote nothing", ending: TalkAnswer.Ending(.service, code: "idle"),
        .band("Talk heard no words for a while, so it stopped.", .dismiss)),
    Row("a take the door refused, told by the refusal it published", refusal: .busy,
        ending: TalkAnswer.Ending(.refused, code: "busy", started: false), endedWhy: .busy, .band("Talk is busy. Try again in a moment.", .dismiss)),
    Row("a refusal at the press over an earlier take's words", refusal: .offline, ending: TalkAnswer.Ending(.person),
        addedWords: true, .band("Talk needs a connection. Typing works offline.", .dismiss)),
  ]

  @Test(arguments: cannotStart) func whenTalkCannotStart(_ row: Row) { expect(row) }

  @Test(arguments: takeEnds) func whenATakeEnds(_ row: Row) { expect(row) }

  @Test func noTakeAndNoRefusalSaysNothing() {
    #expect(TalkAnswer(refusal: nil, lift: nil, ending: nil, endedWhy: nil, stop: nil, addedWords: false) == nil)
  }

  // What VoiceOver hears as an answer stands: that the take's words are in where they are only lit, else the band's sentence.
  @Test func anAnswerIsSpokenWhole() {
    let answers: [TalkAnswer] = [.added, .band("Talk stops at ten minutes. Tap Talk to go on.", .dismiss, lit: true)]
    #expect(answers.map(\.spoken) == ["Added to today", "Talk stops at ten minutes. Tap Talk to go on."])
  }

  func expect(_ row: Row) {
    let lift = TalkLift(row.refusal, canBuyWindmillOne: row.canBuyWindmillOne)
    let answer = TalkAnswer(refusal: row.refusal, lift: lift, ending: row.ending, endedWhy: row.endedWhy, stop: row.stop,
                            addedWords: row.addedWords)
    #expect(answer == row.answer)
  }
}

extension TalkAnswer {
  static func band(_ sentence: String, _ control: TalkBand.Control, lit: Bool = false) -> TalkAnswer { .says(TalkBand(sentence, control), lit: lit) }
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
