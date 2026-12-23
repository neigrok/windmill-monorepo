import Foundation
import DomainKitTesting
import SyncCore
import SyncEngine
import Testing
import UIKit
import WindmillPlatform
@testable import Windmill

@Suite @MainActor struct PlanScreensTests {
  private let usLocale = Locale(identifier: "en_US")
  private let utc = TimeZone(secondsFromGMT: 0)!
  private let dec14Ms: Int64 = 1_797_206_400_000 // 2026-12-14T00:00:00Z
  private let dec30Ms: Int64 = 1_798_588_800_000 // 2026-12-30T00:00:00Z
  private let dec3Ms: Int64 = 1_796_256_000_000  // 2026-12-03T00:00:00Z
  private let nov14Ms: Int64 = 1_794_614_400_000 // 2026-11-14T00:00:00Z

  private func makeRecord(
    id: String = "sub_1",
    store: String = "app_store",
    state: SubscriptionState = .active,
    autoRenew: Bool = true,
    periodStart: Int64? = nil,
    periodEnd: Int64? = nil,
    accessUntil: Int64? = nil,
    nextChargeAt: Int64? = nil,
    nextCharge: SubscriptionMoney? = SubscriptionMoney(amount: "12.00", currency: "USD"),
    graceEndsAt: Int64? = nil,
    endedAt: Int64? = nil,
    endReason: String? = nil
  ) -> SubscriptionRecord {
    SubscriptionRecord(
      subscriptionId: id,
      store: store,
      state: state,
      startedAt: nov14Ms,
      currentPeriod: SubscriptionPeriod(start: periodStart ?? nov14Ms, end: periodEnd ?? dec14Ms),
      accessUntil: accessUntil,
      autoRenew: autoRenew,
      nextChargeAt: nextChargeAt,
      nextCharge: nextCharge,
      nextProductId: nil,
      cancelRequestedAt: nil,
      paymentFailedAt: nil,
      graceEndsAt: graceEndsAt,
      pauseScheduledFor: nil,
      pausedAt: nil,
      resumesAt: nil,
      offerKind: nil,
      offerEndsAt: nil,
      endedAt: endedAt,
      endReason: endReason
    )
  }

  private func makeResponse(
    windmillOne: Bool = false,
    environment: String = "production",
    governing: SubscriptionRecord? = nil,
    others: [SubscriptionRecord] = [],
    manage: SubscriptionManage? = nil,
    purchasable: [String] = []
  ) -> SubscriptionResponse {
    SubscriptionResponse(
      windmillOne: windmillOne,
      environment: environment,
      plan: windmillOne ? "one" : nil,
      accessUntil: governing?.accessUntil,
      governing: governing,
      others: others,
      manage: manage,
      purchasable: purchasable,
      offer: purchasable.isEmpty ? nil : SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD"))
    )
  }

  // The contract's allowance of `name`, as the AI service answers it.
  private func allowance(_ name: String) throws -> AiAllowance {
    try #require(AiAllowance(service: try Contract.wire().member("allowances").member(name)))
  }

