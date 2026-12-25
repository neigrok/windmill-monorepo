import SyncAPI
import SyncCore

// §2.5 the client's local store table by table, each record in the JSON form the stored blobs and the corpus share, and
// equal only when that form is, byte for byte.

// MARK: - Device and replica meta

public struct DeviceMeta: Sendable, Hashable {
  public var forkGuard: String?
  public var pendingSignIn: String?

  // `pendingSignIn`: the account of an incomplete sign-in, resumed at the next engine start (§7.10).
  public init(forkGuard: String? = nil, pendingSignIn: String? = nil) {
    self.forkGuard = forkGuard
    self.pendingSignIn = pendingSignIn
  }

  public init(json: JSON?) throws {
    forkGuard = try json?["forkGuard"]?.asString()
    pendingSignIn = try json?["pendingSignIn"]?.member("account").asString()
  }

  public var json: JSON {
    var object = JSON.Object()
    object["forkGuard"] = forkGuard.map { .string($0) }
    object["pendingSignIn"] = pendingSignIn.map { ["account": .string($0)] }
    return .object(object)
  }

  public static func == (lhs: DeviceMeta, rhs: DeviceMeta) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

public struct ReplicaMeta: Sendable, Hashable {
  public enum State: String, Sendable, Hashable {
    case anon, bound, dormant
  }

  public var replica: String
  public var state: State
  public var account: String?
  public var nextN: Int64
  public var hlc: HLC
  public var hlcHigh: Stamp
  public var admittedHigh: Stamp
  public var serverOffsetMs: Int64
  public var offset: ServerOffset
  public var serverEpoch: String?
  public var ackThrough: Int64
  public var authPaused: Bool

  // A new replica: numbered from 1, its clock and offset unset (corpus/README.md "Client steps").
  public init(replica: String, state: State, account: String? = nil) {
    self.replica = replica
    self.state = state
    self.account = account
    nextN = 1
    hlc = HLC()
    hlcHigh = .unset
    admittedHigh = .unset
    serverOffsetMs = 0
    offset = ServerOffset()
    serverEpoch = nil
    ackThrough = 0
    authPaused = false
  }

  // D-27: the account entries are committed under, or `anon`.
  public var lineage: String { state == .anon ? "anon" : account ?? "anon" }

  public var node: ReplicaNode { ReplicaNode(rawValue: state.rawValue)! }

  // §10.2 physNow() at a device time.
  public func physNow(deviceNow: Int64) -> Int64 { deviceNow + serverOffsetMs }

  // §10.2 observe() over stamps the replica receives: the clock and hlcHigh rise to the greatest.
  public mutating func observe(_ stamps: [Stamp]) {
    for stamp in stamps {
      hlc.observe(stamp)
      hlcHigh = max(hlcHigh, stamp)
    }
  }

  // §2.5 admittedHigh: the greatest stamp in any row the server sent or in an acked entry.
  public mutating func admit(_ stamps: [Stamp]) {
    for stamp in stamps { admittedHigh = max(admittedHigh, stamp) }
  }

  // §10.4 one response's offset sample; a request that straddles a clock jump takes none.
  public mutating func sample(serverTime: Int64, send: ClockReading, recv: ClockReading) {
    if offset.take(serverTime: serverTime, send: send, recv: recv) { serverOffsetMs = offset.ms }
  }

  public init(json: JSON) throws {
    let object = try json.asObject()
    replica = try object.member("replica").asString()
    guard let state = State(rawValue: try object.member("state").asString()) else { throw JSONError.shape("not a replica state") }
    self.state = state
    account = try object["account"]?.asString()
    nextN = try object.member("nextN").asInteger()
    hlc = try HLC(json: object.member("hlc"))
    hlcHigh = try Stamp(json: object.member("hlcHigh"))
    admittedHigh = try Stamp(json: object.member("admittedHigh"))
    serverOffsetMs = try object.member("serverOffsetMs").asInteger()
    offset = ServerOffset(
      samples: try object.member("offsetSamples").asArray().map { try ServerOffset.Sample(json: $0) },
      clockReading: try object["clockReading"].map { try ClockReading(json: $0) })
    let epoch = try object.member("serverEpoch")
    serverEpoch = epoch.isNull ? nil : try epoch.asString()
    ackThrough = try object.member("ackThrough").asInteger()
    authPaused = try object.member("authPaused").asBool()
  }

  public var json: JSON {
    var object: JSON.Object = [
      "replica": .string(replica), "state": .string(state.rawValue), "nextN": JSON(nextN), "hlc": hlc.json,
      "hlcHigh": hlcHigh.json, "admittedHigh": admittedHigh.json, "serverOffsetMs": JSON(serverOffsetMs),
      "offsetSamples": .array(offset.samples.map(\.json)), "serverEpoch": serverEpoch.map { .string($0) } ?? .null,
      "ackThrough": JSON(ackThrough), "authPaused": .bool(authPaused),
    ]
    object["account"] = account.map { .string($0) }
    object["clockReading"] = offset.clockReading?.json
    return .object(object)
  }

  public static func == (lhs: ReplicaMeta, rhs: ReplicaMeta) -> Bool { lhs.json == rhs.json && lhs.offset == rhs.offset }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

// MARK: - Outbox

// A text field of one record: the key `baseTexts` stores the text it was edited from under, jcs([t, id, field]).
public struct TextRef: Sendable, Hashable, Comparable {
  public let key: RecordKey
  public let field: String

  public init(_ key: RecordKey, _ field: String) {
    self.key = key
    self.field = field
  }

  public init(text: String) throws {
    let parts = try JSON(parsing: text).asArray()
    guard parts.count == 3 else { throw JSONError.shape("a base text key is [t, id, field]") }
    self.init(RecordKey(try parts[0].asString(), try RecordID(json: parts[1])), try parts[2].asString())
  }

  public var text: String { JSON.array([.string(key.type), key.id.json, .string(field)]).jcsText }

  public static func == (lhs: TextRef, rhs: TextRef) -> Bool { lhs.key == rhs.key && lhs.field.utf8.elementsEqual(rhs.field.utf8) }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(key)
    hasher.combine(Array(field.utf8))
  }

