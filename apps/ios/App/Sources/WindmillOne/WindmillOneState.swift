import Foundation

// What the Windmill One screen shows: what the account holds, where a purchase or a restore stands, and whether the App Store
// may sell to it. Every door opens the one screen, so the three are read together here and nowhere else.
struct WindmillOneState: Equatable {
  nonisolated enum Band: Equatable {
    case offer
    case progress
    case updatePayment(store: String)
    case readAgain
    case none
  }

  let standing: PlanStanding
  let progress: PurchaseProgress
  let canBuy: Bool

  init(standing: PlanStanding, progress: PurchaseProgress, canBuy: Bool) {
    self.standing = standing
    self.progress = progress
    self.canBuy = canBuy
  }

  init(_ subscription: SubscriptionModel, nowMs: Int64) {
    self.init(
      standing: PlanStanding(readState: subscription.readState, allowance: subscription.allowance, nowMs: nowMs),
      progress: PurchaseProgress(subscription.activityState),
      canBuy: subscription.canBuyAppStore
    )
  }

  // The account may buy, or a purchase or a restore of its own is under way or has just ended.
  private var sells: Bool { canBuy || progress != .idle }

  // The offer's headline takes the standing's place for an account that has never held Windmill One, and stays while a
  // purchase the account does not show yet is being added.
  var offers: Bool {
    switch standing {
    case .free, .loading, .unavailable: sells
    case .activeRenewing, .activeEnds, .grace, .onHold, .paused, .ended, .refunded, .ownerActive: false
    }
  }

  var headline: String? {
    offers ? String(localized: "More of Windmill’s AI") : standing.title
  }

  // What Windmill One gives is said to whoever has it or may buy it, and to no one else (subscriptions INV-12).
  var describes: Bool {
    switch standing {
    case .activeRenewing, .activeEnds, .grace, .onHold, .paused, .ownerActive: true
    case .loading, .unavailable, .ended, .refunded, .free: sells
    }
  }

  var band: Band {
    guard progress.leavesTheOffer else { return .progress }
    switch standing {
    case .free, .ended, .refunded: return sells ? .offer : .none
    case .grace(let store, _, _), .onHold(let store, _, _): return .updatePayment(store: store)
    case .unavailable: return .readAgain
    case .loading, .activeRenewing, .activeEnds, .paused, .ownerActive: return .none
    }
  }

  // An account that held Windmill One once subscribes again.
  var heldBefore: Bool {
    switch standing {
    case .ended, .refunded: true
    case .loading, .unavailable, .activeRenewing, .activeEnds, .grace, .onHold, .paused, .ownerActive, .free: false
    }
  }
}

// What the account holds, as its subscription read and its allowance say.
enum PlanStanding: Equatable {
  case loading
  case unavailable
  case activeRenewing(renewsOn: Int64, periodEnd: Int64, nextCharge: SubscriptionMoney?, store: String, sandbox: Bool, renewalSlack: Bool, funded: Bool)
  case activeEnds(endsOn: Int64, store: String, sandbox: Bool)
  case grace(store: String, sandbox: Bool, funded: Bool)
  case onHold(store: String, sandbox: Bool, accessOff: Bool)
  case paused(store: String, sandbox: Bool)
  case ended(endedOn: Int64, reason: String?, store: String)
  case refunded(refundedOn: Int64)
  case ownerActive(withoutSubscription: Bool)
  case free

  struct Fact: Equatable, Identifiable {
    let label: String
    let value: String

    var id: String { label }
  }

