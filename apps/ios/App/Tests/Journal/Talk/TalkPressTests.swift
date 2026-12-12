import Testing
import JournalDomain
@testable import Windmill

// The finger on Talk (D-6) and what a take's end is felt as (docs/design/ios/journal-talk.md, Haptics).
@Suite struct TalkPressTests {
  // What a finger made of a press, step by step: each step's answer, then how it was pressed, how far it rose, and whether
  // its lift ends the take.
  static func made(_ steps: [Step]) -> [String] {
    var finger = TalkFinger()
    return steps.map { step in
      let answer = switch step {
      case .held: finger.held()
      case .rising(let rise): finger.moved(rising: rise)
      }
      return "\(answer) \(finger.press.rawValue) \(Int(finger.rise)) \(finger.liftEnds ? "ends" : "runs")"
    }
  }

  enum Step { case held, rising(CGFloat) }

  @Test func aFingerLiftedBeforeHoldMinIsATapThatRuns() {
    #expect(Self.made([.rising(80)]) == ["false tap 0 runs"])
  }

  @Test func aFingerStillDownAtHoldMinIsAHoldThatItsLiftEnds() {
    #expect(Self.made([.held, .held]) == ["true hold 0 ends", "false hold 0 ends"])
  }

  // Only upward travel counts toward the lock, which closes at LOCK_TRAVEL and stays closed however the finger moves after.
  @Test func aHoldLocksOnceItHasRisenLockTravel() {
    #expect(Self.made([.held, .rising(-30), .rising(40), .rising(63.5), .rising(64), .rising(10)])
              == ["true hold 0 ends", "false hold 0 ends", "false hold 40 ends", "false hold 63 ends", "true lock 64 runs",
                  "false lock 64 runs"])
  }

  // A take's end: a refusal and what ended it before its first `started` as a refusal; the end of a take that had begun as
  // its own; the person's end and leaving the foreground as nothing more.
  @Test(arguments: [
    (TakeEnd.Cause.person, false, false, nil as TalkFeel?),
    (.background, true, false, nil),
    (.refused, false, false, .refused),
    (.person, false, true, .refused),
    (.pageFull, false, false, .refused),
    (.dayEnd, false, false, .refused),
    (.pageFull, true, false, .endedItself),
    (.dayEnd, true, false, .endedItself),
    (.limit, true, false, .endedItself),
    (.capture, false, false, .endedItself),
    (.service, true, true, .refused),
  ])
  func aTakesEndIsFeltByWhatEndedIt(_ cause: TakeEnd.Cause, _ started: Bool, _ refused: Bool, _ feel: TalkFeel?) {
    let end = TakeEnd(cause: cause, code: nil, heard: started, turns: 0, commits: 0, bridges: 0)
    #expect(TalkFeel(ending: end, started: started, refused: refused) == feel)
  }
}
