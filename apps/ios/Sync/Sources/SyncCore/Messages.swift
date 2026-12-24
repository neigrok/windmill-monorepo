// §9.2–§9.6 the exchanges, the same only byte for byte: hello, push and pull, live requests and frames, HTTP failures and
// refusal codes, and whom each answer and frame was served as (§9.1).

// MARK: - Refusal codes

// §9.6 the engine's closed list, and the `codes` each product's registry declares (§2.4); compared by bytes. A code no
// registry declares, a product's newer than this version, is a refusal like any other.
public struct RefusalCode: Sendable, Hashable, CustomStringConvertible, ExpressibleByStringLiteral {
  public let text: String

  public init(_ text: String) {
    self.text = text
  }

  public init(stringLiteral value: String) {
    self.init(value)
  }

  public var description: String { text }
  public var json: JSON { .string(text) }

  public static func == (lhs: RefusalCode, rhs: RefusalCode) -> Bool { lhs.text.utf8.elementsEqual(rhs.text.utf8) }
  public func hash(into hasher: inout Hasher) { hasher.combine(Array(text.utf8)) }

  public static let notFound: RefusalCode = "not-found"
  public static let scopeDead: RefusalCode = "scope-dead"
  public static let forbidden: RefusalCode = "forbidden"
  public static let invalid: RefusalCode = "invalid"
  public static let tooLarge: RefusalCode = "too-large"
  public static let clockSkew: RefusalCode = "clock-skew"
  public static let idTaken: RefusalCode = "id-taken"
  public static let idSpent: RefusalCode = "id-spent"
  public static let unknownRecord: RefusalCode = "unknown-record"
  public static let recordDead: RefusalCode = "record-dead"
  public static let parentDead: RefusalCode = "parent-dead"
  public static let stale: RefusalCode = "stale"
  public static let cap: RefusalCode = "cap"
  public static let baseUnknown: RefusalCode = "base-unknown"
  public static let outOfTurn: RefusalCode = "out-of-turn"
  public static let requestConflict: RefusalCode = "request-conflict"
  public static let requestRunning: RefusalCode = "request-running"
  public static let `internal`: RefusalCode = "internal"
  public static let targetMerged: RefusalCode = "target-merged"

  // §9.6's table, which no product's `codes` declares again.
  public static let engine: [RefusalCode] = [
    .notFound, .scopeDead, .forbidden, .invalid, .tooLarge, .clockSkew, .idTaken, .idSpent, .unknownRecord, .recordDead,
    .parentDead, .stale, .cap, .baseUnknown, .outOfTurn, .requestConflict, .requestRunning, .internal, .targetMerged,
  ]

  // §7.7 step 1: a client recovers from these, sending the write again.
  public static let recovered: [RefusalCode] = [.clockSkew, .baseUnknown, .outOfTurn]
}

// MARK: - Served as (§9.1)

// Every answer from authentication on, and every change, gone and not-found frame, says whom it was served as, its `as`:
// the id of the account its credential resolved to, or null for a request that carried none and for every 401.
// `servedAs` is nil for null, and for an answer or frame that does not say it as an account id.
public protocol Served {
  var servedAs: String? { get }
}

extension Served {
  // A replica of `account` takes only what was served as that account, and handles anything else as a 401; a replica
  // bound to no account (`anon`) is never answered as another.
  public func isServed(to account: String?) -> Bool {
    guard let account else { return true }
    return account.isSameID(as: servedAs)
  }
}

extension JSON {
  // The `as` of a body or frame: its account, nil for null, absent or any value but a string, which no replica's account
  // equals, so a replica of an account handles the answer as a 401 rather than as no answer at all (§9.1).
  var servedAs: String? {
    guard case .string(let account)? = self["as"] else { return nil }
    return account
  }
}

// MARK: - HTTP failures

// A response other than 200: its status, its `error`, the `serverTime` and `epoch` every response carries, and its `as`
// (§9.1).
public struct HTTPFailure: Sendable, Hashable, Served {
  public let status: Int
  public let error: String?
  public let serverTime: Int64?
  public let epoch: String?
  public let retryAfterMs: Int64?
  public let servedAs: String?

  public init(status: Int, error: String? = nil, serverTime: Int64? = nil, epoch: String? = nil, retryAfterMs: Int64? = nil,
              servedAs: String? = nil) {
    self.status = status
    self.error = error
    self.serverTime = serverTime
    self.epoch = epoch
    self.retryAfterMs = retryAfterMs
    self.servedAs = servedAs
  }