  public static func < (lhs: TextRef, rhs: TextRef) -> Bool { lhs.text.utf8.lexicographicallyPrecedes(rhs.text.utf8) }
}

// A command's original output identity and its latest resolved target, retained until the command settles.
public struct WriteTarget: Sendable, Hashable {
  public var key: RecordKey
  public var from: RecordID
  public var born: Stamp?

  public init(key: RecordKey, from: RecordID, born: Stamp? = nil) {
    self.key = key
    self.from = from
    self.born = born
  }

  public init(json: JSON) throws {
    let object = try json.asObject()
    key = RecordKey(try object.member("t").asString(), try RecordID(json: object.member("id")))
    from = try RecordID(json: object.member("from"))
    born = try object["born"].map { try Stamp(json: $0) }
  }

  public var json: JSON {
    var object: JSON.Object = ["t": .string(key.type), "from": from.json, "id": key.id.json]
    object["born"] = born?.json
    return .object(object)
  }
}

// E-7 an opted entry's effects in one scope: the deltas it predicts there, and from its acknowledgement the seq of that
// scope which covers them. A covered projection draws nothing more; the entry resolves once every one is covered
// (§7.5). The origin's projection is always present, empty or not, and the intent's own deltas belong to it.
public struct Projection: Sendable, Hashable {
  public var scope: ScopeRef
  public var deltas: [Delta]
  public var resultSeq: Int64?
  public var covered: Bool

  public init(scope: ScopeRef, deltas: [Delta] = [], resultSeq: Int64? = nil, covered: Bool = false) {
    self.scope = scope
    self.deltas = deltas
    self.resultSeq = resultSeq
    self.covered = covered
  }

  public init(json: JSON, unknown: UnknownKeys = .refused) throws {
    let object = try json.asObject()
    try object.expectKeys(required: ["scope", "d"], optional: ["resultSeq", "covered"], unknown: unknown)
    self.init(
      scope: try ScopeRef(json: object.member("scope")), deltas: try object.member("d").asArray().map { try Delta(json: $0) },
      resultSeq: try object["resultSeq"]?.asInteger(), covered: try object["covered"]?.asBool() ?? false)
  }

  public var json: JSON {
    var object: JSON.Object = ["scope": scope.json, "d": .array(deltas.map(\.json))]
    object["resultSeq"] = resultSeq.map { JSON($0) }
    object["covered"] = covered ? true : nil
    return .object(object)
  }

  // Projections a governor's remap brought into one scope join: their deltas in order, covered only if each was, at the
  // greatest seq; the origin's first, then the rest by byte order, the origin's present even when empty.
  public static func merged(_ projections: [Projection], origin: ScopeRef) -> [Projection] {
    var byScope: [ScopeRef: Projection] = [:]
    for projection in projections {
      guard var joined = byScope[projection.scope] else {
        byScope[projection.scope] = projection
        continue
      }
      joined.deltas += projection.deltas
      joined.covered = joined.covered && projection.covered
      if let seq = projection.resultSeq { joined.resultSeq = max(joined.resultSeq ?? 0, seq) }
      byScope[projection.scope] = joined
    }
    return EffectReceipt.ordered(origin: origin, byScope.keys).map { byScope[$0] ?? Projection(scope: $0) }
  }

  public static func == (lhs: Projection, rhs: Projection) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

// §2.5 one intent in the outbox; `n` lives in the intent, set iff sent or acked. A legacy command's prediction folds into
// its scope (`predict`); an opted command's (`scopedEffects`, E-7) keeps one projection a scope (`predictions`), and from
// its acknowledgement the receipt's accepted versions (`acceptedEffects`), until the entry resolves.
public struct OutboxEntry: Sendable, Hashable {
  public var localId: String
  public var gestureId: String
  public var lineage: String
  public var scope: ScopeRef
  public var state: EntryState
  public var commitOrder: Int64
  public var releaseAt: Int64
  public var stamp: Stamp
  public var intent: Intent
  public var predict: [Delta]
  public var predictions: [Projection]?
  public var acceptedEffects: [EffectReceipt]?
  public var baseTexts: [TextRef: String]
  public var digest: String?
  public var resultSeq: Int64?
  public var resultEpoch: String?
  public var orphanOf: String?
  public var writeTargets: [WriteTarget]?
  // K-3: the inverse request whose slot this entry is (§7.3 Undo of an act).
  public var inverseOf: String?

  public init(localId: String, gestureId: String, lineage: String, scope: ScopeRef, state: EntryState, commitOrder: Int64,
              releaseAt: Int64, stamp: Stamp, intent: Intent, predict: [Delta] = [], predictions: [Projection]? = nil,
              baseTexts: [TextRef: String] = [:]) {
    self.localId = localId
    self.gestureId = gestureId
    self.lineage = lineage
    self.scope = scope
    self.state = state
    self.commitOrder = commitOrder
    self.releaseAt = releaseAt
    self.stamp = stamp
    self.intent = intent
    self.predict = predict
    self.predictions = predictions
    self.baseTexts = baseTexts
  }

  public var n: Int64? { intent.n }

  // Held or ready: not yet on the wire, so every part of it is rewritable.
  public var isQueued: Bool { state == .held || state == .ready }

  // Everything the entry holds, scope by scope: its intent's deltas and its predictions, the stored effects dependents,
  // identity recovery and notices read. `active` keeps only the projections no cursor covers yet, the ones views draw
  // (§7.6): an opted entry's ordinary deltas draw while its origin projection is uncovered, at their accepted versions.
  public func effects(active: Bool = false) -> [ScopedDeltas] {
    guard let predictions else { return [ScopedDeltas(scope: scope, deltas: intent.deltas + predict)] }
    let ordinary = active ? acceptedDeltas : intent.deltas
    return predictions.filter { !active || !$0.covered }.map { projection in
      ScopedDeltas(scope: projection.scope, deltas: (projection.scope == scope ? ordinary : []) + projection.deltas)
    }
  }

