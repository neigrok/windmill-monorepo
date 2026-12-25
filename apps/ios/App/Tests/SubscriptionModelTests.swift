import Foundation
import SyncEngine
import Synchronization
import Testing
@testable import Windmill

nonisolated final class FakeSubscriptionStore: SubscriptionStore, @unchecked Sendable {
  struct State {
    var sandboxBuild: Bool? = false
    var sandboxProbeCount = 0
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
    var unfinishedReads = 0
    var loadedProductIDs: [String] = []
    var purchases: [(productID: String, appAccountToken: UUID)] = []
    var syncCount = 0
  }

  let state = Mutex(State())
  let loadProductHandler = Mutex<(@Sendable (String) async throws -> StoreProduct)?>(nil)
  let purchaseHandler = Mutex<(@Sendable (String, UUID) async throws -> StorePurchaseResult)?>(nil)
  let updatesContinuation: AsyncStream<StoreVerifiedTransaction>.Continuation
  let updatesStream: AsyncStream<StoreVerifiedTransaction>

  init(sandboxBuild: Bool? = false) {
    let (stream, continuation) = AsyncStream<StoreVerifiedTransaction>.makeStream()
    updatesStream = stream
    updatesContinuation = continuation
    state.withLock { $0.sandboxBuild = sandboxBuild }
  }

  func isSandboxBuild() async -> Bool? {
    state.withLock { state in
      state.sandboxProbeCount += 1
      return state.sandboxBuild
    }
  }

  func loadProduct(id: String) async throws -> StoreProduct {
    state.withLock { $0.loadedProductIDs.append(id) }
    if let handler = loadProductHandler.withLock({ $0 }) {
      return try await handler(id)
    }
    return try state.withLock { try $0.productResult.get() }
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

  // Answered on the main actor: whoever asks there goes on in the turn that counts the read.
  @MainActor func unfinishedTransactions() async -> [StoreVerifiedTransaction] {
    state.withLock { state in
      state.unfinishedReads += 1
      return state.unfinished
    }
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
  static let redirectTarget = Mutex<URL?>(nil)

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    guard let callback = Self.handler.withLock({ $0 }) else {
      client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
      return
    }
    do {
      let (response, data) = try callback(request)
      if (300..<400).contains(response.statusCode), let target = Self.redirectTarget.withLock({ $0 }) {
        var redirected = URLRequest(url: target)
        redirected.httpMethod = request.httpMethod
        if let auth = request.value(forHTTPHeaderField: "Authorization") {
          redirected.setValue(auth, forHTTPHeaderField: "Authorization")
        }
        client?.urlProtocol(self, wasRedirectedTo: redirected, redirectResponse: response)
      }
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
      "never_subscribed_line_closed", "owner_line_open", "charged_twice", "sandbox_active_production_expired"
    ]
    #expect(Set(examples.keys) == expectedNames)

    let active = try #require(examples["active"])
    #expect(active.windmillOne == true)
    #expect(active.environment == "production")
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

    let sandbox = try #require(examples["sandbox_active_production_expired"])
    #expect(sandbox.windmillOne == true && sandbox.environment == "sandbox" && sandbox.purchasable.isEmpty)

    let closed = try #require(examples["never_subscribed_line_closed"])
    #expect(closed.purchasable.isEmpty && closed.offer == nil)
  }

  // The backend still sends `allowlisted`, always true, for builds up to 59 (subscriptions.md §5.3); this one ignores it.
  @Test func decodesAResponseThatStillCarriesAllowlisted() throws {
    let body = Data(#"""
      {"windmillOne":false,"environment":"production","allowlisted":true,"plan":null,"accessUntil":null,
       "governing":null,"others":[],"manage":null,"purchasable":["app_store"],
       "offer":{"aiAllowance":{"amount":"7.00","currency":"USD"}}}
      """#.utf8)

    let response = try JSONDecoder().decode(SubscriptionResponse.self, from: body)

    #expect(response == SubscriptionResponse(
      windmillOne: false, environment: "production", plan: nil, accessUntil: nil, governing: nil, others: [],
      manage: nil, purchasable: ["app_store"],
      offer: SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD"))
    ))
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

  @Test func aPlanReadAgainQuietlyStandsUntilItsAnswerLands() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let active = try #require(examples["active"])
    let cancelled = try #require(examples["cancelled_access_continues"])

    let accountId = UUID().uuidString.lowercased()
    let transport = FakeSubscriptionTransport()
    let model = SubscriptionModel(
      store: FakeSubscriptionStore(), transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountId, token: SessionToken("tok")) },
      sleep: { _ in }
    )

    let answer = SyncBox<CheckedContinuation<SubscriptionResponse, any Error>?>(nil)
    transport.fetchHandler.withLock { handler in
      handler = { _ in try await withCheckedThrowingContinuation { continuation in answer.withLock { $0 = continuation } } }
    }
    func read(_ response: Result<SubscriptionResponse, any Error>) async -> SubscriptionModel.ReadState {
      let reading = Task { await model.refresh(quietly: true) }
      while answer.withLock({ $0 }) == nil { await Task.yield() }
      let shown = model.readState
      answer.withLock { continuation in
        continuation?.resume(with: response)
        continuation = nil
      }
      await reading.value
      return shown
    }

    // Nothing is shown before the first answer, so the first read says it is loading.
    #expect(await read(.success(active)) == .loading)
    #expect(model.readState == .loaded(active))

    #expect(await read(.success(cancelled)) == .loaded(active))
    #expect(model.readState == .loaded(cancelled))

    #expect(await read(.failure(SubscriptionTransportError.transport)) == .loaded(cancelled))
    #expect(model.readState == .unavailable)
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
      windmillOne: true, environment: "production", plan: "windmill_one",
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

    // Sandbox build + line open: a sandbox purchase counts for every account (§6.2), so it buys and loads product.
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    await sandboxModel.refresh()
    #expect(sandboxModel.canBuyAppStore)
    #expect(sandboxStore.state.withLock(\.loadedProductIDs) == [SubscriptionWire.productID])
    #expect(sandboxModel.product?.id == SubscriptionWire.productID)

    // Production build + line open: buys and loads product.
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
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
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
      windmillOne: false, environment: "production", plan: nil,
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

  @Test func buy202PollTimeoutTransitionsToNonBlockingConfirmingDelayed() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (tx, finished) = Self.makeTransaction(appAccountToken: accountUUID)
    let copyBehind = SubscriptionResponse(
      windmillOne: false, environment: "production", plan: nil,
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
    #expect(model.activityState == .confirmingDelayed)
    #expect(!model.isBusy)
    #expect(!model.canBuyAppStore)

    // Manual refresh returning windmillOne == true completes .confirmingDelayed -> .bought.
    transport.state.withLock { $0.fetchResults = [.success(examples["active"]!)] }
    await model.refresh()
    #expect(model.activityState == .bought && model.windmillOne == true)

    // clearActivityState() preserves .confirmingDelayed (INV-12: copy lag must not re-enable buying);
    // only windmills confirmation or an account reset clears it.
    let copyBehindPurchasable = SubscriptionResponse(
      windmillOne: false, environment: "production", plan: nil,
      accessUntil: nil, governing: nil, others: [], manage: nil, purchasable: ["app_store"], offer: nil
    )
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!), .success(copyBehindPurchasable)]
      $0.claimResults = [.success(.recordedCopyBehind(copyBehindPurchasable))]
    }
    await model.refresh()
    await model.buy()
    await model.confirmingTask?.value
    #expect(model.activityState == .confirmingDelayed)
    #expect(!model.canBuyAppStore)
    model.clearActivityState()
    #expect(model.activityState == .confirmingDelayed)
    #expect(!model.canBuyAppStore)
    model.resetForAccountChange()
    #expect(model.activityState == .idle)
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
        sleep: { _ in try await Task.sleep(for: .seconds(60)) }
      )
      await model.refresh()
      await model.buy()
      model.stop()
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
    #expect(model.activityState == .purchaseFailed)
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
    #expect(model.activityState == .restoreFailed(.nothingFound))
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
    #expect(model.activityState == .restoreFailed(.storeUnreachable))
    #expect(telemetry.failures.last?.operation == "subscription.storekit")
    #expect(telemetry.events.contains { $0.name == "subscription_restore_completed" && $0.properties["outcome"] == "failed" })
  }

  // A restore says apart an App Store that holds no Windmill One and one it could not reach; Try again after either restores
  // again and never buys.
  @Test func aRestoreSaysWhatTheAppStoreAnsweredAndTryAgainRestoresAgain() async throws {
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

    store.state.withLock { $0.syncError = SubscriptionStoreError.unavailable }
    await model.restore()
    #expect(model.activityState == .restoreFailed(.storeUnreachable))
    #expect(PurchaseProgress(model.activityState).retry == .restore)

    store.state.withLock { $0.syncError = nil }
    await model.restore()
    #expect(model.activityState == .restoreFailed(.nothingFound))

    let (tx, finished) = Self.makeTransaction(id: 701, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx] }
    transport.state.withLock { $0.claimResults = [.success(.accepted(examples["active"]!))] }
    await model.restore()
    #expect(model.activityState == .restored)

    #expect(store.state.withLock(\.syncCount) == 3)
    #expect(store.state.withLock(\.purchases).isEmpty)
    #expect(finished.value == 1)
    #expect(telemetry.events.filter { $0.name.hasPrefix("subscription_restore") }.map { $0.properties["outcome"] ?? "started" } == [
      "started", "failed", "started", "empty", "started", "ok",
    ])
    #expect(telemetry.failures.map(\.operation) == ["subscription.storekit"])
  }

  // A restored transaction is often finished already, and then no launch claims it again: a claim the service could not
  // take is tried again while the app runs, and the sheet's "still adding it" holds until it lands.
  @Test func aRestoredClaimTheServiceCouldNotTakeIsTriedAgainUntilItLands() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let waits = SyncBox<[Duration]>([])
    let (tx, finished) = Self.makeTransaction(id: 702, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx] }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.unavailable), .success(.unavailable), .success(.accepted(examples["active"]!))]
    }
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { wait in waits.withLock { $0.append(wait) } },
      claimRetryDelays: [.seconds(5), .seconds(15), .seconds(30)]
    )
    await model.refresh()

    await model.restore()
    #expect(PurchaseProgress(model.activityState) == .received)
    #expect(!model.canBuyAppStore)

    await model.claimRetryTask?.value
    #expect(model.activityState == .restored)
    #expect(model.windmillOne == true)
    #expect(waits.withLock { $0 } == [.seconds(5), .seconds(15)])
    #expect(transport.state.withLock(\.claimRequests).count == 3)
    #expect(finished.value == 1)
    #expect(telemetry.events.map(\.name) == [
      "subscription_restore_started", "subscription_claim_refused", "subscription_claim_retry", "subscription_restore_completed",
      "subscription_claim_refused", "subscription_claim_accepted",
    ])
    #expect(telemetry.events.first { $0.name == "subscription_claim_retry" }?.properties == ["store": "app_store", "outcome": "started"])
    #expect(telemetry.events.first { $0.name == "subscription_restore_completed" }?.properties == ["store": "app_store", "outcome": "pending"])
  }

  // A claim refused until its waits run out says so, and stays said across the sheet's close, until Try again lands it.
  @Test func aClaimThatDoesNotHealSaysSoAndTryAgainClaimsAgain() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let waits = SyncBox<[Duration]>([])
    let (tx, finished) = Self.makeTransaction(id: 703, appAccountToken: accountUUID)
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.rateLimited), .success(.unavailable), .failure(SubscriptionTransportError.offline)]
    }
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { wait in waits.withLock { $0.append(wait) } },
      claimRetryDelays: [.seconds(5), .seconds(15)]
    )
    await model.refresh()

    await model.buy()
    await model.claimRetryTask?.value
    #expect(model.activityState == .claimStopped)
    #expect(PurchaseProgress(model.activityState) == .notAdded)
    #expect(waits.withLock { $0 } == [.seconds(5), .seconds(15)])
    #expect(finished.value == 0)

    model.clearActivityState()
    await model.refresh()
    #expect(model.activityState == .claimStopped)
    #expect(!model.canBuyAppStore)

    transport.state.withLock { $0.claimResults = [.success(.accepted(examples["active"]!))] }
    model.claimAgain()
    #expect(model.activityState == .claimUnavailable)
    await model.claimRetryTask?.value
    #expect(model.activityState == .bought)
    #expect(waits.withLock { $0 } == [.seconds(5), .seconds(15), .zero])
    #expect(transport.state.withLock(\.claimRequests).count == 4)
    #expect(finished.value == 1)
    #expect(telemetry.events.filter { $0.name == "subscription_claim_retry" }.map { $0.properties["outcome"] } == ["started", "stopped", "started"])
    #expect(telemetry.events.filter { $0.name == "subscription_claim_refused" }.map { $0.properties["code"] } == [
      "rate_limited", "subscriptions_unavailable", "offline",
    ])
    for event in telemetry.events {
      #expect(TelemetryPrivacy.events.contains(event.name))
      #expect(TelemetryPrivacy.properties(event.properties).count == event.properties.count, "\(event.name)")
    }
  }

  // A read once begun lands though the page that asked for it has gone, and the newest of two overlapping reads wins.
  @Test func aReadLandsThoughThePageThatAskedForItHasGone() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let transport = FakeSubscriptionTransport()
    let entered = FinishCounter()
    let released = SyncBox<Bool>(false)
    let model = SubscriptionModel(
      store: FakeSubscriptionStore(sandboxBuild: false), transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    transport.fetchHandler.withLock { handler in
      handler = { _ in
        let call = entered.count.withLock { count -> Int in
          count += 1
          return count
        }
        let deadline = ContinuousClock.now + .seconds(10)
        while !released.withLock({ $0 }), ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        return call == 1 ? examples["never_subscribed_line_open"]! : examples["active"]!
      }
    }

    let older = Task { await model.refresh() }
    let deadline = ContinuousClock.now + .seconds(10)
    while entered.value < 1, ContinuousClock.now < deadline { await Task.yield() }
    let newer = Task { await model.refresh() }
    while entered.value < 2, ContinuousClock.now < deadline { await Task.yield() }
    try #require(entered.value == 2)
    #expect(model.readState == .loading)

    newer.cancel()
    released.withLock { $0 = true }
    await newer.value
    await older.value
    #expect(model.readState == .loaded(examples["active"]!))
  }

  // A try made while the session is paused is refused as one the service could not take: the tries run out into "couldn't
  // add it", whose Try again lands the restore once the session is back.
  @Test func aRetryOnAPausedSessionCountsAsRefusedAndTryAgainLandsIt() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let paused = SyncBox<Bool>(false)
    let (tx, _) = Self.makeTransaction(id: 704, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx] }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.unavailable), .success(.accepted(examples["active"]!))]
    }
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: {
        SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: paused.withLock { $0 } ? nil : SessionToken("tok"))
      },
      sleep: { _ in },
      claimRetryDelays: [.seconds(5), .seconds(15)]
    )
    await model.refresh()

    await model.restore()
    paused.withLock { $0 = true }
    await model.claimRetryTask?.value
    #expect(model.activityState == .claimStopped)
    #expect(transport.state.withLock(\.claimRequests).count == 1)

    paused.withLock { $0 = false }
    model.claimAgain()
    await model.claimRetryTask?.value
    #expect(model.activityState == .restored)
    #expect(transport.state.withLock(\.claimRequests).count == 2)
  }

  // A purchase the App Store holds that the service takes but that turns on no Windmill One, as one that has expired, is
  // said as that, never as no purchase found.
  @Test func aRestoreTheServiceTookThatTurnsNothingOnSaysSo() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: true)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, finished) = Self.makeTransaction(id: 705, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx] }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.accepted(examples["expired_line_open"]!))]
    }
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()

    await model.restore()
    #expect(model.activityState == .restoreFailed(.notEntitled))
    #expect(finished.value == 1)
    #expect(telemetry.events.last == SubscriptionTelemetrySpy.EventRecord(
      name: "subscription_restore_completed", properties: ["store": "app_store", "outcome": "not_entitled"]))
    #expect(TelemetryPrivacy.properties(telemetry.events.last?.properties ?? [:]).count == 2)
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
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.accepted(examples["active"]!))]
    }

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

    // Only the first request is held: a second one would be answered at once, and shows in the counts below.
    transport.claimHandler.withLock { $0 = nil }

    // The second reclaim has joined the held claim once its read is counted.
    let secondReclaim = Task { await model.reclaimUnfinishedTransactions() }
    while store.state.withLock(\.unfinishedReads) < 2 { await Task.yield() }

    claimContinuation.withLock { $0 }?.resume(returning: .accepted(examples["active"]!))
    await firstReclaim.value
    await secondReclaim.value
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

  // Finding #1: Foreground buy() / restore() joining an already-in-flight background claim settles cleanly without wedging.
  @Test func foregroundBuyAndRestoreJoinInFlightBackgroundClaimWithoutWedging() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, finished) = Self.makeTransaction(id: 910, appAccountToken: accountUUID)
    store.state.withLock {
      $0.purchaseResult = .success(.verified(tx))
      $0.entitlements = [tx]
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
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()

    // Background Transaction.updates arrives first and puts tx 910 in flight.
    model.startTransactionUpdates()
    store.yieldUpdate(tx)
    while claimContinuation.withLock({ $0 }) == nil { await Task.yield() }

    // Foreground buy() returns the exact same transaction while background claim is still in flight.
    let buyTask = Task { await model.buy() }
    while model.activityState != .claiming { await Task.yield() }
    #expect(transport.state.withLock(\.claimRequests).count == 1)

    // Settle the single shared HTTP claim; buy() must transition to .bought (never stuck in .purchasing/.claiming).
    claimContinuation.withLock { $0 }?.resume(returning: .accepted(examples["active"]!))
    await buyTask.value
    #expect(model.activityState == .bought)
    #expect(!model.isBusy)
    #expect(finished.value == 1)
    #expect(transport.state.withLock(\.claimRequests).count == 1)
    #expect(telemetry.events.filter { $0.name == "subscription_claim_accepted" }.count == 1)

    // Same race with restore() and a 409 refusal: restore() settles cleanly to .boundToAnotherAccount.
    let (tx2, finished2) = Self.makeTransaction(id: 911, appAccountToken: accountUUID)
    store.state.withLock { $0.entitlements = [tx2] }
    claimContinuation.withLock { $0 = nil }
    store.yieldUpdate(tx2)
    while claimContinuation.withLock({ $0 }) == nil { await Task.yield() }

    let restoreTask = Task { await model.restore() }
    while model.activityState != .claiming { await Task.yield() }
    claimContinuation.withLock { $0 }?.resume(returning: .boundToAnotherAccount)
    await restoreTask.value
    store.finishUpdates()
    await model.updatesTask?.value
    #expect(model.activityState == .boundToAnotherAccount)
    #expect(!model.isBusy)
    #expect(finished2.value == 1)
  }

  // Finding #2: Background reclaim and Transaction.updates skip another account's appAccountToken; explicit restore still claims it.
  @Test func backgroundPathsSkipOtherAccountsTransactionsWhileExplicitRestoreStillClaims() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountA = UUID()
    let accountB = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (txA, finishedA) = Self.makeTransaction(id: 920, appAccountToken: accountA)
    store.state.withLock {
      $0.unfinished = [txA]
      $0.entitlements = [txA]
    }
    transport.state.withLock { $0.claimResults = [.success(.boundToAnotherAccount)] }

    let session = SyncBox<SubscriptionSession?>(SubscriptionSession(accountId: accountB.uuidString.lowercased(), token: SessionToken("tok-b")))
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { session.withLock { $0 } }, sleep: { _ in }
    )

    // Account B's background reclaim & Transaction.updates must NOT touch Account A's txA!
    await model.reclaimUnfinishedTransactions()
    model.startTransactionUpdates()
    store.yieldUpdate(txA)
    store.finishUpdates()
    await model.updatesTask?.value
    #expect(transport.state.withLock(\.claimRequests).isEmpty)
    #expect(finishedA.value == 0)

    // When Account A signs in, txA is still unfinished and reclaims cleanly!
    session.withLock { $0 = SubscriptionSession(accountId: accountA.uuidString.lowercased(), token: SessionToken("tok-a")) }
    model.accountChanged(to: accountA.uuidString.lowercased())
    transport.state.withLock { $0.claimResults = [.success(.accepted(examples["active"]!))] }
    await model.reclaimUnfinishedTransactions()
    #expect(transport.state.withLock(\.claimRequests).count == 1)
    #expect(finishedA.value == 1)
    #expect(model.windmillOne == true)

    // Explicit restore under Account B STILL claims txA and surfaces .boundToAnotherAccount (R-3 / R-9).
    let (txOther, finishedOther) = Self.makeTransaction(id: 921, appAccountToken: accountA)
    store.state.withLock { $0.entitlements = [txOther] }
    session.withLock { $0 = SubscriptionSession(accountId: accountB.uuidString.lowercased(), token: SessionToken("tok-b")) }
    model.accountChanged(to: accountB.uuidString.lowercased())
    transport.state.withLock { $0.claimResults = [.success(.boundToAnotherAccount)] }
    await model.restore()
    #expect(model.activityState == .boundToAnotherAccount)
    #expect(finishedOther.value == 1)
  }

  // Finding #3: Cancelling buy() during loadProduct or claim(), or restore() during claim(), resets to .idle without false failure events.
  @Test func cancellingBuyOrRestoreDuringProductLoadOrClaimResetsToIdleCleanly() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    let (tx, finished) = Self.makeTransaction(id: 930, appAccountToken: accountUUID)
    store.state.withLock {
      $0.purchaseResult = .success(.verified(tx))
      $0.entitlements = [tx]
    }
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )

    // 1. Cancel buy() during claim(): must reset to .idle and keep tx unfinished.
    await model.refresh()
    let claimStarted = FinishCounter()
    transport.claimHandler.withLock { handler in
      handler = { _, _ in
        claimStarted.increment()
        try await Task.sleep(for: .seconds(30))
        return .accepted(examples["active"]!)
      }
    }
    let buyTask = Task { await model.buy() }
    while claimStarted.value == 0 || model.activityState != .claiming { await Task.yield() }
    buyTask.cancel()
    await buyTask.value
    #expect(model.activityState == .idle && !model.isBusy && finished.value == 0)

    // 2. Cancel restore() during claim(): must reset to .idle and emit NO subscription_restore_completed(failed).
    let restoreTask = Task { await model.restore() }
    while claimStarted.value < 2 || model.activityState != .claiming { await Task.yield() }
    restoreTask.cancel()
    await restoreTask.value
    #expect(model.activityState == .idle && !model.isBusy && finished.value == 0)
    #expect(!telemetry.events.contains { $0.name == "subscription_restore_completed" })

    // 3. Cancel buy() during loadProduct(): must reset to .idle without emitting subscription_purchase_failed.
    let loadStore = FakeSubscriptionStore(sandboxBuild: false)
    let loadTelemetry = SubscriptionTelemetrySpy()
    let loadTransport = FakeSubscriptionTransport()
    loadTransport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }
    loadStore.state.withLock { $0.productResult = .failure(SubscriptionStoreError.unavailable) }
    let loadModel = SubscriptionModel(
      store: loadStore, transport: loadTransport, telemetry: loadTelemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await loadModel.refresh()
    #expect(loadModel.productState == .failed)

    let loadEntered = FinishCounter()
    loadStore.loadProductHandler.withLock { handler in
      handler = { _ in
        loadEntered.increment()
        try await Task.sleep(for: .seconds(30))
        return StoreProduct(id: SubscriptionWire.productID, displayName: "Windmill One", displayPrice: "$12.00", subscriptionPeriod: nil)
      }
    }
    let buyLoadTask = Task { await loadModel.buy() }
    while loadEntered.value == 0 { await Task.yield() }
    buyLoadTask.cancel()
    await buyLoadTask.value
    #expect(loadModel.activityState == .idle && !loadModel.isBusy)
    #expect(!loadTelemetry.events.contains { $0.name == "subscription_purchase_failed" })
  }

  // Finding #4: GET /v1/subscription returning 429 records api_request_failed without reporting a Sentry Issue.
  @Test func read429DoesNotReportSentryIssue() async {
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let telemetry = SubscriptionTelemetrySpy()
    transport.state.withLock { $0.fetchResults = [.failure(SubscriptionTransportError.http(status: 429))] }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: telemetry,
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )
    await model.refresh()
    #expect(model.readState == .unavailable)
    #expect(telemetry.failures.isEmpty)
    #expect(telemetry.events.contains { $0.name == "api_request_failed" && $0.properties["operation"] == "subscription.read" && $0.properties["status"] == "429" })
  }

  // Finding #5: sessionRefreshed() during in-flight launch reclaim coalesces instead of cancelling it.
  @Test func sessionRefreshedCoalescesWithInFlightLaunchReclaim() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (tx, finished) = Self.makeTransaction(id: 950, appAccountToken: accountUUID)
    store.state.withLock { $0.unfinished = [tx] }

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
    model.start()
    while claimContinuation.withLock({ $0 }) == nil { await Task.yield() }

    // Calling sessionRefreshed() while launch reclaim is in flight must NOT cancel it.
    model.sessionRefreshed()
    claimContinuation.withLock { $0 }?.resume(returning: .accepted(examples["active"]!))
    await model.reclaimTask?.value
    model.stop()

    #expect(finished.value == 1)
    #expect(model.windmillOne == true)
    #expect(transport.state.withLock(\.claimRequests).count == 1)
  }

  // Finding #7: Transient AppTransaction.shared failure (nil) fails closed and re-probes on subsequent refresh().
  @Test func transientSandboxProbeFailureFailsClosedAndRecoversOnNextRefresh() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: nil)
    let transport = FakeSubscriptionTransport()
    transport.state.withLock { $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)] }

    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in }
    )

    // First refresh: sandbox probe returns nil -> fails closed (cannot buy, does not load product).
    await model.refresh()
    #expect(model.isSandboxBuild == nil)
    #expect(!model.canBuyAppStore)
    #expect(store.state.withLock(\.loadedProductIDs).isEmpty)
    #expect(store.state.withLock(\.sandboxProbeCount) == 1)

    // Second refresh: probe recovers and returns false (production) -> canBuyAppStore opens and loads product.
    store.state.withLock { $0.sandboxBuild = false }
    await model.refresh()
    #expect(model.isSandboxBuild == false)
    #expect(model.canBuyAppStore)
    #expect(store.state.withLock(\.loadedProductIDs) == [SubscriptionWire.productID])
    #expect(store.state.withLock(\.sandboxProbeCount) == 2)
  }

  // Finding #8: Older overlapping refresh() cannot clobber a newer confirming poll result.
  @Test func confirmingPollBumpsReadGenerationSoStaleRefreshCannotClobberIt() async throws {
    let examples = try Self.loadSubscriptionExamples()
    let accountUUID = UUID()
    let store = FakeSubscriptionStore(sandboxBuild: false)
    let transport = FakeSubscriptionTransport()
    let (tx, _) = Self.makeTransaction(id: 980, appAccountToken: accountUUID)
    let copyBehind = SubscriptionResponse(
      windmillOne: false, environment: "production", plan: nil,
      accessUntil: nil, governing: nil, others: [], manage: nil, purchasable: [], offer: nil
    )
    store.state.withLock { $0.purchaseResult = .success(.verified(tx)) }
    transport.state.withLock {
      $0.fetchResults = [.success(examples["never_subscribed_line_open"]!)]
      $0.claimResults = [.success(.recordedCopyBehind(copyBehind))]
    }

    let sleepGate = SyncBox<CheckedContinuation<Void, any Error>?>(nil)
    let model = SubscriptionModel(
      store: store, transport: transport, telemetry: SubscriptionTelemetrySpy(),
      session: { SubscriptionSession(accountId: accountUUID.uuidString.lowercased(), token: SessionToken("tok")) },
      sleep: { _ in
        try await withCheckedThrowingContinuation { continuation in
          sleepGate.withLock { $0 = continuation }
        }
      },
      confirmingPollInterval: .milliseconds(1),
      confirmingMaxAttempts: 2
    )
    await model.refresh()
    await model.buy()
    while sleepGate.withLock({ $0 }) == nil { await Task.yield() }

    // Start an overlapping refresh() that hangs while confirming poll completes with active entitlement.
    let staleRefreshContinuation = SyncBox<CheckedContinuation<SubscriptionResponse, any Error>?>(nil)
    let fetchCount = FinishCounter()
    transport.fetchHandler.withLock { handler in
      handler = { _ in
        let call = fetchCount.count.withLock { c -> Int in c += 1; return c }
        if call == 1 {
          return try await withCheckedThrowingContinuation { continuation in
            staleRefreshContinuation.withLock { $0 = continuation }
          }
        }
        return examples["active"]!
      }
    }

    let staleRefresh = Task { await model.refresh() }
    while staleRefreshContinuation.withLock({ $0 }) == nil { await Task.yield() }

    // Let confirming poll finish and write active entitlement.
    sleepGate.withLock { $0 }?.resume()
    await model.confirmingTask?.value
    #expect(model.windmillOne == true && model.activityState == .bought)

    // Now the stale refresh finishes with stale copyBehind: must be ignored!
    staleRefreshContinuation.withLock { $0 }?.resume(returning: copyBehind)
    await staleRefresh.value
    #expect(model.windmillOne == true && model.activityState == .bought)
  }

  // Finding #10: HTTPSubscriptionTransport blocks cross-origin redirects without forwarding Authorization and rejects foreign origins.
  @Test func httpTransportBlocksCrossOriginRedirectWithoutForwardingAuthorization() async {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [SubscriptionURLProtocolStub.self]
    let session = URLSession(configuration: config, delegate: AiInstallationRedirects(), delegateQueue: nil)
    let transport = HTTPSubscriptionTransport(baseURL: URL(string: "https://windmill.invalid")!, readSession: session, claimSession: session)
    defer {
      SubscriptionURLProtocolStub.handler.withLock { $0 = nil }
      SubscriptionURLProtocolStub.redirectTarget.withLock { $0 = nil }
    }

    let seenHosts = SyncBox<[String]>([])
    SubscriptionURLProtocolStub.redirectTarget.withLock { $0 = URL(string: "https://evil.invalid/steal")! }
    SubscriptionURLProtocolStub.handler.withLock { handler in
      handler = { request in
        seenHosts.withLock { $0.append(request.url?.host ?? "") }
        let response = HTTPURLResponse(
          url: request.url!,
          statusCode: 302,
          httpVersion: nil,
          headerFields: ["Location": "https://evil.invalid/steal"]
        )!
        return (response, Data())
      }
    }

    do {
      _ = try await transport.fetchSubscription(token: SessionToken("secret-bearer"))
      Issue.record("Expected redirect to be refused")
    } catch let error as SubscriptionTransportError {
      #expect(error == .http(status: 302))
    } catch {
      Issue.record("Unexpected error: \(error)")
    }
    #expect(seenHosts.withLock { $0 } == ["windmill.invalid"])

    // Also verify origin-mismatch guard rejects a response whose URL host differs from baseURL.
    SubscriptionURLProtocolStub.redirectTarget.withLock { $0 = nil }
    SubscriptionURLProtocolStub.handler.withLock { handler in
      handler = { _ in
        let foreign = HTTPURLResponse(url: URL(string: "https://evil.invalid/v1/subscription")!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        return (foreign, Data("{}".utf8))
      }
    }
    do {
      _ = try await transport.fetchSubscription(token: SessionToken("secret-bearer"))
      Issue.record("Expected foreign origin response to be rejected")
    } catch let error as SubscriptionTransportError {
      #expect(error == .transport)
    } catch {
      Issue.record("Unexpected error: \(error)")
    }
  }
}