  public init(status: Int, body: JSON?) throws(JSONError) {
    // Keep the principal readable even when a conflict's recovery envelope is malformed.
    if status == 409 {
      self.init(status: status, error: try? body?["error"]?.asString(), serverTime: try? body?["serverTime"]?.asInteger(),
                epoch: try? body?["epoch"]?.asString(), retryAfterMs: try? body?["retryAfterMs"]?.asInteger(), servedAs: body?.servedAs)
      return
    }
    self.init(
      status: status,
      error: try body?["error"]?.asString(),
      serverTime: try body?["serverTime"]?.asInteger(),
      epoch: try body?["epoch"]?.asString(),
      retryAfterMs: try body?["retryAfterMs"]?.asInteger(),
      servedAs: body?.servedAs)
  }

  // §9.6: a push naming an account other than the one it was served as.
  public var isAccountMismatch: Bool { status == 409 && error.map { $0.utf8.elementsEqual("account-mismatch".utf8) } == true }

  // §9.2: the server's own 426 names its cause; a bare 426 (a proxy, a captive portal) is a failure like any other.
  public var requiresUpgrade: Bool { status == 426 && error.map { $0.utf8.elementsEqual("upgrade-required".utf8) } == true }

  // §9.6: the server's own 503 is its `unavailable` in the sync envelope; a bare or foreign 503 (an edge with no
  // upstream, a maintenance page) is a failure like any other.
  public var isUnavailable: Bool {
    status == 503 && error.map { $0.utf8.elementsEqual("unavailable".utf8) } == true && serverTime != nil && epoch != nil
  }

  public var isRecoveryConflict: Bool {
    guard status == 409, let error, ["gap", "replica-forked", "replica-foreign"].contains(where: { $0.utf8.elementsEqual(error.utf8) }),
          let epoch, !epoch.isEmpty, let serverTime, serverTime >= 0, serverTime <= JSON.maxSafeInteger else { return false }
    return true
  }

  public static func == (lhs: HTTPFailure, rhs: HTTPFailure) -> Bool {
    lhs.status == rhs.status && lhs.error.map { Array($0.utf8) } == rhs.error.map { Array($0.utf8) }
      && lhs.serverTime == rhs.serverTime && lhs.epoch.map { Array($0.utf8) } == rhs.epoch.map { Array($0.utf8) }
      && lhs.retryAfterMs == rhs.retryAfterMs && lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) }
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(status)
    hasher.combine(error.map { Array($0.utf8) })
    hasher.combine(serverTime)
    hasher.combine(epoch.map { Array($0.utf8) })
    hasher.combine(retryAfterMs)
    hasher.combine(servedAs.map { Array($0.utf8) })
  }
}

// One HTTP answer: a 200 body, or a failure.
public enum Answer<Body: Sendable>: Sendable {
  case ok(Body)
  case failed(HTTPFailure)
}

// MARK: - Response bodies

// A §9 200 body a reply decodes: hello, push or pull, each carrying the server's time (§9.1) and whom it was served as.
public protocol ResponseBody: Sendable, Served {
  init(json: JSON) throws
  var serverTime: Int64 { get }
}

extension Answer where Body: ResponseBody {
  // The server's time the answer carries, for its offset sample (§10.4); a failure's body may carry none.
  public var serverTime: Int64? {
    switch self {
    case .ok(let body): body.serverTime
    case .failed(let failure): failure.serverTime
    }
  }

  // §9.1, §9.6: what a replica of `account` handles as a 401, pausing sync with nothing applied and nothing forgotten: a
  // 401, a 409 `account-mismatch`, or a 200 or 409 served as anyone but that account. Only a 200's and a 409's handling
  // depends on the principal; a 400, 413, 426 or 503 is handled by its status alone.
  public func isUnauthenticated(for account: String?) -> Bool {
    switch self {
    case .ok(let body): !body.isServed(to: account)
    case .failed(let failure):
      failure.status == 401 || failure.isAccountMismatch || (failure.status == 409 && !failure.isServed(to: account))
    }
  }
}

// MARK: - Hello

public struct HelloResponse: Hashable, ResponseBody {
  public let serverTime: Int64
  public let epoch: String
  public let servedAs: String?
  public let schema: Int
  public let minSchema: Int
  // §2.4 the registry the server names; nil where it names none, or names it by no string.
  public let registry: String?
  // Present iff the hello was served as an account (§9.2).
  public let holdsRecords: [String: Bool]?
  public let holdings: [String: Holding]?

