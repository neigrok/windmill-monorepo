import UIKit

// The screen kept from sleeping, one flag of the whole app's (UIApplication.isIdleTimerDisabled): held while any of its
// holders needs it, so a Talk take (journal-talk.md R-11) and a workout open on screen, ending in any order, let the screen
// sleep only once neither needs it.
@MainActor final class ScreenAwake {
  enum Holder: Hashable {
    case talk, workout
  }

  static let app = ScreenAwake { UIApplication.shared.isIdleTimerDisabled = $0 }

  let apply: (Bool) -> Void
  private(set) var holders: Set<Holder> = []

  init(apply: @escaping (Bool) -> Void) { self.apply = apply }

  func keep(_ awake: Bool, for holder: Holder) {
    let before = !holders.isEmpty
    if awake { holders.insert(holder) } else { holders.remove(holder) }
    let now = !holders.isEmpty
    guard now != before else { return }
    apply(now)
  }
}
