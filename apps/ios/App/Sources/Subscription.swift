import Foundation
import SyncEngine

// Windmill One as the backend answers it for the account signed in (subscriptions.md §5.3): whether the account holds it.
// Access is read from `windmillOne` alone, never from `accessUntil` and this phone's clock.
nonisolated struct Subscription: Decodable, Equatable, Sendable {
  let windmillOne: Bool
}

// Why a read of the subscription has no answer.
nonisolated enum SubscriptionFailure: Error, Equatable, Sendable {
  // No account is signed in, or the server has refused its session: on this phone, or by the route's 401.
  case signedOut
  // No connection, or a request that met none.
  case offline
  // No answer within the read's deadline.
  case timedOut
  // The route refused with another status: 503 while the backend cannot read the subscription, 429 past its rate.
  case refused(status: Int)
  // No answer that can be read: a body that is not a subscription, or a request the transport broke, as TLS does.
  case unreadable
  // The account or its session changed while the read was in flight, so its answer is not this account's.
  case stale
}

@MainActor protocol SubscriptionReading: AnyObject {
  // Throws a `SubscriptionFailure`, or `CancellationError` when its caller is cancelled.
  func read() async throws -> Subscription
}

// `GET /v1/subscription` under the session of the account signed in, on the server's origin alone: a redirect is refused.
// A failed read is an `api_request_failed` metric, and one no one expects is also a report; the statuses the app expects, a
// missing connection, and a 429 or 5xx, an outage the backend reports itself, are metrics alone.
@MainActor final class SubscriptionREST: SubscriptionReading {
  let runtime: AppRuntime
  let telemetry: any Telemetry
  let session: URLSession
  // Every read ends by its deadline, an answer that trickles in included.
  let deadline: TimeInterval

  init(runtime: AppRuntime, telemetry: any Telemetry = NoopTelemetry(), session: URLSession? = nil, deadline: TimeInterval = 10) {
    self.runtime = runtime; self.telemetry = telemetry; self.deadline = deadline
    let configuration = session?.configuration ?? URLSessionConfiguration.ephemeral
    configuration.httpShouldSetCookies = false; configuration.httpCookieStorage = nil
    configuration.urlCache = nil; configuration.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
    configuration.waitsForConnectivity = false
    configuration.timeoutIntervalForRequest = deadline; configuration.timeoutIntervalForResource = deadline
    self.session = URLSession(configuration: configuration, delegate: AiInstallationRedirects(), delegateQueue: nil)
  }

  deinit { session.invalidateAndCancel() }

  func read() async throws -> Subscription {
    try Task.checkCancellation()
    // A build with no server signs no one in.
    guard let baseURL = runtime.settings.baseURL, let url = URL(string: "/v1/subscription", relativeTo: baseURL)?.absoluteURL,
          let account = try? runtime.account(), !runtime.replicas.primary.status.authPaused,
          let token = runtime.replicas.primary.tokens.token(for: account) else { throw SubscriptionFailure.signedOut }
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalAndRemoteCacheData, timeoutInterval: deadline)
    request.httpMethod = "GET"; request.httpShouldHandleCookies = false
    request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization")
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    request.setValue("no-store", forHTTPHeaderField: "Cache-Control")
    let started = ContinuousClock.now
    var kind = "transport"
    var status: Int?
    let failure: SubscriptionFailure
    do {
      guard runtime.replicas.primary.status.online else { throw URLError(.notConnectedToInternet) }
      let (data, response) = try await withThrowingTaskGroup(of: (Data, URLResponse).self) { group in
        group.addTask { [session, request] in try await session.data(for: request) }
        group.addTask { [deadline] in
          try await Task.sleep(for: .seconds(deadline))
          throw URLError(.timedOut)
        }
        defer { group.cancelAll() }
        return try await group.next()!
      }
      try Task.checkCancellation()
      guard (try? runtime.account()) == account, runtime.replicas.primary.tokens.token(for: account) == token,
            !runtime.replicas.primary.status.authPaused else { throw SubscriptionFailure.stale }
      guard let response = response as? HTTPURLResponse, response.url?.host == baseURL.host, response.url?.scheme == baseURL.scheme,
            response.url?.port == baseURL.port else { throw URLError(.badServerResponse) }
      status = response.statusCode
      guard (200..<300).contains(response.statusCode) else {
        kind = "http"
        throw response.statusCode == 401 ? SubscriptionFailure.signedOut : SubscriptionFailure.refused(status: response.statusCode)
      }
      kind = "decode"
      do { return try JSONDecoder().decode(Subscription.self, from: data) } catch { throw SubscriptionFailure.unreadable }
    } catch SubscriptionFailure.stale {
      throw SubscriptionFailure.stale
    } catch {
      try Task.checkCancellation()
      if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
      guard (try? runtime.account()) == account, runtime.replicas.primary.tokens.token(for: account) == token,
            !runtime.replicas.primary.status.authPaused else { throw SubscriptionFailure.stale }
      switch (error as? URLError)?.code {
      case .notConnectedToInternet?, .cannotFindHost?, .cannotConnectToHost?, .dnsLookupFailed?, .networkConnectionLost?:
        kind = "offline"; failure = .offline
      case .timedOut?: kind = "timeout"; failure = .timedOut
      case .secureConnectionFailed?, .serverCertificateHasBadDate?, .serverCertificateUntrusted?, .serverCertificateHasUnknownRoot?,
           .serverCertificateNotYetValid?, .clientCertificateRejected?, .clientCertificateRequired?:
        kind = "tls"; failure = .unreadable
      default: failure = error as? SubscriptionFailure ?? .unreadable
      }
    }
    let elapsed = started.duration(to: .now).components
    let ms = elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
    var properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": kind]
    if let status { properties["status"] = String(status) }
    telemetry.event("api_request_failed", properties: properties, durationMs: ms)
    if kind != "offline", !ExpectedStatuses.contains(status), !(500...599).contains(status ?? 0) {
      telemetry.failure("subscription_read", kind: kind, properties: properties, durationMs: ms)
    }
    throw failure
  }
}