  // §9.2 a product's headline records in the account: how many, and when the server last received a write to one.
  public struct Holding: Sendable, Hashable {
    public let count: Int
    public let lastWrittenAt: Int64?

    public init(count: Int, lastWrittenAt: Int64?) {
      self.count = count
      self.lastWrittenAt = lastWrittenAt
    }

    init(json: JSON) throws {
      count = Int(try json.member("count").asInteger())
      let lastWritten = try json.member("lastWrittenAt")
      lastWrittenAt = lastWritten.isNull ? nil : try lastWritten.asInteger()
    }
  }

  public init(json: JSON) throws {
    serverTime = try json.member("serverTime").asInteger()
    epoch = try json.member("epoch").asString()
    servedAs = json.servedAs
    schema = Int(try json.member("schema").asInteger())
    minSchema = Int(try json.member("minSchema").asInteger())
    registry = try? json["registry"]?.asString()
    holdsRecords = try json["holdsRecords"].map { try JSON.map($0) { try $0.asBool() } }
    holdings = try json["holdings"].map { try JSON.map($0) { try Holding(json: $0) } }
  }

  public static func == (lhs: HelloResponse, rhs: HelloResponse) -> Bool {
    lhs.serverTime == rhs.serverTime && lhs.epoch.utf8.elementsEqual(rhs.epoch.utf8)
      && lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) } && lhs.schema == rhs.schema
      && lhs.minSchema == rhs.minSchema && lhs.registry.map { Array($0.utf8) } == rhs.registry.map { Array($0.utf8) }
      && lhs.holdsRecords == rhs.holdsRecords && lhs.holdings == rhs.holdings
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(serverTime)
    hasher.combine(Array(epoch.utf8))
    hasher.combine(servedAs.map { Array($0.utf8) })
    hasher.combine(schema)
    hasher.combine(minSchema)
    hasher.combine(registry.map { Array($0.utf8) })
    hasher.combine(holdsRecords)
    hasher.combine(holdings)
  }
}

// MARK: - Request bodies

// §9.1 a request on the wire: a client sends its JCS bytes (§7.4), which is the body a server measures as received.
public protocol RequestBody {
  var json: JSON { get }
}

extension RequestBody {
  public var body: [UInt8] { json.jcs }
}

// MARK: - Push

// §9.3: a push names its replica and the account the replica is bound to (§6.2 step 3).
public struct PushRequest: Sendable, Hashable, RequestBody {
  public let replica: String
  public let account: String
  public let ackThrough: Int64
  public let intents: [Intent]

  public init(replica: String, account: String, ackThrough: Int64, intents: [Intent]) {
    self.replica = replica
    self.account = account
    self.ackThrough = ackThrough
    self.intents = intents
  }

  // §7.1 step 8: the widest request `intent` goes in alone: its `n` and `ackThrough` at their widest, 2^53 − 1, and the
  // replica's account, or for an `anon` replica, which has none yet, the widest account a push can name.
  public init(widestFor intent: Intent, of replica: String, account: String?) {
    var numbered = intent
    numbered.n = JSON.maxSafeInteger
    self.init(replica: replica, account: account ?? AccountID.widest, ackThrough: JSON.maxSafeInteger, intents: [numbered])
  }

  public var json: JSON {
    [
      "replica": .string(replica), "account": .string(account), "ackThrough": JSON(ackThrough),
      "intents": .array(intents.map(\.json)),
    ]
  }

  public static func == (lhs: PushRequest, rhs: PushRequest) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

// D-20 one record a command wrote or resolved to: the id it was called with, its born, and each field's stamp.
public struct WriteMapEntry: Sendable, Hashable {
  public let key: RecordKey
  public let from: RecordID?
  public let born: Stamp?
  public let fields: [String: Stamp]

  public init(json: JSON) throws {
    let object = try json.asObject()
    key = RecordKey(try object.member("t").asString(), try RecordID(json: object.member("id")))
    from = try object["from"].map { try RecordID(json: $0) }
    born = try object["born"].map { try Stamp(json: $0) }
    fields = try JSON.map(object["f"]) { try Stamp(json: $0) }
  }

  // Every stamp the map gives: the born, then each field's.
  public var stamps: [Stamp] { [born].compactMap { $0 } + fields.values }

