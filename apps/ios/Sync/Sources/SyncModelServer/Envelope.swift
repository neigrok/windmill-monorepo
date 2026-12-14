import SyncCore

// §9.1 what a request carries beside its body, which every endpoint checks before it: the registry version, and the
// credentials, read from its header fields as received, every occurrence kept in order. A framework's header map keeps
// one of two headers, so an adapter hands over the fields themselves.

// Why a server refuses the registry version a request carries, its raw value the code it answers.
public enum VersionRefusal: String, Sendable {
  // 400: no version, or one that is not a JSON integer within the safe-integer range.
  case malformed
  // 426: a version below the server's minSchema, a negative one included.
  case upgradeRequired = "upgrade-required"

  // The refusal of `version`, its carrier's text as the HTTP framework presents it (nil when the request carries none);
  // nil for a version the server serves. A JSON integer is `-?(0|[1-9][0-9]*)`, so `06`, `+6` and ` 6` are malformed and
  // `-0` is zero.
  public init?(version: String?, minSchema: Int64) {
    let jsonInteger = #/-?(0|[1-9][0-9]*)/#.matchingSemantics(.unicodeScalar)
    guard let version, version.wholeMatch(of: jsonInteger) != nil, let schema = Int64(version),
          (-JSON.maxSafeInteger...JSON.maxSafeInteger).contains(schema) else {
      self = .malformed
      return
    }
    if schema < minSchema {
      self = .upgradeRequired
      return
    }
    return nil
  }
}

// What a request's credentials resolved to: none was sent, so the request is anonymous; they resolved to an account; or
// they were sent and resolved to none (revoked, expired, unknown or malformed, two of one kind, or two accounts). Ones
// that do not resolve, or resolve to an account id outside §9.1's form, fail: every endpoint answers them 401, never as
// anonymous.
public enum Credential: Sendable, Hashable {
  case absent
  case account(String)
  case unresolved

  public static let sessionCookie = "wm_session"

  // The credentials `headers` send, against `sessions`, each live session's token to its account. They resolve only when
  // at most one Authorization header and at most one session cookie are sent, each of its form, each token a live
  // session's, and a cookie and a header sent together name one account. Tokens and accounts compare byte for byte.
  public init(headers: [(name: String, value: String)], sessions: [String: String]) {
    let sent = SentCredential.all(in: headers)
    guard !sent.isEmpty else {
      self = .absent
      return
    }
    guard Set(sent.map(\.kind)).count == sent.count else {
      self = .unresolved
      return
    }
    let accounts = sent.map { credential in
      credential.token.flatMap { token in sessions.first { $0.key.utf8.elementsEqual(token.utf8) }?.value }
    }
    guard let account = accounts[0], accounts.allSatisfy({ $0?.utf8.elementsEqual(account.utf8) == true }) else {
      self = .unresolved
      return
    }
    self = .account(account)
  }

  public var fails: Bool {
    switch self {
    case .absent: false
    case .account(let account): !AccountID.isWellFormed(account)
    case .unresolved: true
    }
  }

  // The account a request is served as, nil when anonymous.
  public var account: String? {
    guard case .account(let account) = self else { return nil }
    return account
  }
}

// One credential a request sends: an Authorization header, or a Cookie piece named the session cookie, whatever its
// shape. Its token is the one `Bearer <token>` or `wm_session=<token>` carries, each value with only space and tab
// trimmed: no quote is stripped, nothing unescaped. Any other shape carries none: another scheme or separator, a token
// outside RFC 6750's b64token, a bare `wm_session` with no `=`, or an empty value.
struct SentCredential: Hashable {
  enum Kind: Hashable {
    case authorization, cookie
  }

  let kind: Kind
  let token: String?

  // Every credential `headers` send, in their order. Header names compare in ASCII case only, so a Kelvin sign is no `k`;
  // a Cookie header splits on `;` into pieces, a piece's name is what precedes its first `=` and its value what follows
  // it. Names and tokens are read as Unicode scalars, so they compare byte for byte.
  static func all(in headers: [(name: String, value: String)]) -> [SentCredential] {
    headers.flatMap { header -> [SentCredential] in
      switch header.name.unicodeScalars.map(asciiLowercased) {
      case Array("authorization".unicodeScalars): [SentCredential(kind: .authorization, token: bearerToken(Array(header.value.unicodeScalars)))]
      case Array("cookie".unicodeScalars): sessionCookies(in: Array(header.value.unicodeScalars))
      default: []
      }
    }
  }

  static func sessionCookies(in value: [Unicode.Scalar]) -> [SentCredential] {
    value.split(separator: ";", omittingEmptySubsequences: false).compactMap { piece in
      let equals = piece.firstIndex(of: "=")
      let name = trimmingSpaceAndTab(piece[..<(equals ?? piece.endIndex)])
      guard name == Array(Credential.sessionCookie.unicodeScalars) else { return nil }
      let token = equals.map { trimmingSpaceAndTab(piece[($0 + 1)...]) } ?? []
      return SentCredential(kind: .cookie, token: token.isEmpty ? nil : String(String.UnicodeScalarView(token)))
    }
  }

  // The whitespace around an Authorization value and a cookie's name and value (RFC 9110 OWS, RFC 6265): space and tab
  // only, so a no-break space, a NEL or a BOM stays.
  static func trimmingSpaceAndTab(_ scalars: ArraySlice<Unicode.Scalar>) -> [Unicode.Scalar] {
    let spaceAndTab: Set<Unicode.Scalar> = [" ", "\t"]
    guard let first = scalars.firstIndex(where: { !spaceAndTab.contains($0) }),
          let last = scalars.lastIndex(where: { !spaceAndTab.contains($0) }) else { return [] }
    return Array(scalars[first...last])
  }

  // The form `Bearer <token>`: the scheme in any ASCII case, one space, and an RFC 6750 b64token.
  static func bearerToken(_ value: [Unicode.Scalar]) -> String? {
    let form = #/[Bb][Ee][Aa][Rr][Ee][Rr] ([A-Za-z0-9\-._~+\/]+=*)/#.matchingSemantics(.unicodeScalar)
    let trimmed = String(String.UnicodeScalarView(trimmingSpaceAndTab(value[...])))
    return trimmed.wholeMatch(of: form).map { String($0.1) }
  }

  static func asciiLowercased(_ scalar: Unicode.Scalar) -> Unicode.Scalar {
    ("A"..."Z").contains(scalar) ? Unicode.Scalar(scalar.value + 32)! : scalar
  }
}