  // The intent's deltas as views draw them once its receipt is applied: copies, each born, life and field the origin's
  // receipt versions at its accepted stamp, so a guard read after the ACK holds what the server stored. The numbered
  // intent never changes.
  var acceptedDeltas: [Delta] {
    let rows = acceptedEffects?.first { $0.scope == scope }?.rows ?? []
    let slotsByRecord = Dictionary(rows.map { ($0.key, $0.slots) }) { first, _ in first }
    return intent.deltas.map { delta in
      guard let slots = slotsByRecord[delta.key] else { return delta }
      var accepted = delta
      for slot in slots {
        guard case .stamp(let stamp) = slot.version else { continue }
        switch slot.slot {
        case .born: accepted.lattice.born = accepted.lattice.born.map { _ in stamp }
        case .life: accepted.lattice.life = accepted.lattice.life.map { Life($0.state, stamp) }
        case .field(let name): accepted.lattice.fields[name] = accepted.lattice.fields[name].map { Register($0.value, stamp) }
        case .text: continue
        }
      }
      return accepted
    }
  }

  // The entry's effects in `scope`.
  public func deltas(in scope: ScopeRef, active: Bool = false) -> [Delta] {
    effects(active: active).filter { $0.scope == scope }.flatMap(\.deltas)
  }

  // What the command predicts, scope by scope: an opted entry's projections, a legacy one's prediction in its scope.
  public var projected: [ScopedDeltas] {
    predictions.map { $0.map { ScopedDeltas(scope: $0.scope, deltas: $0.deltas) } } ?? [ScopedDeltas(scope: scope, deltas: predict)]
  }

  // The scopes the entry has effects in.
  public var scopes: [ScopeRef] { effects().map(\.scope) }

  // What a notice holds of this entry: its deltas, its command and an opted command's predictions.
  public var content: NoticeContent {
    NoticeContent(deltas: intent.deltas, command: intent.command, predictions: predictions.map { $0.map { ScopedDeltas(scope: $0.scope, deltas: $0.deltas) } })
  }

  public init(json: JSON) throws {
    let object = try json.asObject()
    guard let state = EntryState(rawValue: try object.member("state").asString()) else { throw JSONError.shape("not an entry state") }
    self.init(
      localId: try object.member("localId").asString(), gestureId: try object.member("gestureId").asString(),
      lineage: try object.member("lineage").asString(), scope: try ScopeRef(json: object.member("scope")), state: state,
      commitOrder: try object.member("commitOrder").asInteger(), releaseAt: try object.member("releaseAt").asInteger(),
      stamp: try Stamp(json: object.member("stamp")), intent: try Intent(json: object.member("intent")),
      predict: try object["predict"]?.asArray().map { try Delta(json: $0) } ?? [],
      predictions: try object["predictions"]?.asArray().map { try Projection(json: $0) },
      baseTexts: Dictionary(uniqueKeysWithValues: try (object["baseTexts"]?.asObject().members ?? []).map {
        (try TextRef(text: $0.key), try $0.value.asString())
      }))
    acceptedEffects = try object["acceptedEffects"]?.asArray().map { try EffectReceipt(json: $0) }
    digest = try object["digest"]?.asString()
    resultSeq = try object["resultSeq"].map { try $0.asInteger() }
    resultEpoch = try object["resultEpoch"]?.asString()
    orphanOf = try object["orphanOf"]?.asString()
    writeTargets = try object["writeTargets"]?.asArray().map { try WriteTarget(json: $0) }
    inverseOf = try object["inverseOf"]?.asString()
  }

  public var json: JSON {
    var object: JSON.Object = [
      "localId": .string(localId), "gestureId": .string(gestureId), "lineage": .string(lineage), "scope": scope.json,
      "state": .string(state.rawValue), "commitOrder": JSON(commitOrder), "releaseAt": JSON(releaseAt), "stamp": stamp.json,
      "intent": intent.json,
    ]
    object["predict"] = predict.isEmpty ? nil : .array(predict.map(\.json))
    object["predictions"] = predictions.map { .array($0.map(\.json)) }
    object["acceptedEffects"] = acceptedEffects.map { .array($0.map(\.json)) }
    object["baseTexts"] = baseTexts.isEmpty ? nil : .object(JSON.Object(uniqueKeysWithValues: baseTexts.map { ($0.key.text, .string($0.value)) }))
    object["n"] = n.map { JSON($0) }
    object["digest"] = digest.map { .string($0) }
    object["resultSeq"] = resultSeq.map { JSON($0) }
    object["resultEpoch"] = resultEpoch.map { .string($0) }
    object["orphanOf"] = orphanOf.map { .string($0) }
    object["writeTargets"] = writeTargets.map { .array($0.map(\.json)) }
    object["inverseOf"] = inverseOf.map(JSON.string)
    return .object(object)
  }

  public static func == (lhs: OutboxEntry, rhs: OutboxEntry) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

// An entry as a load holds it: the entry, and its deltas by the record they touch, scope by scope, each record's in the
// entry's order: all its effects (`every`), and those views draw (`active`, §7.6). Built once from the entry, so a read of
// one record looks its deltas up and never walks the others an entry of many records holds.
public struct IndexedEntry: Sendable {
  public let entry: OutboxEntry
  let every: [ScopeRef: [RecordKey: [Delta]]]
  let active: [ScopeRef: [RecordKey: [Delta]]]

  public init(_ entry: OutboxEntry) {
    let byRecord = { (effects: [ScopedDeltas]) -> [ScopeRef: [RecordKey: [Delta]]] in
      var records: [ScopeRef: [RecordKey: [Delta]]] = [:]
      for effect in effects {
        for delta in effect.deltas { records[effect.scope, default: [:]][delta.key, default: []].append(delta) }
      }
      return records
    }
    self.entry = entry
    every = byRecord(entry.effects())
    active = entry.predictions == nil ? every : byRecord(entry.effects(active: true))
  }

  // Whether any effect touches a record `coverage` reads in `scope`.
  func touches(_ coverage: Rows.Coverage, in scope: ScopeRef) -> Bool {
    guard let records = every[scope] else { return false }
    switch coverage {
    case .all: return true
    case .some(let keys, let types, _):
      if !types.isEmpty && records.keys.contains(where: { types.contains($0.type) }) { return true }
      return keys.count < records.count ? keys.contains { records[$0] != nil } : records.keys.contains { keys.contains($0) }
    }
  }

