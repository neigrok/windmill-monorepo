import Foundation
import SyncEngine
import Testing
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
    endedAt: Int64? = nil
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
      endReason: nil
    )
  }

  private func makeResponse(
    windmillOne: Bool = false,
    environment: String = "production",
    allowlisted: Bool = false,
    governing: SubscriptionRecord? = nil,
    others: [SubscriptionRecord] = [],
    manage: SubscriptionManage? = nil,
    purchasable: [String] = []
  ) -> SubscriptionResponse {
    SubscriptionResponse(
      windmillOne: windmillOne,
      environment: environment,
      allowlisted: allowlisted,
      plan: windmillOne ? "one" : nil,
      accessUntil: governing?.accessUntil,
      governing: governing,
      others: others,
      manage: manage,
      purchasable: purchasable,
      offer: purchasable.isEmpty ? nil : SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD"))
    )
  }

  private func makeAllowance(
    tier: String = "windmill_one",
    configured: Bool = true,
    limit: String? = "7.000000000",
    remaining: String = "4.200000000"
  ) -> AiAllowance {
    AiAllowance(
      code: "ok",
      currency: "USD",
      period: "billing_period",
      tier: tier,
      configured: configured,
      limit: limit,
      used: "2.800000000",
      reserved: "0",
      remaining: remaining,
      resetsAtMs: dec14Ms,
      budgetResetsAtMs: nil
    )
  }

  private actor StubTransport: SubscriptionTransport {
    var response: SubscriptionResponse
    var allowance: AiAllowance?
    var allowanceError: (any Error)?

    init(response: SubscriptionResponse, allowance: AiAllowance? = nil, allowanceError: (any Error)? = nil) {
      self.response = response
      self.allowance = allowance
      self.allowanceError = allowanceError
    }

    func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse { response }

    func fetchAllowance(token: SessionToken) async throws -> AiAllowance {
      if let allowanceError { throw allowanceError }
      guard let allowance else { throw SubscriptionTransportError.unconfigured }
      return allowance
    }

    func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
      .accepted(response)
    }
  }

  private actor StubStore: SubscriptionStore {
    let sandbox: Bool?
    let latestTx: UInt64?

    init(sandbox: Bool? = false, latestTx: UInt64? = nil) {
      self.sandbox = sandbox
      self.latestTx = latestTx
    }

    func isSandboxBuild() async -> Bool? { sandbox }
    func loadProduct(id: String) async throws -> StoreProduct {
      StoreProduct(id: id, displayName: "Windmill One", displayPrice: "$12.00", subscriptionPeriod: .init(unit: .month, value: 1))
    }
    func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult { .userCancelled }
    func syncAppStore() async throws {}
    func currentEntitlements() async -> [StoreVerifiedTransaction] { [] }
    func unfinishedTransactions() async -> [StoreVerifiedTransaction] { [] }
    nonisolated func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> { AsyncStream { $0.finish() } }
    func latestTransactionID(for productID: String) async -> UInt64? { latestTx }
  }

  private func makeModel(
    response: SubscriptionResponse,
    allowance: AiAllowance? = nil,
    sandbox: Bool? = false,
    signedIn: Bool = true,
    latestTx: UInt64? = nil
  ) async -> SubscriptionModel {
    let id = UUID().uuidString.lowercased()
    let session: SubscriptionSession? = signedIn ? SubscriptionSession(accountId: id, token: SessionToken("tok-1")) : nil
    let model = SubscriptionModel(
      store: StubStore(sandbox: sandbox, latestTx: latestTx),
      transport: StubTransport(response: response, allowance: allowance),
      session: { session }
    )
    if signedIn {
      await model.refresh()
      await model.refreshAllowance()
    }
    return model
  }

  @Test func formattersRenderStoreNamesPeriodsDatesMoneyAndAllowance() {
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
    #expect(PlanFormat.allowanceLeft(makeAllowance(), locale: usLocale) == "$4.20 of $7.00")
    #expect(PlanFormat.allowanceLeft(makeAllowance(configured: false), locale: usLocale) == nil)
    #expect(PlanFormat.allowanceLeft(makeAllowance(limit: nil), locale: usLocale) == nil)
  }

  @Test func planPagePresentationCoversEverySpecStateAndRenewalSlack() {
    #expect(PlanPagePresentation.resolve(readState: .loading, activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms) == .loading)
    #expect(PlanPagePresentation.resolve(readState: .unavailable, activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms) == .unavailable)
    #expect(PlanPagePresentation.resolve(readState: .unavailable, activityState: .confirming, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms) == .confirming)

    let active = makeRecord(state: .active, autoRenew: true, accessUntil: dec14Ms, nextChargeAt: dec14Ms)
    let activeResp = makeResponse(windmillOne: true, governing: active)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(activeResp), activityState: .idle, allowance: makeAllowance(), canBuyAppStore: false, nowMs: nov14Ms)
        == .activeRenewing(renewsOn: dec14Ms, nextCharge: active.nextCharge, store: "app_store", sandbox: false, renewalSlack: false)
    )
    // 33a': renewal slack when clock passes nextChargeAt or allowance fell back to free tier while renewing.
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(activeResp), activityState: .idle, allowance: makeAllowance(), canBuyAppStore: false, nowMs: dec14Ms + 1)
        == .activeRenewing(renewsOn: dec14Ms, nextCharge: active.nextCharge, store: "app_store", sandbox: false, renewalSlack: true)
    )
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(activeResp), activityState: .idle, allowance: makeAllowance(tier: "free"), canBuyAppStore: false, nowMs: nov14Ms)
        == .activeRenewing(renewsOn: dec14Ms, nextCharge: active.nextCharge, store: "app_store", sandbox: false, renewalSlack: true)
    )

    let cancelled = makeRecord(state: .active, autoRenew: false, accessUntil: dec14Ms)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: true, governing: cancelled)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .activeEnds(endsOn: dec14Ms, store: "app_store", sandbox: false)
    )

    let grace = makeRecord(state: .grace, autoRenew: true, accessUntil: dec30Ms, graceEndsAt: dec30Ms)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: true, governing: grace)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .grace(accessUntil: dec30Ms, store: "app_store", sandbox: false)
    )

    let onHold = makeRecord(state: .onHold, autoRenew: true)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false, governing: onHold)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .onHold(store: "app_store", sandbox: false)
    )

    let paused = makeRecord(store: "play_store", state: .paused, autoRenew: true)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false, governing: paused)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .paused(store: "play_store", sandbox: false)
    )

    let expired = makeRecord(state: .expired, autoRenew: false, endedAt: dec14Ms)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false, governing: expired, purchasable: ["app_store"])), activityState: .idle, allowance: nil, canBuyAppStore: true, nowMs: dec30Ms)
        == .ended(endedOn: dec14Ms, canSubscribeAgain: true)
    )
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false, governing: expired)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: dec30Ms)
        == .ended(endedOn: dec14Ms, canSubscribeAgain: false)
    )

    let revoked = makeRecord(state: .revoked, autoRenew: false, endedAt: dec3Ms)
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false, governing: revoked, purchasable: ["app_store"])), activityState: .idle, allowance: nil, canBuyAppStore: true, nowMs: dec14Ms)
        == .refunded(refundedOn: dec3Ms, canSubscribeAgain: true)
    )

    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: true)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .ownerActive
    )
    #expect(
      PlanPagePresentation.resolve(readState: .loaded(makeResponse(windmillOne: false)), activityState: .idle, allowance: nil, canBuyAppStore: false, nowMs: nov14Ms)
        == .free(canSubscribe: false)
    )
  }

  @Test func youPlanRowValueAndBuySheetRoutingRespectInv12() async {
    let freeClosed = await makeModel(response: makeResponse(windmillOne: false, purchasable: []))
    #expect(freeClosed.youPlanRowValue(locale: usLocale) == "Free")
    #expect(!freeClosed.opensBuySheetFromYou)

    let freeOpen = await makeModel(response: makeResponse(windmillOne: false, purchasable: ["app_store"]))
    #expect(freeOpen.youPlanRowValue(locale: usLocale) == "Free")
    #expect(freeOpen.opensBuySheetFromYou)

    let active = await makeModel(response: makeResponse(windmillOne: true, governing: makeRecord(state: .active, autoRenew: true)))
    #expect(active.youPlanRowValue(locale: usLocale) == "Windmill One")
    #expect(!active.opensBuySheetFromYou)

    let grace = await makeModel(response: makeResponse(windmillOne: true, governing: makeRecord(state: .grace, autoRenew: true)))
    #expect(grace.youPlanRowValue(locale: usLocale) == "Payment issue")

    let paused = await makeModel(response: makeResponse(windmillOne: false, governing: makeRecord(store: "play_store", state: .paused, autoRenew: true)))
    #expect(paused.youPlanRowValue(locale: usLocale) == "Paused")

    let owner = await makeModel(response: makeResponse(windmillOne: true))
    #expect(owner.youPlanRowValue(locale: usLocale) == "Windmill One")
    #expect(!owner.opensBuySheetFromYou)
  }

  @Test func autoRenewingDetectionCoversGoverningAndOthersOnlyInProduction() async {
    let renewingProd = await makeModel(response: makeResponse(windmillOne: true, environment: "production", governing: makeRecord(state: .active, autoRenew: true)))
    #expect(renewingProd.hasAutoRenewingSubscription)

    let cancelledProd = await makeModel(response: makeResponse(windmillOne: true, environment: "production", governing: makeRecord(state: .active, autoRenew: false)))
    #expect(!cancelledProd.hasAutoRenewingSubscription)

    let otherRenewing = await makeModel(response: makeResponse(
      windmillOne: true,
      environment: "production",
      governing: makeRecord(id: "sub_1", state: .active, autoRenew: false),
      others: [makeRecord(id: "sub_2", state: .active, autoRenew: true)]
    ))
    #expect(otherRenewing.hasAutoRenewingSubscription)
    #expect(otherRenewing.liveOtherSubscriptions.count == 1)

    let renewingSandbox = await makeModel(response: makeResponse(windmillOne: true, environment: "sandbox", allowlisted: true, governing: makeRecord(state: .active, autoRenew: true)), sandbox: true)
    #expect(!renewingSandbox.hasAutoRenewingSubscription)

    let expired = await makeModel(response: makeResponse(windmillOne: false, environment: "production", governing: makeRecord(state: .expired, autoRenew: false)))
    #expect(!expired.hasAutoRenewingSubscription)
  }

  @Test func allowanceFetchesAndClearsOnAccountChange() async {
    let allowance = makeAllowance()
    let model = await makeModel(response: makeResponse(windmillOne: true), allowance: allowance, latestTx: 42)
    #expect(model.allowance == allowance)
    #expect(await model.latestTransactionID() == 42)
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
}
