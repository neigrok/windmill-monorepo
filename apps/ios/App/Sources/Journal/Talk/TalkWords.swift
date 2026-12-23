import Foundation
import DomainKit
import JournalDomain
import SyncCore

// What the room answers Talk with (docs/design/ios/journal-talk.md, When a take ends and When Talk cannot start), read from
// what the driver published: words the person's own Stop added, which the bar's Undo stands for with nothing said, or a
// band that says a sentence. A refusal is what the last press met and wins over an earlier take's end; one that opens a
// door at the lift, the sign-in door, the ask to turn Talk on or the store door, has no answer. An Undo that wrote takes
// the answer with it; one that wrote nothing and is no longer offered met a page changed elsewhere, and a band says so. A
// take the person ended before it wrote a word has none; any other take that wrote nothing says why with the dismiss, and
// one that wrote says why with Undo. A take that ended before its first `started` is answered as at the press.
nonisolated enum TalkAnswer: Equatable, Sendable {
  case added
  case says(TalkBand)

  // How the last take ended, as the answer reads it: its cause and code, and whether its first session said `started`.
  struct Ending: Equatable {
    let cause: TakeEnd.Cause
    let code: String?
    let started: Bool

    init(_ cause: TakeEnd.Cause, code: String? = nil, started: Bool = true) { self.cause = cause; self.code = code; self.started = started }

    @MainActor init(_ ended: TalkDriver.Ended) { self.init(ended.end.cause, code: ended.end.code, started: ended.started) }
  }

  init?(refusal: TalkRefusal?, lift: TalkLift?, ending: Ending?, endedWhy: TalkRefusal?, stop: CaptureStop?, offersUndo: Bool,
        undone: Bool? = nil) {
    if let refusal {
      guard lift == nil, let band = TalkBand.refused(refusal) else { return nil }
      self = .says(band)
      return
    }
    if undone == true { return nil }
    if undone == false && !offersUndo {
      self = .says(TalkBand(String(localized: "Couldn’t undo. The page changed."), .dismiss))
      return
    }
    guard let ending else { return nil }
    if !ending.started, let band = TalkBand.atThePress(ending.cause) {
      self = .says(band)
      return
    }
    // An Undo still offered over a take that never started is the take's before it, which this answer does not speak for.
    let undoes = offersUndo && ending.started
    guard let why = TalkBand.why(ending, endedWhy: endedWhy, stop: stop) else {
      guard undoes else { return nil }
      self = .added
      return
    }
    self = .says(TalkBand(why, undoes ? .undo : .dismiss))
  }

  var offersUndo: Bool {
    switch self {
    case .added: true
    case .says(let band): band.control == .undo
    }
  }

  // What VoiceOver says once the answer stands: the bar's Undo draws no sentence.
  var spoken: String {
    switch self {
    case .added: String(localized: "Added to today")
    case .says(let band): band.sentence
    }
  }
}