  // The deltas views draw in `scope` of the records `coverage` reads, each record's in the entry's order.
  func activeDeltas(in scope: ScopeRef, of coverage: Rows.Coverage) -> [Delta] {
    guard let records = active[scope] else { return [] }
    switch coverage {
    case .all: return records.values.flatMap { $0 }
    case .some(let keys, let types, _):
      if types.isEmpty && keys.count < records.count { return keys.flatMap { records[$0] ?? [] } }
      return records.flatMap { key, deltas in keys.contains(key) || types.contains(key.type) ? deltas : [] }
    }
  }
}

// Where a delta stands in an entry: its intent's deltas, a legacy command's prediction, or an opted command's projection
// (the projection's index, then the delta's).
public enum DeltaPlace: Sendable, Hashable, Comparable {
  case intent(Int)
  case predict(Int)
  case projection(Int, Int)
}

// A queued entry as an ACK restamps it (§7.7): its head, and of its deltas and guards only those at the records the
// receipt names, each by its place in the entry, so a restamp rewrites those where they stand and never reads or writes
// the rest. A push answer's load reads a queued entry only its receipt names so from the store; a load that holds an
// entry whole cuts one from it.
public struct EntryExcerpt: Sendable, Hashable {
  public let localId: String
  public let commitOrder: Int64
  public let scope: ScopeRef
  public let stamp: Stamp
  // Each projection's scope, by its index: the scope its deltas write.
  public let projectionScopes: [ScopeRef]
  public internal(set) var deltas: [DeltaPlace: Delta]
  // Its guards at those records, by their index in the intent.
  public internal(set) var guards: [Int: Guard]

  public init(localId: String, commitOrder: Int64, scope: ScopeRef, stamp: Stamp, projectionScopes: [ScopeRef],
              deltas: [DeltaPlace: Delta], guards: [Int: Guard]) {
    self.localId = localId
    self.commitOrder = commitOrder
    self.scope = scope
    self.stamp = stamp
    self.projectionScopes = projectionScopes
    self.deltas = deltas
    self.guards = guards
  }

  public init(of entry: OutboxEntry, at records: Set<RecordAddress>) {
    var deltas: [DeltaPlace: Delta] = [:]
    let take = { (place: DeltaPlace, scope: ScopeRef, delta: Delta) in
      if records.contains(RecordAddress(scope: scope, key: delta.key)) { deltas[place] = delta }
    }
    for (index, delta) in entry.intent.deltas.enumerated() { take(.intent(index), entry.scope, delta) }
    for (index, delta) in entry.predict.enumerated() { take(.predict(index), entry.scope, delta) }
    for (p, projection) in (entry.predictions ?? []).enumerated() {
      for (index, delta) in projection.deltas.enumerated() { take(.projection(p, index), projection.scope, delta) }
    }
    let guards = entry.intent.guards.enumerated().filter { records.contains(RecordAddress(scope: entry.scope, key: $0.element.key)) }
    self.init(localId: entry.localId, commitOrder: entry.commitOrder, scope: entry.scope, stamp: entry.stamp,
              projectionScopes: (entry.predictions ?? []).map(\.scope), deltas: deltas,
              guards: Dictionary(uniqueKeysWithValues: guards.map { ($0.offset, $0.element) }))
  }

  // The scope a delta at `place` writes.
  public func scope(of place: DeltaPlace) -> ScopeRef {
    if case .projection(let p, _) = place { return projectionScopes[p] }
    return scope
  }

  // Whether it holds a delta or a guard at any of `records`.
  public func names(_ records: Set<RecordAddress>) -> Bool {
    deltas.contains { records.contains(RecordAddress(scope: scope(of: $0.key), key: $0.value.key)) }
      || guards.values.contains { records.contains(RecordAddress(scope: scope, key: $0.key)) }
  }

  // `entry` with this excerpt's deltas and guards in their places.
  public func patched(_ entry: OutboxEntry) -> OutboxEntry {
    var entry = entry
    for (place, delta) in deltas { entry.replace(at: place, with: delta) }
    for (index, guarded) in guards { entry.replace(guardAt: index, with: guarded) }
    return entry
  }
}

// MARK: - Scopes: cursors, staging, spent ids, known scopes

public struct CursorRecord: Sendable, Hashable {
  public var cursor: String?
  public var digest: ScopeDigest
  public var booted: Bool
  public var behind: Bool
  public var mismatchReset: Bool
  public var digestStop: String?

  // `cursor` nil boots at the next pull; `digest` is the §6.12 sum of the scope's confirmed rows; `behind` is §2.5's.
  public init(cursor: String? = nil, digest: ScopeDigest = .zero, booted: Bool = false, behind: Bool = false,
              mismatchReset: Bool = false, digestStop: String? = nil) {
    self.cursor = cursor
    self.digest = digest
    self.booted = booted
    self.behind = behind
    self.mismatchReset = mismatchReset
    self.digestStop = digestStop
  }

  public init(json: JSON) throws {
    let cursor = try json.member("cursor")
    self.init(
      cursor: cursor.isNull ? nil : try cursor.asString(), digest: try ScopeDigest(hex: json.member("digest").asString()),
      booted: try json.member("booted").asBool(), behind: try json["behind"]?.asBool() ?? false,
      mismatchReset: try json["mismatchReset"]?.asBool() ?? false, digestStop: try json["digestStop"]?.asString())
  }

  // §7.5 the last seq the stored cursor has received whole; nil while booting or without a cursor.
  public var cleanSeq: Int64? { cursor.flatMap(Cursor.init(decoding:))?.cleanSeq }

  public var json: JSON {
    var object: JSON.Object = ["cursor": cursor.map { .string($0) } ?? .null, "digest": .string(digest.hex), "booted": .bool(booted)]
    object["behind"] = behind ? true : nil
    object["mismatchReset"] = mismatchReset ? true : nil
    object["digestStop"] = digestStop.map { .string($0) }
    return .object(object)
  }

