import Foundation
import SyncEngine
import Synchronization
import Testing
@testable import Windmill

nonisolated final class FakeSubscriptionStore: SubscriptionStore, @unchecked Sendable {
  struct State {
    var sandboxBuild = false
    var productResult: Result<StoreProduct, any Error> = .success(
      StoreProduct(
        id: SubscriptionWire.productID,
        displayName: "Windmill One",
        displayPrice: "$12.00",
        subscriptionPeriod: StoreProduct.Period(unit: .month, value: 1)
      )
    )
    var purchaseResult: Result<StorePurchaseResult, any Error> = .success(.userCancelled)
    var syncError: (any Error)?
    var entitlements: [StoreVerifiedTransaction] = []
    var unfinished: [StoreVerifiedTransaction] = []
    var loadedProductIDs: [String] = []
    var purchases: [(productID: String, appAccountToken: UUID)] = []
    var syncCount = 0
  }

  let state = Mutex(State())
  let purchaseHandler = Mutex<(@Sendable (String, UUID) async throws -> StorePurchaseResult)?>(nil)
  let updatesContinuation: AsyncStream<StoreVerifiedTransaction>.Continuation
  let updatesStream: AsyncStream<StoreVerifiedTransaction>

  init(sandboxBuild: Bool = false) {
    let (stream, continuation) = AsyncStream<StoreVerifiedTransaction>.makeStream()
    updatesStream = stream
    updatesContinuation = continuation
    state.withLock { $0.sandboxBuild = sandboxBuild }
  }

  func isSandboxBuild() async -> Bool {
    state.withLock(\.sandboxBuild)
  }

  func loadProduct(id: String) async throws -> StoreProduct {
    try state.withLock { state in
      state.loadedProductIDs.append(id)
      return try state.productResult.get()
    }
  }

  func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult {
    state.withLock { $0.purchases.append((productID, appAccountToken)) }
    if let handler = purchaseHandler.withLock({ $0 }) {
      return try await handler(productID, appAccountToken)
    }
    return try state.withLock { try $0.purchaseResult.get() }
  }

  func syncAppStore() async throws {
    try state.withLock { state in
      state.syncCount += 1
      if let error = state.syncError { throw error }
    }
  }

  func currentEntitlements() async -> [StoreVerifiedTransaction] {
    state.withLock(\.entitlements)
  }

  func unfinishedTransactions() async -> [StoreVerifiedTransaction] {
    state.withLock(\.unfinished)
  }

  func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> {
    updatesStream
  }

  func yieldUpdate(_ transaction: StoreVerifiedTransaction) {
    updatesContinuation.yield(transaction)
  }

  func finishUpdates() {
    updatesContinuation.finish()
  }
}

nonisolated final class FakeSubscriptionTransport: SubscriptionTransport, @unchecked Sendable {
  struct State {
    var fetchResults: [Result<SubscriptionResponse, any Error>] = []
    var claimResults: [Result<AppStoreClaimOutcome, any Error>] = []
    var fetchTokens: [SessionToken] = []
    var claimRequests: [(request: AppStoreClaimRequest, token: SessionToken)] = []
  }

  let state = Mutex(State())
  let fetchHandler = Mutex<(@Sendable (SessionToken) async throws -> SubscriptionResponse)?>(nil)
  let claimHandler = Mutex<(@Sendable (AppStoreClaimRequest, SessionToken) async throws -> AppStoreClaimOutcome)?>(nil)

  func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse {
    state.withLock { $0.fetchTokens.append(token) }
    if let handler = fetchHandler.withLock({ $0 }) {
      return try await handler(token)
    }
    return try state.withLock { state in
      guard !state.fetchResults.isEmpty else { throw SubscriptionTransportError.transport }
      let next = state.fetchResults.count > 1 ? state.fetchResults.removeFirst() : state.fetchResults[0]
      return try next.get()
    }
  }

  func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
    state.withLock { $0.claimRequests.append((request, token)) }
    if let handler = claimHandler.withLock({ $0 }) {
      return try await handler(request, token)
    }
    return try state.withLock { state in
      guard !state.claimResults.isEmpty else { throw SubscriptionTransportError.transport }
      let next = state.claimResults.count > 1 ? state.claimResults.removeFirst() : state.claimResults[0]
      return try next.get()
    }
  }
}

