import Foundation
import Observation
import SyncEngine

nonisolated struct SubscriptionSession: Equatable, Sendable {
  let accountId: String
  let token: SessionToken?
}

@Observable @MainActor
final class SubscriptionModel {
  static let productID = SubscriptionWire.productID
  static let defaultConfirmingPollInterval: Duration = .seconds(2)
  static let defaultConfirmingMaxAttempts = 15

  enum ReadState: Equatable {
    case idle
    case loading
    case loaded(SubscriptionResponse)
    case unavailable
  }

  enum ProductState: Equatable {
    case idle
    case loading
    case loaded(StoreProduct)
    case failed
  }

  enum ActivityState: Equatable {
    case idle
    case purchasing
    case claiming
    case confirming
    case restoring
    case bought
    case restored
    case pending
    case cancelled
    case boundToAnotherAccount
    case restoreNothingFound
    case signedOut
    case claimFailed
    case claimUnavailable
    case storeUnavailable
  }

  enum ClaimSource {
    case buy
    case restore
    case background
  }

  private struct ClaimKey: Hashable {
    let epoch: Int
    let transactionID: UInt64
  }

  let store: any SubscriptionStore
  let transport: any SubscriptionTransport
  let telemetry: any Telemetry
  let sleep: @Sendable (Duration) async throws -> Void
  let confirmingPollInterval: Duration
  let confirmingMaxAttempts: Int

  @ObservationIgnored var sessionProvider: @MainActor () -> SubscriptionSession?
  #if DEBUG
  @ObservationIgnored var onVerifiedTransaction: (@MainActor (StoreVerifiedTransaction) -> Void)?
  #endif

  private(set) var readState: ReadState = .idle
  private(set) var productState: ProductState = .idle
  private(set) var activityState: ActivityState = .idle
  private(set) var isSandboxBuild: Bool?

  @ObservationIgnored private var accountEpoch = 0
  @ObservationIgnored private var readGeneration = 0
  @ObservationIgnored private var observedAccountId: String?
  @ObservationIgnored private var started = false
  @ObservationIgnored private var confirmingCompletionState: ActivityState = .bought
  @ObservationIgnored private var inFlightClaims: Set<ClaimKey> = []
  @ObservationIgnored var confirmingTask: Task<Void, Never>?
  @ObservationIgnored var updatesTask: Task<Void, Never>?
  @ObservationIgnored var reclaimTask: Task<Void, Never>?

  init(
    store: any SubscriptionStore = StoreKitSubscriptionStore(),
    transport: any SubscriptionTransport = UnconfiguredSubscriptionTransport(),
    telemetry: any Telemetry = NoopTelemetry(),
    session: @escaping @MainActor () -> SubscriptionSession? = { nil },
    sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
    confirmingPollInterval: Duration = defaultConfirmingPollInterval,
    confirmingMaxAttempts: Int = defaultConfirmingMaxAttempts
  ) {
    self.store = store
    self.transport = transport
    self.telemetry = telemetry
    self.sessionProvider = session
    self.sleep = sleep
    self.confirmingPollInterval = confirmingPollInterval
    self.confirmingMaxAttempts = confirmingMaxAttempts
    self.observedAccountId = session()?.accountId
  }

  var subscription: SubscriptionResponse? {
    guard case .loaded(let response) = readState else { return nil }
    return response
  }

  var windmillOne: Bool? {
    subscription?.windmillOne
  }

  var product: StoreProduct? {
    guard case .loaded(let product) = productState else { return nil }
    return product
  }

  var isBusy: Bool {
    switch activityState {
    case .purchasing, .claiming, .restoring: true
    default: false
    }
  }

  var canBuyAppStore: Bool {
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          session.token != nil,
          case .loaded(let response) = readState,
          response.isAppStorePurchasable,
          let sandbox = isSandboxBuild,
          !sandbox || response.allowlisted,
          activityState != .confirming else { return false }
    return true
  }

  func start() {
    guard !started else { return }
    started = true
    startTransactionUpdates()
    scheduleReclaimIfSignedIn()
  }