  private actor StubTransport: SubscriptionTransport {
    var response: SubscriptionResponse
    var claimOutcome: AppStoreClaimOutcome?

    init(response: SubscriptionResponse, claimOutcome: AppStoreClaimOutcome? = nil) {
      self.response = response
      self.claimOutcome = claimOutcome
    }

    func setResponse(_ next: SubscriptionResponse) { response = next }
    func setClaimOutcome(_ next: AppStoreClaimOutcome?) { claimOutcome = next }

    func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse { response }

    func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
      claimOutcome ?? .accepted(response)
    }
  }

  private actor StubStore: SubscriptionStore {
    let sandbox: Bool?
    let latestTx: UInt64?
    var purchaseResult: StorePurchaseResult = .userCancelled
    private let updatesContinuation: AsyncStream<StoreVerifiedTransaction>.Continuation
    nonisolated let updatesStream: AsyncStream<StoreVerifiedTransaction>

    init(sandbox: Bool? = false, latestTx: UInt64? = nil, purchaseResult: StorePurchaseResult = .userCancelled) {
      self.sandbox = sandbox
      self.latestTx = latestTx
      self.purchaseResult = purchaseResult
      var continuation: AsyncStream<StoreVerifiedTransaction>.Continuation!
      self.updatesStream = AsyncStream { continuation = $0 }
      self.updatesContinuation = continuation
    }

    func yieldUpdate(_ tx: StoreVerifiedTransaction) { updatesContinuation.yield(tx) }
    func finishUpdates() { updatesContinuation.finish() }

    func isSandboxBuild() async -> Bool? { sandbox }
    func loadProduct(id: String) async throws -> StoreProduct {
      StoreProduct(id: id, displayName: "Windmill One", displayPrice: "$12.00", subscriptionPeriod: .init(unit: .month, value: 1))
    }
    func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult { purchaseResult }
    func syncAppStore() async throws {}
    func currentEntitlements() async -> [StoreVerifiedTransaction] { [] }
    func unfinishedTransactions() async -> [StoreVerifiedTransaction] { [] }
    nonisolated func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> { updatesStream }
    func latestTransactionID(for productID: String) async -> UInt64? { latestTx }
  }

  private final class SpyTelemetry: Telemetry, @unchecked Sendable {
    struct Event: Equatable { let name: String; let properties: [String: String] }
    struct Failure: Equatable { let operation: String; let kind: String; let properties: [String: String] }
    var events: [Event] = []
    var failures: [Failure] = []

    func event(_ name: String, properties: [String: String], durationMs: Int64?) {
      events.append(Event(name: name, properties: properties))
    }

    func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
      failures.append(Failure(operation: operation, kind: kind, properties: properties))
    }

    func setAccount(_ account: String?) {}
  }

  private func makeModel(
    response: SubscriptionResponse,
    allowanceReader: AiAllowanceReader? = nil,
    sandbox: Bool? = false,
    signedIn: Bool = true,
    latestTx: UInt64? = nil
  ) async -> SubscriptionModel {
    let id = UUID().uuidString.lowercased()
    let session: SubscriptionSession? = signedIn ? SubscriptionSession(accountId: id, token: SessionToken("tok-1")) : nil
    let model = SubscriptionModel(
      store: StubStore(sandbox: sandbox, latestTx: latestTx),
      transport: StubTransport(response: response),
      allowanceReader: allowanceReader,
      session: { session }
    )
    if signedIn {
      await model.refresh()
      await model.refreshAllowance()
    }
    return model
  }

  @Test func formattersRenderStoreNamesPeriodsDatesMoneyAndAllowance() throws {
    #expect(PlanFormat.storeName("app_store") == "App Store")
    #expect(PlanFormat.storeName("play_store") == "Google Play")
    #expect(PlanFormat.storeName("paddle") == "Paddle")
    #expect(PlanFormat.periodSuffix(.init(unit: .month, value: 1)) == "/ month")
    #expect(PlanFormat.periodSuffix(.init(unit: .year, value: 1)) == "/ year")
    #expect(PlanFormat.periodSuffix(.init(unit: .month, value: 3)) == "/ 3 months")
    #expect(PlanFormat.periodSuffix(nil) == "")
    #expect(PlanFormat.shortDate(dec14Ms, locale: usLocale, timeZone: utc) == "Dec 14")
    #expect(PlanFormat.fullDate(dec14Ms, locale: usLocale, timeZone: utc) == "Dec 14, 2026")
    #expect(PlanFormat.money(SubscriptionMoney(amount: "12.00", currency: "USD"), locale: usLocale) == "$12.00")
    #expect(PlanFormat.allowanceLeft(try allowance("one_subscription"), locale: usLocale) == "$6.70 of $7.00")
    #expect(PlanFormat.allowanceLeft(try allowance("free"), locale: usLocale) == "$0.47 of $0.50")
  }

  private func standing(_ response: SubscriptionResponse, allowance: AiAllowance? = nil, nowMs: Int64? = nil) -> PlanStanding {
    PlanStanding(readState: .loaded(response), allowance: allowance, nowMs: nowMs ?? nov14Ms)
  }

  @Test func theStandingCoversEverySpecStateAndRenewalSlack() {
    #expect(PlanStanding(readState: .loading, allowance: nil, nowMs: nov14Ms) == .loading)
    #expect(PlanStanding(readState: .unavailable, allowance: nil, nowMs: nov14Ms) == .unavailable)

    let active = makeRecord(state: .active, autoRenew: true, accessUntil: dec14Ms, nextChargeAt: dec14Ms)
    let renewing = { (slack: Bool) in
      PlanStanding.activeRenewing(renewsOn: self.dec14Ms, periodEnd: self.dec14Ms, nextCharge: active.nextCharge, store: "app_store", sandbox: false,
                                  renewalSlack: slack, funded: false)
    }
    #expect(standing(makeResponse(windmillOne: true, governing: active)) == renewing(false))
    // Renewal slack once the clock passes nextChargeAt, and never before it.
    #expect(standing(makeResponse(windmillOne: true, governing: active), nowMs: dec14Ms + 1) == renewing(true))

    let cancelled = makeRecord(state: .active, autoRenew: false, accessUntil: dec14Ms)
    #expect(standing(makeResponse(windmillOne: true, governing: cancelled)) == .activeEnds(endsOn: dec14Ms, store: "app_store", sandbox: false))

    let grace = makeRecord(state: .grace, autoRenew: true, accessUntil: dec30Ms, graceEndsAt: dec30Ms)
    let onHold = makeRecord(state: .onHold, autoRenew: true)
    let paused = makeRecord(store: "play_store", state: .paused, autoRenew: true)
    #expect(standing(makeResponse(windmillOne: true, governing: grace)) == .grace(store: "app_store", sandbox: false, funded: false))
    #expect(standing(makeResponse(governing: onHold)) == .onHold(store: "app_store", sandbox: false, accessOff: true))
    #expect(standing(makeResponse(governing: paused)) == .paused(store: "play_store", sandbox: false))

    let expired = makeRecord(state: .expired, autoRenew: false, endedAt: dec14Ms, endReason: "cancelled")
    let revoked = makeRecord(state: .revoked, autoRenew: false, endedAt: dec3Ms)
    #expect(standing(makeResponse(governing: expired)) == .ended(endedOn: dec14Ms, reason: "cancelled", store: "app_store"))
    #expect(standing(makeResponse(governing: revoked)) == .refunded(refundedOn: dec3Ms))

    #expect(standing(makeResponse(windmillOne: true)) == .ownerActive(withoutSubscription: true))
    #expect(standing(makeResponse()) == .free)
  }

  // The one screen, whichever door opened it: its headline, whether it says what Windmill One gives, and the act in reach.
  @Test func theOneScreenSaysWhatWindmillOneGivesToWhoeverHasItOrMayBuyIt() {
    struct Shown: Equatable {
      let headline: String?
      let describes: Bool
      let band: WindmillOneState.Band

      init(_ headline: String?, describes: Bool, _ band: WindmillOneState.Band) {
        self.headline = headline
        self.describes = describes
        self.band = band
      }

      @MainActor init(_ state: WindmillOneState) {
        self.init(state.headline, describes: state.describes, state.band)
      }
    }
    let shown = { (standing: PlanStanding, progress: PurchaseProgress, canBuy: Bool) in
      Shown(WindmillOneState(standing: standing, progress: progress, canBuy: canBuy))
    }
    let ends = PlanStanding.activeEnds(endsOn: dec14Ms, store: "app_store", sandbox: false)
    let ended = PlanStanding.ended(endedOn: dec14Ms, reason: "cancelled", store: "app_store")
    let grace = PlanStanding.grace(store: "app_store", sandbox: false, funded: false)
    let offer = "More of Windmill’s AI"

    #expect(shown(.free, .idle, true) == Shown(offer, describes: true, .offer))
    #expect(shown(.free, .nothingToRestore, true) == Shown(offer, describes: true, .offer))
    #expect(shown(.free, .adding, true) == Shown(offer, describes: true, .progress))
    #expect(shown(.free, .received, false) == Shown(offer, describes: true, .progress))
    #expect(shown(.unavailable, .notAdded, false) == Shown(offer, describes: true, .progress))
    #expect(shown(.free, .idle, false) == Shown("Free", describes: false, .none))

    #expect(shown(ended, .idle, true) == Shown(ended.title, describes: true, .offer))
    #expect(shown(ended, .idle, false) == Shown(ended.title, describes: false, .none))

    #expect(shown(ends, .on, false) == Shown(ends.title, describes: true, .progress))
    #expect(shown(ends, .idle, false) == Shown(ends.title, describes: true, .none))
    #expect(shown(.ownerActive(withoutSubscription: true), .idle, false) == Shown("Active", describes: true, .none))
    #expect(shown(grace, .idle, false) == Shown("Payment problem", describes: true, .updatePayment(store: "app_store")))

    #expect(shown(.loading, .idle, false) == Shown(nil, describes: false, .none))
    #expect(shown(.unavailable, .idle, false) == Shown("Couldn’t load your plan", describes: false, .readAgain))
  }

  @Test func theScreenSaysWhereEveryPurchaseAndRestoreStands() {
    typealias Said = [String?]
    let said = { (activity: SubscriptionModel.ActivityState) -> Said in
      let progress = PurchaseProgress(activity)
      return [progress.title, progress.sentence]
    }
    let atRest: Said = [nil, nil]
    let adding: Said = [nil, "Adding Windmill One to your account…"]
    let received: Said = ["Purchase received", "Windmill is still adding it to your account. You won’t pay twice."]
    let on: Said = ["Windmill One is on", "Manage or cancel it anytime in You › Windmill One."]
    #expect(said(.idle) == atRest)
    #expect(said(.cancelled) == atRest)
    #expect(said(.signedOut) == atRest)
    #expect(said(.purchaseFailed) == ["Purchase failed", "The purchase didn’t go through."])
    #expect(said(.restoreFailed(.nothingFound)) == ["Nothing to restore", "No Windmill One purchase was found for this Apple Account."])
    #expect(said(.restoreFailed(.storeUnreachable)) == ["Couldn’t restore your purchase", "Windmill couldn’t reach the App Store."])
    #expect(said(.restoring) == [nil, "Checking your Apple Account…"])
    #expect(said(.purchasing) == adding)
    #expect(said(.claiming) == adding)
    #expect(said(.pending) == ["Waiting for approval", "Windmill One starts once the purchase is approved."])
    #expect(said(.confirming) == received)
    #expect(said(.confirmingDelayed) == received)
    #expect(said(.claimUnavailable) == received)
    #expect(said(.restoreFailed(.notEntitled)) == ["Couldn’t restore your purchase", "The purchase doesn’t turn on Windmill One for this account."])
    #expect(said(.claimStopped) == ["Couldn’t add your purchase", "It isn’t on your account yet. You won’t pay twice."])
    #expect(said(.claimFailed) == ["Couldn’t confirm the purchase", "It isn’t on your account. If Apple charged you, request a refund."])
    #expect(said(.bought) == on)
    #expect(said(.restored) == on)
    #expect(said(.boundToAnotherAccount) == [
      "Linked to another account",
      "This Apple Account pays for Windmill One on a different Windmill account. Sign in to that one to use it.",
    ])
  }

  // Try again stands on the control of what failed: a restore that could not reach the App Store relabels Restore
  // purchase, never Subscribe; the offer stays under each failed restore.
  @Test func eachTryAgainStandsOnTheControlOfWhatFailed() {
    let failures: [SubscriptionModel.ActivityState] = [
      .purchaseFailed, .restoreFailed(.storeUnreachable), .restoreFailed(.nothingFound), .restoreFailed(.notEntitled), .claimStopped,
    ]
    let retries = failures.map { PurchaseProgress($0).retry }
    #expect(retries == [.purchase, .restore, nil, nil, .claim])

    let offering: [SubscriptionModel.ActivityState] = [
      .idle, .purchaseFailed, .restoreFailed(.nothingFound), .restoreFailed(.storeUnreachable), .restoreFailed(.notEntitled), .restoring,
      .claimUnavailable, .claimStopped, .claimFailed, .bought,
    ]
    #expect(offering.map { PurchaseProgress($0).leavesTheOffer } == [true, true, true, true, true, true, false, false, false, false])
  }

  // The picture is drawn clipped to its inscribed circle, so whatever replaces it is a square that holds it at three pixels a point.
  @Test func thePictureIsASquareLargeEnoughForItsRoundelAndGivesWayOnAShortScreen() throws {
    let picture = try #require(UIImage(named: WindmillOneScreen.picture))
    let sizes = [CGFloat.infinity, 720, 600, 500].map { WindmillOneScreen.pictureSize(screenHeight: $0) }

    #expect(sizes == [208, 208, 144, 120])
    #expect(picture.size.width == picture.size.height)
    #expect(picture.size.width * picture.scale >= sizes[0] * 3)
  }

  @Test func eachStandingIsSaidUnderItsTitleAndNamesAppleOnlyForTheAppStore() {
    let sandboxLine = "Test purchase. No money is taken."
    let keeps = "Everything you made stays, and AI is back on the free allowance."
    let charge = SubscriptionMoney(amount: "12.00", currency: "USD")
    let renewing = { (store: String, sandbox: Bool, slack: Bool) in
      PlanStanding.activeRenewing(renewsOn: dec14Ms, periodEnd: dec14Ms, nextCharge: charge, store: store, sandbox: sandbox, renewalSlack: slack, funded: false)
    }
    let ended = { (reason: String?, store: String) in
      PlanStanding.ended(endedOn: dec14Ms, reason: reason, store: store).lines
    }
    let footer = { (standing: PlanStanding) in standing.manageFooter(locale: usLocale, timeZone: utc) }

    #expect(PlanStanding.loading.lines == [])
    #expect(PlanStanding.unavailable.lines == [])
    #expect(PlanStanding.ownerActive(withoutSubscription: true).lines == ["This account has Windmill One without a subscription. Nothing is charged."])
    #expect(PlanStanding.free.lines == [])

    #expect(renewing("app_store", false, false).lines == [])
    #expect(footer(renewing("app_store", false, false)) == "Cancel anytime in the App Store. Windmill One stays on until Dec 14.")
    #expect(renewing("app_store", true, false).lines == [sandboxLine])
    #expect(renewing("app_store", false, true).lines == ["Waiting for Apple to confirm the renewal. Until then, AI runs on the free allowance."])
    #expect(footer(renewing("app_store", false, true)) == nil)
    #expect(renewing("play_store", false, true).lines == [])
    #expect(footer(renewing("play_store", false, false)) == nil)

    let ends = PlanStanding.activeEnds(endsOn: dec14Ms, store: "app_store", sandbox: true)
    #expect(ends.lines == [sandboxLine, "Renewal is off, so Apple won’t charge again."])
    #expect(footer(ends) == "To keep Windmill One, turn renewal back on in the App Store.")
    let endsElsewhere = PlanStanding.activeEnds(endsOn: dec14Ms, store: "paddle", sandbox: false)
    #expect(endsElsewhere.lines == [])
    #expect(footer(endsElsewhere) == nil)

    #expect(PlanStanding.grace(store: "app_store", sandbox: false, funded: false).lines
            == ["Apple is retrying the payment. Until it goes through, AI runs on the free allowance and Talk waits."])
    #expect(PlanStanding.grace(store: "play_store", sandbox: false, funded: false).lines == [])
    #expect(footer(.grace(store: "app_store", sandbox: false, funded: false)) == nil)
    #expect(PlanStanding.onHold(store: "app_store", sandbox: true, accessOff: true).lines
            == [sandboxLine, "Apple couldn’t charge your payment method. Windmill One comes back when a charge goes through."])
    #expect(PlanStanding.onHold(store: "play_store", sandbox: false, accessOff: true).lines == [])
    #expect(PlanStanding.paused(store: "play_store", sandbox: true).lines == [sandboxLine])

    #expect(ended("cancelled", "app_store") == ["Renewal was turned off. \(keeps)"])
    #expect(ended("cancelled", "play_store") == ["Renewal was turned off. \(keeps)"])
    #expect(ended("billing", "app_store") == ["Apple couldn’t charge your payment method. \(keeps)"])
    #expect(ended("billing", "play_store") == [keeps])
    for reason in ["price_change_declined", "product_unavailable", "replaced", "sharing_removed", "unknown", nil] {
      #expect(ended(reason, "app_store") == [keeps])
    }
    #expect(PlanStanding.refunded(refundedOn: dec3Ms).lines
            == ["Windmill One and the AI that was left ended then."])
  }

  @Test func theFreeAllowanceIsSaidOnlyOfAProductionSubscriptionTheAllowanceDoesNotFund() throws {
    let page = { (environment: String, governing: SubscriptionRecord, allowance: AiAllowance?, nowMs: Int64) in
      self.standing(self.makeResponse(windmillOne: true, environment: environment, governing: governing), allowance: allowance, nowMs: nowMs)
    }
    let one = try allowance("one_subscription"), free = try allowance("free")
    let grace = makeRecord(state: .grace, autoRenew: true, graceEndsAt: dec30Ms), renewing = makeRecord(state: .active, autoRenew: true, nextChargeAt: dec14Ms)
    let slack = { (sandbox: Bool, funded: Bool) in
      PlanStanding.activeRenewing(renewsOn: self.dec14Ms, periodEnd: self.dec14Ms, nextCharge: renewing.nextCharge, store: "app_store",
                                          sandbox: sandbox, renewalSlack: true, funded: funded)
    }
    let sandboxLine = "Test purchase. No money is taken."
    let retrying = "Apple is retrying the payment. Until it goes through, AI runs on the free allowance and Talk waits."
    let awaited = "Waiting for Apple to confirm the renewal. Until then, AI runs on the free allowance."
    #expect((one.tier, free.tier) == ("one", "free"))

    #expect(page("sandbox", grace, one, nov14Ms) == .grace(store: "app_store", sandbox: true, funded: true))
    #expect(page("sandbox", grace, nil, nov14Ms) == .grace(store: "app_store", sandbox: true, funded: true))
    #expect(PlanStanding.grace(store: "app_store", sandbox: true, funded: true).lines == [sandboxLine])
    #expect(page("sandbox", renewing, nil, dec14Ms + 1) == slack(true, true))
    #expect(slack(true, true).lines == [sandboxLine])

    #expect(page("production", grace, one, nov14Ms) == .grace(store: "app_store", sandbox: false, funded: true))
    #expect(PlanStanding.grace(store: "app_store", sandbox: false, funded: true).lines == [])
    #expect(page("production", grace, free, nov14Ms) == .grace(store: "app_store", sandbox: false, funded: false))
    #expect(page("production", grace, nil, nov14Ms) == .grace(store: "app_store", sandbox: false, funded: false))
    #expect(PlanStanding.grace(store: "app_store", sandbox: false, funded: false).lines == [retrying])

    #expect(page("production", renewing, one, dec14Ms + 1) == slack(false, true))
    #expect(slack(false, true).lines == [])
    #expect(page("production", renewing, free, dec14Ms + 1) == slack(false, false))
    #expect(slack(false, false).lines == [awaited])
  }

  @Test func theFactsShowTheAIThatIsLeftOnlyWhereThePeriodFundsIt() throws {
    let one = try allowance("one_subscription")
    let renewing = { (slack: Bool, funded: Bool) in
      PlanStanding.activeRenewing(renewsOn: self.dec14Ms, periodEnd: self.dec14Ms, nextCharge: SubscriptionMoney(amount: "12.00", currency: "USD"),
                                  store: "app_store", sandbox: false, renewalSlack: slack, funded: funded)
    }
    let labels = { (standing: PlanStanding) in standing.facts(allowance: one).map(\.label) }
    let ai = { (standing: PlanStanding) in standing.facts(allowance: one).filter { $0.label == "AI allowance" }.map(\.value) }

    #expect(labels(renewing(false, true)) == ["Renews", "Next charge", "AI left", "Billed by"])
    #expect(labels(renewing(true, false)) == ["Renews", "Next charge", "AI allowance", "Billed by"])
    #expect(ai(renewing(true, false)) == ["Free until renewed"])
    #expect(labels(.grace(store: "app_store", sandbox: false, funded: true)) == ["AI left", "Billed by"])
    #expect(ai(.grace(store: "app_store", sandbox: false, funded: false)) == ["Free until paid"])
    #expect(labels(.onHold(store: "app_store", sandbox: false, accessOff: true)) == ["Billed by"])
    #expect(labels(.ownerActive(withoutSubscription: true)) == ["AI left"])
    #expect(PlanStanding.free.facts(allowance: nil) == [])
  }

  @Test func anAccountThatHoldsWindmillOneByItselfReadsActiveBesideASubscriptionThatGrantsNothing() {
    let page = { (windmillOne: Bool, governing: SubscriptionRecord?) in
      self.standing(self.makeResponse(windmillOne: windmillOne, governing: governing), nowMs: self.dec30Ms)
    }
    let expired = makeRecord(state: .expired, autoRenew: false, endedAt: dec14Ms, endReason: "cancelled")
    let revoked = makeRecord(state: .revoked, autoRenew: false, endedAt: dec3Ms)
    let onHold = makeRecord(state: .onHold, autoRenew: true), unknown = makeRecord(state: .unknown("frozen"), autoRenew: true)

    #expect(page(true, nil) == .ownerActive(withoutSubscription: true))
    #expect(page(true, expired) == .ownerActive(withoutSubscription: true))
    #expect(page(true, revoked) == .ownerActive(withoutSubscription: true))
    #expect(page(true, unknown) == .ownerActive(withoutSubscription: false))
    #expect(page(true, onHold) == .onHold(store: "app_store", sandbox: false, accessOff: false))
    #expect(PlanStanding.onHold(store: "app_store", sandbox: false, accessOff: false).lines == [])
    #expect(PlanStanding.ownerActive(withoutSubscription: false).lines == [])

    #expect(page(false, expired) == .ended(endedOn: dec14Ms, reason: "cancelled", store: "app_store"))
    #expect(page(false, revoked) == .refunded(refundedOn: dec3Ms))
    #expect(page(false, unknown) == .free)
    #expect(page(false, onHold) == .onHold(store: "app_store", sandbox: false, accessOff: true))
  }

  @Test func twoSubscriptionsPayTwiceOnlyWhenBothRenewInProduction() {
    let renewing = makeRecord(state: .active, autoRenew: true)
    let other = { (state: SubscriptionState, autoRenew: Bool) in
      self.makeRecord(id: "sub_2", store: "play_store", state: state, autoRenew: autoRenew)
    }
    let pairs: [(String, SubscriptionResponse)] = [
      ("both renewing", makeResponse(windmillOne: true, governing: renewing, others: [other(.active, true)])),
      ("both renewing beside an ended third", makeResponse(windmillOne: true, governing: renewing, others: [other(.active, true), other(.expired, false)])),
      ("other on hold", makeResponse(windmillOne: true, governing: renewing, others: [other(.onHold, true)])),
      ("other paused", makeResponse(windmillOne: true, governing: renewing, others: [other(.paused, true)])),
      ("other in grace", makeResponse(windmillOne: true, governing: renewing, others: [other(.grace, true)])),
      ("other with renewal off", makeResponse(windmillOne: true, governing: renewing, others: [other(.active, false)])),
      ("governing ended", makeResponse(windmillOne: true, governing: makeRecord(state: .expired, autoRenew: false, endedAt: dec3Ms), others: [other(.active, true)])),
      ("governing with renewal off", makeResponse(windmillOne: true, governing: makeRecord(state: .active, autoRenew: false), others: [other(.active, true)])),
      ("sandbox pair", makeResponse(windmillOne: true, environment: "sandbox", governing: renewing, others: [other(.active, true)])),
      ("two others renewing", makeResponse(windmillOne: true, governing: renewing, others: [other(.active, true), other(.active, true)])),
      ("no other", makeResponse(windmillOne: true, governing: renewing)),
      ("no governing", makeResponse(windmillOne: true, others: [other(.active, true)])),
    ]
    #expect(pairs.filter { $0.1.paysTwice }.map(\.0) == ["both renewing", "both renewing beside an ended third"])
  }

  // 35a: Delete account names every subscription that keeps charging, a sandbox one too, so App Review sees what a buyer will.
  @Test func deleteAccountNamesEverySubscriptionThatKeepsCharging() {
    let fact = { (response: SubscriptionResponse) in DeletionPlanFact(readState: .loaded(response)) }
    let play = SubscriptionManage(store: "play_store", url: "https://play.google.com/store/account/subscriptions")

    let twoCharging = fact(makeResponse(
      windmillOne: true,
      governing: makeRecord(store: "play_store", state: .active, autoRenew: true),
      others: [makeRecord(id: "sub_2", store: "app_store", state: .grace, autoRenew: true), makeRecord(id: "sub_3", store: "paddle", state: .expired)],
      manage: play
    ))
    let named = [
      DeletionPlanFact.ChargingSubscription(store: "play_store", manageURL: URL(string: play.url)),
      DeletionPlanFact.ChargingSubscription(store: "app_store", manageURL: nil),
    ]
    #expect(twoCharging == .charging(named))
    #expect(named.map(\.line) == ["Google Play keeps charging until you cancel.", "Apple keeps charging until you cancel."])
    #expect(named.map(\.canManage) == [true, true])

    let sandbox = fact(makeResponse(windmillOne: true, environment: "sandbox", governing: makeRecord(state: .active, autoRenew: true)))
    #expect(sandbox == .charging([DeletionPlanFact.ChargingSubscription(store: "app_store", manageURL: nil)]))

    let paddle = DeletionPlanFact.ChargingSubscription(store: "paddle", manageURL: nil)
    #expect(fact(makeResponse(windmillOne: true, governing: makeRecord(store: "paddle", state: .paused, autoRenew: true))) == .charging([paddle]))
    #expect(paddle.line == "Paddle keeps charging until you cancel.")
    #expect(!paddle.canManage)

    #expect(fact(makeResponse(windmillOne: true, environment: "sandbox", governing: makeRecord(state: .active, autoRenew: false))) == .renewalOff)
    #expect(fact(makeResponse(windmillOne: true, governing: makeRecord(store: "play_store", state: .active, autoRenew: false))) == nil)
    #expect(fact(makeResponse(windmillOne: false, governing: makeRecord(state: .expired, autoRenew: false, endReason: "cancelled"))) == nil)
    #expect(fact(makeResponse(windmillOne: true)) == nil)
  }

  // Delete waits while the plan is read, and says the plan is not known once the read fails.
  @Test func deleteAccountWaitsForThePlanOrSaysItIsNotKnown() {
    let facts = [SubscriptionModel.ReadState.idle, .loading, .unavailable].map { DeletionPlanFact(readState: $0) }
    #expect(facts == [.reading, .reading, .unknown])
    #expect(facts.map { $0?.holdsDelete } == [true, true, false])
    #expect(DeletionPlanFact.renewalOff.holdsDelete == false)
    #expect(DeletionPlanFact.charging([]).holdsDelete == false)
  }

  // A short date ends in a period in several languages, and a sentence that closes on one must not double it.
  @Test func everyDateCarryingMessageReadsWithoutADoubledPeriodInEveryLanguage() throws {
    struct Catalog: Decodable {
      struct Entry: Decodable {
        struct Localization: Decodable {
          struct Unit: Decodable { let value: String }
          let stringUnit: Unit?
        }

        let localizations: [String: Localization]?
      }

      let strings: [String: Entry]
    }
    let app = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
    let catalog = try JSONDecoder().decode(Catalog.self, from: Data(contentsOf: app.appending(path: "Resources/Localizable.xcstrings")))
    let footer = "Cancel anytime in the App Store. Windmill One stays on until %@.", titles = ["Ends %@", "Ended %@", "Refunded %@"]
    var gregorian = Calendar(identifier: .gregorian)
    gregorian.timeZone = utc
    let days = try (1...12).map { month in
      Int64(try #require(gregorian.date(from: DateComponents(year: 2027, month: month, day: 14))).timeIntervalSince1970 * 1000)
    }
    var read: [String] = [], closedByTheDate = Set<String>()
    for language in ["en", "de", "es", "fr", "pt-BR", "ru", "bn", "id"] {
      let written = try ([footer] + titles).map { message in
        language == "en" ? message : try #require(catalog.strings[message]?.localizations?[language]?.stringUnit?.value)
      }
      for region in Locale.Region.isoRegions {
        for calendar in [Calendar.Identifier.gregorian, .islamicUmmAlQura] {
          var phone = Locale.Components(languageCode: Locale.Language(identifier: language).languageCode, languageRegion: region)
          phone.calendar = calendar
          let locale = Locale(app: language, preferred: [language], current: Locale(components: phone))
          for day in days {
            let date = PlanFormat.shortDate(day, locale: locale, timeZone: utc)
            let lines = [PlanFormat.closing(written[0].replacingOccurrences(of: "%@", with: date), on: date)]
              + written.dropFirst().map { $0.replacingOccurrences(of: "%@", with: date) }
            read += lines.filter { $0.contains("..") || $0.contains("%") }.map { "\(language)_\(region.identifier) \(calendar): \($0)" }
            if written[0].replacingOccurrences(of: "%@", with: date).contains("..") { closedByTheDate.insert("\(language)_\(region.identifier)") }
          }
        }
      }
    }
    #expect(read == [])
    #expect(closedByTheDate.isSuperset(of: ["en_HU", "en_CZ", "en_SA", "es_PE", "es_CL", "es_CO", "id_CZ"]))

    let renewing = PlanStanding.activeRenewing(renewsOn: dec14Ms, periodEnd: dec14Ms, nextCharge: nil, store: "app_store", sandbox: false,
                                                       renewalSlack: false, funded: true)
    let hungary = Locale(app: "en", preferred: ["en"], current: Locale(identifier: "en_HU"))
    #expect(PlanFormat.shortDate(dec14Ms, locale: hungary, timeZone: utc) == "Dec 14.")
    #expect(renewing.manageFooter(locale: hungary, timeZone: utc) == "Cancel anytime in the App Store. Windmill One stays on until Dec 14.")
    #expect(renewing.manageFooter(locale: usLocale, timeZone: utc) == "Cancel anytime in the App Store. Windmill One stays on until Dec 14.")
  }

  // You's row says what the account holds where that is news, asks for the person where something waits on them, and names
  // the plan alone to an account that cannot buy one (Shell · iOS S.13).
  @Test func windmillOnesRowOfYouSaysWhatTheAccountHoldsAndWhatWaitsOnThePerson() {
    let row = { (standing: PlanStanding, progress: PurchaseProgress, canBuy: Bool, paysTwice: Bool) in
      WindmillOneLine(WindmillOneState(standing: standing, progress: progress, canBuy: canBuy), paysTwice: paysTwice, locale: self.usLocale)
    }
    let renewing = { (renewalSlack: Bool) in
      PlanStanding.activeRenewing(renewsOn: self.dec14Ms, periodEnd: self.dec14Ms, nextCharge: nil, store: "app_store", sandbox: false,
                                  renewalSlack: renewalSlack, funded: true)
    }
    let ended = PlanStanding.ended(endedOn: dec14Ms, reason: "cancelled", store: "app_store")
    // Noon UTC is the fourteenth in every time zone these tests run in.
    let noonDec14Ms = dec14Ms + 12 * 3_600_000

    #expect(row(renewing(false), .idle, false, false) == .gives(on: true))
    #expect(row(.ownerActive(withoutSubscription: true), .idle, false, false) == .gives(on: true))
    #expect(row(.free, .idle, true, false) == .gives(on: false))
    #expect(row(ended, .idle, true, false) == .gives(on: false))

    #expect(row(renewing(true), .idle, false, false) == .stands("Renewing"))
    #expect(row(.activeEnds(endsOn: noonDec14Ms, store: "app_store", sandbox: false), .idle, false, false) == .stands("Ends Dec 14"))
    #expect(row(.paused(store: "play_store", sandbox: false), .idle, false, false) == .stands("Paused"))
    #expect(row(.free, .received, false, false) == .stands("Confirming"))

    #expect(row(.grace(store: "app_store", sandbox: false, funded: false), .idle, false, true) == .needsYou("Payment didn’t go through"))
    #expect(row(.onHold(store: "app_store", sandbox: false, accessOff: true), .idle, false, false) == .needsYou("Payment didn’t go through"))
    #expect(row(.free, .notAdded, false, false) == .needsYou("Couldn’t add your purchase"))
    #expect(row(renewing(false), .idle, false, true) == .needsYou("You’re paying twice"))

    #expect(row(.free, .idle, false, false) == .plan("Free"))
    #expect(row(.refunded(refundedOn: dec14Ms), .idle, false, false) == .plan("Free"))
    #expect(row(.loading, .idle, false, false) == .plan(nil))
    #expect(row(.unavailable, .idle, false, false) == .plan("Couldn’t load"))
  }

  @Test func allowanceIsTheAiServicesAnswerReadUnderANewPassEachReadAndClearsOnAccountChange() async throws {
    let door = PlayedAiDoor(allowance: try Contract.allowance("one_subscription"))
    let reader = AiAllowanceReader(transport: door, use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"),
                                   telemetry: NoopTelemetry())
    let model = await makeModel(response: makeResponse(windmillOne: true), allowanceReader: reader, latestTx: 42)
    #expect(model.allowance == AiAllowance(code: "ok", currency: "USD", period: "billing_period", tier: "one", configured: true, limit: "7",
                                           used: "0.1", reserved: "0.2", remaining: "6.7", resetsAtMs: 1_802_592_000_000, budgetResetsAtMs: nil))
    #expect(await model.latestTransactionID() == 42)

    await model.refreshAllowance()
    #expect(door.paths == ["POST /v1/ai/passes", "GET /v1/allowance", "POST /v1/ai/passes", "GET /v1/allowance"])
    #expect(door.requests.map { $0.headers["Authorization"] } == ["Bearer tok-1", "Bearer played-pass", "Bearer tok-1", "Bearer played-pass"])
    #expect(try JSON(parsing: try #require(door.requests[0].body)) == ["client": "ios", "use": "gym.coach", "version": 1])

    model.accountChanged(to: nil)
    #expect(model.allowance == nil)
  }

  @Test func coachRecoveryOffersWindmillOneOnlyWhenSignedInAndCanBuy() {
    let shortfall = CoachTurnRefusal.shortfall(.spent)
    #expect(shortfall.recovery(anonymous: true, canBuyWindmillOne: false) == .signIn)
    #expect(shortfall.recovery(anonymous: true, canBuyWindmillOne: true) == .signIn)
    #expect(shortfall.recovery(anonymous: false, canBuyWindmillOne: false) == nil)
    #expect(shortfall.recovery(anonymous: false, canBuyWindmillOne: true) == .windmillOne)
    #expect(CoachRecovery.windmillOne.title == "Get Windmill One")
    #expect(CoachRecovery.windmillOne.identifier == "coach-windmill-one")
  }

  @Test func allowanceReadFailureShowsNoAllowanceAndTellsWhatFailedByTheDoorItReached() async throws {
    typealias Event = SpyTelemetry.Event
    typealias Failure = SpyTelemetry.Failure
    let metric = { (door: [String: String], outcome: [String: String]) in
      Event(name: "api_request_failed", properties: door.merging(outcome) { $1 }.merging(["operation": "subscription.read"]) { $1 })
    }
    let issue = { (kind: String, door: [String: String]) in Failure(operation: "subscription.read", kind: kind, properties: door) }
    let read = ["method": "GET", "route": "/v1/allowance"]
    let pass = ["method": "POST", "route": "/v1/ai"]
    let cases: [(String, pass: PlayedAiDoor.Answer?, allowance: PlayedAiDoor.Answer, events: [Event], failures: [Failure])] = [
      ("the pass door cannot be reached", .offline, .offline, [metric(pass, ["failure_kind": "offline"])], []),
      ("the AI service cannot be reached", nil, .offline, [metric(read, ["failure_kind": "offline"])], []),
      ("the session lapsed", PlayedAiDoor.passRefused("unauthenticated", status: 401), .offline,
       [metric(pass, ["failure_kind": "http", "status": "401"])], []),
      ("the pass door is unavailable", PlayedAiDoor.passRefused("unavailable", status: 503), .offline,
       [metric(pass, ["failure_kind": "refusal", "status": "503"])], []),
      ("the service limits the rate", nil, try Contract.refused("rate_limited"), [metric(read, ["failure_kind": "http", "status": "429"])], []),
      ("the service's ledger is unavailable", nil, try Contract.refused("accounting_unavailable"),
       [metric(read, ["failure_kind": "refusal", "status": "503"])], []),
      ("the service answers no allowance", nil, .json(["status": "ok"], status: 200), [], [issue("wire", read.merging(["status": "200"]) { $1 })]),
      ("a proxy's page stands in for the pass door", .page(status: 502), .offline, [], [issue("proxy-5xx", pass.merging(["status": "502"]) { $1 })]),
      ("the pass door fails with no refusal", .json(["error": "Internal error"], status: 500), .offline,
       [], [issue("proxy-5xx", pass.merging(["status": "500"]) { $1 })]),
      ("a proxy's page stands in for the AI service", nil, .page(status: 502), [], [issue("proxy-5xx", read.merging(["status": "502"]) { $1 })]),
      ("the AI service fails with no refusal", nil, .json(["error": "Internal error"], status: 500),
       [], [issue("proxy-5xx", read.merging(["status": "500"]) { $1 })]),
      ("this Windmill runs no AI", .json([:], status: 404), .offline, [], []),
    ]
    for (name, passAnswer, allowanceAnswer, events, failures) in cases {
      let door = PlayedAiDoor(allowance: allowanceAnswer)
      if let passAnswer { door.passes = [passAnswer] }
      let telemetry = SpyTelemetry()
      let reader = AiAllowanceReader(transport: door, use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"),
                                     telemetry: telemetry)
      let model = await makeModel(response: makeResponse(windmillOne: true), allowanceReader: reader)
      #expect(model.allowance == nil, "\(name)")
      #expect(telemetry.events == events, "\(name)")
      #expect(telemetry.failures == failures, "\(name)")
    }
  }

  @Test func aWindmillOneAccountTheServiceStillReadsAsFreeIsReadAgainUntilItsGrantArrives() async throws {
    let renewing = makeResponse(windmillOne: true, governing: makeRecord(state: .active, autoRenew: true, accessUntil: dec14Ms, nextChargeAt: dec14Ms))
    let session = SubscriptionSession(accountId: UUID().uuidString.lowercased(), token: SessionToken("tok-1"))
    let waits = SyncBox<[Duration]>([])

    // Just after a purchase the service holds no grant yet: the page shows no slack, and settles once the grant arrives.
    let arriving = PlayedAiDoor(allowance: try Contract.allowance("one_without_grant"))
    arriving.allowances = [try Contract.allowance("one_without_grant"), try Contract.allowance("one_subscription")]
    let model = SubscriptionModel(
      store: StubStore(sandbox: false),
      transport: StubTransport(response: renewing),
      allowanceReader: AiAllowanceReader(transport: arriving, use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"),
                                         telemetry: NoopTelemetry()),
      session: { session },
      sleep: { wait in waits.withLock { $0.append(wait) } }
    )
    await model.refresh()
    #expect(PlanStanding(readState: model.readState, allowance: model.allowance, nowMs: nov14Ms)
      == .activeRenewing(renewsOn: dec14Ms, periodEnd: dec14Ms, nextCharge: renewing.governing?.nextCharge, store: "app_store", sandbox: false, renewalSlack: false, funded: false))
    await model.refreshAllowance()
    #expect(model.allowance?.tier == "one")
    #expect(waits.withLock { $0 } == [.seconds(2)])
    #expect(arriving.paths == ["POST /v1/ai/passes", "GET /v1/allowance", "POST /v1/ai/passes", "GET /v1/allowance"])

    // A grant that never arrives is read three times more, then left as the service answers it.
    waits.withLock { $0 = [] }
    let absent = PlayedAiDoor(allowance: try Contract.allowance("one_without_grant"))
    let waiting = SubscriptionModel(
      store: StubStore(sandbox: false),
      transport: StubTransport(response: renewing),
      allowanceReader: AiAllowanceReader(transport: absent, use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"),
                                         telemetry: NoopTelemetry()),
      session: { session },
      sleep: { wait in waits.withLock { $0.append(wait) } }
    )
    await waiting.refresh()
    await waiting.refreshAllowance()
    #expect(waiting.allowance?.tier == "free")
    #expect(waits.withLock { $0 } == [.seconds(2), .seconds(5), .seconds(15)])
    #expect(absent.paths.count == 8)

    // An account without Windmill One reads free once.
    let free = PlayedAiDoor(allowance: try Contract.allowance("free"))
    let unpaid = await makeModel(response: makeResponse(windmillOne: false),
                                 allowanceReader: AiAllowanceReader(transport: free, use: AiUse(name: GymProfile.name, version: GymProfile.version,
                                                                                                label: "coach"), telemetry: NoopTelemetry()))
    #expect(unpaid.allowance?.tier == "free")
    #expect(free.paths == ["POST /v1/ai/passes", "GET /v1/allowance"])
  }

  @Test func acceptedClaimClearsStaleFreeAllowanceAndPendingCompletesInBackground() async throws {
    let accountUUID = UUID()
    let tx = StoreVerifiedTransaction(
      id: 99,
      originalID: 99,
      productID: SubscriptionWire.productID,
      environment: "production",
      appAccountToken: accountUUID,
      jwsRepresentation: "header.payload.sig",
      finish: {}
    )
    let activeResp = makeResponse(windmillOne: true, governing: makeRecord(state: .active, autoRenew: true, accessUntil: dec14Ms, nextChargeAt: dec14Ms))
    let freeResp = makeResponse(windmillOne: false, purchasable: ["app_store"])
    let transport = StubTransport(response: freeResp, claimOutcome: .accepted(activeResp))
    let store = StubStore(sandbox: false, purchaseResult: .verified(tx))
    let model = SubscriptionModel(
      store: store,
      transport: transport,
      allowanceReader: AiAllowanceReader(transport: PlayedAiDoor(allowance: try Contract.allowance("free")),
                                         use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"), telemetry: NoopTelemetry()),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok-1")) }
    )
    await model.refresh()
    await model.refreshAllowance()
    #expect(model.allowance?.tier == "free")

    await model.buy()
    #expect(model.activityState == .bought)
    #expect(model.windmillOne == true)
    #expect(model.allowance == nil)
    #expect(
      PlanStanding(readState: model.readState, allowance: model.allowance, nowMs: nov14Ms)
        == .activeRenewing(renewsOn: dec14Ms, periodEnd: dec14Ms, nextCharge: activeResp.governing?.nextCharge, store: "app_store", sandbox: false, renewalSlack: false, funded: false)
    )

    // Ask to Buy .pending transitions to .bought when Transaction.updates delivers accepted claim.
    let pendingStore = StubStore(sandbox: false, purchaseResult: .pending)
    let pendingTransport = StubTransport(response: freeResp, claimOutcome: .accepted(activeResp))
    let pendingModel = SubscriptionModel(
      store: pendingStore,
      transport: pendingTransport,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok-1")) }
    )
    pendingModel.start()
    await pendingModel.refresh()
    await pendingModel.buy()
    #expect(pendingModel.activityState == .pending)
    await pendingStore.yieldUpdate(tx)
    await pendingStore.finishUpdates()
    await pendingModel.updatesTask?.value
    #expect(pendingModel.activityState == .bought)
    #expect(pendingModel.windmillOne == true)
  }

  @Test func claimUnavailableBlocksBuySurvivesClearAndResolvesToConfirming() async {
    let accountUUID = UUID()
    let tx = StoreVerifiedTransaction(
      id: 101,
      originalID: 101,
      productID: SubscriptionWire.productID,
      environment: "production",
      appAccountToken: accountUUID,
      jwsRepresentation: "header.payload.sig",
      finish: {}
    )
    let freeResp = makeResponse(windmillOne: false, purchasable: ["app_store"])
    let transport = StubTransport(response: freeResp, claimOutcome: .unavailable)
    let store = StubStore(sandbox: false, purchaseResult: .verified(tx))
    let model = SubscriptionModel(
      store: store,
      transport: transport,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok-1")) }
    )
    await model.refresh()
    await model.buy()
    #expect(model.activityState == .claimUnavailable)
    #expect(!model.canBuyAppStore)
    #expect(WindmillOneState(model, nowMs: nov14Ms) == WindmillOneState(standing: .free, progress: .received, canBuy: false))
    #expect(WindmillOneState(model, nowMs: nov14Ms).band == .progress)
    model.clearActivityState()
    #expect(model.activityState == .claimUnavailable)
    #expect(!model.canBuyAppStore)
  }
}