  public static func == (lhs: CursorRecord, rhs: CursorRecord) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }
}

// A boot filling rows beside the confirmed ones, with its own digest, until the swap (§7.5).
public struct Staging: Sendable, Hashable {
  public var digest: ScopeDigest
  public var rows: Rows

  public init(digest: ScopeDigest = .zero, rows: Rows = Rows()) {
    self.digest = digest
    self.rows = rows
  }
}

// §2.5 a spent id of a derived type, with the born and the seq of the dead row it came from (§7.5). A spent id stored
// without a seq keeps none, and gives a preimage read over it none (§7.3).
public struct SpentID: Sendable, Hashable {
  public let key: RecordKey
  public let born: Stamp
  public let seq: Int64?

  public init(key: RecordKey, born: Stamp, seq: Int64?) {
    self.key = key
    self.born = born
    self.seq = seq
  }

  public init(json: JSON) throws {
    self.init(key: RecordKey(try json.member("t").asString(), try RecordID(json: json.member("id"))), born: try Stamp(json: json.member("born")),
              seq: try json["seq"].map { (seq: JSON) throws -> Int64 in try seq.asInteger() })
  }

  public var json: JSON {
    var object: JSON.Object = ["t": .string(key.type), "id": key.id.json, "born": born.json]
    if let seq { object["seq"] = JSON(seq) }
    return .object(object)
  }
}

// A tree or overlay scope the replica learned is gone or not found (§7.5), which §7.1 step 2 refuses.
public enum KnownKind: String, Sendable, Hashable {
  case gone
  case notFound = "not-found"
}

// One scope's rows as an Action loaded them: every row, or the rows of some keys and some whole types. Reading a row
// the load did not cover is a loader bug, which its replica's `UnloadedReads` records; rows of no replica trap. Rows are
// equal by what they hold and cover.
public struct Rows: Sendable, Hashable {
  public enum Coverage: Sendable, Hashable {
    case all
    case some(keys: Set<RecordKey>, types: Set<String>, empty: Bool)

    func covers(_ key: RecordKey) -> Bool {
      switch self {
      case .all: true
      case .some(let keys, let types, _): keys.contains(key) || types.contains(key.type)
      }
    }
  }

  public private(set) var loaded: [RecordKey: Row]
  // What may be read: what the load read, and every row written since.
  public private(set) var coverage: Coverage
  // What the load read, whose touching entries loaded with it (`EntrySelection`); a write never widens it.
  public let read: Coverage
  var unloadedReads = UnloadedReads.outsideATransaction

  // Every row of the scope.
  public init(_ rows: [Row] = []) {
    loaded = Dictionary(uniqueKeysWithValues: rows.map { ($0.key, $0) })
    coverage = .all
    read = .all
  }

  // The rows of `keys` and of `types`; `empty` says whether the scope holds no row at all.
  public init(loaded rows: [Row], keys: Set<RecordKey>, types: Set<String>, empty: Bool) {
    loaded = Dictionary(uniqueKeysWithValues: rows.map { ($0.key, $0) })
    coverage = .some(keys: keys, types: types, empty: empty)
    read = coverage
  }

  public func covers(_ key: RecordKey) -> Bool {
    coverage.covers(key)
  }

  // Whether the load read `key`'s row, so the entries touching it loaded too; a row only written since was not read.
  public func wasRead(_ key: RecordKey) -> Bool {
    read.covers(key)
  }

  public func covers(type: String) -> Bool {
    switch coverage {
    case .all: true
    case .some(_, let types, _): types.contains(type)
    }
  }

  public func row(_ key: RecordKey) -> Row? {
    unloadedReads.require(covers(key), .rows, "\(key) was read but not loaded")
    return loaded[key]
  }

  public func rows(ofType type: String) -> [Row] {
    unloadedReads.require(covers(type: type), .rows, "the rows of \(type) were read but not loaded")
    return loaded.values.filter { $0.key.type.utf8.elementsEqual(type.utf8) }.sorted { $0.key < $1.key }
  }

  // Every row of the scope, in record order.
  public var all: [Row] {
    unloadedReads.require(coverage == .all, .rows, "every row was read but not every row was loaded")
    return loaded.values.sorted { $0.key < $1.key }
  }

  // The same rows, their reads recorded by `unloadedReads`.
  func reporting(to unloadedReads: UnloadedReads) -> Rows {
    var rows = self
    rows.unloadedReads = unloadedReads
    return rows
  }

  public static func == (lhs: Rows, rhs: Rows) -> Bool {
    lhs.loaded == rhs.loaded && lhs.coverage == rhs.coverage && lhs.read == rhs.read
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(loaded)
    hasher.combine(coverage)
    hasher.combine(read)
  }

  public var isEmpty: Bool {
    switch coverage {
    case .all: loaded.isEmpty
    case .some(_, _, let empty): empty && loaded.isEmpty
    }
  }

  // A written row is known, present or absent, whatever the load covered.
  mutating func put(_ row: Row) {
    loaded[row.key] = row
    learn(row.key)
  }

  mutating func remove(_ key: RecordKey) {
    loaded[key] = nil
    learn(key)
  }

  mutating func learn(_ key: RecordKey) {
    guard case .some(var keys, let types, let empty) = coverage else { return }
    keys.insert(key)
    coverage = .some(keys: keys, types: types, empty: empty && loaded.isEmpty)
  }
}

// What a planner reads of one scope's rows, so its Action loads exactly that: some records and some whole types, or
// every row. The outbox entries that touch the records it covers load with them (`EntrySelection`). `counts` names the
// types whose visible records the load bounds from the store's indexes (`LoadedReplica.visibleBounds`), reading none.
public struct RowSelection: Sendable, Hashable {
  public var keys: Set<RecordKey>
  public var types: Set<String>
  public var counts: Set<String>
  public var all: Bool

  public init(keys: Set<RecordKey> = [], types: Set<String> = [], counts: Set<String> = [], all: Bool = false) {
    self.keys = keys
    self.types = types
    self.counts = counts
    self.all = all
  }

