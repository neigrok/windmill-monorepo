import Foundation
import Agent
import StoreKit
import SyncEngine
import WindmillPlatform

nonisolated struct StoreProduct: Equatable, Sendable {
  nonisolated enum PeriodUnit: String, Equatable, Sendable {
    case day, week, month, year, unknown
  }

  nonisolated struct Period: Equatable, Sendable {
    let unit: PeriodUnit
    let value: Int
  }

  let id: String
  let displayName: String
  let displayPrice: String
  let subscriptionPeriod: Period?
}

nonisolated struct StoreVerifiedTransaction: Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  let id: UInt64
  let originalID: UInt64
  let productID: String
  let environment: String
  let appAccountToken: UUID?
  let jwsRepresentation: String
  let finish: @Sendable () async -> Void

  var description: String { debugDescription }
  var debugDescription: String {
    "StoreVerifiedTransaction(product:\(productID),environment:\(environment))"
  }
}

nonisolated enum StorePurchaseResult: Sendable {
  case verified(StoreVerifiedTransaction)
  case unverified
  case userCancelled
  case pending
}

nonisolated enum SubscriptionStoreError: Error, Equatable, Sendable {
  case productNotFound
  case userCancelled
  case unavailable
}

nonisolated protocol SubscriptionStore: Sendable {
  func isSandboxBuild() async -> Bool?
  func loadProduct(id: String) async throws -> StoreProduct
  func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult
  func syncAppStore() async throws
  func currentEntitlements() async -> [StoreVerifiedTransaction]
  func unfinishedTransactions() async -> [StoreVerifiedTransaction]
  func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction>
  func latestTransactionID(for productID: String) async -> UInt64?
}

extension SubscriptionStore {
  nonisolated func latestTransactionID(for productID: String) async -> UInt64? { nil }
}