  func stop() {
    started = false
    updatesTask?.cancel()
    updatesTask = nil
    reclaimTask?.cancel()
    reclaimTask = nil
    confirmingTask?.cancel()
    confirmingTask = nil
  }

  func accountChanged(to newAccountId: String?) {
    guard newAccountId != observedAccountId else { return }
    observedAccountId = newAccountId
    resetState()
    if started, newAccountId != nil {
      scheduleReclaimIfSignedIn()
    }
  }

  func resetForAccountChange() {
    observedAccountId = sessionProvider()?.accountId
    resetState()
  }

  private func resetState() {
    accountEpoch += 1
    readGeneration += 1
    confirmingTask?.cancel()
    confirmingTask = nil
    reclaimTask?.cancel()
    reclaimTask = nil
    readState = .idle
    productState = .idle
    activityState = .idle
  }

  func sessionRefreshed() {
    guard started else { return }
    scheduleReclaimIfSignedIn()
  }

  func clearActivityState() {
    guard !isBusy, activityState != .confirming else { return }
    activityState = .idle
  }

  func recordBuyControlShown() {
    telemetry.event("subscription_buy_shown", properties: ["store": SubscriptionWire.appStore])
  }

  func recordManageOpened(store: String) {
    telemetry.event("subscription_manage_opened", properties: ["store": store])
  }

  func refresh() async {
    guard let session = sessionProvider() else {
      resetSignedOutState()
      return
    }
    guard let token = session.token else {
      readState = .unavailable
      productState = .idle
      return
    }
    let accountId = session.accountId
    let epoch = accountEpoch
    readGeneration += 1
    let generation = readGeneration
    readState = .loading

    if isSandboxBuild == nil {
      let sandbox = await store.isSandboxBuild()
      guard isCurrent(epoch: epoch, accountId: accountId), readGeneration == generation else { return }
      isSandboxBuild = sandbox
    }

    let start = ContinuousClock.now
    do {
      let response = try await transport.fetchSubscription(token: token)
      guard isCurrent(epoch: epoch, accountId: accountId), readGeneration == generation else { return }
      applyReadResponse(response)
      if canBuyAppStore {
        await loadProductIfAllowed(epoch: epoch, accountId: accountId)
      } else {
        productState = .idle
      }
    } catch is CancellationError {
      return
    } catch {
      guard isCurrent(epoch: epoch, accountId: accountId), readGeneration == generation else { return }
      readState = .unavailable
      productState = .idle
      reportReadFailure(error, durationMs: Self.elapsedMs(since: start))
    }
  }

  func loadProduct() async {
    guard canBuyAppStore, let session = sessionProvider() else { return }
    await loadProductIfAllowed(epoch: accountEpoch, accountId: session.accountId)
  }