nonisolated final class SubscriptionTelemetrySpy: Telemetry, @unchecked Sendable {
  struct EventRecord: Equatable, Sendable {
    let name: String
    let properties: [String: String]
  }
  struct FailureRecord: Equatable, Sendable {
    let operation: String
    let kind: String
    let properties: [String: String]
  }

  struct State {
    var events: [EventRecord] = []
    var failures: [FailureRecord] = []
  }

  let state = Mutex(State())

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    state.withLock { $0.events.append(EventRecord(name: name, properties: properties)) }
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    state.withLock { $0.failures.append(FailureRecord(operation: operation, kind: kind, properties: properties)) }
  }

  var events: [EventRecord] { state.withLock(\.events) }
  var failures: [FailureRecord] { state.withLock(\.failures) }
}

nonisolated final class FinishCounter: Sendable {
  let count = Mutex(0)
  func increment() { count.withLock { $0 += 1 } }
  var value: Int { count.withLock { $0 } }
}

nonisolated final class SyncBox<Value: Sendable>: Sendable {
  let storage: Mutex<Value>
  init(_ value: Value) { storage = Mutex(value) }
  func withLock<Result>(_ body: (inout sending Value) throws -> sending Result) rethrows -> sending Result {
    try storage.withLock(body)
  }
}

nonisolated final class SubscriptionURLProtocolStub: URLProtocol, @unchecked Sendable {
  static let handler = Mutex<(@Sendable (URLRequest) throws -> (HTTPURLResponse, Data))?>(nil)

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    guard let callback = Self.handler.withLock({ $0 }) else {
      client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
      return
    }
    do {
      let (response, data) = try callback(request)
      client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
      client?.urlProtocol(self, didLoad: data)
      client?.urlProtocolDidFinishLoading(self)
    } catch {
      client?.urlProtocol(self, didFailWithError: error)
    }
  }

  override func stopLoading() {}
}

@Suite(.serialized) @MainActor struct SubscriptionModelTests {
  static func contractURL(_ relativePath: String, from file: String = #filePath) throws -> URL {
    var directory = URL(fileURLWithPath: file).deletingLastPathComponent()
    while directory.path != "/" && !FileManager.default.fileExists(atPath: directory.appending(path: relativePath).path) {
      directory = directory.deletingLastPathComponent()
    }
    let url = directory.appending(path: relativePath)
    #expect(FileManager.default.fileExists(atPath: url.path))
    return url
  }

  static func loadSubscriptionExamples() throws -> [String: SubscriptionResponse] {
    struct Envelope: Decodable {
      struct Example: Decodable {
        let name: String
        let body: SubscriptionResponse
      }
      let examples: [Example]
    }
    let data = try Data(contentsOf: contractURL("packages/api-contract/subscriptions/subscription.json"))
    let envelope = try JSONDecoder().decode(Envelope.self, from: data)
    return Dictionary(uniqueKeysWithValues: envelope.examples.map { ($0.name, $0.body) })
  }