  public var json: JSON {
    var object: JSON.Object = ["t": .string(key.type), "id": key.id.json]
    object["from"] = from?.json
    object["born"] = born?.json
    object["f"] = JSON.object(from: fields) { $0.json }
    return .object(object)
  }
}

// D-16 the server's one final answer for an intent.
public struct PushResult: Sendable, Hashable {
  public enum Verdict: Sendable, Hashable {
    case ok(seq: Int64, write: [WriteMapEntry]?)
    case refused(RefusalCode)
  }

  public let n: Int64
  public let verdict: Verdict
  public let detail: JSON?

  public init(json: JSON) throws {
    let object = try json.asObject()
    n = try object.member("n").asInteger()
    detail = object["detail"]
    switch try object.member("s").asString() {
    case "ok":
      verdict = .ok(seq: try object.member("seq").asInteger(), write: try object["write"]?.asArray().map { try WriteMapEntry(json: $0) })
    case "refused":
      verdict = .refused(RefusalCode(try object.member("code").asString()))
    case let other:
      throw JSONError.shape("\(other) is not a result")
    }
  }

  public var json: JSON {
    var object: JSON.Object = ["n": JSON(n)]
    switch verdict {
    case .ok(let seq, let write):
      object["s"] = "ok"
      object["seq"] = JSON(seq)
      object["write"] = write.map { .array($0.map(\.json)) }
    case .refused(let code):
      object["s"] = "refused"
      object["code"] = code.json
    }
    object["detail"] = detail
    return .object(object)
  }
}

public struct PushResponse: Hashable, ResponseBody {
  public let serverTime: Int64
  public let epoch: String
  public let servedAs: String?
  public let lastN: Int64
  // In ascending n, the order §7.4 records them in, however the answer lists them.
  public let results: [PushResult]
  public let retry: Retry?

  // `retry {n, retryAfterMs}`: the server stopped before `n` (§6.2 step 5, §6.6).
  public struct Retry: Sendable, Hashable {
    public let n: Int64
    public let retryAfterMs: Int64
  }

  public init(json: JSON) throws {
    serverTime = try json.member("serverTime").asInteger(atLeast: 0)
    epoch = try json.member("epoch").asString()
    guard !epoch.isEmpty else { throw JSONError.shape("a push response epoch is empty") }
    servedAs = json.servedAs
    lastN = try json.member("lastN").asInteger()
    results = try json.member("results").asArray().map { try PushResult(json: $0) }.sorted { $0.n < $1.n }
    retry = try json["retry"].map { Retry(n: try $0.member("n").asInteger(), retryAfterMs: try $0.member("retryAfterMs").asInteger()) }
    guard lastN >= 0 else { throw JSONError.shape("a push response's lastN is negative") }
    if let retry {
      guard retry.n >= 1, retry.n <= lastN + 1, retry.retryAfterMs >= 0, results.allSatisfy({ $0.n < retry.n }) else {
        throw JSONError.shape("a push response continues out of its bounds")
      }
    }
  }

  // §9.3: the UTF-8 bytes of a push response carrying `results`, each already under its `n`, its envelope at the widest
  // safe integers, as the account it is served as in the epoch it answers from.
  public static func widestBytes(of results: [JSON], epoch: String, account: String) -> Int {
    let widest = JSON(JSON.maxSafeInteger)
    let response: JSON = [
      "serverTime": widest, "epoch": .string(epoch), "as": .string(account), "lastN": widest, "results": .array(results),
      "retry": ["n": widest, "retryAfterMs": widest],
    ]
    return response.jcs.count
  }

  // §6.1 step 16: the bytes of that response carrying `result` alone, under the widest `n`.
  public static func aloneBytes(of result: JSON, epoch: String, account: String) -> Int {
    var numbered = (try? result.asObject()) ?? JSON.Object()
    numbered["n"] = JSON(JSON.maxSafeInteger)
    return widestBytes(of: [.object(numbered)], epoch: epoch, account: account)
  }

  // The answer as the wire carries it, which an opted command's answer is bounded by (§9.3).
  public var json: JSON {
    var object: JSON.Object = [
      "serverTime": JSON(serverTime), "epoch": .string(epoch), "as": servedAs.map(JSON.string) ?? .null, "lastN": JSON(lastN),
      "results": .array(results.map(\.json)),
    ]
    object["retry"] = retry.map { ["n": JSON($0.n), "retryAfterMs": JSON($0.retryAfterMs)] }
    return .object(object)
  }