  init(readState: SubscriptionModel.ReadState, allowance: AiAllowance?, nowMs: Int64) {
    switch readState {
    case .idle, .loading:
      self = .loading
    case .unavailable:
      self = .unavailable
    case .loaded(let response):
      let sandbox = response.environment == "sandbox"
      // AI runs on the free allowance only in production, and only while the allowance does not read tier one: sandbox access is funded as the owner's is.
      let funded = response.environment != "production" || allowance?.tier == "one"
      guard let governing = response.governing else {
        self = response.windmillOne ? .ownerActive(withoutSubscription: true) : .free
        return
      }

      switch governing.state {
      case .active:
        guard governing.autoRenew else {
          self = .activeEnds(endsOn: governing.accessUntil ?? response.accessUntil ?? governing.currentPeriod.end, store: governing.store, sandbox: sandbox)
          return
        }
        let renewsOn = governing.nextChargeAt ?? governing.currentPeriod.end
        // Renewal slack (subscriptions §3.3): the period has ended and the store has not yet reported its renewal, access
        // held on for RENEWAL_SLACK. Never before the period ends.
        self = .activeRenewing(
          renewsOn: renewsOn,
          periodEnd: governing.currentPeriod.end,
          nextCharge: governing.nextCharge,
          store: governing.store,
          sandbox: sandbox,
          renewalSlack: renewsOn <= nowMs,
          funded: funded
        )
      case .grace:
        self = .grace(store: governing.store, sandbox: sandbox, funded: funded)
      case .onHold:
        self = .onHold(store: governing.store, sandbox: sandbox, accessOff: !response.windmillOne)
      case .paused:
        self = .paused(store: governing.store, sandbox: sandbox)
      // An account that holds Windmill One by itself keeps it when its subscription has ended.
      case .expired where response.windmillOne, .revoked where response.windmillOne:
        self = .ownerActive(withoutSubscription: true)
      case .expired:
        self = .ended(endedOn: governing.endedAt ?? governing.currentPeriod.end, reason: governing.endReason, store: governing.store)
      case .revoked:
        self = .refunded(refundedOn: governing.endedAt ?? governing.currentPeriod.end)
      case .unknown:
        self = response.windmillOne ? .ownerActive(withoutSubscription: false) : .free
      }
    }
  }

  var title: String? {
    switch self {
    case .loading:
      return nil
    case .unavailable:
      return String(localized: "Couldn’t load your plan")
    case .activeRenewing, .ownerActive:
      return String(localized: "Active")
    case .activeEnds(let endsOn, _, _):
      let day = PlanFormat.shortDate(endsOn)
      return String(localized: "Ends \(day)")
    case .grace:
      return String(localized: "Payment problem")
    case .onHold:
      return String(localized: "On hold")
    case .paused:
      return String(localized: "Paused")
    case .ended(let endedOn, _, _):
      let day = PlanFormat.shortDate(endedOn)
      return String(localized: "Ended \(day)")
    case .refunded(let refundedOn):
      let day = PlanFormat.shortDate(refundedOn)
      return String(localized: "Refunded \(day)")
    case .free:
      return String(localized: "Free")
    }
  }

  var sandbox: Bool {
    switch self {
    case .activeRenewing(_, _, _, _, let sandbox, _, _), .activeEnds(_, _, let sandbox), .grace(_, let sandbox, _), .onHold(_, let sandbox, _),
         .paused(_, let sandbox): sandbox
    case .loading, .unavailable, .ended, .refunded, .ownerActive, .free: false
    }
  }

