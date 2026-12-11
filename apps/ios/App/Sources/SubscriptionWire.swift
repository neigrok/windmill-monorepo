import Foundation

nonisolated enum SubscriptionWire {
  static let appStore = "app_store"
  static let productID = "works.windmill.app.one.monthly"
  static let maxSignedTransactionBytes = 32 * 1024
  static let maxResponseBytes = 1_000_000
}

nonisolated enum SubscriptionState: Codable, Equatable, Sendable {
  case active
  case grace
  case onHold
  case paused
  case expired
  case revoked
  case unknown(String)

  var rawValue: String {
    switch self {
    case .active: "active"
    case .grace: "grace"
    case .onHold: "on_hold"
    case .paused: "paused"
    case .expired: "expired"
    case .revoked: "revoked"
    case .unknown(let value): value
    }
  }

  var isLive: Bool {
    self != .expired && self != .revoked
  }

  init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    switch raw {
    case "active": self = .active
    case "grace": self = .grace
    case "on_hold": self = .onHold
    case "paused": self = .paused
    case "expired": self = .expired
    case "revoked": self = .revoked
    default: self = .unknown(raw)
    }
  }

  func encode(to encoder: any Encoder) throws {
    var container = encoder.singleValueContainer()
    try container.encode(rawValue)
  }
}

nonisolated struct SubscriptionPeriod: Codable, Equatable, Sendable {
  let start: Int64
  let end: Int64
}

nonisolated struct SubscriptionMoney: Codable, Equatable, Sendable {
  let amount: String
  let currency: String
}

nonisolated struct SubscriptionManage: Codable, Equatable, Sendable {
  let store: String
  let url: String
}

nonisolated struct SubscriptionOffer: Codable, Equatable, Sendable {
  let aiAllowance: SubscriptionMoney
}

nonisolated struct SubscriptionRecord: Codable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  let subscriptionId: String
  let store: String
  let state: SubscriptionState
  let startedAt: Int64
  let currentPeriod: SubscriptionPeriod
  let accessUntil: Int64?
  let autoRenew: Bool
  let nextChargeAt: Int64?
  let nextCharge: SubscriptionMoney?
  let nextProductId: String?
  let cancelRequestedAt: Int64?
  let paymentFailedAt: Int64?
  let graceEndsAt: Int64?
  let pauseScheduledFor: Int64?
  let pausedAt: Int64?
  let resumesAt: Int64?
  let offerKind: String?
  let offerEndsAt: Int64?
  let endedAt: Int64?
  let endReason: String?

  var description: String { debugDescription }
  var debugDescription: String {
    "SubscriptionRecord(store:\(store),state:\(state.rawValue),autoRenew:\(autoRenew))"
  }
}

nonisolated struct SubscriptionResponse: Codable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  let windmillOne: Bool
  let environment: String
  let allowlisted: Bool
  let plan: String?
  let accessUntil: Int64?
  let governing: SubscriptionRecord?
  let others: [SubscriptionRecord]
  let manage: SubscriptionManage?
  let purchasable: [String]
  let offer: SubscriptionOffer?

  var isAppStorePurchasable: Bool {
    purchasable.contains(SubscriptionWire.appStore)
  }

  // 33j: real money is charged twice when the governing subscription and the only other live one both renew in production.
  var paysTwice: Bool {
    let live = others.filter(\.state.isLive)
    guard environment == "production", let governing, live.count == 1 else { return false }
    return (live + [governing]).allSatisfy { $0.state == .active && $0.autoRenew }
  }

  var description: String { debugDescription }
  var debugDescription: String {
    "SubscriptionResponse(windmillOne:\(windmillOne),environment:\(environment),allowlisted:\(allowlisted),purchasable:\(purchasable.count),others:\(others.count))"
  }
}

nonisolated struct AppStoreClaimRequest: Codable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  let signedTransaction: String

  var description: String { debugDescription }
  var debugDescription: String { "AppStoreClaimRequest(redacted)" }
}

nonisolated struct SubscriptionErrorBody: Decodable, Equatable, Sendable {
  let code: String?
}

nonisolated enum SubscriptionTransportError: Error, Equatable, Sendable {
  case unconfigured
  case unauthorized
  case offline
  case timeout
  case tls
  case http(status: Int)
  case decode
  case encode
  case transport
}

nonisolated enum AppStoreClaimOutcome: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  case accepted(SubscriptionResponse)
  case recordedCopyBehind(SubscriptionResponse)
  case boundToAnotherAccount
  case invalidTransaction
  case rateLimited
  case unavailable
  case unauthorized

  var description: String { debugDescription }
  var debugDescription: String {
    switch self {
    case .accepted(let response): "AppStoreClaimOutcome.accepted(\(response.debugDescription))"
    case .recordedCopyBehind(let response): "AppStoreClaimOutcome.recordedCopyBehind(\(response.debugDescription))"
    case .boundToAnotherAccount: "AppStoreClaimOutcome.boundToAnotherAccount"
    case .invalidTransaction: "AppStoreClaimOutcome.invalidTransaction"
    case .rateLimited: "AppStoreClaimOutcome.rateLimited"
    case .unavailable: "AppStoreClaimOutcome.unavailable"
    case .unauthorized: "AppStoreClaimOutcome.unauthorized"
    }
  }

  static func decode(status: Int, data: Data) throws -> AppStoreClaimOutcome {
    let decoder = JSONDecoder()
    switch status {
    case 200:
      do { return .accepted(try decoder.decode(SubscriptionResponse.self, from: data)) }
      catch { throw SubscriptionTransportError.decode }
    case 202:
      do { return .recordedCopyBehind(try decoder.decode(SubscriptionResponse.self, from: data)) }
      catch { throw SubscriptionTransportError.decode }
    case 401:
      return .unauthorized
    case 409:
      let body = try? decoder.decode(SubscriptionErrorBody.self, from: data)
      guard body?.code == "bound_to_another_account" else { throw SubscriptionTransportError.http(status: 409) }
      return .boundToAnotherAccount
    case 400:
      let body = try? decoder.decode(SubscriptionErrorBody.self, from: data)
      guard body?.code == "invalid_transaction" else { throw SubscriptionTransportError.http(status: 400) }
      return .invalidTransaction
    case 429:
      return .rateLimited
    case 503:
      let body = try? decoder.decode(SubscriptionErrorBody.self, from: data)
      guard body?.code == "subscriptions_unavailable" else { throw SubscriptionTransportError.http(status: 503) }
      return .unavailable
    default:
      throw SubscriptionTransportError.http(status: status)
    }
  }
}