actor StoreKitSubscriptionStore: SubscriptionStore {
  private var cachedProducts: [String: Product] = [:]

  func isSandboxBuild() async -> Bool? {
    #if DEBUG
    return true
    #else
    do {
      let verification = try await AppTransaction.shared
      switch verification {
      case .verified(let appTransaction):
        return appTransaction.environment != .production
      case .unverified:
        return nil
      }
    } catch {
      return nil
    }
    #endif
  }

  func loadProduct(id: String) async throws -> StoreProduct {
    let product = try await fetchProduct(id: id)
    return StoreProduct(
      id: product.id,
      displayName: product.displayName,
      displayPrice: product.displayPrice,
      subscriptionPeriod: Self.mapPeriod(product.subscription?.subscriptionPeriod)
    )
  }

  func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult {
    let product: Product
    if let cached = cachedProducts[productID] {
      product = cached
    } else {
      product = try await fetchProduct(id: productID)
    }
    do {
      let result = try await product.purchase(options: [.appAccountToken(appAccountToken)])
      switch result {
      case .success(let verification):
        switch verification {
        case .verified(let transaction):
          return .verified(Self.mapTransaction(transaction, jws: verification.jwsRepresentation))
        case .unverified:
          return .unverified
        }
      case .userCancelled:
        return .userCancelled
      case .pending:
        return .pending
      @unknown default:
        throw SubscriptionStoreError.unavailable
      }
    } catch StoreKitError.userCancelled {
      return .userCancelled
    } catch let error as SubscriptionStoreError {
      throw error
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      throw SubscriptionStoreError.unavailable
    }
  }

  func syncAppStore() async throws {
    do {
      try await AppStore.sync()
    } catch StoreKitError.userCancelled {
      throw SubscriptionStoreError.userCancelled
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      throw SubscriptionStoreError.unavailable
    }
  }

  func currentEntitlements() async -> [StoreVerifiedTransaction] {
    var result: [StoreVerifiedTransaction] = []
    for await verification in Transaction.currentEntitlements {
      if case .verified(let transaction) = verification {
        result.append(Self.mapTransaction(transaction, jws: verification.jwsRepresentation))
      }
    }
    return result
  }

  func unfinishedTransactions() async -> [StoreVerifiedTransaction] {
    var result: [StoreVerifiedTransaction] = []
    for await verification in Transaction.unfinished {
      if case .verified(let transaction) = verification {
        result.append(Self.mapTransaction(transaction, jws: verification.jwsRepresentation))
      }
    }
    return result
  }

  nonisolated func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> {
    AsyncStream { continuation in
      let task = Task {
        for await verification in Transaction.updates {
          if case .verified(let transaction) = verification {
            continuation.yield(Self.mapTransaction(transaction, jws: verification.jwsRepresentation))
          }
        }
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  func latestTransactionID(for productID: String) async -> UInt64? {
    guard let verification = await Transaction.latest(for: productID),
          case .verified(let transaction) = verification else {
      return nil
    }
    return transaction.id
  }

  private func fetchProduct(id: String) async throws -> Product {
    let products: [Product]
    do {
      products = try await Product.products(for: [id])
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      throw SubscriptionStoreError.unavailable
    }
    guard let product = products.first(where: { $0.id == id }) else {
      throw SubscriptionStoreError.productNotFound
    }
    cachedProducts[id] = product
    return product
  }

  private static func mapTransaction(_ transaction: Transaction, jws: String) -> StoreVerifiedTransaction {
    StoreVerifiedTransaction(
      id: transaction.id,
      originalID: transaction.originalID,
      productID: transaction.productID,
      environment: transaction.environment.rawValue,
      appAccountToken: transaction.appAccountToken,
      jwsRepresentation: jws,
      finish: { await transaction.finish() }
    )
  }

  private static func mapPeriod(_ period: Product.SubscriptionPeriod?) -> StoreProduct.Period? {
    guard let period else { return nil }
    let unit: StoreProduct.PeriodUnit
    switch period.unit {
    case .day: unit = .day
    case .week: unit = .week
    case .month: unit = .month
    case .year: unit = .year
    @unknown default: unit = .unknown
    }
    return StoreProduct.Period(unit: unit, value: period.value)
  }
}

nonisolated struct NoopSubscriptionStore: SubscriptionStore {
  func isSandboxBuild() async -> Bool? { true }
  func loadProduct(id: String) async throws -> StoreProduct { throw SubscriptionStoreError.unavailable }
  func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult { throw SubscriptionStoreError.unavailable }
  func syncAppStore() async throws { throw SubscriptionStoreError.unavailable }
  func currentEntitlements() async -> [StoreVerifiedTransaction] { [] }
  func unfinishedTransactions() async -> [StoreVerifiedTransaction] { [] }
  func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> { AsyncStream { $0.finish() } }
}

nonisolated protocol SubscriptionTransport: Sendable {
  func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse
  func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome
}

nonisolated struct UnconfiguredSubscriptionTransport: SubscriptionTransport {
  func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse {
    throw SubscriptionTransportError.unconfigured
  }
  func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
    throw SubscriptionTransportError.unconfigured
  }
}

nonisolated final class HTTPSubscriptionTransport: SubscriptionTransport, Sendable {
  let baseURL: URL
  let readSession: URLSession
  let claimSession: URLSession
  private let ownsReadSession: Bool
  private let ownsClaimSession: Bool

  init(baseURL: URL, readSession: URLSession? = nil, claimSession: URLSession? = nil) {
    self.baseURL = baseURL
    let delegate = AiInstallationRedirects()
    ownsReadSession = readSession == nil
    ownsClaimSession = claimSession == nil
    self.readSession = readSession ?? Self.makeSession(requestTimeout: 8, resourceTimeout: 15, delegate: delegate)
    self.claimSession = claimSession ?? Self.makeSession(requestTimeout: 30, resourceTimeout: 55, delegate: delegate)
  }

  deinit {
    if ownsReadSession { readSession.finishTasksAndInvalidate() }
    if ownsClaimSession { claimSession.finishTasksAndInvalidate() }
  }

  static func makeSession(requestTimeout: TimeInterval, resourceTimeout: TimeInterval, delegate: AiInstallationRedirects) -> URLSession {
    let config = URLSessionConfiguration.ephemeral
    config.httpShouldSetCookies = false
    config.httpCookieStorage = nil
    config.urlCache = nil
    config.waitsForConnectivity = false
    config.timeoutIntervalForRequest = requestTimeout
    config.timeoutIntervalForResource = resourceTimeout
    return URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
  }

  func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse {
    var request = URLRequest(url: baseURL.appending(path: "v1/subscription"))
    request.httpMethod = "GET"
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    request.setValue("no-store", forHTTPHeaderField: "Cache-Control")
    request.setValue("Bearer " + token.value, forHTTPHeaderField: "Authorization")
    let (data, status) = try await perform(request, session: readSession)
    if status == 401 { throw SubscriptionTransportError.unauthorized }
    guard status == 200 else { throw SubscriptionTransportError.http(status: status) }
    do { return try JSONDecoder().decode(SubscriptionResponse.self, from: data) }
    catch { throw SubscriptionTransportError.decode }
  }

  func claimAppStoreTransaction(_ claim: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
    guard claim.signedTransaction.utf8.count <= SubscriptionWire.maxSignedTransactionBytes else {
      throw SubscriptionTransportError.encode
    }
    var request = URLRequest(url: baseURL.appending(path: "v1/subscription/app-store/claims"))
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    request.setValue("no-store", forHTTPHeaderField: "Cache-Control")
    request.setValue("Bearer " + token.value, forHTTPHeaderField: "Authorization")
    do { request.httpBody = try JSONEncoder().encode(claim) }
    catch { throw SubscriptionTransportError.encode }
    let (data, status) = try await perform(request, session: claimSession)
    return try AppStoreClaimOutcome.decode(status: status, data: data)
  }

  private func perform(_ request: URLRequest, session: URLSession) async throws -> (Data, Int) {
    do {
      let (data, response) = try await NativeAuth.data(for: request, session: session)
      guard let http = response as? HTTPURLResponse else {
        throw SubscriptionTransportError.decode
      }
      guard http.url?.host == baseURL.host,
            http.url?.scheme == baseURL.scheme,
            http.url?.port == baseURL.port else {
        throw SubscriptionTransportError.transport
      }
      guard data.count <= SubscriptionWire.maxResponseBytes else {
        throw SubscriptionTransportError.decode
      }
      return (data, http.statusCode)
    } catch let error as SubscriptionTransportError {
      throw error
    } catch is CancellationError {
      throw CancellationError()
    } catch let error as URLError {
      if error.code == .cancelled { throw CancellationError() }
      if [.notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .networkConnectionLost].contains(error.code) {
        throw SubscriptionTransportError.offline
      }
      if error.code == .timedOut { throw SubscriptionTransportError.timeout }
      if [.secureConnectionFailed, .serverCertificateHasBadDate, .serverCertificateUntrusted,
          .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid, .clientCertificateRejected,
          .clientCertificateRequired].contains(error.code) {
        throw SubscriptionTransportError.tls
      }
      throw SubscriptionTransportError.transport
    } catch {
      throw SubscriptionTransportError.transport
    }
  }
}

// The account's AI allowance as the AI service answers it (AI service §6.3), read through the app's AI client under a
// pass for `use`: the service answers the account's allowance whatever use names the pass. Each read is a client of its
// own, so its pass is new and states the plan the account holds now. Each failure is told under the door the read last
// reached, with the status it answered: what the client could not read, and an answer of 5xx that carries no refusal it
// knows (`proxy-5xx`), are filed under `subscription.read`; a refusal either door explains and a lost connection are
// `api_request_failed` metrics alone; a pass door that is absent, where this Windmill runs no AI, says nothing.
@MainActor final class AiAllowanceReader {
  let transport: any AiTransport
  let use: AiUse
  let telemetry: any EventTelemetry

  init(transport: any AiTransport, use: AiUse, telemetry: any EventTelemetry) {
    self.transport = transport
    self.use = use
    self.telemetry = telemetry
  }

  func allowance(account: String, token: SessionToken) async throws -> AiAllowance {
    let doors = Doors(transport)
    let diagnostics = Diagnostics(telemetry, doors: doors)
    let client = ServiceAiClient(transport: doors, clock: AiSystemClock(), diagnostics: diagnostics,
                                 credentials: { _ in AiCredentials(session: token.value) })
    let start = ContinuousClock.now
    do {
      let answer = try await client.allowance(for: use, seat: Agent.Seat(kind: .bound, key: account))
      guard let allowance = AiAllowance(service: answer) else {
        client.invalidAnswer()
        throw AiFailure(source: .wire, code: "invalid-answer")
      }
      return allowance
    } catch let failure as AiFailure {
      guard !diagnostics.filed, !(failure.source == .pass && failure.code == "not-found") else { throw failure }
      if failure.code == nil, let status = doors.status, status >= 500 {
        telemetry.failure("subscription.read", kind: "proxy-5xx", properties: doors.properties)
        throw failure
      }
      var properties = doors.properties
      properties["operation"] = "subscription.read"
      properties["failure_kind"] = switch failure.code {
      case nil: "offline"
      case "unauthenticated", "rate_limited": "http"
      default: "refusal"
      }
      telemetry.event("api_request_failed", properties: properties, durationMs: Int64(start.duration(to: .now) / .milliseconds(1)))
      throw failure
    }
  }

  // The transport as this read reaches it: the door of the last request sent, the pass door or the AI service's allowance,
  // and the status it answered, none while it has not.
  final class Doors: AiTransport {
    let base: any AiTransport
    private(set) var pass = false
    private(set) var status: Int?

    init(_ base: any AiTransport) { self.base = base }

    func send(_ request: AiRequest) async throws -> AiResponse {
      pass = request.path == "/v1/ai/passes"
      status = nil
      let response = try await base.send(request)
      status = response.status
      return response
    }

    func cancel() { base.cancel() }

    // The door as telemetry names it, with the status it answered.
    var properties: [String: String] {
      var door = pass ? ["method": "POST", "route": "/v1/ai"] : ["method": "GET", "route": "/v1/allowance"]
      if let status { door["status"] = String(status) }
      return door
    }
  }

  // The AI client's reports of what it could not read, filed under the allowance read's operation and the door it reached.
  final class Diagnostics: AiDiagnostics {
    let telemetry: any EventTelemetry
    let doors: Doors
    private(set) var filed = false

    init(_ telemetry: any EventTelemetry, doors: Doors) {
      self.telemetry = telemetry
      self.doors = doors
    }

    func failure(operation: String, kind: String) {
      filed = true
      telemetry.failure("subscription.read", kind: kind, properties: doors.properties)
    }
  }
}
