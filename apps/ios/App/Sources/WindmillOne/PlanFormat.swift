import Foundation

nonisolated enum PlanFormat {
  static let termsURL = URL(string: "https://windmill.works/terms.html")!
  static let privacyURL = URL(string: "https://windmill.works/privacy.html")!
  static let appStoreManageURL = URL(string: "https://apps.apple.com/account/subscriptions")!
  static let appleRefundURL = URL(string: "https://reportaproblem.apple.com")!

  static func storeName(_ store: String) -> String {
    switch store {
    case "app_store": String(localized: "App Store")
    case "play_store": String(localized: "Google Play")
    case "paddle": String(localized: "Paddle")
    default: store
    }
  }

  static func periodSuffix(_ period: StoreProduct.Period?) -> String {
    guard let period, period.value > 0 else { return "" }
    switch (period.unit, period.value) {
    case (.day, 1): return String(localized: "/ day")
    case (.week, 1): return String(localized: "/ week")
    case (.month, 1): return String(localized: "/ month")
    case (.year, 1): return String(localized: "/ year")
    case (.day, let count): return String(localized: "/ \(count) days", locale: .app)
    case (.week, let count): return String(localized: "/ \(count) weeks", locale: .app)
    case (.month, let count): return String(localized: "/ \(count) months", locale: .app)
    case (.year, let count): return String(localized: "/ \(count) years", locale: .app)
    case (.unknown, _): return ""
    }
  }

  static func shortDate(_ epochMs: Int64, locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    return date.formatted(.app(locale, in: timeZone).month(.abbreviated).day())
  }

  // A short date that ends in its own period closes the sentence with it, so a line that ends on the date never carries two.
  static func closing(_ line: String, on date: String) -> String {
    date.hasSuffix(".") ? line.replacingOccurrences(of: date + ".", with: date) : line
  }

  static func fullDate(_ epochMs: Int64, locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    return date.formatted(.app(locale, in: timeZone).month(.abbreviated).day().year())
  }

  static func money(_ money: SubscriptionMoney, locale: Locale = .app) -> String {
    let trimmed = money.amount.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, let value = Decimal(string: trimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return "\(money.amount) \(money.currency)"
    }
    return value.formatted(.currency(code: money.currency).locale(locale))
  }

  static func allowanceLeft(_ allowance: AiAllowance, locale: Locale = .app) -> String? {
    guard let limitString = allowance.limit else { return nil }
    let remainingTrimmed = allowance.remaining.trimmingCharacters(in: .whitespacesAndNewlines)
    let limitTrimmed = limitString.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let remaining = Decimal(string: remainingTrimmed, locale: Locale(identifier: "en_US_POSIX")),
          let limit = Decimal(string: limitTrimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return nil
    }
    let leftText = remaining.formatted(.currency(code: allowance.currency).locale(locale))
    let totalText = limit.formatted(.currency(code: allowance.currency).locale(locale))
    return String(localized: "\(leftText) of \(totalText)", locale: .app)
  }

  static func stateLabel(_ state: SubscriptionState) -> String {
    switch state {
    case .active: String(localized: "Active")
    case .grace: String(localized: "Payment problem")
    case .onHold: String(localized: "On hold")
    case .paused: String(localized: "Paused")
    case .expired: String(localized: "Ended")
    case .revoked: String(localized: "Refunded")
    case .unknown(let raw): raw
    }
  }
}