  static func loadClaimFixture() throws -> (request: AppStoreClaimRequest, examples: [(name: String, status: Int, bodyData: Data)]) {
    let data = try Data(contentsOf: contractURL("packages/api-contract/subscriptions/app-store-claim.json"))
    let json = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    let requestObj = try #require(json["request"] as? [String: Any])
    let requestData = try JSONSerialization.data(withJSONObject: requestObj)
    let request = try JSONDecoder().decode(AppStoreClaimRequest.self, from: requestData)
    let rawExamples = try #require(json["examples"] as? [[String: Any]])
    let examples = try rawExamples.map { item -> (String, Int, Data) in
      let name = try #require(item["name"] as? String)
      let status = try #require(item["status"] as? Int)
      let bodyData = try JSONSerialization.data(withJSONObject: try #require(item["body"]))
      return (name, status, bodyData)
    }
    return (request, examples)
  }

  static func makeTransaction(
    id: UInt64 = 2_000_000_001,
    originalID: UInt64 = 2_000_000_001,
    productID: String = SubscriptionWire.productID,
    environment: String = "Sandbox",
    appAccountToken: UUID? = nil,
    jws: String = "eyJhbGciOiJFUzI1NiJ9.eyJ0cmFuc2FjdGlvbklkIjoiMSJ9.secret-jws-signature",
    finished: FinishCounter = FinishCounter()
  ) -> (StoreVerifiedTransaction, FinishCounter) {
    let tx = StoreVerifiedTransaction(
      id: id,
      originalID: originalID,
      productID: productID,
      environment: environment,
      appAccountToken: appAccountToken,
      jwsRepresentation: jws,
      finish: { finished.increment() }
    )
    return (tx, finished)
  }

  @Test func decodesEveryGoldenSubscriptionFixtureByteForByte() throws {
    let examples = try Self.loadSubscriptionExamples()
    let expectedNames: Set<String> = [
      "active", "cancelled_access_continues", "grace", "on_hold",
      "expired_line_open", "revoked_line_open", "never_subscribed_line_open",
      "allowlisted_never_subscribed_line_open", "never_subscribed_line_closed",
      "owner_line_open", "charged_twice", "sandbox_allowlisted", "sandbox_not_allowlisted_line_open"
    ]
    #expect(Set(examples.keys) == expectedNames)

    let active = try #require(examples["active"])
    #expect(active.windmillOne == true)
    #expect(active.environment == "production")
    #expect(active.allowlisted == false)
    #expect(active.plan == "windmill_one")
    #expect(active.accessUntil == 1_799_056_800_000)
    #expect(active.governing?.subscriptionId == "a7d40c52-1e8b-4f3a-9c26-5b0e8c3a1f94")
    #expect(active.governing?.store == "app_store")
    #expect(active.governing?.state == .active)
    #expect(active.governing?.currentPeriod == SubscriptionPeriod(start: 1_796_292_000_000, end: 1_798_970_400_000))
    #expect(active.governing?.nextCharge == SubscriptionMoney(amount: "12.00", currency: "USD"))
    #expect(active.manage == SubscriptionManage(store: "app_store", url: "https://apps.apple.com/account/subscriptions"))
    #expect(active.purchasable.isEmpty && active.offer == nil)

    let cancelled = try #require(examples["cancelled_access_continues"])
    #expect(cancelled.windmillOne == true && cancelled.governing?.autoRenew == false && cancelled.governing?.cancelRequestedAt == 1_804_708_800_000)

    let grace = try #require(examples["grace"])
    #expect(grace.windmillOne == true && grace.governing?.state == .grace && grace.governing?.graceEndsAt == 1_803_031_200_000)

    let onHold = try #require(examples["on_hold"])
    #expect(onHold.windmillOne == false && onHold.governing?.state == .onHold && onHold.purchasable.isEmpty)

    let expired = try #require(examples["expired_line_open"])
    #expect(expired.windmillOne == false && expired.governing?.state == .expired && expired.governing?.endReason == "cancelled")
    #expect(expired.purchasable == ["app_store"])
    #expect(expired.offer == SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD")))

    let revoked = try #require(examples["revoked_line_open"])
    #expect(revoked.governing?.state == .revoked && revoked.governing?.endReason == "refunded" && revoked.purchasable == ["app_store"])

    let owner = try #require(examples["owner_line_open"])
    #expect(owner.windmillOne == true && owner.plan == nil && owner.governing == nil && owner.purchasable.isEmpty)

    let chargedTwice = try #require(examples["charged_twice"])
    #expect(chargedTwice.others.count == 1)
    #expect(chargedTwice.others[0].subscriptionId == "b51b3cd0-b863-46c7-844e-8bc69ecbf266")

    let sandboxAllowlisted = try #require(examples["sandbox_allowlisted"])
    #expect(sandboxAllowlisted.windmillOne == true && sandboxAllowlisted.environment == "sandbox" && sandboxAllowlisted.allowlisted == true)

    let allowlistedOpen = try #require(examples["allowlisted_never_subscribed_line_open"])
    #expect(allowlistedOpen.allowlisted == true && allowlistedOpen.purchasable == ["app_store"])

    let closed = try #require(examples["never_subscribed_line_closed"])
    #expect(closed.purchasable.isEmpty && closed.offer == nil)
  }

  @Test func decodesEveryGoldenClaimFixtureByteForByte() throws {
    let (request, examples) = try Self.loadClaimFixture()
    #expect(!request.signedTransaction.isEmpty)
    #expect(examples.map(\.name) == [
      "bound_to_caller", "already_bound_to_caller", "recorded_copy_behind",
      "bound_to_another_account", "transaction_not_verified", "service_unavailable"
    ])

    let outcomes = try Dictionary(uniqueKeysWithValues: examples.map { example in
      (example.name, try AppStoreClaimOutcome.decode(status: example.status, data: example.bodyData))
    })

    if case .accepted(let response) = outcomes["bound_to_caller"] {
      #expect(response.windmillOne == true && response.governing?.subscriptionId == "77f866f6-f995-40d1-b179-345ae244fcc3")
    } else { Issue.record("Expected accepted for bound_to_caller") }

    if case .accepted(let response) = outcomes["already_bound_to_caller"] {
      #expect(response.windmillOne == true)
    } else { Issue.record("Expected accepted for already_bound_to_caller") }

    if case .recordedCopyBehind(let response) = outcomes["recorded_copy_behind"] {
      #expect(response.windmillOne == false && response.purchasable.isEmpty && response.offer == nil)
    } else { Issue.record("Expected recordedCopyBehind for recorded_copy_behind") }

