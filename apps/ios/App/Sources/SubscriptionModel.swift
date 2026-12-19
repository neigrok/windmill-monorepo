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
  static let allowanceRereads: [Duration] = [.seconds(2), .seconds(5), .seconds(15)]
  static let defaultClaimRetryDelays: [Duration] = [.seconds(5), .seconds(15), .seconds(30), .seconds(60), .seconds(120)]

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
    case confirmingDelayed
    case restoring
    case bought
    case restored
    case pending
    case cancelled
    case boundToAnotherAccount
    case signedOut
    case claimFailed
    // The service could not take the claim (429, 503, no connection), and the app is trying it again.
    case claimUnavailable
    // The tries of a claim the service could not take ran out; Try again starts them over.
    case claimStopped
    case purchaseFailed
    case restoreFailed(RestoreFailure)

    var isBusy: Bool {
      switch self {
      case .purchasing, .claiming, .restoring: true
      case .idle, .confirming, .confirmingDelayed, .bought, .restored, .pending, .cancelled, .boundToAnotherAccount, .signedOut,
           .claimFailed, .claimUnavailable, .claimStopped, .purchaseFailed, .restoreFailed: false
      }
    }

    // A purchase or a restore the App Store took that Windmill is still adding to the account.
    var isBeingAdded: Bool {
      switch self {
      case .confirming, .confirmingDelayed, .claimUnavailable: true
      case .idle, .purchasing, .claiming, .restoring, .bought, .restored, .pending, .cancelled, .boundToAnotherAccount, .signedOut,
           .claimFailed, .claimStopped, .purchaseFailed, .restoreFailed: false
      }
    }

    // A purchase or a restore the App Store took that the account does not show yet: still being added, or stopped.
    var isNotAddedYet: Bool {
      isBeingAdded || self == .claimStopped
    }
  }

  // Why Restore purchase brought no Windmill One back: the App Store held none, could not be reached, or held a purchase
  // the service took that turns on no Windmill One for this account (a period that has ended).
  enum RestoreFailure: Equatable {
    case nothingFound
    case storeUnreachable
    case notEntitled
  }

  enum ClaimSource {
    case buy
    case restore
    case background

    // Where a claim from this source lands once the account shows Windmill One.
    var completion: ActivityState {
      switch self {
      case .buy: .bought
      case .restore: .restored
      case .background: .idle
      }
    }
  }

  // A claim the service could not take, kept to be tried again, with the source whose state it lands in.
  private struct WaitingClaim {
    let transaction: StoreVerifiedTransaction
    let source: ClaimSource
    let accountId: String
    let epoch: Int
  }

  private struct ClaimKey: Hashable {
    let epoch: Int
    let transactionID: UInt64
  }

  private enum SettledClaim {
    case accepted(SubscriptionResponse)
    case recordedCopyBehind(SubscriptionResponse)
    case boundToAnotherAccount
    case invalidTransaction
    case rateLimited
    case unavailable
    case unauthorized
    case transportFailure
    case stale
  }

  @MainActor
  private final class InFlightClaim {
    var task: Task<Void, Never>?
    var result: SettledClaim?
    var waiters: [UUID: CheckedContinuation<SettledClaim, any Error>] = [:]

    func complete(_ settled: SettledClaim) {
      guard result == nil else { return }
      result = settled
      let pending = waiters
      waiters.removeAll()
      for continuation in pending.values {
        continuation.resume(returning: settled)
      }
    }

    func cancelWaiter(_ id: UUID) -> Bool {
      guard let continuation = waiters.removeValue(forKey: id) else { return false }
      continuation.resume(throwing: CancellationError())
      return waiters.isEmpty && result == nil
    }
  }

  let store: any SubscriptionStore
  let transport: any SubscriptionTransport
  let allowanceReader: AiAllowanceReader?
  let telemetry: any Telemetry
  let sleep: @Sendable (Duration) async throws -> Void
  let confirmingPollInterval: Duration
  let confirmingMaxAttempts: Int
  let claimRetryDelays: [Duration]

  @ObservationIgnored var sessionProvider: @MainActor () -> SubscriptionSession?

  private(set) var readState: ReadState = .idle
  private(set) var productState: ProductState = .idle
  private(set) var activityState: ActivityState = .idle
  private(set) var allowance: AiAllowance?
  private(set) var isSandboxBuild: Bool?

  @ObservationIgnored private var accountEpoch = 0
  @ObservationIgnored private var readGeneration = 0
  @ObservationIgnored private var observedAccountId: String?
  @ObservationIgnored private var started = false
  // Where a purchase or a restore being added lands once the account shows Windmill One.
  @ObservationIgnored private var completionState: ActivityState = .bought
  @ObservationIgnored private var confirmingEpoch: Int?
  @ObservationIgnored private var reclaimEpoch: Int?
  @ObservationIgnored private var waitingClaim: WaitingClaim?
  @ObservationIgnored private var inFlightClaims: [ClaimKey: InFlightClaim] = [:]
  @ObservationIgnored var confirmingTask: Task<Void, Never>?
  @ObservationIgnored var claimRetryTask: Task<Void, Never>?
  @ObservationIgnored var updatesTask: Task<Void, Never>?
  @ObservationIgnored var reclaimTask: Task<Void, Never>?

  init(
    store: any SubscriptionStore = StoreKitSubscriptionStore(),
    transport: any SubscriptionTransport = UnconfiguredSubscriptionTransport(),
    allowanceReader: AiAllowanceReader? = nil,
    telemetry: any Telemetry = NoopTelemetry(),
    session: @escaping @MainActor () -> SubscriptionSession? = { nil },
    sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
    confirmingPollInterval: Duration = defaultConfirmingPollInterval,
    confirmingMaxAttempts: Int = defaultConfirmingMaxAttempts,
    claimRetryDelays: [Duration] = defaultClaimRetryDelays
  ) {
    self.store = store
    self.transport = transport
    self.allowanceReader = allowanceReader
    self.telemetry = telemetry
    self.sessionProvider = session
    self.sleep = sleep
    self.confirmingPollInterval = confirmingPollInterval
    self.confirmingMaxAttempts = confirmingMaxAttempts
    self.claimRetryDelays = claimRetryDelays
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
    activityState.isBusy
  }

  // A sandbox build buys as a production one does, a sandbox purchase counting for every account (subscriptions.md §6.2);
  // neither offers one before its own AppTransaction verifies.
  var canBuyAppStore: Bool {
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          session.token != nil,
          case .loaded(let response) = readState,
          response.isAppStorePurchasable,
          isSandboxBuild != nil,
          !activityState.isNotAddedYet else { return false }
    return true
  }

  var liveOtherSubscriptions: [SubscriptionRecord] {
    subscription?.others.filter { $0.state.isLive } ?? []
  }

  func manageURL(for store: String) -> URL? {
    subscription?.manage.flatMap { manage in
      manage.store == store ? URL(string: manage.url) : nil
    }
  }

  var opensBuySheetFromYou: Bool {
    guard case .loaded(let response) = readState,
          response.governing == nil,
          !response.windmillOne,
          canBuyAppStore else { return false }
    return true
  }

  func youPlanRowValue(locale: Locale = .app) -> String? {
    if activityState.isBeingAdded {
      return String(localized: "Confirming")
    }
    guard case .loaded(let response) = readState else { return nil }
    guard let governing = response.governing else {
      return response.windmillOne ? String(localized: "Windmill One") : String(localized: "Free")
    }
    switch governing.state {
    case .active:
      if governing.autoRenew { return String(localized: "Windmill One") }
      let until = governing.accessUntil ?? response.accessUntil ?? governing.currentPeriod.end
      let day = PlanFormat.shortDate(until, locale: locale)
      return String(localized: "Ends \(day)")
    case .grace, .onHold:
      return String(localized: "Payment issue")
    case .paused:
      return String(localized: "Paused")
    case .expired, .revoked:
      return response.windmillOne ? String(localized: "Windmill One") : String(localized: "Free")
    case .unknown:
      return response.windmillOne ? String(localized: "Windmill One") : nil
    }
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
    cancelBackgroundWork()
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
    cancelBackgroundWork()
    readState = .idle
    productState = .idle
    activityState = .idle
    allowance = nil
  }

  private func cancelBackgroundWork() {
    confirmingTask?.cancel()
    confirmingTask = nil
    confirmingEpoch = nil
    claimRetryTask?.cancel()
    claimRetryTask = nil
    waitingClaim = nil
    reclaimTask?.cancel()
    reclaimTask = nil
    reclaimEpoch = nil
    let pending = inFlightClaims
    inFlightClaims.removeAll()
    for claim in pending.values {
      claim.task?.cancel()
      claim.complete(.stale)
    }
  }

  func sessionRefreshed() {
    guard started else { return }
    scheduleReclaimIfSignedIn()
  }

  // The buy sheet's state goes with the sheet, but for a purchase still being added or one that could not be added yet.
  func clearActivityState() {
    guard !activityState.isBusy, !activityState.isNotAddedYet else { return }
    activityState = .idle
  }

  // Try again once the tries of a claim the service could not take ran out: at once, then after each wait again.
  func claimAgain() {
    guard activityState == .claimStopped,
          let waitingClaim,
          isCurrent(epoch: waitingClaim.epoch, accountId: waitingClaim.accountId) else { return }

    activityState = .claimUnavailable
    keepClaiming(waitingClaim, after: [.zero] + claimRetryDelays)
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
      // A read once begun lands though the page that asked for it has gone, so the plan never waits on a read no one ends.
      let read = Task { try await transport.fetchSubscription(token: token) }
      let response = try await read.value
      guard isCurrent(epoch: epoch, accountId: accountId), readGeneration == generation else { return }
      applyReadResponse(response)
      if canBuyAppStore {
        try await loadProductIfAllowed(epoch: epoch, accountId: accountId)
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
    try? await loadProductIfAllowed(epoch: accountEpoch, accountId: session.accountId)
  }

  // The allowance as the AI service answers it. An account holding Windmill One that the service still reads as free is
  // one whose grant has not reached the service yet, as just after a purchase: it is read again after each of
  // `allowanceRereads`, then left as it stands. The reader tells what failed; a read that failed shows no allowance.
  func refreshAllowance() async {
    guard let allowanceReader, let session = sessionProvider(), let token = session.token else {
      allowance = nil
      return
    }
    let accountId = session.accountId
    let epoch = accountEpoch
    var rereads = Self.allowanceRereads[...]
    while true {
      do {
        let read = try await allowanceReader.allowance(account: accountId, token: token)
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        allowance = read
        guard windmillOne == true, read.tier != "one", let wait = rereads.popFirst() else { return }
        try await sleep(wait)
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      } catch is CancellationError {
        return
      } catch {
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        allowance = nil
        return
      }
    }
  }

  func latestTransactionID() async -> UInt64? {
    await store.latestTransactionID(for: Self.productID)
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

    do {
      if case .loaded = productState {} else {
        try await loadProductIfAllowed(epoch: epoch, accountId: accountId)
        guard isCurrent(epoch: epoch, accountId: accountId) else { return }
        guard case .loaded = productState else {
          telemetry.event("subscription_purchase_failed", properties: ["store": SubscriptionWire.appStore, "reason": "storekit"])
          activityState = .purchaseFailed
          return
        }
      }

      let result = try await store.purchase(productID: Self.productID, appAccountToken: accountUUID)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      switch result {
      case .verified(let transaction):
        telemetry.event("subscription_purchase_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "ok"])
        try await claim(transaction, source: .buy, accountId: accountId, token: token, epoch: epoch)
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
      activityState = .purchaseFailed
    }
  }

  // Restore purchase: the App Store's sync, then a claim of the Windmill One it holds. Each way it ends is said apart, so
  // a restore that could not reach the App Store never reads as a purchase, and its Try again restores.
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
      activityState = .restoreFailed(.storeUnreachable)
      return
    }

    guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else {
      if isCurrent(epoch: epoch, accountId: accountId) { activityState = .idle }
      return
    }
    let entitlement = await store.currentEntitlements().first { $0.productID == Self.productID }
    guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else {
      if isCurrent(epoch: epoch, accountId: accountId) { activityState = .idle }
      return
    }
    guard let entitlement else {
      telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": "empty"])
      activityState = .restoreFailed(.nothingFound)
      return
    }

    let settled: SettledClaim
    do {
      settled = try await claim(entitlement, source: .restore, accountId: accountId, token: token, epoch: epoch)
    } catch {
      return
    }

    let outcome: String? = switch settled {
    case .accepted(let response): response.windmillOne ? "ok" : "not_entitled"
    case .recordedCopyBehind, .rateLimited, .unavailable, .transportFailure: "pending"
    case .boundToAnotherAccount, .unauthorized: "refused"
    case .invalidTransaction: "failed"
    case .stale: nil
    }
    guard let outcome, isCurrent(epoch: epoch, accountId: accountId) else { return }
    telemetry.event("subscription_restore_completed", properties: ["store": SubscriptionWire.appStore, "outcome": outcome])
  }

  func reclaimUnfinishedTransactions() async {
    guard let session = sessionProvider(),
          let accountUUID = UUID(uuidString: session.accountId),
          let token = session.token else { return }
    let accountId = session.accountId
    let epoch = accountEpoch
    let unfinished = await store.unfinishedTransactions().filter { transaction in
      guard transaction.productID == Self.productID else { return false }
      if let hint = transaction.appAccountToken, hint != accountUUID { return false }
      return true
    }
    guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else { return }
    for transaction in unfinished {
      guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else { return }
      _ = try? await claim(transaction, source: .background, accountId: accountId, token: token, epoch: epoch)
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
              let accountUUID = UUID(uuidString: session.accountId),
              let token = session.token else { continue }
        if let hint = transaction.appAccountToken, hint != accountUUID { continue }
        _ = try? await self.claim(transaction, source: .background, accountId: session.accountId, token: token, epoch: self.accountEpoch)
      }
    }
  }

  private func scheduleReclaimIfSignedIn() {
    guard let session = sessionProvider(),
          UUID(uuidString: session.accountId) != nil,
          session.token != nil else { return }
    if reclaimTask != nil, reclaimEpoch == accountEpoch { return }
    let epoch = accountEpoch
    reclaimEpoch = epoch
    reclaimTask = Task { [weak self] in
      defer {
        if self?.reclaimEpoch == epoch {
          self?.reclaimTask = nil
          self?.reclaimEpoch = nil
        }
      }
      await self?.reclaimUnfinishedTransactions()
    }
  }

  private func resetSignedOutState() {
    confirmingTask?.cancel()
    confirmingTask = nil
    confirmingEpoch = nil
    claimRetryTask?.cancel()
    claimRetryTask = nil
    waitingClaim = nil
    readState = .idle
    productState = .idle
    allowance = nil
    if !isBusy { activityState = .idle }
  }

  private func isCurrent(epoch: Int, accountId: String) -> Bool {
    accountEpoch == epoch && sessionProvider()?.accountId == accountId
  }

  private func applyReadResponse(_ response: SubscriptionResponse) {
    let previousWindmillOne = windmillOne
    readState = .loaded(response)
    if previousWindmillOne != response.windmillOne {
      allowance = nil
    }
    guard response.windmillOne else { return }

    if activityState.isNotAddedYet {
      finishAdding()
    } else if activityState == .pending {
      activityState = .bought
    }
  }

  // The purchase or the restore being added shows on the account: its waits end, and it lands where it was headed.
  private func finishAdding() {
    confirmingTask?.cancel()
    confirmingTask = nil
    confirmingEpoch = nil
    claimRetryTask?.cancel()
    claimRetryTask = nil
    waitingClaim = nil
    activityState = completionState
  }

  private func loadProductIfAllowed(epoch: Int, accountId: String) async throws {
    guard canBuyAppStore, productState != .loading else { return }
    if case .loaded = productState { return }
    productState = .loading
    do {
      let loaded = try await store.loadProduct(id: Self.productID)
      try Task.checkCancellation()
      guard isCurrent(epoch: epoch, accountId: accountId), canBuyAppStore else {
        if isCurrent(epoch: epoch, accountId: accountId) { productState = .idle }
        return
      }
      productState = .loaded(loaded)
    } catch is CancellationError {
      if isCurrent(epoch: epoch, accountId: accountId) { productState = .idle }
      throw CancellationError()
    } catch {
      guard isCurrent(epoch: epoch, accountId: accountId) else { return }
      productState = .failed
      telemetry.failure("subscription.storekit", kind: "storekit", properties: ["store": SubscriptionWire.appStore])
    }
  }

  // Every caller hands a transaction of Windmill One's product: a purchase of it, or one filtered to it.
  @discardableResult
  private func claim(
    _ transaction: StoreVerifiedTransaction,
    source: ClaimSource,
    accountId: String,
    token: SessionToken,
    epoch: Int
  ) async throws -> SettledClaim {
    if source != .background { activityState = .claiming }
    do {
      let settled = try await awaitClaim(transaction: transaction, accountId: accountId, token: token, epoch: epoch)
      guard isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
      applySettledClaim(settled, of: transaction, source: source, accountId: accountId, epoch: epoch)
      return settled
    } catch is CancellationError {
      if source != .background, isCurrent(epoch: epoch, accountId: accountId) {
        activityState = .idle
      }
      throw CancellationError()
    }
  }

  private func awaitClaim(
    transaction: StoreVerifiedTransaction,
    accountId: String,
    token: SessionToken,
    epoch: Int
  ) async throws -> SettledClaim {
    let key = ClaimKey(epoch: epoch, transactionID: transaction.id)
    let inFlight: InFlightClaim
    if let existing = inFlightClaims[key] {
      inFlight = existing
    } else {
      let created = InFlightClaim()
      inFlightClaims[key] = created
      created.task = Task { [weak self] in
        guard let self else { created.complete(.stale); return }
        let settled = await self.executeClaim(transaction: transaction, accountId: accountId, token: token, epoch: epoch)
        if self.inFlightClaims[key] === created {
          self.inFlightClaims.removeValue(forKey: key)
        }
        created.complete(settled)
      }
      inFlight = created
    }

    if let settled = inFlight.result { return settled }
    if Task.isCancelled { throw CancellationError() }

    let waiterID = UUID()
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        if let settled = inFlight.result {
          continuation.resume(returning: settled)
        } else if Task.isCancelled {
          continuation.resume(throwing: CancellationError())
        } else {
          inFlight.waiters[waiterID] = continuation
        }
      }
    } onCancel: {
      Task { @MainActor [weak self] in
        if inFlight.cancelWaiter(waiterID) {
          inFlight.task?.cancel()
          if self?.inFlightClaims[key] === inFlight {
            self?.inFlightClaims.removeValue(forKey: key)
          }
        }
      }
    }
  }

  private func executeClaim(
    transaction: StoreVerifiedTransaction,
    accountId: String,
    token: SessionToken,
    epoch: Int
  ) async -> SettledClaim {
    let start = ContinuousClock.now
    do {
      let outcome = try await transport.claimAppStoreTransaction(
        AppStoreClaimRequest(signedTransaction: transaction.jwsRepresentation),
        token: token
      )
      let durationMs = Self.elapsedMs(since: start)
      guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
      switch outcome {
      case .accepted(let response):
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
        confirmingTask?.cancel()
        confirmingTask = nil
        confirmingEpoch = nil
        readGeneration += 1
        readState = .loaded(response)
        allowance = nil
        if !canBuyAppStore { productState = .idle }
        telemetry.event("subscription_claim_accepted", properties: ["store": SubscriptionWire.appStore, "outcome": "ok"], durationMs: durationMs)
        return .accepted(response)
      case .recordedCopyBehind(let response):
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
        readGeneration += 1
        readState = .loaded(response)
        productState = .idle
        telemetry.event("subscription_claim_accepted", properties: ["store": SubscriptionWire.appStore, "outcome": "copy_behind"], durationMs: durationMs)
        return .recordedCopyBehind(response)
      case .boundToAnotherAccount:
        await transaction.finish()
        guard isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "bound_to_another_account"], durationMs: durationMs)
        return .boundToAnotherAccount
      case .invalidTransaction:
        telemetry.failure(
          "subscription.claim",
          kind: "refusal",
          properties: ["method": "POST", "route": "/v1/subscription", "status": "400", "code": "invalid_transaction", "store": SubscriptionWire.appStore],
          durationMs: durationMs
        )
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "invalid_transaction"], durationMs: durationMs)
        return .invalidTransaction
      case .rateLimited:
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "rate_limited"], durationMs: durationMs)
        return .rateLimited
      case .unavailable:
        telemetry.failure(
          "subscription.claim",
          kind: "http",
          properties: ["method": "POST", "route": "/v1/subscription", "status": "503", "code": "subscriptions_unavailable", "store": SubscriptionWire.appStore],
          durationMs: durationMs
        )
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "subscriptions_unavailable"], durationMs: durationMs)
        return .unavailable
      case .unauthorized:
        telemetry.event("subscription_claim_refused", properties: ["store": SubscriptionWire.appStore, "code": "unauthorized"], durationMs: durationMs)
        return .unauthorized
      }
    } catch is CancellationError {
      return .stale
    } catch {
      let durationMs = Self.elapsedMs(since: start)
      guard !Task.isCancelled, isCurrent(epoch: epoch, accountId: accountId) else { return .stale }
      reportClaimTransportFailure(error, durationMs: durationMs)
      return .transportFailure
    }
  }

  private func applySettledClaim(
    _ settled: SettledClaim,
    of transaction: StoreVerifiedTransaction,
    source: ClaimSource,
    accountId: String,
    epoch: Int
  ) {
    switch settled {
    case .accepted(let response):
      switch source {
      case .buy:
        activityState = response.windmillOne ? .bought : .idle
      case .restore:
        activityState = response.windmillOne ? .restored : .restoreFailed(.notEntitled)
      case .background:
        if response.windmillOne, activityState.isNotAddedYet {
          finishAdding()
        } else if response.windmillOne, activityState == .pending {
          activityState = .bought
        } else if activityState == .claimFailed {
          activityState = .idle
        }
      }
    case .recordedCopyBehind:
      switch source {
      case .buy, .restore:
        completionState = source.completion
      case .background where !activityState.isNotAddedYet:
        completionState = source.completion
      case .background:
        break
      }
      claimRetryTask?.cancel()
      claimRetryTask = nil
      waitingClaim = nil
      activityState = .confirming
      startConfirmingPoll(accountId: accountId, epoch: epoch)
    case .boundToAnotherAccount:
      if source != .background { activityState = .boundToAnotherAccount }
    case .invalidTransaction:
      if source != .background { activityState = .claimFailed }
    case .rateLimited, .unavailable, .transportFailure:
      switch source {
      case .buy, .restore:
        completionState = source.completion
        activityState = .claimUnavailable
        keepClaiming(WaitingClaim(transaction: transaction, source: source, accountId: accountId, epoch: epoch), after: claimRetryDelays)
      case .background:
        break
      }
    case .unauthorized:
      if source != .background { activityState = .signedOut }
    case .stale:
      break
    }
  }

  // A claim the service could not take is tried again after each of `delays`, while the buy sheet and the Plan page say
  // Windmill is still adding it. Once the waits run out they say it could not be added, and Try again starts them over.
  private func keepClaiming(_ waiting: WaitingClaim, after delays: [Duration]) {
    claimRetryTask?.cancel()
    waitingClaim = waiting
    telemetry.event("subscription_claim_retry", properties: ["store": SubscriptionWire.appStore, "outcome": "started"])

    claimRetryTask = Task { [weak self] in
      guard let self else { return }
      for delay in delays {
        do { try await self.sleep(delay) } catch { return }
        guard !Task.isCancelled,
              self.isCurrent(epoch: waiting.epoch, accountId: waiting.accountId),
              self.activityState == .claimUnavailable else { return }

        // A paused session holds no token: that try is refused as one the service could not take.
        guard let token = self.sessionProvider()?.token else { continue }

        let settled: SettledClaim
        do {
          settled = try await self.awaitClaim(transaction: waiting.transaction, accountId: waiting.accountId, token: token, epoch: waiting.epoch)
        } catch {
          return
        }
        guard !Task.isCancelled,
              self.isCurrent(epoch: waiting.epoch, accountId: waiting.accountId),
              self.activityState == .claimUnavailable else { return }

        switch settled {
        case .rateLimited, .unavailable, .transportFailure, .stale:
          continue
        case .accepted, .recordedCopyBehind, .boundToAnotherAccount, .invalidTransaction, .unauthorized:
          self.claimRetryTask = nil
          self.waitingClaim = nil
          self.applySettledClaim(settled, of: waiting.transaction, source: waiting.source, accountId: waiting.accountId, epoch: waiting.epoch)
          return
        }
      }

      guard !Task.isCancelled,
            self.isCurrent(epoch: waiting.epoch, accountId: waiting.accountId),
            self.activityState == .claimUnavailable else { return }
      self.claimRetryTask = nil
      self.activityState = .claimStopped
      self.telemetry.event("subscription_claim_retry", properties: ["store": SubscriptionWire.appStore, "outcome": "stopped"])
    }
  }

  private func startConfirmingPoll(accountId: String, epoch: Int) {
    if confirmingTask != nil, confirmingEpoch == epoch { return }
    confirmingTask?.cancel()
    confirmingEpoch = epoch
    confirmingTask = Task { [weak self] in
      guard let self else { return }
      defer {
        if self.confirmingEpoch == epoch {
          self.confirmingTask = nil
          self.confirmingEpoch = nil
        }
      }
      for _ in 0..<self.confirmingMaxAttempts {
        do { try await self.sleep(self.confirmingPollInterval) }
        catch { return }
        guard !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId) else { return }
        guard let token = self.sessionProvider()?.token else { continue }
        let start = ContinuousClock.now
        do {
          let response = try await self.transport.fetchSubscription(token: token)
          guard !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId) else { return }
          self.readGeneration += 1
          let previousWindmillOne = self.windmillOne
          self.readState = .loaded(response)
          if previousWindmillOne != response.windmillOne {
            self.allowance = nil
          }
          if response.windmillOne {
            self.finishAdding()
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
      if !Task.isCancelled, self.isCurrent(epoch: epoch, accountId: accountId), self.activityState == .confirming {
        self.activityState = .confirmingDelayed
      }
    }
  }

  private func reportReadFailure(_ error: any Error, durationMs: Int64) {
    if let transportError = error as? SubscriptionTransportError {
      if transportError == .unconfigured { return }
      if transportError == .unauthorized {
        telemetry.event(
          "api_request_failed",
          properties: ["operation": "subscription.read", "method": "GET", "route": "/v1/subscription", "failure_kind": "http", "status": "401"],
          durationMs: durationMs
        )
        return
      }
      if transportError == .http(status: 429) {
        telemetry.event(
          "api_request_failed",
          properties: ["operation": "subscription.read", "method": "GET", "route": "/v1/subscription", "failure_kind": "http", "status": "429"],
          durationMs: durationMs
        )
        return
      }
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
