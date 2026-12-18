import Foundation
import SyncCore
import SyncEngine
import WindmillPlatform

// `GET /v1/me/ai-services` and `PUT /v1/me/ai-services/{feature}` under the signed-in session, on the server's origin alone.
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

  var reachable: Bool { runtime.replicas.primary.status.online && !runtime.replicas.primary.status.authPaused }

  func read(for account: String) async throws -> AiServiceAnswers {
    try await exchange(method: "GET", path: "/v1/me/ai-services", body: nil, for: account, operation: "ai_services_read")
  }

  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers {
    try await exchange(method: "PUT", path: "/v1/me/ai-services/\(write.feature.rawValue)", body: write.body, for: account, operation: "ai_services_write")
  }

  // One request under `account`'s session, answered by the account's answers whole; each failure is a metric, and a reportable one a report.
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

    let started = ContinuousClock.now
    let stillThisSession = { [runtime] in
      (try? runtime.account()) == account && runtime.replicas.primary.tokens.token(for: account) == token
        && !runtime.replicas.primary.status.authPaused
    }
    let failed = { [telemetry] (failure: AiServicesFailure, kind: String, status: Int?) -> AiServicesFailure in
      let elapsed = started.duration(to: .now).components
      let ms = elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
      var properties = ["method": method, "route": "/v1/me", "operation": operation, "failure_kind": kind]
      if let status { properties["status"] = String(status) }

      telemetry.event("api_request_failed", properties: properties, durationMs: ms)
      if failure.reportable { telemetry.failure(operation, kind: kind, properties: properties, durationMs: ms) }
      return failure
    }

    let reply: (data: Data, response: URLResponse)
    do {
      guard runtime.replicas.primary.status.online else { throw URLError(.notConnectedToInternet) }
      reply = try await withThrowingTaskGroup(of: (Data, URLResponse).self) { group in
        group.addTask { [session, request] in try await session.data(for: request) }
        group.addTask { [deadline] in
          try await Task.sleep(for: .seconds(deadline))
          throw URLError(.timedOut)
        }
        defer { group.cancelAll() }
        guard let first = try await group.next() else { throw URLError(.unknown) }
        return first
      }
    } catch {
      try Task.checkCancellation()
      if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
      guard stillThisSession() else { throw AiServicesFailure.stale }

      switch (error as? URLError)?.code {
      case .notConnectedToInternet?, .cannotFindHost?, .cannotConnectToHost?, .dnsLookupFailed?, .networkConnectionLost?:
        throw failed(.offline, "offline", nil)
      case .timedOut?:
        throw failed(.timedOut, "timeout", nil)
      case .secureConnectionFailed?, .serverCertificateHasBadDate?, .serverCertificateUntrusted?, .serverCertificateHasUnknownRoot?,
           .serverCertificateNotYetValid?, .clientCertificateRejected?, .clientCertificateRequired?:
        throw failed(.unreadable, "tls", nil)
      default:
        throw failed(.unreadable, "transport", nil)
      }
    }

    try Task.checkCancellation()
    guard stillThisSession() else { throw AiServicesFailure.stale }
    guard let response = reply.response as? HTTPURLResponse, response.url?.host == baseURL.host, response.url?.scheme == baseURL.scheme,
          response.url?.port == baseURL.port else { throw failed(.unreadable, "transport", nil) }

    let status = response.statusCode
    if status == 401 { throw failed(.signedOut, "http", status) }
    if status == 404, (try? JSON(parsing: [UInt8](reply.data)).member("code").asString()) != "unknown-feature" { throw failed(.notServed, "http", status) }
    guard (200..<300).contains(status) else { throw failed(.refused(status: status), "http", status) }

    do {
      return try AiServiceAnswers(json: JSON(parsing: [UInt8](reply.data)))
    } catch {
      throw failed(.unreadable, "decode", status)
    }
  }
}