  func buy() async {
    guard !isBusy else { return }
    guard let session = sessionProvider(),
          let accountUUID = UUID(uuidString: session.accountId),
          let token = session.token else {
      activityState = .signedOut
      return
    }
    guard canBuyAppStore else { return }

    let accountId = session.accountId
    let epoch = accountEpoch
    telemetry.event("subscription_purchase_started", properties: ["store": SubscriptionWire.appStore])
    activityState = .purchasing

    if case .loaded = productState {} else {
      await loadProductIfAllowed(epoch: epoch, accountId: accountId)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      guard case .loaded = productState else {
        telemetry.event("subscription_purchase_failed", properties: ["store": SubscriptionWire.appStore, "reason": "storekit"])
        activityState = .storeUnavailable
        return
      }
    }

    do {
      let result = try await store.purchase(productID: Self.productID, appAccountToken: accountUUID)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      switch result {
      case .verified(let transaction):
        #if DEBUG
        onVerifiedTransaction?(transaction)
        #endif
        telemetry.event("subscription_purchase_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "ok"])
        await claim(transaction, source: .buy, accountId: accountId, token: token, epoch: epoch)
      case .unverified:
        telemetry.failure("subscription.storekit", kind: "unverified", properties: ["store": SubscriptionWire.appStore])
        telemetry.event("subscription_purchase_failed", properties: ["store": SubscriptionWire.appStore, "reason": "unverified"])
        activityState = .claimFailed
      case .userCancelled:
        telemetry.event("subscription_purchase_cancelled", properties: ["store": SubscriptionWire.appStore])
        activityState = .cancelled
      case .pending:
        telemetry.event("subscription_purchase_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "pending"])
        activityState = .pending
      }
    } catch is CancellationError {
      if isCurrent(epoch: epoch, accountId: accountId) { activityState = .idle }
    } catch SubscriptionStoreError.userCancelled {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      telemetry.event("subscription_purchase_cancelled", properties: ["store": SubscriptionWire.appStore])
      activityState = .cancelled
    } catch {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      telemetry.failure("subscription.storekit", kind: "storekit", properties: ["store": SubscriptionWire.appStore])
      telemetry.event("subscription_purchase_failed", properties: ["store": SubscriptionWire.appStore, "reason": "storekit"])
      activityState = .storeUnavailable
    }
  }

  func restore() async {
    guard !isBusy else { return }
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          let token = session.token else {
      activityState = .signedOut
      return
    }
    let accountId = session.accountId
    let epoch = accountEpoch
    telemetry.event("subscription_restore_started", properties: ["store": SubscriptionWire.appStore])
    activityState = .restoring

    do {
      try await store.syncAppStore()
    } catch is CancellationError {
      if isCurrent(epoch: epoch, accountId: accountId) { activityState = .idle }
      return
    } catch SubscriptionStoreError.userCancelled {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "cancelled"])
      activityState = .cancelled
      return
    } catch {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      telemetry.failure("subscription.storekit", kind: "storekit", properties: ["store": SubscriptionWire.appStore])
      telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "failed"])
      activityState = .storeUnavailable
      return
    }

    guard isCurrent(epoch: epoch, accountId: accountId) else { return }
    let entitlements = await store.currentEntitlements().filter { $0.productID == Self.productID }
    guard isCurrent(epoch: epoch, accountId: accountId) else { return }
    guard !entitlements.isEmpty else {
      telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "empty"])
      activityState = .restoreNothingFound
      return
    }

    for transaction in entitlements {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      await claim(transaction, source: .restore, accountId: accountId, token: token, epoch: epoch)
      if activityState == .restored || activityState == .confirming { break }
    }

    guard isCurrent(epoch: epoch, accountId: accountId) else { return }
    let outcome: String = switch activityState {
    case .restored: "ok"
    case .confirming: "pending"
    case .boundToAnotherAccount, .signedOut: "refused"
    case .restoreNothingFound: "empty"
    case .cancelled: "cancelled"
    default: "failed"
    }
    telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": outcome])
  }

  func reclaimUnfinishedTransactions() async {
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          let token = session.token else { return }
    let accountId = session.accountId
    let epoch = accountEpoch
    let unfinished = await store.unfinishedTransactions().filter { $0.productID == Self.productID }
    guard isCurrent(epoch: epoch, accountId: accountId) else { return }
    for transaction in unfinished {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      await claim(transaction, source: .background, accountId: accountId, token: token, epoch: epoch)
    }
  }

  func startTransactionUpdates() {
    guard updatesTask == nil else { return }
    let updates = store.transactionUpdates()
    updatesTask = Task { [weak self] in
      for await transaction in updates {
        guard let self, !Task.isCancelled else { return }
        guard transaction.productID == Self.productID,
              let session = self.sessionProvider(),
              UUID(uuidString: session.accountId) != nil,
              let token = session.token else { continue }
        await self.claim(transaction, source: .background, accountId: session.accountId, token: token, epoch: self.accountEpoch)
      }
    }
  }

  private func scheduleReclaimIfSignedIn() {
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          session.token != nil else { return }
    reclaimTask?.cancel()
    reclaimTask = Task { [weak self] in
      await self?.reclaimUnfinishedTransactions()
    }
  }

  private func resetSignedOutState() {
    confirmingTask?.cancel()
    confirmingTask = nil
    readState = .idle
    productState = .idle
    if !isBusy { activityState = .idle }
  }

  private func isCurrent(epoch: Int, accountId: String) -> Bool {
    accountEpoch == epoch && sessionProvider()?.accountId == accountId
  }

  private func applyReadResponse(_ response: SubscriptionResponse) {
    readState = .loaded(response)
    if activityState == .confirming, response.windmillOne {
      confirmingTask?.cancel()
      confirmingTask = nil
      activityState = confirmingCompletionState
    }
  }

  private func loadProductIfAllowed(epoch: Int, accountId: String) async {
    guard canBuyAppStore, productState != .loading else { return }
    if case .loaded = productState { return }
    productState = .loading
    do {
      let loaded = try await store.loadProduct(id: Self.productID)
      guard isCurrent(epoch: epoch, accountId: accountId), canBuyAppStore else {
        if isCurrent(epoch: epoch, accountId: accountId) { productState = .idle }
        return
      }
      productState = .loaded(loaded)
    } catch is CancellationError {
      if isCurrent(epoch: epoch, accountId: accountId) { productState = .idle }
    } catch {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      productState = .failed
      telemetry.failure("subscription.storekit", kind: "storekit", properties: ["store": SubscriptionWire.appStore])
    }
  }

  private func claim(
    _ transaction: StoreVerifiedTransaction,
    source: ClaimSource,
    accountId: String,
    token: SessionToken,
    epoch: Int
  ) async {
    guard transaction.productID == Self.productID else { return }
    let key = ClaimKey(epoch: epoch, transactionID: transaction.id)
    guard inFlightClaims.insert(key).inserted else { return }
    defer { inFlightClaims.remove(key) }

    if source != .background { activityState = .claiming }
    let start = ContinuousClock.now
    do {
      let outcome = try await transport.claimAppStoreTransaction(
        AppStoreClaimRequest(signedTransaction: transaction.jwsRepresentation),
        token: token
      )
      let durationMs = Self.elapsedMs(since: start)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      switch outcome {
      case .accepted(let response):
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        confirmingTask?.cancel()
        confirmingTask = nil
        readGeneration += 1
        readState = .loaded(response)
        if !canBuyAppStore { productState = .idle }
        telemetry.event("subscription_claim_accepted", properties: ["store": SubscriptionWire.appStore, "outcome": "ok"], durationMs: durationMs)
        switch source {
        case .buy:
          activityState = response.windmillOne ? .bought : .idle
        case .restore:
          activityState = response.windmillOne ? .restored : .restoreNothingFound
        case .background:
          if activityState == .confirming, response.windmillOne {
            activityState = confirmingCompletionState
          } else if activityState == .claimUnavailable || activityState == .claimFailed {
            activityState = .idle
          }
        }
      case .recordedCopyBehind(let response):
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        readGeneration += 1
        readState = .loaded(response)
        productState = .idle
        telemetry.event("subscription_claim_accepted", properties: ["store": SubscriptionWire.appStore, "outcome": "copy_behind"], durationMs: durationMs)
        let completion: ActivityState = switch source {
        case .buy: .bought
        case .restore: .restored
        case .background: activityState == .confirming ? confirmingCompletionState : .idle
        }
        confirmingCompletionState = completion
        activityState = .confirming
        startConfirmingPoll(accountId: accountId, epoch: epoch, completionState: completion)
      case .boundToAnotherAccount:
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "bound_to_another_account"], durationMs: durationMs)
        if source != .background { activityState = .boundToAnotherAccount }
      case .invalidTransaction:
        telemetry.failure(
          "subscription.claim",
          kind: "refusal",
          properties: ["method": "POST", "route": "/v1/subscription", "status": "400", "code": "invalid_transaction", "store": SubscriptionWire.appStore],
          durationMs: durationMs
        )
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "invalid_transaction"], durationMs: durationMs)
        if source != .background { activityState = .claimFailed }
      case .rateLimited:
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "rate_limited"], durationMs: durationMs)
        if source != .background { activityState = .claimUnavailable }
      case .unavailable:
        telemetry.failure(
          "subscription.claim",
          kind: "http",
          properties: ["method": "POST", "route": "/v1/subscription", "status": "503", "code": "subscriptions_unavailable", "store": SubscriptionWire.appStore],
          durationMs: durationMs
        )
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "subscriptions_unavailable"], durationMs: durationMs)
        if source != .background { activityState = .claimUnavailable }
      case .unauthorized:
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "unauthorized"], durationMs: durationMs)
        if source != .background { activityState = .signedOut }
      }
    } catch is CancellationError {
      return
    } catch {
      let durationMs = Self.elapsedMs(since: start)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      reportClaimTransportFailure(error, durationMs: durationMs)
      if source != .background { activityState = .claimUnavailable }
    }
  }

  private func startConfirmingPoll(accountId: String, epoch: Int, completionState: ActivityState) {
    confirmingTask?.cancel()
    confirmingTask = Task { [weak self] in
      guard let self else { return }
      for _ in 0..<self.confirmingMaxAttempts {
        do { try await self.sleep(self.confirmingPollInterval) }
        catch { return }
        guard !Task.isCancelled,
              self.isCurrent(epoch: epoch, accountId: accountId),
              let token = self.sessionProvider()?.token else { return }
        let start = ContinuousClock.now
        do {
          let response = try await self.transport.fetchSubscription(token: token)
          guard !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId) else { return }
          self.readState = .loaded(response)
          if response.windmillOne {
            self.activityState = completionState
            return
          }
        } catch is CancellationError {
          return
        } catch SubscriptionTransportError.unauthorized {
          guard !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId) else { return }
          self.activityState = .signedOut
          return
        } catch {
          guard !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId) else { return }
          self.reportReadFailure(error, durationMs: Self.elapsedMs(since: start))
        }
      }
    }
  }

  private func reportReadFailure(_ error: any Error, durationMs: Int64) {
    if let transportError = error as? SubscriptionTransportError, transportError == .unauthorized {
      telemetry.event(
        "api_request_failed",
        properties: ["operation": "subscription.read", "method": "GET", "route": "/v1/subscription", "failure_kind": "http", "status": "401"],
        durationMs: durationMs
      )
      return
    }
    let (kind, status, _) = Self.classifyTransportError(error)
    var properties = ["method": "GET", "route": "/v1/subscription"]
    if let status { properties["status"] = String(status) }
    telemetry.failure("subscription.read", kind: kind, properties: properties, durationMs: durationMs)
  }

  private func reportClaimTransportFailure(_ error: any Error, durationMs: Int64) {
    let (kind, status, code) = Self.classifyTransportError(error)
    var properties = ["method": "POST", "route": "/v1/subscription", "store": SubscriptionWire.appStore]
    if let status { properties["status"] = String(status) }
    telemetry.failure("subscription.claim", kind: kind, properties: properties, durationMs: durationMs)
    telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": code], durationMs: durationMs)
  }

  private static func classifyTransportError(_ error: any Error) -> (kind: String, status: Int?, code: String) {
    guard let transportError = error as? SubscriptionTransportError else {
      return ("transport", nil, "transport")
    }
    switch transportError {
    case .unconfigured, .offline: return ("offline", nil, "offline")
    case .timeout: return ("timeout", nil, "timeout")
    case .tls: return ("tls", nil, "tls")
    case .decode: return ("decode", nil, "decode")
    case .encode: return ("encode", nil, "other")
    case .unauthorized: return ("http", 401, "unauthorized")
    case .http(let status): return ("http", status, "unavailable")
    case .transport: return ("transport", nil, "transport")
    }
  }

  private static func elapsedMs(since start: ContinuousClock.Instant) -> Int64 {
    let elapsed = start.duration(to: .now).components
    return elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
  }
}