  // The lines under the title. A sentence that names Apple is said of an App Store subscription alone.
  var lines: [String] {
    func billed(by store: String, sandbox: Bool, apple sentence: String? = nil) -> [String] {
      [sandbox ? String(localized: "Test purchase. No money is taken.") : nil, store == SubscriptionWire.appStore ? sentence : nil]
        .compactMap { $0 }
    }
    switch self {
    case .loading, .unavailable, .free:
      return []
    case .ownerActive(let withoutSubscription):
      return withoutSubscription ? [String(localized: "This account has Windmill One without a subscription. Nothing is charged.")] : []
    case .activeRenewing(_, _, _, let store, let sandbox, let renewalSlack, let funded):
      return billed(by: store, sandbox: sandbox, apple: renewalSlack && !funded
        ? String(localized: "Waiting for Apple to confirm the renewal. Until then, AI runs on the free allowance.") : nil)
    case .activeEnds(_, let store, let sandbox):
      return billed(by: store, sandbox: sandbox, apple: String(localized: "Renewal is off, so Apple won’t charge again."))
    case .grace(let store, let sandbox, let funded):
      return billed(by: store, sandbox: sandbox, apple: funded
        ? nil : String(localized: "Apple is retrying the payment. Until it goes through, AI runs on the free allowance and Talk waits."))
    case .onHold(let store, let sandbox, let accessOff):
      return billed(by: store, sandbox: sandbox, apple: accessOff
        ? String(localized: "Apple couldn’t charge your payment method. Windmill One comes back when a charge goes through.") : nil)
    case .paused(let store, let sandbox):
      return billed(by: store, sandbox: sandbox)
    case .ended(_, let reason, let store):
      let keeps = String(localized: "Everything you made stays, and AI is back on the free allowance.")
      switch reason {
      case "cancelled": return [String(localized: "Renewal was turned off.") + " " + keeps]
      case "billing" where store == SubscriptionWire.appStore: return [String(localized: "Apple couldn’t charge your payment method.") + " " + keeps]
      default: return [keeps]
      }
    case .refunded:
      return [String(localized: "Windmill One and the AI that was left ended then.")]
    }
  }

  func facts(allowance: AiAllowance?) -> [Fact] {
    func billed(by store: String) -> Fact { Fact(label: String(localized: "Billed by"), value: PlanFormat.storeName(store)) }
    func runsFree(until: String) -> Fact { Fact(label: String(localized: "AI allowance"), value: until) }
    let left = allowance.flatMap { PlanFormat.allowanceLeft($0) }.map { Fact(label: String(localized: "AI left"), value: $0) }

    switch self {
    case .loading, .unavailable, .ended, .refunded:
      return []
    case .free, .ownerActive:
      return [left].compactMap { $0 }
    case .activeRenewing(let renewsOn, _, let nextCharge, let store, _, let renewalSlack, let funded):
      return [
        Fact(label: String(localized: "Renews"), value: renewalSlack ? String(localized: "Renewing") : PlanFormat.fullDate(renewsOn)),
        nextCharge.map { Fact(label: String(localized: "Next charge"), value: PlanFormat.money($0)) },
        renewalSlack && !funded ? runsFree(until: String(localized: "Free until renewed")) : left,
        billed(by: store),
      ].compactMap { $0 }
    case .activeEnds(_, let store, _):
      return [left, billed(by: store)].compactMap { $0 }
    case .grace(let store, _, let funded):
      return [funded ? left : runsFree(until: String(localized: "Free until paid")), billed(by: store)].compactMap { $0 }
    case .onHold(let store, _, _), .paused(let store, _):
      return [billed(by: store)]
    }
  }

  // The store whose page manages the subscription. An App Store one may stand behind a plan that did not load.
  var managedStore: String? {
    switch self {
    case .activeRenewing(_, _, _, let store, _, _, _), .activeEnds(_, let store, _), .grace(let store, _, _), .onHold(let store, _, _),
         .paused(let store, _): store
    case .unavailable: SubscriptionWire.appStore
    case .loading, .ended, .refunded, .ownerActive, .free: nil
    }
  }

  var refundable: Bool {
    switch self {
    case .activeRenewing(_, _, _, let store, _, _, _), .activeEnds(_, let store, _): store == SubscriptionWire.appStore
    case .loading, .unavailable, .grace, .onHold, .paused, .ended, .refunded, .ownerActive, .free: false
    }
  }

