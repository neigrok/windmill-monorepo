import Foundation

// 35a: Delete account's first fact (subscriptions §6.4): what deleting the account does not cancel, read from the plan.
// Delete waits while the plan is read, so no one deletes before the app knows what keeps charging.
enum DeletionPlanFact: Equatable {
  case reading
  case unknown
  case charging([ChargingSubscription])
  case renewalOff

  // A subscription the store goes on charging once the account is deleted, and the page of that store that cancels it.
  struct ChargingSubscription: Equatable {
    let store: String
    let manageURL: URL?

    var line: String {
      guard store != SubscriptionWire.appStore else { return String(localized: "Apple keeps charging until you cancel.") }
      let name = PlanFormat.storeName(store)
      return String(localized: "\(name) keeps charging until you cancel.", comment: "A store that bills Windmill One: Google Play or Paddle")
    }

    var canManage: Bool {
      store == SubscriptionWire.appStore || manageURL != nil
    }
  }

  // Every live subscription that renews, of any environment, so App Review sees on a sandbox purchase what a buyer will.
  init?(readState: SubscriptionModel.ReadState) {
    switch readState {
    case .idle, .loading:
      self = .reading
    case .unavailable:
      self = .unknown
    case .loaded(let response):
      let charging = ([response.governing].compactMap { $0 } + response.others)
        .filter { $0.state.isLive && $0.autoRenew }
        .map { record in
          ChargingSubscription(store: record.store, manageURL: response.manage.flatMap { $0.store == record.store ? URL(string: $0.url) : nil })
        }
      if !charging.isEmpty {
        self = .charging(charging)
        return
      }

      guard let governing = response.governing,
            governing.store == SubscriptionWire.appStore,
            governing.state == .active,
            !governing.autoRenew else { return nil }
      self = .renewalOff
    }
  }

  var holdsDelete: Bool {
    switch self {
    case .reading: true
    case .unknown, .charging, .renewalOff: false
    }
  }
}