  // What either selection reads.
  public func union(_ other: RowSelection) -> RowSelection {
    RowSelection(keys: keys.union(other.keys), types: types.union(other.types), counts: counts.union(other.counts), all: all || other.all)
  }
}

// A replica's device rows by product as an Action loaded them: every row, or those a selection names. Reading a row, or a
// set of rows, the load did not cover is a loader bug, which its replica's `UnloadedReads` records, as one of `Rows` is.
public struct DeviceRows: Sendable {
  private var loaded: [String: JSON.Object]
  // What may be read: what the load read, and every row written since.
  private var coverage: DeviceRowSelection
  private var unloadedReads = UnloadedReads.outsideATransaction

  public init(_ rows: [String: JSON.Object] = [:], covering coverage: DeviceRowSelection = .every) {
    loaded = rows
    self.coverage = coverage
  }

  var isWhole: Bool { coverage.all }

  // Whether the load read the row under `key`, or found none there.
  func covers(_ key: DeviceRowKey) -> Bool { coverage.covers(key) }

  public func row(_ key: DeviceRowKey) -> JSON? {
    unloadedReads.require(coverage.covers(key), .deviceRows, "\(key) was read but not loaded")
    return loaded[key.product]?[key.key]
  }

  // Every row of `product`.
  public func rows(of product: String) -> JSON.Object {
    unloadedReads.require(coverage.covers(prefix: .every(of: product)), .deviceRows, "every device row of \(product) was read but not every one was loaded")
    return loaded[product] ?? [:]
  }

  // The rows `selection` names, in their keys' order.
  public func rows(_ selection: DeviceRowSelection) -> [(key: DeviceRowKey, value: JSON)] {
    unloadedReads.require(coverage.covers(selection), .deviceRows, "\(selection) was read but not loaded")
    return loaded.flatMap { product, rows in rows.members.map { (key: DeviceRowKey(product, $0.key), value: $0.value) } }
      .filter { selection.covers($0.key) }.sorted { $0.key < $1.key }
  }

  // Every row, by product.
  public var all: [String: JSON.Object] {
    unloadedReads.require(coverage.all, .deviceRows, "every device row was read but not every one was loaded")
    return loaded
  }

  // The same rows, their reads recorded by `unloadedReads`.
  func reporting(to unloadedReads: UnloadedReads) -> DeviceRows {
    var rows = self
    rows.unloadedReads = unloadedReads
    return rows
  }

  // A written row is known, present or absent, whatever the load covered.
  mutating func put(_ value: JSON, at key: DeviceRowKey) {
    loaded[key.product, default: JSON.Object()][key.key] = value
    coverage.keys.insert(key)
  }

  mutating func remove(_ key: DeviceRowKey) {
    loaded[key.product]?[key.key] = nil
    coverage.keys.insert(key)
  }

  mutating func removeAll(of product: String) {
    loaded[product] = nil
    coverage.prefixes.insert(.every(of: product))
  }
}

// What a planner reads of one replica's outbox, so its Action loads exactly that: every entry, or those its row reads touch and each field names.
public struct EntrySelection: Sendable, Hashable {
  public var all: Bool
  public var heldGestures: Bool
  public var numbered: Set<Int64>
  // The entries the stored cursor of each page a transaction applies covers (§7.5 step 2).
  public var covered: Set<CoveredEntries>
  public var scopes: Set<ScopeRef>
  // The scopes uncovered projections target, which a subscription set read in the transaction joins (§7.9).
  public var projectionTargets: Bool
  // Entries by local id: one a planner names, and those the journal names, loaded with it where a load reads the journal
  // (§7.3 Undo of an act).
  public var localIds: Set<String>
  // The entries whose deltas, predictions or guards name any of these records: those an ACK's accepted versions can move.
  public var records: Set<RecordAddress>
  // What numbering reads (§7.4): every sent and held entry, every orphan awaiting its result, and the first `numbering`
  // ready entries in commit order.
  public var numbering: Int?
  // Every acked entry, found through the state index: what ends where a scope leaves the subscription set (§7.9), and what
  // holds the joined predictions a pull's plan reads (§7.7).
  public var acked: Bool

  public init(all: Bool = false, heldGestures: Bool = false, numbered: Set<Int64> = [], covered: Set<CoveredEntries> = [],
              scopes: Set<ScopeRef> = [], projectionTargets: Bool = false, localIds: Set<String> = [], records: Set<RecordAddress> = [],
              numbering: Int? = nil, acked: Bool = false) {
    self.all = all
    self.heldGestures = heldGestures
    self.numbered = numbered
    self.covered = covered
    self.scopes = scopes
    self.projectionTargets = projectionTargets
    self.localIds = localIds
    self.records = records
    self.numbering = numbering
    self.acked = acked
  }

  public static let every = EntrySelection(all: true)

