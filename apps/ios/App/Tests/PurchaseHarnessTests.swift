#if DEBUG
import Foundation
import SyncEngine
import Testing
@testable import Windmill

@Suite @MainActor struct PurchaseHarnessTests {
  static let openAllowlistedResponse = SubscriptionResponse(
    windmillOne: false,
    environment: "production",
    allowlisted: true,
    plan: nil,
    accessUntil: nil,
    governing: nil,
    others: [],
    manage: nil,
    purchasable: ["app_store"],
    offer: SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD"))
  )

  static let activeResponse = SubscriptionResponse(
    windmillOne: true,
    environment: "sandbox",
    allowlisted: true,
    plan: "windmill_one",
    accessUntil: 1_799_766_300_000,
    governing: nil,
    others: [],
    manage: SubscriptionManage(store: "app_store", url: "https://apps.apple.com/account/subscriptions"),
    purchasable: [],
    offer: nil
  )

  @Test func launchArgumentGatesTheHarness() {
    #expect(!PurchaseHarness.isEnabled(arguments: ["Windmill"]))
    #expect(!PurchaseHarness.isEnabled(arguments: ["Windmill", "-model-server"]))
    #expect(PurchaseHarness.isEnabled(arguments: ["Windmill", "-windmill-one-purchase-harness"]))
  }

  @Test func accountIDMustBeASignedInUUID() {
    let id = UUID()
    #expect(PurchaseHarness.parseAccountID(nil) == .failure(.signedOut))
    #expect(PurchaseHarness.parseAccountID("") == .failure(.signedOut))
    #expect(PurchaseHarness.parseAccountID("model-sam@example.com") == .failure(.invalidUUID("model-sam@example.com")))
    #expect(PurchaseHarness.parseAccountID(id.uuidString.lowercased()) == .success(id))
  }

  @Test func harnessDrivesFullBuyAndClaimLoopThroughSubscriptionModelAndPrintsJWS() async {
    let accountUUID = UUID()
    let jws = "eyJhbGciOiJFUzI1NiJ9.eyJ0cmFuc2FjdGlvbklkIjoiMSJ9.signature"
    let finished = FinishCounter()
    var printed: [String] = []

    let store = FakeSubscriptionStore(sandboxBuild: true)
    let tx = StoreVerifiedTransaction(
      id: 2_000_000_123,
      originalID: 2_000_000_123,
      productID: PurchaseHarness.productID,
      environment: "Sandbox",
      appAccountToken: accountUUID,
      jwsRepresentation: jws,
      finish: { finished.increment() }
    )
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }

    let transport = FakeSubscriptionTransport()
    transport.state.withLock {
      $0.fetchResults = [.success(Self.openAllowlistedResponse)]
      $0.claimResults = [.success(.accepted(Self.activeResponse))]
    }

    let subscription = SubscriptionModel(
      store: store,
      transport: transport,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("session-tok")) },
      sleep: { _ in }
    )
    let harness = PurchaseHarnessModel(subscription: subscription, printJWS: { printed.append($0) })

    await harness.refresh()
    #expect(harness.canPurchase)
    #expect(harness.buyBlockedReason == nil)
    #expect(subscription.product?.id == PurchaseHarness.productID)

    await harness.purchase()
    #expect(printed == [jws])
    #expect(finished.value == 1)
    #expect(subscription.activityState == .bought)
    #expect(subscription.windmillOne == true)
    #expect(harness.lastVerifiedTransaction?.jwsRepresentation == jws)

    harness.printCurrentJWS()
    #expect(printed == [jws, jws])
  }

  @Test func harnessExplainsINV12BlockAndAccountChangeClearsVerifiedTransaction() async {
    let firstAccount = UUID(), secondAccount = UUID()
    let session = SyncBox<SubscriptionSession?>(nil)

    let store = FakeSubscriptionStore(sandboxBuild: true)
    let transport = FakeSubscriptionTransport()
    let subscription = SubscriptionModel(
      store: store,
      transport: transport,
      session: { session.withLock { $0 } },
      sleep: { _ in }
    )
    let harness = PurchaseHarnessModel(subscription: subscription, printJWS: { _ in })

    #expect(!harness.canPurchase)
    #expect(harness.buyBlockedReason == PurchaseHarness.AccountProblem.signedOut.message)

    // Non-allowlisted sandbox account is blocked by INV-12.
    session.withLock { $0 = SubscriptionSession(accountId: firstAccount.uuidString.lowercased(), token: SessionToken("tok-1")) }
    harness.resetForAccountChange()
    let notAllowlisted = SubscriptionResponse(
      windmillOne: false, environment: "production", allowlisted: false, plan: nil,
      accessUntil: nil, governing: nil, others: [], manage: nil, purchasable: ["app_store"],
      offer: SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD"))
    )
    transport.state.withLock { $0.fetchResults = [.success(notAllowlisted)] }
    await harness.refresh()
    #expect(!harness.canPurchase)
    #expect(harness.buyBlockedReason == "Sandbox build requires an allowlisted account (INV-12).")

    // Allowlisted purchase captures JWS; switching account clears it and resets model.
    transport.state.withLock {
      $0.fetchResults = [.success(Self.openAllowlistedResponse)]
      $0.claimResults = [.success(.accepted(Self.activeResponse))]
    }
    let (tx, _) = SubscriptionModelTests.makeTransaction(appAccountToken: firstAccount, jws: "header.payload.sig")
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    await harness.refresh()
    await harness.purchase()
    harness.copiedJWS = true
    #expect(harness.lastVerifiedTransaction != nil)

    session.withLock { $0 = SubscriptionSession(accountId: secondAccount.uuidString.lowercased(), token: SessionToken("tok-2")) }
    harness.resetForAccountChange()
    #expect(harness.lastVerifiedTransaction == nil)
    #expect(!harness.copiedJWS)
    #expect(subscription.readState == .idle)
    #expect(subscription.activityState == .idle)
  }

  @Test func previewsShortAndLongJWSAndFormatsPeriod() {
    #expect(PurchaseHarnessView.previewJWS("short.jws.token") == "short.jws.token")
    let long = String(repeating: "a", count: 40) + String(repeating: "b", count: 40)
    let preview = PurchaseHarnessView.previewJWS(long)
    #expect(preview.hasPrefix(String(repeating: "a", count: 36) + "..."))
    #expect(preview.hasSuffix(String(repeating: "b", count: 24)))
    #expect(PurchaseHarness.formatPeriod(nil) == "None")
    #expect(PurchaseHarness.formatPeriod(StoreProduct.Period(unit: .month, value: 1)) == "1 month")
    #expect(PurchaseHarness.formatPeriod(StoreProduct.Period(unit: .year, value: 2)) == "2 years")
  }
}
#endif
