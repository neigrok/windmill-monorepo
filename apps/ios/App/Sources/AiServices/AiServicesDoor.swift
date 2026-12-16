import Foundation
import SyncCore
import SyncEngine
import WindmillPlatform

// Why the account's door for the AI services answers gave none.
nonisolated enum AiServicesFailure: Error, Equatable, Sendable {
  // No account is signed in on this phone, the build has no server, or the server refused the session (401).
  case signedOut
  // No connection, or a request that met none.
  case offline
  // No answer within the request's deadline.
  case timedOut
  // The route refused with another status: 400 for a body it cannot read, 404 for a feature it does not know, or 429 and 5xx.
  case refused(status: Int)
  // No answer that can be read: a body that is not the answers, or a request the transport broke, as TLS does.
  case unreadable
  // The account or its session changed while the request was in flight, so its answer is not this account's.
  case stale
}

// The account's answers on its door, `/v1/me/ai-services`: read whole, and written one feature at a time, each write answered
// with the answers the account then holds. Throws an `AiServicesFailure`, or `CancellationError` when its caller is cancelled.
@MainActor protocol AiServicesDoor: AnyObject {
  func read(for account: String) async throws -> AiServiceAnswers
  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers
}

// A door no account reaches: a build with no server, a board's model server and the unit tests that compose no door. The
// answers stay this phone's.
@MainActor final class UnreachableAiServicesDoor: AiServicesDoor {
  func read(for account: String) async throws -> AiServiceAnswers { throw AiServicesFailure.signedOut }
  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers { throw AiServicesFailure.signedOut }
}

// `GET /v1/me/ai-services` and `PUT /v1/me/ai-services/{feature}` under the session of the account signed in, on the
// server's origin alone: a redirect is refused. A failed request is an `api_request_failed` metric, and one no one expects
// is also a report; a missing connection, a session refused (401), a rate (429) and a 5xx, an outage the backend reports
// itself, are metrics alone. A 400 or 404 is this phone's defect: the door knows every feature and body it sends.
@MainActor final class AiServicesREST: AiServicesDoor {
  let runtime: AppRuntime
  let telemetry: any Telemetry
  let session: URLSession
  // Every request ends by its deadline, an answer that trickles in included.
  let deadline: TimeInterval

  init(runtime: AppRuntime, telemetry: any Telemetry, session: URLSession? = nil, deadline: TimeInterval = 10) {
    self.runtime = runtime
    self.telemetry = telemetry
    self.deadline = deadline

    let configuration = session?.configuration ?? URLSessionConfiguration.ephemeral
    configuration.httpShouldSetCookies = false
    configuration.httpCookieStorage = nil
    configuration.urlCache = nil
    configuration.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
    configuration.waitsForConnectivity = false
    configuration.timeoutIntervalForRequest = deadline
    configuration.timeoutIntervalForResource = deadline
    self.session = URLSession(configuration: configuration, delegate: AiInstallationRedirects(), delegateQueue: nil)
  }

  deinit { session.invalidateAndCancel() }

  func read(for account: String) async throws -> AiServiceAnswers {
    try await exchange(method: "GET", path: "/v1/me/ai-services", body: nil, for: account, operation: "ai_services_read")
  }

  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers {
    try await exchange(method: "PUT", path: "/v1/me/ai-services/\(write.feature.rawValue)", body: write.body, for: account, operation: "ai_services_write")
  }

  // One request under `account`'s session, answered by the account's answers, read whole.
  func exchange(method: String, path: String, body: JSON?, for account: String, operation: String) async throws -> AiServiceAnswers {
    try Task.checkCancellation()
    guard let baseURL = runtime.settings.baseURL, let url = URL(string: path, relativeTo: baseURL)?.absoluteURL,
          (try? runtime.account()) == account, !runtime.replicas.primary.status.authPaused,
          let token = runtime.replicas.primary.tokens.token(for: account) else { throw AiServicesFailure.signedOut }

    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalAndRemoteCacheData, timeoutInterval: deadline)
    request.httpMethod = method
    request.httpShouldHandleCookies = false
    request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization")
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    request.setValue("no-store", forHTTPHeaderField: "Cache-Control")
    if let body {
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      request.httpBody = Data(body.jcs)
    }

    let stillThisSession = { [runtime] in
      (try? runtime.account()) == account && runtime.replicas.primary.tokens.token(for: account) == token
        && !runtime.replicas.primary.status.authPaused
    }
    let started = ContinuousClock.now
    var kind = "transport"
    var status: Int?
    let failure: AiServicesFailure
    do {
      guard runtime.replicas.primary.status.online else { throw URLError(.notConnectedToInternet) }
      let (data, response) = try await withThrowingTaskGroup(of: (Data, URLResponse).self) { group in
        group.addTask { [session, request] in try await session.data(for: request) }
        group.addTask { [deadline] in
          try await Task.sleep(for: .seconds(deadline))
          throw URLError(.timedOut)
        }
        defer { group.cancelAll() }
        guard let first = try await group.next() else { throw URLError(.unknown) }
        return first
      }
      try Task.checkCancellation()
      guard stillThisSession() else { throw AiServicesFailure.stale }
      guard let response = response as? HTTPURLResponse, response.url?.host == baseURL.host, response.url?.scheme == baseURL.scheme,
            response.url?.port == baseURL.port else { throw URLError(.badServerResponse) }

      status = response.statusCode
      guard (200..<300).contains(response.statusCode) else {
        kind = "http"
        throw response.statusCode == 401 ? AiServicesFailure.signedOut : AiServicesFailure.refused(status: response.statusCode)
      }

      kind = "decode"
      do { return try AiServiceAnswers(json: JSON(parsing: [UInt8](data))) } catch { throw AiServicesFailure.unreadable }
    } catch AiServicesFailure.stale {
      throw AiServicesFailure.stale
    } catch {
      try Task.checkCancellation()
      if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
      guard stillThisSession() else { throw AiServicesFailure.stale }

      switch (error as? URLError)?.code {
      case .notConnectedToInternet?, .cannotFindHost?, .cannotConnectToHost?, .dnsLookupFailed?, .networkConnectionLost?:
        kind = "offline"
        failure = .offline
      case .timedOut?:
        kind = "timeout"
        failure = .timedOut
      case .secureConnectionFailed?, .serverCertificateHasBadDate?, .serverCertificateUntrusted?, .serverCertificateHasUnknownRoot?,
           .serverCertificateNotYetValid?, .clientCertificateRejected?, .clientCertificateRequired?:
        kind = "tls"
        failure = .unreadable
      default:
        failure = error as? AiServicesFailure ?? .unreadable
      }
    }

    let elapsed = started.duration(to: .now).components
    let ms = elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
    var properties = ["method": method, "route": "/v1/me", "operation": operation, "failure_kind": kind]
    if let status { properties["status"] = String(status) }
    telemetry.event("api_request_failed", properties: properties, durationMs: ms)
    if kind != "offline", status != 401, status != 429, !(500...599).contains(status ?? 0) {
      telemetry.failure(operation, kind: kind, properties: properties, durationMs: ms)
    }
    throw failure
  }
}