  // What either selection reads.
  public func union(_ other: EntrySelection) -> EntrySelection {
    EntrySelection(
      all: all || other.all, heldGestures: heldGestures || other.heldGestures, numbered: numbered.union(other.numbered),
      covered: covered.union(other.covered), scopes: scopes.union(other.scopes), projectionTargets: projectionTargets || other.projectionTargets,
      localIds: localIds.union(other.localIds), records: records.union(other.records), numbering: [numbering, other.numbering].compactMap { $0 }.max(),
      acked: acked || other.acked)
  }
}

// What a planner reads of one replica's journal (§7.3 Undo of an act): none of it, as a reader's load, whose cost does not
// follow what the journal holds; every act, request and cancellation, with the entries it names; its requests, and the
// rest only where one is unsettled, which is all a commit settles; or what a push answer reads: the acts of the entries it
// answers (`EntrySelection.numbered`), and of every other act only its preimages of `records`. A journal holding any
// request or cancellation is read whole for an answer, since settling one may collect any act.
public enum JournalSelection: Sendable, Hashable {
  case unread
  case whole
  case whereUnsettled
  case answering(Set<RecordAddress>)
}

// A planner found its load short of what its decision reads (a numbering that walked past the ready entries it loaded, a
// refusal folding dependents a partial load left unread, a write map that moved an id any device row may name, or a
// product's result hook that asked for a device row): the Action loads every entry, and what else that decision may read,
// and plans again.
public struct LoadShort: Error, Hashable {
  public init() {}
}

// The parts of a replica an Action loads in part, by a static name.
public enum LoadedPart: String, Sendable, Hashable {
  case rows, spentIds, entries, notices, deviceRows, journal
}

// What planners read that their load left out, which is a loader bug. While its store transaction is open it records
// the first such part, lets the planner read on over what was loaded, and the transaction fails whatever it planned
// (`StoreError.unloaded`), so it rolls back and the store stays as it was. Closed, as outside any transaction, nothing
// can roll a read back, and it traps. A recorder changes only on the thread that runs its transaction, which closes it
// before anything it loaded leaves; it is only read after that. A replica a read returns carries its closed recorder, so
// reading what it did not load traps wherever it goes, a later transaction included.
//
// Once a short read is recorded, the guarantee is that the transaction fails `unloaded` and the process lives: the
// working copy's own invariants (`invariant`), which an answer from what was loaded can break, no longer trap, and the
// step that met one does nothing or throws. With nothing recorded they trap as preconditions.
public final class UnloadedReads: @unchecked Sendable {
  public static let outsideATransaction = UnloadedReads(open: false)

  var open: Bool
  // The first part read but not loaded; nil while every read was loaded.
  public private(set) var part: LoadedPart?

  public convenience init() {
    self.init(open: true)
  }

  init(open: Bool) {
    self.open = open
  }

  // Its transaction ended: a read of what was not loaded traps from now on.
  public func close() {
    open = false
  }

  // A read of `part` that `loaded` says the load covered; one it did not is noted.
  func require(_ loaded: Bool, _ part: LoadedPart, _ message: @autoclosure () -> String) {
    if !loaded { note(part, message()) }
  }

  // A read of `part` the load left out: recorded, or a trap with `message`.
  func note(_ part: LoadedPart, _ message: @autoclosure () -> String) {
    precondition(open, message())
    self.part = self.part ?? part
  }

  // Whether an invariant of the working copy `holds`; one that does not traps with `message` unless a short read is
  // recorded, which may have broken it, and then answers false for the caller to step over.
  @discardableResult
  func invariant(_ holds: Bool, _ message: @autoclosure () -> String) -> Bool {
    if holds { return true }
    precondition(part != nil, message())
    return false
  }
}

// §7.5 step 2 the acked entries with an uncovered effect in `scope` that a cursor live at `cleanSeq` covers in `epoch`,
// the first `limit` of them.
public struct CoveredEntries: Sendable, Hashable {
  public let scope: ScopeRef
  public let epoch: String
  public let cleanSeq: Int64
  public let limit: Int

  public init(scope: ScopeRef, epoch: String, cleanSeq: Int64, limit: Int) {
    self.scope = scope
    self.epoch = epoch
    self.cleanSeq = cleanSeq
    self.limit = limit
  }
}

// MARK: - Events

// What a planner reports beside its writes: intents that ended, telemetry, and §7.12's change of the active replica.
public enum EngineEvent: Sendable, Hashable {
  // `orphanOf`: the refused entry whose notice holds this entry's content.
  case ended(localId: String, outcome: Outcome, event: IntentEvent, orphanOf: String?)
  // `kind`: product, tree or overlay; no row content.
  case digestMismatch(kind: String, seq: Int64)
  case pushMalformed
  // An orphan was refused while the replica held its origin's notice in no form (§7.7 step 3): no notice an orphan names is
  // ever deleted, so a bug or lost storage. No content.
  case orphanOriginGone
  // `activeReplica()` answers `replica` where it answered `previous`; not durable.
  case activeReplicaChanged(previous: String, replica: String)
  // An inverse request the device sent settled, with its operation counts and why any were skipped; the engine reports it
  // as a product event, which the shared contract does not describe.
  case inverseSettled(applied: Int, skipped: Int, reason: InverseSkipReason)
  // Sign-in's Add made the acts it adopted give up targets the adopting replica holds writes of (§7.10), with how many;
  // the engine reports it as a product event, which the shared contract does not describe.
  case adoptionGaveUp(targets: Int)
  // A hello named the store's registry after one stopped the store (§2.4 One registry a product), which sends again; not
  // durable.
  case registryCleared

  public var json: JSON {
    switch self {
    case .ended(let localId, let outcome, let event, let orphanOf):
      var object: JSON.Object = ["localId": .string(localId), "outcome": .string(outcome.rawValue), "event": .string(event.rawValue)]
      object["orphanOf"] = orphanOf.map { .string($0) }
      return .object(object)
    case .digestMismatch(let kind, let seq): return ["event": "sync-digest-mismatch", "kind": .string(kind), "seq": JSON(seq)]
    case .pushMalformed: return ["event": "sync-push-malformed"]
    case .orphanOriginGone: return ["event": "sync-orphan-origin-gone"]
    case .activeReplicaChanged(let previous, let replica):
      return ["event": "activeReplicaChanged", "previous": .string(previous), "replica": .string(replica)]
    case .inverseSettled(let applied, let skipped, let reason):
      return ["event": "sync-inverse", "outcome": "settled", "applied": JSON(applied), "skipped": JSON(skipped), "reason": .string(reason.rawValue)]
    case .adoptionGaveUp(let targets): return ["event": "sync-inverse", "outcome": "adopted", "givenUp": JSON(targets)]
    case .registryCleared: return ["event": "registryCleared"]
    }
  }

  // Whether the shared corpus describes it: every event but the engine's own product reports.
  public var isContract: Bool {
    switch self {
    case .inverseSettled, .adoptionGaveUp, .registryCleared: false
    case .ended, .digestMismatch, .pushMalformed, .orphanOriginGone, .activeReplicaChanged: true
    }
  }

  public var isEnded: Bool {
    if case .ended = self { return true }
    return false
  }