  public static func == (lhs: PushResponse, rhs: PushResponse) -> Bool {
    lhs.serverTime == rhs.serverTime && lhs.epoch.utf8.elementsEqual(rhs.epoch.utf8)
      && lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) } && lhs.lastN == rhs.lastN
      && lhs.results == rhs.results && lhs.retry == rhs.retry
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(serverTime)
    hasher.combine(Array(epoch.utf8))
    hasher.combine(servedAs.map { Array($0.utf8) })
    hasher.combine(lastN)
    hasher.combine(results)
    hasher.combine(retry)
  }
}

// MARK: - Pull

public struct PullRequest: Sendable, Hashable, RequestBody {
  // One scope and the cursor it is pulled from; nil boots it.
  public struct Pulled: Sendable, Hashable {
    public let scope: ScopeRef
    public let cursor: String?

    public init(scope: ScopeRef, cursor: String?) {
      self.scope = scope
      self.cursor = cursor
    }

    public static func == (lhs: Pulled, rhs: Pulled) -> Bool {
      lhs.scope == rhs.scope && lhs.cursor.map { Array($0.utf8) } == rhs.cursor.map { Array($0.utf8) }
    }

    public func hash(into hasher: inout Hasher) {
      hasher.combine(scope)
      hasher.combine(cursor.map { Array($0.utf8) })
    }
  }

  public let scopes: [Pulled]

  public init(scopes: [Pulled]) {
    self.scopes = scopes
  }

  public var json: JSON {
    ["scopes": .array(scopes.map { ["scope": $0.scope.json, "cursor": $0.cursor.map { .string($0) } ?? .null] })]
  }
}

// §9.4 one scope's page: rows under a cursor, or a reset, gone or not-found answer.
public struct PullPage: Sendable, Hashable {
  public enum Body: Sendable, Hashable {
    case rows(RowsPage)
    case reset
    case gone
    case notFound
  }

  public let scope: ScopeRef
  public let body: Body

  public init(scope: ScopeRef, body: Body) {
    self.scope = scope
    self.body = body
  }

  public init(json: JSON) throws {
    scope = try ScopeRef(json: json.member("scope"))
    switch try json.member("kind").asString() {
    case "rows": body = .rows(try RowsPage(json: json))
    case "reset": body = .reset
    case "gone": body = .gone
    case "not-found": body = .notFound
    case let other: throw JSONError.shape("\(other) is not a page kind")
    }
  }
}

public struct RowsPage: Sendable, Hashable {
  public let rows: [Row]
  // Each row's hash (§6.12), taken as the page is made, so the transactions that apply its chunks hash none of its rows (§2.5).
  public let rowDigests: [ScopeDigest]
  public let cursor: String
  public let more: Bool
  public let seq: Int64
  public let digest: ScopeDigest

  public init(rows: [Row], cursor: String, more: Bool, seq: Int64, digest: ScopeDigest) {
    self.rows = rows
    rowDigests = rows.map(\.digest)
    self.cursor = cursor
    self.more = more
    self.seq = seq
    self.digest = digest
  }

  public init(json: JSON) throws {
    self.init(
      rows: try json.member("rows").asArray().map { try Row(json: $0) },
      cursor: try json.member("cursor").asString(),
      more: try json.member("more").asBool(),
      seq: try json.member("seq").asInteger(),
      digest: try ScopeDigest(hex: json.member("digest").asString()))
  }

  public static func == (lhs: RowsPage, rhs: RowsPage) -> Bool {
    lhs.rows == rhs.rows && lhs.cursor.utf8.elementsEqual(rhs.cursor.utf8) && lhs.more == rhs.more && lhs.seq == rhs.seq
      && lhs.digest == rhs.digest
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(rows)
    hasher.combine(Array(cursor.utf8))
    hasher.combine(more)
    hasher.combine(seq)
    hasher.combine(digest)
  }
}

public struct PullResponse: Hashable, ResponseBody {
  public let serverTime: Int64
  public let epoch: String
  public let servedAs: String?
  public let pages: [PullPage]

  public init(json: JSON) throws {
    serverTime = try json.member("serverTime").asInteger()
    epoch = try json.member("epoch").asString()
    servedAs = json.servedAs
    pages = try json.member("pages").asArray().map { try PullPage(json: $0) }
  }

  public static func == (lhs: PullResponse, rhs: PullResponse) -> Bool {
    lhs.serverTime == rhs.serverTime && lhs.epoch.utf8.elementsEqual(rhs.epoch.utf8)
      && lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) } && lhs.pages == rhs.pages
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(serverTime)
    hasher.combine(Array(epoch.utf8))
    hasher.combine(servedAs.map { Array($0.utf8) })
    hasher.combine(pages)
  }
}