  // The Manage section's footer, said of an App Store subscription alone and left out during renewal slack.
  func manageFooter(locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String? {
    switch self {
    case .activeRenewing(_, let periodEnd, _, SubscriptionWire.appStore, _, false, _):
      let date = PlanFormat.shortDate(periodEnd, locale: locale, timeZone: timeZone)
      return PlanFormat.closing(String(localized: "Cancel anytime in the App Store. Windmill One stays on until \(date)."), on: date)
    case .activeEnds(_, SubscriptionWire.appStore, _):
      return String(localized: "To keep Windmill One, turn renewal back on in the App Store.")
    case .loading, .unavailable, .activeRenewing, .activeEnds, .grace, .onHold, .paused, .ended, .refunded, .ownerActive, .free:
      return nil
    }
  }
}

// Where a purchase or a restore stands, as the screen's band says it.
enum PurchaseProgress: Equatable {
  case idle, purchaseFailed, nothingToRestore, couldNotRestore, notEntitled, restoring, adding, pending, received, notAdded,
       notConfirmed, on, boundElsewhere

  // What a state's Try again does again. A failed restore restores again and never buys.
  enum Retry {
    case purchase, restore, claim
  }

  init(_ activity: SubscriptionModel.ActivityState) {
    self = switch activity {
    case .idle, .cancelled, .signedOut: .idle
    case .purchaseFailed: .purchaseFailed
    case .restoreFailed(.nothingFound): .nothingToRestore
    case .restoreFailed(.storeUnreachable): .couldNotRestore
    case .restoreFailed(.notEntitled): .notEntitled
    case .restoring: .restoring
    case .purchasing, .claiming: .adding
    case .pending: .pending
    case .confirming, .confirmingDelayed, .claimUnavailable: .received
    case .claimStopped: .notAdded
    case .claimFailed: .notConfirmed
    case .bought, .restored: .on
    case .boundToAnotherAccount: .boundElsewhere
    }
  }

  // The states the price and its buy control stay under.
  var leavesTheOffer: Bool {
    switch self {
    case .idle, .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled, .restoring: true
    case .adding, .pending, .received, .notAdded, .notConfirmed, .on, .boundElsewhere: false
    }
  }

  var retry: Retry? {
    switch self {
    case .purchaseFailed: .purchase
    case .couldNotRestore: .restore
    case .notAdded: .claim
    case .idle, .nothingToRestore, .notEntitled, .restoring, .adding, .pending, .received, .notConfirmed, .on, .boundElsewhere: nil
    }
  }

  // The label a state stands under; the offer at rest and the two waits have none.
  var title: String? {
    switch self {
    case .idle, .restoring, .adding: nil
    case .purchaseFailed: String(localized: "Purchase failed")
    case .nothingToRestore: String(localized: "Nothing to restore")
    case .couldNotRestore, .notEntitled: String(localized: "Couldn’t restore your purchase")
    case .pending: String(localized: "Waiting for approval")
    case .received: String(localized: "Purchase received")
    case .notAdded: String(localized: "Couldn’t add your purchase")
    case .notConfirmed: String(localized: "Couldn’t confirm the purchase")
    case .on: String(localized: "Windmill One is on")
    case .boundElsewhere: String(localized: "Linked to another account")
    }
  }

  var sentence: String? {
    switch self {
    case .idle: nil
    case .purchaseFailed: String(localized: "The purchase didn’t go through.")
    case .nothingToRestore: String(localized: "No Windmill One purchase was found for this Apple Account.")
    case .couldNotRestore: String(localized: "Windmill couldn’t reach the App Store.")
    case .notEntitled: String(localized: "The purchase doesn’t turn on Windmill One for this account.")
    case .restoring: String(localized: "Checking your Apple Account…")
    case .adding: String(localized: "Adding Windmill One to your account…")
    case .pending: String(localized: "Windmill One starts once the purchase is approved.")
    case .received: String(localized: "Windmill is still adding it to your account. You won’t pay twice.")
    case .notAdded: String(localized: "It isn’t on your account yet. You won’t pay twice.")
    case .notConfirmed: String(localized: "It isn’t on your account. If Apple charged you, request a refund.")
    case .on: String(localized: "Manage or cancel it anytime in You › Windmill One.")
    case .boundElsewhere:
      String(localized: "This Apple Account pays for Windmill One on a different Windmill account. Sign in to that one to use it.")
    }
  }
}
