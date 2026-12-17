import Foundation
import WindmillPlatform

// Why the account's door for the AI services answers gave none.
nonisolated enum AiServicesFailure: Error, Equatable, Sendable {
  // No account is signed in on this phone, the build has no server, or the server refused the session (401).
  case signedOut
  // No connection, or a request that met none.
  case offline
  // No answer within the request's deadline.
  case timedOut
  // A 404 that names no feature: a server the door is not deployed on yet.
  case notServed
  // The route refused with another status: 400 for a body it cannot read, 404 `unknown-feature`, 429 or a 5xx.
  case refused(status: Int)
  // No answer that can be read: a body that is not the answers, or a request the transport broke, as TLS does.
  case unreadable
  // The account or its session changed while the request was in flight, so its answer is not this account's.
  case stale

  // Whether the failure is reported, beside its metric: not a connection, a session, a server without the door or an outage it reports itself.
  var reportable: Bool {
    switch self {
    case .signedOut, .offline, .notServed, .stale: false
    case .timedOut, .unreadable: true
    case .refused(let status): status != 429 && !(500...599).contains(status)
    }
  }
}

// The account's answers on its door, `/v1/me/ai-services`: read whole, written one feature at a time, each write answered whole.
@MainActor protocol AiServicesDoor: AnyObject {
  // Whether a request may reach the door now: a connection, and a session not paused.
  var reachable: Bool { get }

  func read(for account: String) async throws -> AiServiceAnswers
  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers
}

// A door no account reaches: a build with no server, a board's model server and the unit tests that compose none.
@MainActor final class UnreachableAiServicesDoor: AiServicesDoor {
  var reachable: Bool { false }

  func read(for account: String) async throws -> AiServiceAnswers { throw AiServicesFailure.signedOut }
  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers { throw AiServicesFailure.signedOut }
}