// MARK: - Live

// §9.5 a message to the server: follow scopes, stop following them, or ask for a `pong`.
public enum LiveRequest: Sendable, Hashable {
  case sub([ScopeRef])
  case unsub([ScopeRef])
  case ping

  public init(json: JSON) throws {
    switch try json.member("op").asString() {
    case "sub": self = .sub(try json.member("scopes").asArray().map { try ScopeRef(json: $0) })
    case "unsub": self = .unsub(try json.member("scopes").asArray().map { try ScopeRef(json: $0) })
    case "ping": self = .ping
    case let other: throw JSONError.shape("\(other) is not a live request")
    }
  }

  public var json: JSON {
    switch self {
    case .sub(let scopes): ["op": "sub", "scopes": .array(scopes.map(\.json))]
    case .unsub(let scopes): ["op": "unsub", "scopes": .array(scopes.map(\.json))]
    case .ping: ["op": "ping"]
    }
  }
}

// §9.5 a frame from the server: a change, gone or not-found frame, each carrying its socket's `as` (§9.1), or a pong; an
// op the engine does not know (presence) is `other` and ignored.
public enum LiveFrame: Sendable, Hashable, Served {
  case change(ChangeFrame)
  case gone(ScopeRef, servedAs: String?)
  case notFound(ScopeRef, servedAs: String?)
  case pong
  case other(String)

  public init(json: JSON) throws {
    switch try json.member("op").asString() {
    case "change": self = .change(try ChangeFrame(json: json))
    case "gone": self = .gone(try ScopeRef(json: json.member("scope")), servedAs: json.servedAs)
    case "not-found": self = .notFound(try ScopeRef(json: json.member("scope")), servedAs: json.servedAs)
    case "pong": self = .pong
    case let other: self = .other(other)
    }
  }

  // The scope a change, gone or not-found frame names.
  public var scope: ScopeRef? {
    switch self {
    case .change(let change): change.scope
    case .gone(let scope, _), .notFound(let scope, _): scope
    case .pong, .other: nil
    }
  }

  // The `as` of a change, gone or not-found frame; a pong and an unknown op carry none.
  public var servedAs: String? {
    switch self {
    case .change(let change): change.servedAs
    case .gone(_, let servedAs), .notFound(_, let servedAs): servedAs
    case .pong, .other: nil
    }
  }

  public static func == (lhs: LiveFrame, rhs: LiveFrame) -> Bool {
    let sameServedAs = lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) }
    switch (lhs, rhs) {
    case (.change(let a), .change(let b)): return a == b
    case (.gone(let a, _), .gone(let b, _)), (.notFound(let a, _), .notFound(let b, _)): return a == b && sameServedAs
    case (.pong, .pong): return true
    case (.other(let a), .other(let b)): return a.utf8.elementsEqual(b.utf8)
    default: return false
    }
  }

  public func hash(into hasher: inout Hasher) {
    switch self {
    case .change(let frame): hasher.combine(frame)
    case .gone(let scope, _), .notFound(let scope, _):
      hasher.combine(scope)
      hasher.combine(servedAs.map { Array($0.utf8) })
    case .pong: hasher.combine(0)
    case .other(let op): hasher.combine(Array(op.utf8))
    }
  }
}

public struct ChangeFrame: Sendable, Hashable, Served {
  public let servedAs: String?
  public let scope: ScopeRef
  public let epoch: String
  public let seq: Int64
  public let digest: ScopeDigest
  public let rows: [Row]?

  public init(json: JSON) throws {
    servedAs = json.servedAs
    scope = try ScopeRef(json: json.member("scope"))
    epoch = try json.member("epoch").asString()
    seq = try json.member("seq").asInteger()
    digest = try ScopeDigest(hex: json.member("digest").asString())
    rows = try json["rows"]?.asArray().map { try Row(json: $0) }
  }

  public static func == (lhs: ChangeFrame, rhs: ChangeFrame) -> Bool {
    lhs.servedAs.map { Array($0.utf8) } == rhs.servedAs.map { Array($0.utf8) } && lhs.scope == rhs.scope
      && lhs.epoch.utf8.elementsEqual(rhs.epoch.utf8) && lhs.seq == rhs.seq && lhs.digest == rhs.digest && lhs.rows == rhs.rows
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(servedAs.map { Array($0.utf8) })
    hasher.combine(scope)
    hasher.combine(Array(epoch.utf8))
    hasher.combine(seq)
    hasher.combine(digest)
    hasher.combine(rows)
  }
}
