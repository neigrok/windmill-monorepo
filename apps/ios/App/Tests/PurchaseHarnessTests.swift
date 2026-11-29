#if DEBUG
import Foundation
import Testing
@testable import Windmill

@Suite @MainActor struct PurchaseHarnessTests {
  final class FakeStore: PurchaseHarnessStore {
    var loadResult: Result<HarnessProduct, any Error>
    var purchaseResult: Result<HarnessPurchaseOutcome, any Error> = .success(.userCancelled)
    var purchaseHandler: (@MainActor (String, UUID) async throws -> HarnessPurchaseOutcome)?
    var loadedIDs: [String] = []
    var purchases: [(productID: String, appAccountToken: UUID)] = []

    init(
      loadResult: Result<HarnessProduct, any Error> = .success(
        HarnessProduct(
          id: PurchaseHarness.productID,
          displayName: "Windmill One",
          displayPrice: "$12.00",
          periodDescription: "1 month"
        )
      )
    ) {
      self.loadResult = loadResult
    }

    func loadProduct(id: String) async throws -> HarnessProduct {
      loadedIDs.append(id)
      return try loadResult.get()
    }

    func purchase(productID: String, appAccountToken: UUID) async throws -> HarnessPurchaseOutcome {
      purchases.append((productID, appAccountToken))
      if let purchaseHandler { return try await purchaseHandler(productID, appAccountToken) }
      return try purchaseResult.get()
    }
  }