// The room's band above the bar: one sentence and at most one control.
nonisolated struct TalkBand: Equatable, Sendable {
  enum Control: Equatable {
    case undo, dismiss, update, openSettings

    var title: String {
      switch self {
      case .undo: String(localized: "Undo")
      case .dismiss: String(localized: "Dismiss")
      case .update: String(localized: "Update")
      case .openSettings: String(localized: "Open Settings")
      }
    }
  }

  let sentence: String
  let control: Control

  init(_ sentence: String, _ control: Control) { self.sentence = sentence; self.control = control }

  // Why Talk cannot start, by the row of §4 that held, where no door opens in the band's place.
  static func refused(_ refusal: TalkRefusal) -> TalkBand? {
    switch refusal {
    case .signedOut, .notTurnedOn: nil
    case .offline: TalkBand(String(localized: "Talk needs a connection. Typing works offline."), .dismiss)
    case .updateRequired: TalkBand(String(localized: "Update Windmill to use Talk."), .update)
    // An account this phone cannot sell Windmill One to (INV-12) is told what Talk is part of, with no offer (R-13).
    case .noWindmillOne: TalkBand(String(localized: "Talk is part of Windmill One."), .dismiss)
    case .notFunded: TalkBand(String(localized: "Talk returns when your Windmill One period is paid."), .dismiss)
    case .allowanceUsed(let returnsAt): TalkBand(allowanceUsed(returnsAt), .dismiss)
    case .microphone: TalkBand(String(localized: "The microphone is off for Windmill."), .openSettings)
    case .anotherRequest: TalkBand(String(localized: "Another AI request is still running. Nothing was recorded."), .dismiss)
    case .busy: TalkBand(String(localized: "Talk is busy. Try again in a moment."), .dismiss)
    case .off, .defect: TalkBand(String(localized: "Talk is not available now."), .dismiss)
    }
  }

  // A take that ended at the press or at a quick open's check, before anything it heard reached the service: the page
  // already full, or the day's last seconds.
  static func atThePress(_ cause: TakeEnd.Cause) -> TalkBand? {
    switch cause {
    case .pageFull: TalkBand(String(localized: "Today’s page is full."), .dismiss)
    case .dayEnd: TalkBand(String(localized: "Talk starts again after midnight."), .dismiss)
    default: nil
    }
  }

  // Why a take ended, by its cause, none for one the person ended; for a take the service ended, by the row its code reads
  // as, and after a bridge that failed, by that cause whatever its code.
  static func why(_ end: TalkAnswer.Ending, endedWhy: TalkRefusal?, stop: CaptureStop?) -> String? {
    switch end.cause {
    case .person: nil
    case .limit: String(localized: "Talk stops at ten minutes. Tap Talk to go on.")
    case .dayEnd: String(localized: "Talk stops just before midnight.")
    case .background: String(localized: "Talk stopped when you left Windmill.")
    case .microphone where stop == .deviceGone: String(localized: "The microphone disconnected, so Talk stopped.")
    case .microphone: String(localized: "Something else took the microphone, so Talk stopped.")
    case .capture: String(localized: "Talk lost the microphone and stopped.")
    case .pageFull: String(localized: "Today’s page is full. The last words did not fit.")
    case .bridge: String(localized: "Talk lost the connection. The last words may be missing.")
    case .defect: String(localized: "Talk is not available now.")
    case .service, .refused: cut(end.code, endedWhy: endedWhy)
    }
  }

  // The service's own end: the row of its code, or a cut Talk has no sentence for.
  static func cut(_ code: String?, endedWhy: TalkRefusal?) -> String {
    switch endedWhy {
    case .allowanceUsed(let returnsAt)?: allowanceUsed(returnsAt)
    case .notFunded?: String(localized: "Talk returns when your Windmill One period is paid.")
    case .off?, .defect?: String(localized: "Talk is not available now.")
    case .busy?: String(localized: "Talk is busy. Try again in a moment.")
    case nil where code == "idle": String(localized: "Talk heard no words for a while, so it stopped.")
    default: String(localized: "Talk stopped. Your words are on the page.")
    }
  }

  // The allowance used, with the day its budget returns on this phone's calendar; with no day, the first sentence alone.
  static func allowanceUsed(_ returnsAt: Instant?) -> String {
    guard let returnsAt else { return String(localized: "Your AI allowance is used.") }
    let day = Date(timeIntervalSince1970: Double(returnsAt.ms) / 1_000).formatted(.app().day().month(.wide))
    return String(localized: "Your AI allowance is used. Talk returns on \(day).", comment: "The band when the AI allowance is used: the day it returns, 1 October")
  }
}

// The take's time in the Talk line (03T.12, 03T.15), on the take's own clock: elapsed since its microphone opened, the press
// on a quick open, and in the last minute before the take must end, the time left.
nonisolated struct TakeTime: Equatable, Sendable {
  let seconds: Int
  let left: Bool

  init(now: Int64, since openedAt: Int64, mustEndBy: Int64) {
    let remaining = mustEndBy - now
    if remaining <= 60_000 {
      (seconds, left) = (Int((max(0, remaining) + 999) / 1_000), true)
      return
    }
    (seconds, left) = (Int(max(0, now - openedAt) / 1_000), false)
  }

  var shown: String {
    let clock = Duration.seconds(seconds).formatted(.time(pattern: .minuteSecond).locale(.app))
    guard left else { return clock }
    return String(localized: "\(clock) left", locale: .app, comment: "The time left in a Talk take's last minute: 0:42 left")
  }

  var spoken: String {
    let length = Duration.seconds(seconds).formatted(.units(allowed: [.minutes, .seconds], width: .wide).locale(.app))
    guard left else { return length }
    return String(localized: "\(length) left", locale: .app, comment: "The time left in a Talk take's last minute, spoken: 42 seconds left")
  }
}
