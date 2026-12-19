import SwiftUI
import JournalDomain

// How a press of Talk was made (D-6), as `journal_talk_ended` names it: a tap, a hold, or a hold locked. A screen reader's
// activation, a switch, voice control and a key each press as a tap.
nonisolated enum TalkPress: String, CaseIterable, Equatable, Sendable {
  case tap, hold, lock
}

// What opens at a press's lift in the band's place: the sign-in door signed out, the ask to turn Talk on while it is not on,
// and without Windmill One the store door, the buy sheet, where the account may buy it on this phone (03.26P row 4, INV-12);
// none otherwise, and the band says why.
nonisolated enum TalkLift: Equatable, Sendable {
  case signIn, ask, windmillOne

  init?(_ refusal: TalkRefusal?, canBuyWindmillOne: Bool) {
    switch refusal {
    case .signedOut?: self = .signIn
    case .notTurnedOn?: self = .ask
    case .noWindmillOne? where canBuyWindmillOne: self = .windmillOne
    case .noWindmillOne?, .offline?, .updateRequired?, .notFunded?, .allowanceUsed?, .microphone?, .anotherRequest?, .busy?, .off?, .defect?,
         nil:
      return nil
    }
  }
}

// The finger on Talk, from its touch to its lift (D-6, journal-talk.md §11): a tap until it is still down at HOLD_MIN,
// then a hold, which locks once it has risen LOCK_TRAVEL above its touch. Only upward travel counts, and a lock stays
// locked. The lift of a hold that has not locked ends the take; a tap's and a lock's leave it running hands-free.
nonisolated struct TalkFinger: Equatable, Sendable {
  static let holdMin: Duration = .milliseconds(500)
  static let lockTravel: CGFloat = 64

  private(set) var press = TalkPress.tap
  // How far the finger has risen toward the lock, from none to LOCK_TRAVEL.
  private(set) var rise: CGFloat = 0

  // The finger still down at HOLD_MIN: whether that made the tap a hold.
  mutating func held() -> Bool {
    guard press == .tap else { return false }
    press = .hold
    return true
  }

  // The finger at `rise` points above its touch: whether that locked the hold.
  mutating func moved(rising rise: CGFloat) -> Bool {
    guard press == .hold else { return false }
    self.rise = min(Self.lockTravel, max(0, rise))
    guard self.rise >= Self.lockTravel else { return false }
    press = .lock
    return true
  }

  var liftEnds: Bool { press == .hold }
}

// What a person feels of a take (docs/design/ios/journal-talk.md, Haptics). One rule: the medium impact means the
// microphone is open. Nothing is heard.
nonisolated enum TalkFeel: Equatable, Sendable {
  // A slow open's press, before its microphone.
  case pressed
  // The microphone opened: a quick open's press, or a slow open's `started`.
  case microphoneOpened
  case locked
  // The person ended the take, with Stop or a lift, a hold let go too soon among them.
  case personEnded
  case endedItself
  case refused

  // How a take that ended is felt: a refusal, or what ended it at the press or before its first `started`, as one; the end
  // of a take that had begun, as its own. The person's end was felt as they made it, and leaving the foreground is felt
  // by no one.
  init?(ending cause: TakeEnd.Cause, started: Bool, refused: Bool) {
    switch cause {
    case _ where refused: self = .refused
    case .person, .background: return nil
    case .dayEnd, .pageFull, .refused: self = started ? .endedItself : .refused
    default: self = .endedItself
    }
  }

  var feedback: SensoryFeedback {
    switch self {
    case .pressed: .impact(weight: .light, intensity: 0.6)
    case .microphoneOpened: .impact(weight: .medium, intensity: 1.0)
    case .locked: .impact(flexibility: .rigid, intensity: 0.9)
    case .personEnded: .impact(flexibility: .soft, intensity: 0.7)
    case .endedItself: .warning
    case .refused: .error
    }
  }
}