  nonisolated struct FakeError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
  }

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

  @Test func loadsProductAndHandlesLoadFailure() async {
    let store = FakeStore()
    let model = PurchaseHarnessModel(store: store, accountID: { nil }, printJWS: { _ in })

    await model.loadProduct()
    #expect(store.loadedIDs == ["works.windmill.app.one.monthly"])
    #expect(model.productState == .loaded(HarnessProduct(
      id: "works.windmill.app.one.monthly",
      displayName: "Windmill One",
      displayPrice: "$12.00",
      periodDescription: "1 month"
    )))

    store.loadResult = .failure(PurchaseHarnessError.productNotFound("works.windmill.app.one.monthly"))
    await model.loadProduct()
    #expect(model.productState == .failed("StoreKit returned no product for works.windmill.app.one.monthly."))
  }

  @Test func refusesPurchaseWithoutValidSignedInAccountUUID() async {
    let store = FakeStore()
    var account: String? = nil
    let model = PurchaseHarnessModel(store: store, accountID: { account }, printJWS: { _ in })
    await model.loadProduct()

    #expect(!model.canPurchase)
    await model.purchase()
    #expect(store.purchases.isEmpty)
    if case .refused(let reason) = model.purchaseState {
      #expect(reason == PurchaseHarness.AccountProblem.signedOut.message)
    } else {
      Issue.record("Expected refused state when signed out")
    }

    account = "not-a-uuid"
    #expect(!model.canPurchase)
    await model.purchase()
    #expect(store.purchases.isEmpty)
    if case .refused(let reason) = model.purchaseState {
      #expect(reason == PurchaseHarness.AccountProblem.invalidUUID("not-a-uuid").message)
    } else {
      Issue.record("Expected refused state for invalid UUID")
    }
  }

  @Test func verifiedPurchasePrintsJWSAndFinishesExplicitly() async {
    let accountUUID = UUID()
    let jws = "eyJhbGciOiJFUzI1NiJ9.eyJ0cmFuc2FjdGlvbklkIjoiMSJ9.signature"
    var finishedCount = 0
    var printed: [String] = []
    let store = FakeStore()
    store.purchaseResult = .success(.verified(VerifiedPurchase(
      productID: PurchaseHarness.productID,
      environment: "Sandbox",
      transactionID: "2000000123",
      originalID: "2000000123",
      appAccountToken: accountUUID,
      jws: jws,
      finish: { finishedCount += 1 }
    )))

    let model = PurchaseHarnessModel(store: store, accountID: { accountUUID.uuidString }, printJWS: { printed.append($0) })
    await model.loadProduct()
    #expect(model.canPurchase)

    await model.purchase()
    #expect(store.purchases.count == 1)
    #expect(store.purchases[0].productID == "works.windmill.app.one.monthly")
    #expect(store.purchases[0].appAccountToken == accountUUID)
    #expect(printed == [jws])
    #expect(finishedCount == 0)

    if case .verified(let verified, let finished, let finishing) = model.purchaseState {
      #expect(verified.environment == "Sandbox")
      #expect(verified.transactionID == "2000000123")
      #expect(verified.appAccountToken == accountUUID)
      #expect(verified.jws == jws)
      #expect(!finished && !finishing)
    } else {
      Issue.record("Expected verified purchase state")
    }

    model.printCurrentJWS()
    #expect(printed == [jws, jws])

    await model.finishTransaction()
    #expect(finishedCount == 1)
    if case .verified(_, let finished, let finishing) = model.purchaseState {
      #expect(finished && !finishing)
    } else {
      Issue.record("Expected verified finished state")
    }

    await model.finishTransaction()
    #expect(finishedCount == 1)
  }

  @Test func handlesUnverifiedCancelledPendingAndThrownError() async {
    let accountUUID = UUID()
    var printed: [String] = []
    let store = FakeStore()
    let model = PurchaseHarnessModel(store: store, accountID: { accountUUID.uuidString }, printJWS: { printed.append($0) })
    await model.loadProduct()

    store.purchaseResult = .success(.unverified("Signature check failed"))
    await model.purchase()
    #expect(printed.isEmpty)
    if case .unverified(let reason) = model.purchaseState {
      #expect(reason == "Signature check failed")
    } else {
      Issue.record("Expected unverified state")
    }

    store.purchaseResult = .success(.userCancelled)
    await model.purchase()
    if case .cancelled = model.purchaseState {} else {
      Issue.record("Expected cancelled state")
    }

    store.purchaseResult = .success(.pending)
    await model.purchase()
    if case .pending = model.purchaseState {} else {
      Issue.record("Expected pending state")
    }

    store.purchaseResult = .failure(FakeError(message: "StoreKit unavailable"))
    await model.purchase()
    if case .failed(let message) = model.purchaseState {
      #expect(message == "StoreKit unavailable")
    } else {
      Issue.record("Expected failed state")
    }
  }

  @Test func previewsShortAndLongJWS() {
    #expect(PurchaseHarnessView.previewJWS("short.jws.token") == "short.jws.token")
    let long = String(repeating: "a", count: 40) + String(repeating: "b", count: 40)
    let preview = PurchaseHarnessView.previewJWS(long)
    #expect(preview.hasPrefix(String(repeating: "a", count: 36) + "..."))
    #expect(preview.hasSuffix(String(repeating: "b", count: 24)))
  }

  @Test func accountChangeResetsVerifiedCopiedJWSAndRefusedState() async {
    let firstAccount = UUID(), secondAccount = UUID()
    var account: String? = nil
    let store = FakeStore()
    let model = PurchaseHarnessModel(store: store, accountID: { account }, printJWS: { _ in })
    await model.loadProduct()

    await model.purchase()
    if case .refused = model.purchaseState {} else { Issue.record("Expected refused state when signed out") }

    account = firstAccount.uuidString
    model.resetForAccountChange()
    if case .idle = model.purchaseState {} else { Issue.record("Expected idle state after signing in") }
    #expect(!model.copiedJWS)

    store.purchaseResult = .success(.verified(VerifiedPurchase(
      productID: PurchaseHarness.productID,
      environment: "Sandbox",
      transactionID: "2000000456",
      originalID: "2000000456",
      appAccountToken: firstAccount,
      jws: "header.payload.sig",
      finish: {}
    )))
    await model.purchase()
    model.copiedJWS = true
    if case .verified = model.purchaseState {} else { Issue.record("Expected verified state") }

    account = secondAccount.uuidString
    model.resetForAccountChange()
    if case .idle = model.purchaseState {} else { Issue.record("Expected idle state after switching accounts") }
    #expect(!model.copiedJWS)

    account = nil
    model.resetForAccountChange()
    if case .idle = model.purchaseState {} else { Issue.record("Expected idle state after signing out") }
  }

  @Test func accountChangeDuringInFlightPurchaseDropsStaleOutcome() async {
    let firstAccount = UUID(), secondAccount = UUID()
    var account: String? = firstAccount.uuidString
    var printed: [String] = []
    var purchaseContinuation: CheckedContinuation<HarnessPurchaseOutcome, any Error>?
    let store = FakeStore()
    store.purchaseHandler = { _, _ in
      try await withCheckedThrowingContinuation { continuation in
        purchaseContinuation = continuation
      }
    }

    let model = PurchaseHarnessModel(store: store, accountID: { account }, printJWS: { printed.append($0) })
    await model.loadProduct()

    let task = Task { await model.purchase() }
    while purchaseContinuation == nil { await Task.yield() }
    #expect(model.isPurchasing)

    account = secondAccount.uuidString
    model.resetForAccountChange()

    purchaseContinuation?.resume(returning: .verified(VerifiedPurchase(
      productID: PurchaseHarness.productID,
      environment: "Sandbox",
      transactionID: "2000000789",
      originalID: "2000000789",
      appAccountToken: firstAccount,
      jws: "stale.jws.token",
      finish: {}
    )))
    await task.value

    if case .idle = model.purchaseState {} else { Issue.record("Expected stale in-flight purchase to clear to idle") }
    #expect(printed.isEmpty)
    #expect(!model.copiedJWS)
  }

  @Test func concurrentPurchaseDoubleTapIsIgnored() async {
    let accountUUID = UUID()
    var purchaseContinuation: CheckedContinuation<HarnessPurchaseOutcome, any Error>?
    let store = FakeStore()
    store.purchaseHandler = { _, _ in
      try await withCheckedThrowingContinuation { continuation in
        purchaseContinuation = continuation
      }
    }

    let model = PurchaseHarnessModel(store: store, accountID: { accountUUID.uuidString }, printJWS: { _ in })
    await model.loadProduct()

    let first = Task { await model.purchase() }
    while purchaseContinuation == nil { await Task.yield() }
    #expect(model.isPurchasing && !model.canPurchase)

    await model.purchase()
    #expect(store.purchases.count == 1)

    purchaseContinuation?.resume(returning: .userCancelled)
    await first.value

    #expect(store.purchases.count == 1)
    if case .cancelled = model.purchaseState {} else { Issue.record("Expected cancelled state") }
  }

  @Test func finishingBlocksPurchaseAndLateFinishDoesNotRestoreStateAfterAccountReset() async {
    let accountUUID = UUID()
    var account: String? = accountUUID.uuidString
    var finishContinuation: CheckedContinuation<Void, Never>?
    let store = FakeStore()
    store.purchaseResult = .success(.verified(VerifiedPurchase(
      productID: PurchaseHarness.productID,
      environment: "Sandbox",
      transactionID: "2000000999",
      originalID: "2000000999",
      appAccountToken: accountUUID,
      jws: "verified.jws.token",
      finish: {
        await withCheckedContinuation { continuation in
          finishContinuation = continuation
        }
      }
    )))

    let model = PurchaseHarnessModel(store: store, accountID: { account }, printJWS: { _ in })
    await model.loadProduct()
    await model.purchase()
    #expect(store.purchases.count == 1)

    let finishing = Task { await model.finishTransaction() }
    while finishContinuation == nil { await Task.yield() }
    #expect(model.isFinishing)
    #expect(!model.canPurchase)

    await model.purchase()
    #expect(store.purchases.count == 1)

    account = nil
    model.resetForAccountChange()
    if case .idle = model.purchaseState {} else { Issue.record("Expected idle state after account reset") }
    #expect(!model.isFinishing)

    finishContinuation?.resume()
    await finishing.value

    if case .idle = model.purchaseState {} else { Issue.record("Late finish must not restore stale verified state") }
  }
}
#endif