  public var isTelemetry: Bool {
    switch self {
    case .digestMismatch, .pushMalformed, .orphanOriginGone, .inverseSettled, .adoptionGaveUp: true
    case .ended, .activeReplicaChanged, .registryCleared: false
    }
  }
}

// MARK: - Notices as stored

extension NoticeContent {
  public init(json: JSON) throws {
    self.init(
      scope: try json["scope"].map { try ScopeRef(json: $0) },
      deltas: try json["d"]?.asArray().map { try Delta(json: $0) } ?? [],
      command: try json["cmd"].map { try Command(json: $0) },
      predictions: try json["predictions"]?.asArray().map { try ScopedDeltas(json: $0) },
      dependents: try json["dependents"]?.asArray().map { try NoticeContent(json: $0) } ?? [])
  }

  public var json: JSON {
    var object = JSON.Object()
    object["scope"] = scope?.json
    object["d"] = deltas.isEmpty ? nil : .array(deltas.map(\.json))
    object["cmd"] = command?.json
    object["predictions"] = predictions.map { .array($0.map(\.json)) }
    object["dependents"] = dependents.isEmpty ? nil : .array(dependents.map(\.json))
    return .object(object)
  }

  public var isEmpty: Bool { deltas.isEmpty && command == nil }
}

extension Notice {
  // The stored form names no product; the registry gives it from the scope. `dismissed` appears only when true.
  public init(json: JSON, registry: Registry) throws {
    let scope = try ScopeRef(json: json.member("scope"))
    guard let product = registry.product(of: scope) else { throw JSONError.shape("\(scope) belongs to no product") }
    self.init(
      id: try json.member("id").asString(), product: product, scope: scope, code: RefusalCode(try json.member("code").asString()),
      detail: json["detail"], content: try NoticeContent(json: json.member("content")), at: try json.member("at").asInteger(),
      isDismissed: try json["dismissed"]?.asBool() ?? false)
  }

  public var storedJSON: JSON {
    var object: JSON.Object = ["id": .string(id), "scope": scope.json, "code": code.json, "content": content.json, "at": JSON(at)]
    object["detail"] = detail
    object["dismissed"] = isDismissed ? true : nil
    return .object(object)
  }

  // The gesture of the entry a notice holds: its id is `notice:<gestureId>/<k>`.
  public static func gestureId(ofNotice id: String) -> String? {
    let bytes = id.utf8
    guard bytes.starts(with: "notice:".utf8), let slash = bytes.lastIndex(of: UInt8(ascii: "/")) else { return nil }
    return String(decoding: bytes[bytes.index(bytes.startIndex, offsetBy: "notice:".utf8.count)..<slash], as: UTF8.self)
  }

  // D-17: the same notice, hidden from its product's list.
  public var dismissed: Notice {
    Notice(id: id, product: product, scope: scope, code: code, detail: detail, content: content, at: at, isDismissed: true)
  }
}

// engine.md §7.6: a stored notice this build cannot decode. Stored notices come from older builds and other devices, so one of
// another shape hides only itself: every read passes over it and counts it, and nothing rewrites or deletes it. `stored` is its
// stored form, where that is JSON at all.
public struct UnreadNotice: Sendable, Hashable {
  public let id: String?
  public let stored: JSON?

  public init(id: String?, stored: JSON?) {
    self.id = id
    self.stored = stored
  }
}

// A replica's stored notice as a load found it, kept in the order notices were written: one that decodes, or one that
// does not, as stored.
public enum StoredNotice: Sendable, Hashable {
  case read(Notice)
  case unread(UnreadNotice)

  public var read: Notice? { if case .read(let notice) = self { notice } else { nil } }
  public var unread: UnreadNotice? { if case .unread(let notice) = self { notice } else { nil } }

  public var id: String {
    switch self {
    case .read(let notice): notice.id
    case .unread(let notice): notice.id ?? ""
    }
  }

  // D-17: hidden by the person, as its stored form says where it does not decode.
  public var isDismissed: Bool {
    switch self {
    case .read(let notice): notice.isDismissed
    case .unread(let notice): notice.stored?["dismissed"] == true
    }
  }
}

// MARK: - What planners are given

// A planner's bounds.
public struct Limits: Sendable, Hashable {
  public let holdMs: Int64
  public let pushMaxIntents: Int
  public let pushMaxBytes: Int
  // The canonical bytes of an opted command's grouped predictions (§9.7); a test may only shrink it.
  public let effectMaxBytes: Int

  public init(holdMs: Int64 = Constants.holdMs, pushMaxIntents: Int = Constants.pushMaxIntents,
              pushMaxBytes: Int = Constants.pushMaxBytes, effectMaxBytes: Int = Constants.effectMaxBytes) {
    precondition((1...Constants.effectMaxBytes).contains(effectMaxBytes), "EFFECT_MAX_BYTES only shrinks")
    self.holdMs = holdMs
    self.pushMaxIntents = pushMaxIntents
    self.pushMaxBytes = pushMaxBytes
    self.effectMaxBytes = effectMaxBytes
  }
}

// The engine instance a planner acts for: its actor (D-2), the device's wall clock now, and the app version.
public struct Instance: Sendable, Hashable {
  public var actor: Stamp.Actor
  public var deviceNow: Int64
  public var appVersion: String

  public init(actor: Stamp.Actor, deviceNow: Int64, appVersion: String) {
    self.actor = actor
    self.deviceNow = deviceNow
    self.appVersion = appVersion
  }
}

public protocol RandomSource: Sendable {
  // 64 uniformly random bits; the engine's only randomness.
  func next() -> UInt64
}

// A source as the standard library's generator, for uniform draws in a range.
package struct Draws: RandomNumberGenerator {
  let source: any RandomSource

  package init(source: any RandomSource) {
    self.source = source
  }

  package mutating func next() -> UInt64 { source.next() }
}

// Every new identity a planner mints: CSPRNG draws for ids (D-8), gesture and replica ids, actors and fork guards.
public protocol IdentitySource: AnyObject {
  // A uniform integer below `bound`.
  func draw(below bound: Int) throws -> Int
  func gestureID() throws -> String
  func replicaID() throws -> String
  func actor() throws -> Stamp.Actor
  func forkGuard() throws -> String
}
