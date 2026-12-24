import Observation

// Why Coach did not take a question, as either room says it.
protocol CoachRefusing {
  // Whether an account that comes to Windmill One leaves this behind: a cap of any allowance but Windmill One's own.
  var endsWithWindmillOne: Bool { get }
}

// A refusal as it was said, with how far the account had come to Windmill One by then.
struct SaidRefusal<Refusal: CoachRefusing> {
  let refusal: Refusal
  let reach: WindmillOneReach

  // A cap stands as long as the allowance that named it: until the account has come further than it had as the cap was said.
  func stands(at come: WindmillOneReach) -> Bool {
    !refusal.endsWithWindmillOne || come <= reach
  }
}

// Coach in either room, which says a cap only as long as it stands: the next question asks the service again.
protocol CapFollowing: AnyObject, Sendable {
  // How far the account has come to Windmill One, as the app's subscription reads it.
  var reach: @MainActor () -> WindmillOneReach { get }
  // Takes back each cap said that stands no more, the account having come so far.
  func dropCaps(at come: WindmillOneReach)
}

extension CapFollowing {
  // Followed from the moment Coach is made, and again each time the account comes further or falls back.
  func followReach() {
    let come = withObservationTracking { reach() } onChange: { [weak self] in
      Task { @MainActor [weak self] in self?.followReach() }
    }
    dropCaps(at: come)
  }
}
