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
    var claimOutcome: AppStoreClaimOutcome?

    init(
      response: SubscriptionResponse,
      allowance: AiAllowance? = nil,
      allowanceError: (any Error)? = nil,
      claimOutcome: AppStoreClaimOutcome? = nil
    ) {
      self.response = response
      self.allowance = allowance
      self.allowanceError = allowanceError
      self.claimOutcome = claimOutcome
    }

    func setResponse(_ next: SubscriptionResponse) { response = next }
    func setAllowanceError(_ next: (any Error)?) { allowanceError = next }
    func setClaimOutcome(_ next: AppStoreClaimOutcome?) { claimOutcome = next }

    func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse { response }

    func fetchAllowance(token: SessionToken) async throws -> AiAllowance {
      if let allowanceError { throw allowanceError }
      guard let allowance else { throw SubscriptionTransportError.unconfigured }
      return allowance
    }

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
    struct Event { let name: String; let properties: [String: String] }
    struct Failure { let operation: String; let kind: String; let properties: [String: String] }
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

  @Test func autoRenewingTargetPicksRenewingStoreAndValidatesManageStore() async {
    // Governing is cancelled App Store; others holds renewing Google Play with matching manage URL.
    let playManage = SubscriptionManage(store: "play_store", url: "https://play.google.com/store/account/subscriptions")
    let modelPlay = await makeModel(response: makeResponse(
      windmillOne: true,
      environment: "production",
      governing: makeRecord(id: "sub_1", store: "app_store", state: .active, autoRenew: false),
      others: [makeRecord(id: "sub_2", store: "play_store", state: .active, autoRenew: true)],
      manage: playManage
    ))
    let targetPlay = modelPlay.autoRenewingProductionSubscription
    #expect(targetPlay?.store == "play_store")
    #expect(targetPlay?.manageURL == URL(string: playManage.url))
    #expect(targetPlay?.canManage == true)

    // Renewing Google Play with no matching manage URL cannot show a dead manage button.
    let modelPlayNoURL = await makeModel(response: makeResponse(
      windmillOne: true,
      environment: "production",
      governing: makeRecord(id: "sub_1", store: "play_store", state: .active, autoRenew: true),
      manage: SubscriptionManage(store: "app_store", url: "https://apps.apple.com/account/subscriptions")
    ))
    let targetNoURL = modelPlayNoURL.autoRenewingProductionSubscription
    #expect(targetNoURL?.store == "play_store")
    #expect(targetNoURL?.manageURL == nil)
    #expect(targetNoURL?.canManage == false)
    #expect(modelPlayNoURL.manageURL(for: "play_store") == nil)
    #expect(modelPlayNoURL.manageURL(for: "app_store") != nil)
  }

  @Test func allowanceReadFailureReportsTelemetryAndSentryByErrorKind() async {
    let accountId = UUID().uuidString.lowercased()
    let transport = StubTransport(response: makeResponse(windmillOne: true), allowanceError: SubscriptionTransportError.offline)
    let telemetry = SpyTelemetry()
    let model = SubscriptionModel(
      store: StubStore(sandbox: false),
      transport: transport,
      telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountId, token: SessionToken("tok-1")) }
    )

    // Offline and 429 emit api_request_failed on /v1/ai without Sentry issues.
    await model.refreshAllowance()
    #expect(telemetry.failures.isEmpty)
    #expect(telemetry.events.contains {
      $0.name == "api_request_failed"
        && $0.properties["operation"] == "subscription.read"
        && $0.properties["route"] == "/v1/ai"
        && $0.properties["failure_kind"] == "offline"
    })

    await transport.setAllowanceError(SubscriptionTransportError.http(status: 429))
    await model.refreshAllowance()
    #expect(telemetry.failures.isEmpty)
    #expect(telemetry.events.contains {
      $0.name == "api_request_failed"
        && $0.properties["route"] == "/v1/ai"
        && $0.properties["status"] == "429"
    })

    // Unexpected 503 reports to Sentry under subscription.read on /v1/ai.
    await transport.setAllowanceError(SubscriptionTransportError.http(status: 503))
    await model.refreshAllowance()
    #expect(telemetry.failures.count == 1)
    #expect(telemetry.failures[0].operation == "subscription.read")
    #expect(telemetry.failures[0].properties["route"] == "/v1/ai")
    #expect(telemetry.failures[0].properties["status"] == "503")

    // Unconfigured transport stays silent.
    await transport.setAllowanceError(SubscriptionTransportError.unconfigured)
    let beforeEvents = telemetry.events.count
    let beforeFailures = telemetry.failures.count
    await model.refreshAllowance()
    #expect(telemetry.events.count == beforeEvents)
    #expect(telemetry.failures.count == beforeFailures)
  }

  @Test func acceptedClaimClearsStaleFreeAllowanceAndPendingCompletesInBackground() async {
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
    let transport = StubTransport(response: freeResp, allowance: makeAllowance(tier: "logged_in"), claimOutcome: .accepted(activeResp))
    let store = StubStore(sandbox: false, purchaseResult: .verified(tx))
    let model = SubscriptionModel(
      store: store,
      transport: transport,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok-1")) }
    )
    await model.refresh()
    await model.refreshAllowance()
    #expect(model.allowance?.tier == "logged_in")

    await model.buy()
    #expect(model.activityState == .bought)
    #expect(model.windmillOne == true)
    #expect(model.allowance == nil)
    #expect(
      PlanPagePresentation.resolve(readState: model.readState, activityState: model.activityState, allowance: model.allowance, canBuyAppStore: model.canBuyAppStore, nowMs: nov14Ms)
        == .activeRenewing(renewsOn: dec14Ms, nextCharge: activeResp.governing?.nextCharge, store: "app_store", sandbox: false, renewalSlack: false)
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
    #expect(model.youPlanRowValue(locale: usLocale) == "Confirming")
    #expect(
      PlanPagePresentation.resolve(readState: model.readState, activityState: model.activityState, allowance: nil, canBuyAppStore: model.canBuyAppStore, nowMs: nov14Ms)
        == .confirming
    )
    model.clearActivityState()
    #expect(model.activityState == .claimUnavailable)
    #expect(!model.canBuyAppStore)
  }
}
