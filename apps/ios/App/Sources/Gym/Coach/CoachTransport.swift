import Foundation
import UIKit
import SyncEngine

extension GymRESTClient {
  // The account's reads the Coach room makes beside the engine: the connected tools' grants and keys.
  func coachRequest(_ path: String, method: String = "GET", body: Data? = nil, expectedAccount: String? = nil) async throws -> Data {
    if let expectedAccount {
      guard let runtime, try runtime.account() == expectedAccount else { throw CancellationError() }
    }
    guard !blocked, let runtime, let baseURL = runtime.settings.baseURL,
          let owner = try runtime.account(), !runtime.gymEngine.status.authPaused,
          let token = runtime.gymEngine.tokens.token(for: owner) else { throw AppFailure(message: String(localized: "Sign in to use this part of Gym.")) }
    guard (path == "/v1/oauth/grants" || path == "/v1/mcp-keys"), !path.contains(".."),
          let url = URL(string: path, relativeTo: baseURL)?.absoluteURL,
          url.host == baseURL.host, url.scheme == baseURL.scheme, url.port == baseURL.port else {
      throw AppFailure(message: String(localized: "Gym could not open this request."))
    }
    var request = URLRequest(url: url)
    request.httpMethod = method; request.httpBody = body
    request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization")
    if body != nil { request.setValue("application/json", forHTTPHeaderField: "Content-Type") }
    let requestGeneration = generation
    let id = UUID()
    let task = Task<(Data, URLResponse), any Error>.detached { [session] in try await NativeAuth.data(for: request, session: session) }
    tasks[id] = task
    defer { tasks[id] = nil }
    do {
      let (data, response) = try await withTaskCancellationHandler { try await task.value } onCancel: { task.cancel() }
      try Task.checkCancellation()
      guard generation == requestGeneration, !blocked, try runtime.account() == owner,
            runtime.gymEngine.tokens.token(for: owner) == token else { throw CancellationError() }
      guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
      guard (200..<300).contains(http.statusCode) else {
        let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        let detail = object["detail"] as? String ?? ""
        throw GymRESTFailure(status: http.statusCode, body: data,
          message: (object["error"] as? String ?? CoachCopy.noAnswer) + (detail.isEmpty ? "" : ". " + detail))
      }
      return data
    } catch {
      if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
      let failure = connectionsFailure(error, at: path, method: method)
      telemetry.event("api_request_failed", properties: failure.properties)
      if failure.reportable { telemetry.failure("account_connections", kind: failure.properties["failure_kind"] ?? "transport", properties: failure.properties) }
      throw error
    }
  }

  // A failed read of the account's connections as its event says it, and whether it is unexpected enough to report. The doors
  // are the account's, though gym's screens read them, so the failure is told as the account's.
  nonisolated func connectionsFailure(_ error: any Error, at path: String, method: String) -> (properties: [String: String], reportable: Bool) {
    let status = (error as? GymRESTFailure)?.status
    let offline = [.notConnectedToInternet, .networkConnectionLost, .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed].contains((error as? URLError)?.code)
    let kind = offline ? "offline" : (error as? URLError)?.code == .timedOut ? "timeout" : status != nil ? "http" : error is DecodingError ? "decode" : "transport"
    let route = path == "/v1/mcp-keys" ? "/v1/mcp-keys" : "/v1/oauth"
    var properties = ["operation": "account_connections", "route": route, "method": method, "failure_kind": kind]
    if let status { properties["status"] = String(status) }
    return (properties, !offline && !ExpectedStatuses.contains(status))
  }
}