    #expect(outcomes["bound_to_another_account"] == .boundToAnotherAccount)
    #expect(outcomes["transaction_not_verified"] == .invalidTransaction)
    #expect(outcomes["service_unavailable"] == .unavailable)
  }

  @Test func wireAndTransactionDescriptionsRedactJWSAndIdentifiers() throws {
    let examples = try Self.loadSubscriptionExamples()
    let active = try #require(examples["active"])
    let record = try #require(active.governing)
    let jws = "eyJhbGciOiJFUzI1NiJ9.sensitive-jws-payload.sensitive-sig"
    let request = AppStoreClaimRequest(signedTransaction: jws)
    let accountUUID = UUID()
    let (tx, _) = Self.makeTransaction(id: 987_654_321_012, originalID: 123_456_789_012, appAccountToken: accountUUID, jws: jws)

    for text in [String(describing: request), String(reflecting: request)] {
      #expect(!text.contains(jws) && !text.contains("sensitive"))
    }
    for text in [String(describing: record), String(reflecting: record), String(describing: active), String(reflecting: active)] {
      #expect(!text.contains(record.subscriptionId))
    }
    for text in [String(describing: tx), String(reflecting: tx)] {
      #expect(!text.contains(jws) && !text.contains("987654321012") && !text.contains("123456789012") && !text.contains(accountUUID.uuidString))
    }
  }

  @Test func refreshDistinguishesLoadedUnavailableAndReadsWindmillOneDirectly() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountId = UUID().uuidString.lowercased()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let model = SubscriptionModel(
      store: store,
      transport: transport,
      telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountId, token: SessionToken("session-token")) },
      sleep: { _ in }
    )

    // Response with accessUntil in the distant past (1970) still trusts response.windmillOne == true (§5.3).
    let staleClockActive = SubscriptionResponse(
      windmillOne: true, environment: "production", allowlisted: false, plan: "windmill_one",
      accessUntil: 1_000, governing: nil, others: [], manage: nil, purchasable: [], offer: nil
    )
    transport.state.withLock { $0.fetchResults = [.success(staleClockActive)] }
    await model.refresh()
    #expect(model.readState == .loaded(staleClockActive))
    #expect(model.windmillOne == true)

    // Owner has no accessUntil and no governing record, yet windmillOne == true.
    let owner = try #require(examples["owner_line_open"])
    transport.state.withLock { $0.fetchResults = [.success(owner)] }
    await model.refresh()
    #expect(model.windmillOne == true)

    // Failed read becomes .unavailable, NEVER degrades to Free (windmillOne == nil, not false).
    transport.state.withLock { $0.fetchResults = [.failure(SubscriptionTransportError.http(status: 503))] }
    await model.refresh()
    #expect(model.readState == .unavailable)
    #expect(model.windmillOne == nil)
    #expect(!model.canBuyAppStore)
    #expect(telemetry.failures.last?.operation == "subscription.read")
    #expect(telemetry.failures.last?.kind == "http")
    #expect(store.state.withLock(\.loadedProductIDs).isEmpty)
  }

  @Test func inv12GatingAndLazyProductLoadingAcrossProductionAndSandboxBuilds() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountId = UUID().uuidString.lowercased()
    let session = SyncBox<SubscriptionSession?>(nil)

    // Signed out: never loads product, canBuyAppStore is false.
    let sandboxStore = FakeSubscriptionStore(sandboxBuild: true)
    let transport = FakeSubscriptionTransport()
    let sandboxModel = SubscriptionModel(
      store: sandboxStore, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { session.withLock { $0 } }, sleep: { _ in }
    )
    await sandboxModel.refresh()
    #expect(!sandboxModel.canBuyAppStore)
    #expect(sandboxStore.state.withLock(\.loadedProductIDs).isEmpty)

    // Signed in, line closed: never loads product.
    session.withLock { $0 = SubscriptionSession(accountId: accountId, token: SessionToken("tok")) }
    sandboxModel.accountChanged(to: accountId)
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_closed"]!)] }
    await sandboxModel.refresh()
    #expect(!sandboxModel.canBuyAppStore)
    #expect(sandboxStore.state.withLock(\.loadedProductIDs).isEmpty)

    // Sandbox build + line open + NOT allowlisted: blocked by INV-12, never loads product.
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    await sandboxModel.refresh()
    #expect(!sandboxModel.canBuyAppStore)
    #expect(sandboxStore.state.withLock(\.loadedProductIDs).isEmpty)

    // Sandbox build + line open + allowlisted: allowed by INV-12, loads product!
    transport.state.withLock { $0.fetchResults = [.success(examples["allowlisted_never_subscribed_line_open"]!)] }
    await sandboxModel.refresh()
    #expect(sandboxModel.canBuyAppStore)
    #expect(sandboxStore.state.withLock(\.loadedProductIDs) == [SubscriptionWire.productID])
    #expect(sandboxModel.product?.id == SubscriptionWire.productID)

    // Production build + line open + NOT allowlisted: allowed by INV-12, loads product!
    let prodStore = FakeSubscriptionStore(sandboxBuild: false)
    let prodTransport = FakeSubscriptionTransport()
    let prodModel = SubscriptionModel(
      store: prodStore, transport: prodTransport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountId, token: SessionToken("tok")) }, sleep: { _ in }
    )
    prodTransport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    await prodModel.refresh()
    #expect(prodModel.canBuyAppStore)
    #expect(prodStore.state.withLock(\.loadedProductIDs) == [SubscriptionWire.productID])

    // Invalid UUID account: blocked by INV-12 even if backend answered purchasable.
    let invalidUUIDStore = FakeSubscriptionStore(sandboxBuild: false)
    let invalidModel = SubscriptionModel(
      store: invalidUUIDStore, transport: prodTransport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: "not-a-uuid", token: SessionToken("tok")) }, sleep: { _ in }
    )
    await invalidModel.refresh()
    #expect(!invalidModel.canBuyAppStore)
    #expect(invalidUUIDStore.state.withLock(\.loadedProductIDs).isEmpty)
  }

  @Test func buyAccepted200FinishesTransactionAndUpdatesEntitlement() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: true)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, finished) = Self.makeTransaction(appAccountToken: accountUUID)
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["allowlisted_never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.accepted(examples["active"]!))]
    }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()
    #expect(model.canBuyAppStore)

    await model.buy()
    #expect(store.state.withLock(\.purchases).count == 1)
    #expect(store.state.withLock(\.purchases)[0].appAccountToken == accountUUID)
    #expect(finished.value == 1)
    #expect(model.activityState == .bought)
    #expect(model.windmillOne == true)
    #expect(!model.canBuyAppStore)
    #expect(telemetry.failures.isEmpty)
    #expect(telemetry.events.map(\.name) == [
      "subscription_purchase_started", "subscription_purchase_completed", "subscription_claim_accepted"
    ])
  }

  @Test func buy202RecordedCopyBehindFinishesTransactionAndPollsUntilConfirmed() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, finished) = Self.makeTransaction(appAccountToken: accountUUID)
    let copyBehind = SubscriptionResponse(
      windmillOne: false, environment: "production", allowlisted: false, plan: nil,
      accessUntil: nil, governing: nil, others: [], manage: nil, purchasable: [], offer: nil
    )
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [
        .success(examples["never_subscribed_line_open"]!),
        .success(copyBehind),
        .success(examples["active"]!)
      ]
      $0.claimResults = [.success(.recordedCopyBehind(copyBehind))]
    }

    let sleepCount = FinishCounter()
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in sleepCount.increment() },
      confirmingPollInterval: .milliseconds(1),
      confirmingMaxAttempts: 5
    )
    await model.refresh()
    await model.buy()

    #expect(finished.value == 1)
    #expect(model.activityState == .confirming)
    #expect(!model.canBuyAppStore)

    await model.confirmingTask?.value
    #expect(sleepCount.value == 2)
    #expect(model.activityState == .bought)
    #expect(model.windmillOne == true)
    #expect(telemetry.events.contains { $0.name == "subscription_claim_accepted" && $0.properties["outcome"] == "copy_behind" })
    #expect(telemetry.failures.isEmpty)
  }

  @Test func buy202PollTimeoutStaysCalmlyConfirming() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (tx, finished) = Self.makeTransaction(appAccountToken: accountUUID)
    let copyBehind = SubscriptionResponse(
      windmillOne: false, environment: "production", allowlisted: false, plan: nil,
      accessUntil: nil, governing: nil, others: [], manage: nil, purchasable: [], offer: nil
    )
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!), .success(copyBehind)]
      $0.claimResults = [.success(.recordedCopyBehind(copyBehind))]
    }

    let sleepCount = FinishCounter()
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in sleepCount.increment() },
      confirmingPollInterval: .milliseconds(1),
      confirmingMaxAttempts: 3
    )
    await model.refresh()
    await model.buy()
    await model.confirmingTask?.value

    #expect(finished.value == 1)
    #expect(sleepCount.value == 3)
    #expect(model.activityState == .confirming)
    #expect(!model.canBuyAppStore)
  }

  @Test func buyClaimRefusalsAndFailuresRespectTransactionFinishingAndSentryRules() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()

    func runClaim(_ claimResult: Result<AppStoreClaimOutcome, any Error>) async -> (SubscriptionModel, Int, SubscriptionTelemetrySpy) {
      let store = FakeSubscriptionStore(sandboxBuild: false)
      let transport = FakeSubscriptionTransport()
      let telemetry = SubscriptionTelemetrySpy()
      let (tx, finished) = Self.makeTransaction(appAccountToken: accountUUID)
      store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
      transport.state.withLock {
        $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
        $0.claimResults = [claimResult]
      }
      let model = SubscriptionModel(
        store: store, transport: transport, telemetry: telemetry,
        session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
        sleep: { _ in }
      )
      await model.refresh()
      await model.buy()
      return (model, finished.value, telemetry)
    }

    // 409 bound_to_another_account: finishes tx, NO Sentry Issue.
    let (m409, f409, t409) = await runClaim(.success(.boundToAnotherAccount))
    #expect(f409 == 1 && m409.activityState == .boundToAnotherAccount && t409.failures.isEmpty)
    #expect(t409.events.contains { $0.name == "subscription_claim_refused" && $0.properties["code"] == "bound_to_another_account" })

    // 400 invalid_transaction: keeps tx UNFINISHED, reports Sentry under subscription.claim!
    let (m400, f400, t400) = await runClaim(.success(.invalidTransaction))
    #expect(f400 == 0 && m400.activityState == .claimFailed)
    #expect(t400.failures.count == 1 && t400.failures[0].operation == "subscription.claim" && t400.failures[0].properties["code"] == "invalid_transaction")

    // 429 rate_limited: keeps tx UNFINISHED, NO Sentry Issue!
    let (m429, f429, t429) = await runClaim(.success(.rateLimited))
    #expect(f429 == 0 && m429.activityState == .claimUnavailable && t429.failures.isEmpty)
    #expect(t429.events.contains { $0.name == "subscription_claim_refused" && $0.properties["code"] == "rate_limited" })

    // 503 subscriptions_unavailable: keeps tx UNFINISHED, reports Sentry under subscription.claim!
    let (m503, f503, t503) = await runClaim(.success(.unavailable))
    #expect(f503 == 0 && m503.activityState == .claimUnavailable)
    #expect(t503.failures.count == 1 && t503.failures[0].operation == "subscription.claim" && t503.failures[0].properties["status"] == "503")

    // 401 unauthorized: keeps tx UNFINISHED, NO Sentry Issue!
    let (m401, f401, t401) = await runClaim(.success(.unauthorized))
    #expect(f401 == 0 && m401.activityState == .signedOut && t401.failures.isEmpty)

    // Transport error: keeps tx UNFINISHED, reports Sentry under subscription.claim!
    let (mErr, fErr, tErr) = await runClaim(.failure(SubscriptionTransportError.transport))
    #expect(fErr == 0 && mErr.activityState == .claimUnavailable)
    #expect(tErr.failures.count == 1 && tErr.failures[0].operation == "subscription.claim" && tErr.failures[0].kind == "transport")
  }

  @Test func buyHandlesPendingCancelledUnverifiedAndStoreKitError() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()

    store.state.withLock { $0.purchaseResult = .success(.pending) }
    await model.buy()
    #expect(model.activityState == .pending && telemetry.failures.isEmpty)

    store.state.withLock { $0.purchaseResult = .success(.userCancelled) }
    await model.buy()
    #expect(model.activityState == .cancelled && telemetry.failures.isEmpty)
    #expect(telemetry.events.contains { $0.name == "subscription_purchase_cancelled" })

    store.state.withLock { $0.purchaseResult = .success(.unverified) }
    await model.buy()
    #expect(model.activityState == .claimFailed)
    #expect(telemetry.failures.last?.operation == "subscription.storekit" && telemetry.failures.last?.kind == "unverified")

    store.state.withLock { $0.purchaseResult = .failure(SubscriptionStoreError.unavailable) }
    await model.buy()
    #expect(model.activityState == .storeUnavailable)
    #expect(telemetry.failures.last?.operation == "subscription.storekit" && telemetry.failures.last?.kind == "storekit")
    #expect(transport.state.withLock(\.claimRequests).isEmpty)
  }

  @Test func restoreCoversNothingFoundRestoredBoundToAnotherAccountAndFailure() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )

    // Nothing found
    await model.restore()
    #expect(store.state.withLock(\.syncCount) == 1)
    #expect(model.activityState == .restoreNothingFound)
    #expect(telemetry.events.contains { $0.name == "subscription_restore_completed" && $0.properties["outcome"] == "empty" })

    // Restored (200)
    let (tx1, fin1) = Self.makeTransaction(id: 101, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx1] }
    transport.state.withLock { $0.claimResults = [.success(.accepted(examples["active"]!))] }
    await model.restore()
    #expect(fin1.value == 1 && model.activityState == .restored && model.windmillOne == true)
    #expect(telemetry.events.contains { $0.name == "subscription_restore_completed" && $0.properties["outcome"] == "ok" })

    // Bound to another account (409)
    let (tx2, fin2) = Self.makeTransaction(id: 102, appAccountToken: UUID())
    store.state.withLock { $0.entitlements = [tx2] }
    transport.state.withLock { $0.claimResults = [.success(.boundToAnotherAccount)] }
    await model.restore()
    #expect(fin2.value == 1 && model.activityState == .boundToAnotherAccount && telemetry.failures.isEmpty)
    #expect(telemetry.events.contains { $0.name == "subscription_restore_completed" && $0.properties["outcome"] == "refused" })

    // Failed sync
    store.state.withLock { $0.syncError = SubscriptionStoreError.unavailable }
    await model.restore()
    #expect(model.activityState == .storeUnavailable)
    #expect(telemetry.failures.last?.operation == "subscription.storekit")
    #expect(telemetry.events.contains { $0.name == "subscription_restore_completed" && $0.properties["outcome"] == "failed" })
  }

  @Test func reclaimsUnfinishedTransactionsAtLaunchAndFromTransactionUpdates() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (txLaunch, finLaunch) = Self.makeTransaction(id: 501, appAccountToken: accountUUID)
    let (txOtherSKU, finOtherSKU) = Self.makeTransaction(id: 502, productID: "works.windmill.app.other", appAccountToken: accountUUID)
    store.state.withLock { $0.unfinished = [txOtherSKU, txLaunch] }
    transport.state.withLock { $0.claimResults = [.success(.accepted(examples["active"]!))] }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.reclaimUnfinishedTransactions()
    #expect(finLaunch.value == 1)
    #expect(finOtherSKU.value == 0)
    #expect(model.windmillOne == true)

    // Transaction.updates stream claims new verified transaction automatically.
    let (txUpdate, finUpdate) = Self.makeTransaction(id: 503, appAccountToken: accountUUID)
    model.startTransactionUpdates()
    store.yieldUpdate(txUpdate)
    store.finishUpdates()
    await model.updatesTask?.value
    #expect(finUpdate.value == 1)
    #expect(transport.state.withLock(\.claimRequests).count == 2)
  }

  @Test func deduplicatesConcurrentClaimsForSameTransactionAndIgnoresBuyDoubleTap() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (tx, finished) = Self.makeTransaction(id: 801, appAccountToken: accountUUID)
    store.state.withLock {
      $0.unfinished = [tx]
      $0.purchaseResult = .success(.verified(tx))
    }
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }

    let claimContinuation = SyncBox<CheckedContinuation<AppStoreClaimOutcome, any Error>?>(nil)
    transport.claimHandler.withLock { handler in
      handler = { _, _ in
        try await withCheckedThrowingContinuation { continuation in
          claimContinuation.withLock { $0 = continuation }
        }
      }
    }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()

    // Concurrent reclaim + second reclaim for the exact same transaction ID sends only ONE claim request.
    let firstReclaim = Task { await model.reclaimUnfinishedTransactions() }
    while claimContinuation.withLock({ $0 }) == nil { await Task.yield() }
    await model.reclaimUnfinishedTransactions()
    #expect(transport.state.withLock(\.claimRequests).count == 1)

    claimContinuation.withLock { $0 }?.resume(returning: .accepted(examples["active"]!))
    await firstReclaim.value
    #expect(finished.value == 1)
    #expect(transport.state.withLock(\.claimRequests).count == 1)
  }

  @Test func accountSwitchResetsStateAndDropsStaleInFlightResults() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountA = UUID().uuidString.lowercased()
    let accountB = UUID().uuidString.lowercased()
    let session = SyncBox<SubscriptionSession?>(SubscriptionSession(accountId: accountA, token: SessionToken("tok-a")))

    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { session.withLock { $0 } }, sleep: { _ in }
    )

    // Load Account A state first.
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    await model.refresh()
    #expect(model.canBuyAppStore && model.product != nil)

    // Hold a claim in flight while switching to Account B.
    let (txA, finA) = Self.makeTransaction(id: 901, appAccountToken: UUID(uuidString: accountA))
    store.state.withLock { $0.purchaseResult = .success(.verified(txA)) }
    let continuationBox = SyncBox<CheckedContinuation<AppStoreClaimOutcome, any Error>?>(nil)
    transport.claimHandler.withLock { handler in
      handler = { _, _ in
        try await withCheckedThrowingContinuation { continuation in
          continuationBox.withLock { $0 = continuation }
        }
      }
    }

    let buyTask = Task { await model.buy() }
    while continuationBox.withLock({ $0 }) == nil { await Task.yield() }
    #expect(model.activityState == .claiming)

    // Switch to Account B mid-claim: Account A's state clears immediately!
    session.withLock { $0 = SubscriptionSession(accountId: accountB, token: SessionToken("tok-b")) }
    model.accountChanged(to: accountB)
    #expect(model.readState == .idle)
    #expect(model.productState == .idle)
    #expect(model.activityState == .idle)
    #expect(model.windmillOne == nil)
    #expect(!model.canBuyAppStore)

    // Stale claim answer arrives for Account A: must be dropped AND txA must NOT be finished!
    continuationBox.withLock { $0 }?.resume(returning: .accepted(examples["active"]!))
    await buyTask.value
    #expect(finA.value == 0)
    #expect(model.readState == .idle)
    #expect(model.activityState == .idle)
    #expect(model.windmillOne == nil)
  }

  @Test func telemetryEmitsNoJWSOrIdentifiersAndHelpersEmitAllowlistedEvents() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let secretJWS = "eyJhbGciOiJFUzI1NiJ9.super-secret-jws.sig"
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, _) = Self.makeTransaction(id: 777_888_999, originalID: 666_555_444, appAccountToken: accountUUID, jws: secretJWS)
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.invalidTransaction)]
    }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("secret-bearer-token")) },
      sleep: { _ in }
    )
    model.recordBuyControlShown()
    model.recordManageOpened(store: "app_store")
    await model.refresh()
    await model.buy()

    #expect(telemetry.events.contains { $0.name == "subscription_buy_shown" && $0.properties == ["store": "app_store"] })
    #expect(telemetry.events.contains { $0.name == "subscription_manage_opened" && $0.properties == ["store": "app_store"] })

    let forbidden = [secretJWS, "777888999", "666555444", accountUUID.uuidString, accountUUID.uuidString.lowercased(), "secret-bearer-token"]
    for event in telemetry.events {
      #expect(TelemetryPrivacy.events.contains(event.name))
      for (key, value) in event.properties {
        #expect(TelemetryPrivacy.properties([key: value])[key] != nil, Comment(rawValue: "\(event.name):\(key)=\(value)"))
        for secret in forbidden { #expect(!value.contains(secret)) }
      }
    }
    for failure in telemetry.failures {
      #expect(TelemetryPrivacy.labels["operation"]?.contains(failure.operation) == true)
      #expect(TelemetryPrivacy.labels["failure_kind"]?.contains(failure.kind) == true)
      for (key, value) in failure.properties {
        #expect(TelemetryPrivacy.properties([key: value])[key] != nil, Comment(rawValue: "\(failure.operation):\(key)=\(value)"))
        for secret in forbidden { #expect(!value.contains(secret)) }
      }
    }
  }

  @Test func httpTransportSendsBearerHeaderAndDecodesReadAndClaimResponses() async throws {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [SubscriptionURLProtocolStub.self]
    let session = URLSession(configuration: config)
    let transport = HTTPSubscriptionTransport(baseURL: URL(string: "https://windmill.invalid")!, readSession: session, claimSession: session)
    defer { SubscriptionURLProtocolStub.handler.withLock { $0 = nil } }

    let examples = try Self.loadSubscriptionExamples()
    let activeBytes = try JSONEncoder().encode(examples["active"]!)

    SubscriptionURLProtocolStub.handler.withLock { handler in
      handler = { request in
        #expect(request.httpMethod == "GET")
        #expect(request.url?.path == "/v1/subscription")
        #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer test-token")
        let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        return (response, activeBytes)
      }
    }
    let read = try await transport.fetchSubscription(token: SessionToken("test-token"))
    #expect(read == examples["active"])

    SubscriptionURLProtocolStub.handler.withLock { handler in
      handler = { request in
        #expect(request.httpMethod == "POST")
        #expect(request.url?.path == "/v1/subscription/app-store/claims")
        #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer test-token")
        let response = HTTPURLResponse(url: request.url!, statusCode: 409, httpVersion: nil, headerFields: nil)!
        return (response, Data("{\"code\":\"bound_to_another_account\"}".utf8))
      }
    }
    let outcome = try await transport.claimAppStoreTransaction(
      AppStoreClaimRequest(signedTransaction: "header.payload.signature"),
      token: SessionToken("test-token")
    )
    #expect(outcome == .boundToAnotherAccount)
  }
}
