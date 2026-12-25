import DomainKit
import SyncAPI
import SyncCore
import SyncTesting

// §15 running a vector: the records it lists as the engine's readers answer them, its value cases, and a product's
// corpus over the product's rule book.

// §15.3 a product's corpus under `packages/api-contract/<product>/`: each LOCAL rule's cases (`domain/values.json`), each
// action's, act's and draft save's decisions (`domain/<feature>-actions.json`) and each derived read's results
// (`rules/<read>.json`), run over the book that declares them.
public struct ProductCorpus {
  let book: RuleBook
  // The type of the records a scene's `saves` wrote, each keyed by its day; none of a product whose scenes list none.
  let savedType: String?

  public init(_ book: RuleBook, savesOf savedType: String? = nil) {
    self.book = book
    self.savedType = savedType
  }

  // `values.json`. A spec case is a value vector (§15.2) whose spec is one of the book's; an entity case, `{entity, id,
  // fields, now, offsetSeconds}`, validates every field of the entity it states → `{fields}` or `{violation}`.
  public func value(_ vector: Vector) throws -> JSON {
    let input = vector.input
    if let spec = input["spec"] {
      guard book.rules.contains(where: { $0.spec == spec }) else { throw ContractError("\(vector) runs a spec the book does not hold") }
      return try ValueVectors.run(input)
    }
    let name = try input.member("entity").asString()
    guard let entity = book.entity(name) as? any Writable.Type else {
      throw ContractError("\(vector) names \(name), no writable entity of the book")
    }
    return try validated(entity, input)
  }

  func validated<E: Writable>(_ type: E.Type, _ input: JSON) throws -> JSON {
    let (entity, moment) = (try E(form: input), try Moment(form: input))
    do throws(Violation) {
      return ["fields": .object(fields: try Valid(entity, at: moment).value.fields)]
    } catch {
      return ["violation": error.form]
    }
  }

  // `<feature>-actions.json`, `{action, input, records: {drawn, stored}, ids, now, offsetSeconds}` → `{decision}`: the
  // decision the decider makes over the records at the moment, minting the listed ids in order, a violation its decide
  // throws folded into its refusal (§9.1). `stored` defaults to `drawn`.
  public func decision<D: Decider>(of decider: D, _ vector: Vector, result: (D.Result) -> JSON, refusal: (D.Refusal) -> JSON)
    throws -> JSON
  {
    let (context, moment) = try scene(of: vector, in: decider.scope)
    let loaded = try decider.load(Reader(context, scope: decider.scope, moment: moment, registry: book.registry))
    let decision = decider.decision(loaded, ids: IDSource(context: context))
    return ["decision": try decision.form(in: decider.scope, registry: book.registry, result: result, refusal: refusal)]
  }

  // An act's case (§9.5), a scene of several scopes, `{scopes: {<scope>: {drawn, stored?, confirmed?, spent?}}, device?,
  // ids?, now, offsetSeconds}` → `{decision}`: the act's load through a reader of each scope's records, one decision
  // minting the listed ids in order across scopes, a violation its decide throws folded into its refusal, and each
  // segment's gesture in its scope, with its Undo recipes where its plan opts in.
  public func act<A: ActAction>(_ action: A, _ vector: Vector, result: (A.Result) -> JSON, refusal: (A.Refusal) -> JSON) throws -> JSON {
    let moment = try Moment(form: vector.input)
    let scene = try VectorScene(vector.input, now: moment.now.ms, registry: book.registry)
    let read = ActReader(scene, registry: book.registry, moment: moment)
    let loaded: A.Loaded = try action.load(read)
    read.end()
    let decision: ActDecision<A.Result, A.Refusal>
    do throws(Violation) {
      decision = try action.decide(loaded, ids: ActIDSource(context: scene))
    } catch {
      decision = .refuse(A.Refusal(error))
    }
    return ["decision": try decision.form(registry: book.registry, result: result, refusal: refusal)]
  }

  // An editor opens the drawn entity or starts a new draft, edits its current value, then decides its save (§10.2).
  public func save<E: Draftable & ProductEntity, R: ProductRefusal>(_ type: SaveDraft<E, R>.Type, _ vector: Vector, opening blank: E,
                                                   edit: (inout E) -> Void, result: (Saved) -> JSON, refusal: (R) -> JSON) throws -> JSON {
    try save(type, vector, opening: blank, in: E.scope, edit: edit, result: result, refusal: refusal)
  }

  public func save<E: Draftable, R: ProductRefusal>(_ type: SaveDraft<E, R>.Type, _ vector: Vector, opening blank: E,
                                                   in scope: ScopeRef, edit: (inout E) -> Void, result: (Saved) -> JSON,
                                                   refusal: (R) -> JSON) throws -> JSON {
    let (context, moment) = try scene(of: vector, in: scope)
    let read = Reader(context, scope: scope, moment: moment, registry: book.registry)
    var draft = try read.repository(E.self).find(blank.id, in: .drawn).map { Draft(opening: $0, in: scope) } ?? Draft(new: blank, in: scope)
    edit(&draft.current)
    return try decision(of: SaveDraft<E, R>(draft), vector, result: result, refusal: refusal)
  }

  // `rules/<read>.json`, `{read, input?, records: {drawn, stored?}, firstPullComplete?, now, offsetSeconds}` → `{result}`:
  // a derived read (§7.4) over a reader of the records in `scope` at the moment, the first pull complete unless the
  // vector says otherwise.
  public func read(_ vector: Vector, in scope: ScopeRef, _ body: (Reader) throws -> JSON) throws -> JSON {
    ["result": try reading(vector, in: scope, body)]
  }

  // What a product reads of a vector's scene.
  public func reading<T>(_ vector: Vector, in scope: ScopeRef, _ body: (Reader) throws -> T) throws -> T {
    let (context, moment) = try scene(of: vector, in: scope)
    return try body(Reader(context, scope: scope, moment: moment, registry: book.registry))
  }

  // A vector's records as the engine's readers of `scope` answer them, at its moment, minting its `ids` in order: its
  // `records`, or the scope's in a scene of several scopes, so every form reads a scene as `act` does. A scene signed out may
  // list its `saves`, `{gestureId, day}` each, oldest first: the queued gestures that wrote a day's record.
  func scene(of vector: Vector, in scope: ScopeRef) throws -> (VectorReader, Moment) {
    let input = vector.input
    var records = try VectorRecords(input, in: scope, registry: book.registry)
    for save in try input["saves"]?.asArray() ?? [] {
      guard let savedType else { throw ContractError("\(vector) lists saves of a product that names no type for them") }
      let key = RecordKey(savedType, RecordID(try save.member("day").asString()))
      records.unsentWrites[key, default: []].append(try save.member("gestureId").asString())
    }

    let (moment, ids) = (try Moment(form: input), try (input["ids"]?.asArray() ?? []).map { try RecordID(json: $0) })
    let firstPullComplete = try input["firstPullComplete"]?.asBool() ?? true
    let reader = VectorReader(records: records, now: moment.now.ms, ids: ids, firstPullComplete: firstPullComplete,
                              isAnonymous: try input["anonymous"]?.asBool() ?? false, checkpoint: try ScopeCheckpoint(form: input["checkpoint"]),
                              scope: (scope, book.registry))
    return (reader, moment)
  }
}

extension Moment {
  // `{now?, offsetSeconds?}`: the instant in a fixed zone, 2027-01-15T08:00:00Z in UTC where a case gives neither.
  init(form: JSON) throws {
    let offset = Int(try form["offsetSeconds"]?.asInteger() ?? 0)
    self.init(now: Instant(ms: try form["now"]?.asInteger() ?? 1_800_000_000_000), zone: FixedZone(offsetSeconds: offset))
  }
}

extension ScopeCheckpoint {
  // A scene's `checkpoint`, `{epoch, cleanSeq}`: how far the scope's log stands clean, each part null where the case gives none.
  package init(form: JSON?) throws {
    let epoch = try form?["epoch"].flatMap { $0.isNull ? nil : try $0.asString() }
    let cleanSeq = try form?["cleanSeq"].flatMap { $0.isNull ? nil : try $0.asInteger() }
    self.init(epoch: epoch, cleanSeq: cleanSeq)
  }
}

// MARK: - Records

// The records a vector lists per view (§15.1), each an engine row as the engine's readers hand it to a product, the
// server's copy of them as the device pulled it (`confirmed`, by default `stored`), the device keys it lists, each key's
// value, and the scope's spent ids it lists, `{t, id, born, seq?}`, each id's born and the `seq` it keeps. A view's record
// is as the engine's readers hand it over: it carries its confirmed row's `seq`, none where the server's copy holds no row
// of it, and it is pending where it is not that row, as a record a queued entry still changes is.
package struct VectorRecords: Sendable {
  package var drawn: [Record]
  package var stored: [Record]
  package var confirmed: [Record]
  package var device: JSON.Object
  package var spent: [RecordKey: (born: Stamp, seq: Int64?)]
  // The queued gestures that wrote each record signed out, oldest first.
  package var unsentWrites: [RecordKey: [String]] = [:]

  package init(drawn: JSON?, stored: JSON?, confirmed: JSON? = nil, device: JSON? = nil, spent: JSON? = nil, registry: Registry) throws {
    let stored = try VectorRecords.records(stored, registry: registry)
    let taken = try confirmed.map { try VectorRecords.records($0, registry: registry) } ?? stored
    let rows = Dictionary(taken.map { (RecordKey($0.type, $0.id), $0) }) { (first: Record, _: Record) -> Record in first }
    let viewed = { (record: Record) -> Record in
      let row = rows[RecordKey(record.type, record.id)]
      let isRow = row.map { (row: Record) -> Bool in
        row.life == record.life && row.born == record.born && row.values == record.values && row.stamps == record.stamps
          && row.texts == record.texts && row.serials == record.serials
      }
      return Record(type: record.type, id: record.id, life: record.life, born: record.born, values: record.values, stamps: record.stamps,
                    texts: record.texts, serials: record.serials, seq: row?.seq, rc: record.rc, ru: record.ru, isVisible: record.isVisible,
                    isPending: isRow != true, isHeld: false)
    }
    self.drawn = try VectorRecords.records(drawn, registry: registry).map(viewed)
    self.stored = stored.map(viewed)
    self.confirmed = taken
    self.device = try device?.asObject() ?? [:]
    self.spent = Dictionary(uniqueKeysWithValues: try (spent?.asArray() ?? []).map { (spentID: JSON) throws -> (RecordKey, (born: Stamp, seq: Int64?)) in
      let seq = try spentID["seq"].map { (seq: JSON) throws -> Int64 in try seq.asInteger() }
      return (RecordKey(try spentID.member("t").asString(), try RecordID(json: spentID.member("id"))), (try Stamp(json: spentID.member("born")), seq))
    })
  }

  // A case's records in `scope`, `stored` defaulting to `drawn`: its `records`, device rows among them, or, in a scene of
  // several scopes, `scopes[scope]` with the scene's `device` rows, a scope the scene leaves out holding none.
  package init(_ input: JSON, in scope: ScopeRef, registry: Registry) throws {
    let (rows, device): (JSON, JSON?)
    if case .object(let scopes)? = input["scopes"] {
      (rows, device) = (scopes[scope.text] ?? ["drawn": []], input["device"])
    } else {
      rows = try input.member("records")
      device = rows["device"]
    }
    try self.init(drawn: rows["drawn"], stored: rows["stored"] ?? rows["drawn"], confirmed: rows["confirmed"], device: device,
                  spent: rows["spent"], registry: registry)
  }

  // Each row as a record. A row that states no `seq` is a record the device wrote that the server has not yet taken, so
  // it reads with none; a text that states no `merged` is not merged.
  static func records(_ rows: JSON?, registry: Registry) throws -> [Record] {
    try (rows?.asArray() ?? []).map { (json: JSON) throws -> Record in
      var row = try json.asObject()
      let taken = row["seq"] != nil
      if !taken { row["seq"] = 0 }
      if case .object(let texts)? = row["x"] {
        row["x"] = .object(JSON.Object(uniqueKeysWithValues: texts.members.map { (name: String, text: JSON) -> (String, JSON) in
          guard case .object(var state) = text, state["merged"] == nil else { return (name, text) }
          state["merged"] = false
          return (name, .object(state))
        }))
      }
      let read = Record(confirmed: try Row(json: .object(row)), registry: registry)
      guard !taken else { return read }
      return Record(type: read.type, id: read.id, life: read.life, born: read.born, values: read.values, stamps: read.stamps, texts: read.texts,
                    serials: read.serials, seq: nil, rc: read.rc, ru: read.ru, isVisible: read.isVisible, isPending: false, isHeld: false)
    }
  }
}

// A reader over a vector's records: the folded record by id visible or not, the records of a type in id order, the visible
// ones or every one, the confirmed record by id with its row's `seq`, and the born and `seq` of a spent id, as the engine's
// readers answer (ER-3, ER-12). Given a scope, it refuses a type of another scope as they do. It mints the ids the vector
// lists, in order, opaque ones included, and no other; the replica it writes to is one no vector names.
package final class VectorReader: CommitContext {
  let records: VectorRecords
  package let now: Int64
  package let replica = "rp_00000000000000000000000000000001"
  package var actor: String { replica }
  package let isAnonymous: Bool
  var ids: [RecordID]
  let pulled: Bool
  let scopeCheckpoint: ScopeCheckpoint
  let scope: (ref: ScopeRef, registry: Registry)?

  package init(records: VectorRecords, now: Int64, ids: [RecordID] = [], firstPullComplete: Bool = true, isAnonymous: Bool = false,
               checkpoint: ScopeCheckpoint = ScopeCheckpoint(), scope: (ref: ScopeRef, registry: Registry)? = nil) {
    self.records = records
    self.now = now
    self.ids = ids
    pulled = firstPullComplete
    self.isAnonymous = isAnonymous
    scopeCheckpoint = checkpoint
    self.scope = scope
  }

  package func drawn(_ type: String, _ id: RecordID) throws -> Record? { find(records.drawn, try lives(type), id) }
  package func stored(_ type: String, _ id: RecordID) throws -> Record? { find(records.stored, try lives(type), id) }
  package func drawn(_ type: String) throws -> [Record] { visible(records.drawn, try lives(type)) }
  package func stored(_ type: String) throws -> [Record] { visible(records.stored, try lives(type)) }

  package func records(_ type: String, in view: ViewMode) throws -> [Record] {
    let type = try lives(type)
    return (view == .drawn ? records.drawn : records.stored).filter { $0.type == type }.sorted { $0.id < $1.id }
  }

  package func drawn(_ type: String, where field: String, is id: RecordID) throws -> [Record] {
    visible(records.drawn, try lives(type)).filter { $0.values[field] == id.json }
  }

  package func stored(_ type: String, where field: String, is id: RecordID) throws -> [Record] {
    visible(records.stored, try lives(type)).filter { $0.values[field] == id.json }
  }

  package func spentBorn(_ type: String, _ id: RecordID) throws -> Stamp? { records.spent[RecordKey(try lives(type), id)]?.born }
  package func spentSeq(_ type: String, _ id: RecordID) throws -> Int64? { records.spent[RecordKey(try lives(type), id)]?.seq }

  // The engine's readers throw on a type of another scope.
  func lives(_ type: String) throws -> String {
    guard let scope, !scope.registry.lives(type, in: scope.ref) else { return type }
    throw CommitFailure.malformed("\(type) is no type of \(scope.ref)")
  }

  package func device(_ key: String) throws -> JSON? { records.device[key] }
  package func firstPullComplete() throws -> Bool { pulled }
  package func confirmed(_ type: String, _ id: RecordID) throws -> Record? { find(records.confirmed, try lives(type), id) }
  package func checkpoint() throws -> ScopeCheckpoint { scopeCheckpoint }
  package func devices(prefix: String) throws -> JSON.Object {
    JSON.Object(uniqueKeysWithValues: records.device.members.filter { $0.key.hasPrefix(prefix) }.map { ($0.key, $0.value) })
  }
  package func commands() throws -> [QueuedCommand] { [] }
  package func unsentWrites(_ type: String, _ id: RecordID) throws -> [String] { records.unsentWrites[RecordKey(try lives(type), id)] ?? [] }

  package func confirmedText(_ type: String, _ id: RecordID, _ field: String) throws -> TextState? {
    throw CommitFailure.malformed("no vector gives the rev of a confirmed text")
  }

  package func opaqueID() throws -> String {
    guard !ids.isEmpty else { throw CommitFailure.malformed("the vector lists no id left to mint an opaque identity") }
    return try ids.removeFirst().json.asString()
  }

  package func mintID(_ type: String) throws -> RecordID {
    guard !ids.isEmpty else { throw CommitFailure.malformed("the vector lists no id left to mint a \(type)") }
    return ids.removeFirst()
  }

  func find(_ records: [Record], _ type: String, _ id: RecordID) -> Record? {
    records.first { $0.type == type && $0.id == id }
  }

  func visible(_ records: [Record], _ type: String) -> [Record] {
    records.filter { $0.type == type && $0.isVisible }.sorted { $0.id < $1.id }
  }
}

// An act's scene: each scope's records as the engine's readers of that scope answer them, whether the copy is the device's
// own signed out (`anonymous`) and how far each scope's log stands clean (`checkpoint`), and the ids it lists, minted in
// order across scopes and no other.
package final class VectorScene: ActContext {
  let input: JSON
  let registry: Registry
  let pulled: Bool
  var ids: [RecordID]
  package let now: Int64
  package let replica = "rp_00000000000000000000000000000001"
  package var actor: String { replica }
  package let isAnonymous: Bool
  let scopeCheckpoint: ScopeCheckpoint

  package init(_ input: JSON, now: Int64, registry: Registry) throws {
    self.input = input
    self.registry = registry
    pulled = try input["firstPullComplete"]?.asBool() ?? true
    isAnonymous = try input["anonymous"]?.asBool() ?? false
    scopeCheckpoint = try ScopeCheckpoint(form: input["checkpoint"])
    ids = try (input["ids"]?.asArray() ?? []).map { (id: JSON) throws -> RecordID in try RecordID(json: id) }
    self.now = now
  }

  package func finishLoad() throws {}

  package func inScope<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    let records = try VectorRecords(input, in: scope, registry: registry)
    return try body(VectorReader(records: records, now: now, firstPullComplete: pulled, isAnonymous: isAnonymous, checkpoint: scopeCheckpoint,
                                 scope: (scope, registry)))
  }

  package func mintID(_ type: String, in scope: ScopeRef) throws -> RecordID {
    guard !ids.isEmpty else { throw CommitFailure.malformed("the vector lists no id left to mint a \(type) in \(scope)") }
    return ids.removeFirst()
  }

  package func opaqueID() throws -> String {
    throw CommitFailure.malformed("an act case mints no opaque id")
  }

  package func stage(_ scope: ScopeRef, _ segment: (any CommitContext) throws -> Gesture) throws -> StagedRefusal? {
    throw CommitFailure.malformed("an act case decides one act, and stages nothing")
  }

  package func beginPart() throws {
    throw CommitFailure.malformed("an act case decides one act, and has no second part")
  }
}

// MARK: - Value vectors

// §15.2 a value vector over the spec its form states: `{spec, value, at?}` (`value` null: the optional overload), a text
// spec's `{spec, measure}` and `{isBlank}`, a number spec's `{spec, value, as: "int"}`, and a count spec's `{spec, items,
// itemSpec?}`. The spec applies at `at`, by default the last dotted component of its path.
package enum ValueVectors {
  package static func run(_ input: JSON) throws -> JSON {
    if let text = input["isBlank"] { return ["isBlank": .bool(TextSpec.isBlank(try text.asString()))] }
    let form = try input.member("spec")
    let path = try form.member("path").asString()
    let at = Path(try input["at"]?.asString() ?? path.split(separator: ".").last.map(String.init) ?? path)
    switch try spec(form) {
    case let spec as TextSpec: return try text(spec, input, at: at)
    case let spec as NumberSpec: return try number(spec, input, at: at)
    case let spec as ChoiceSpec: return try choice(spec, input, at: at)
    case let spec as CountSpec: return try count(spec, input, at: at)
    case let spec: throw ContractError("no value vector for \(spec.json)")
    }
  }

  package static func spec(_ form: JSON) throws -> any ValueSpec {
    switch try form.member("kind").asString() {
    case "text": try TextSpec(form: form)
    case "number": try NumberSpec(form: form)
    case "choice": try ChoiceSpec(form: form)
    case "count": try CountSpec(form: form)
    case let kind: throw ContractError("no spec kind \(kind)")
    }
  }

  static func text(_ spec: TextSpec, _ input: JSON, at: Path) throws -> JSON {
    if let text = input["measure"] { return ["measured": JSON(spec.measure(try text.asString()))] }
    let value = try input.member("value")
    return try violationOr {
      guard case .string(let text) = value else { return ["value": .of(try spec.apply(nil as String?, at: at))] }
      return ["value": .string(try spec.apply(text, at: at) as String)]
    }
  }

  // A number that is not finite is written "NaN", "Infinity" or "-Infinity".
  static func number(_ spec: NumberSpec, _ input: JSON, at: Path) throws -> JSON {
    let value = try input.member("value")
    if input["as"] == "int" {
      if value.isNull { return try violationOr { ["value": .of(try spec.apply(nil as Int?, at: at))] } }
      guard let integer = Int(exactly: try value.asDouble()) else { return ["error": true] }
      return try violationOr { ["value": JSON(try spec.apply(integer, at: at) as Int)] }
    }
    let number: Double? = switch value {
    case .null: nil
    case .string("NaN"): Double.nan
    case .string("Infinity"): Double.infinity
    case .string("-Infinity"): -Double.infinity
    default: try value.asDouble()
    }
    return try violationOr { ["value": .of(try spec.apply(number, at: at))] }
  }

  static func choice(_ spec: ChoiceSpec, _ input: JSON, at: Path) throws -> JSON {
    let value = try input.member("value")
    return try violationOr {
      guard case .string(let text) = value else { return ["value": .of(try spec.apply(nil as String?, at: at))] }
      return ["value": .string(try spec.apply(text, at: at) as String)]
    }
  }

  static func count(_ spec: CountSpec, _ input: JSON, at: Path) throws -> JSON {
    let itemSpec = try input["itemSpec"].map(ValueVectors.spec)
    let items = try input.member("items")
    if items.isNull { return try violationOr { ["items": try spec.apply(nil as [Item]?, at: at).map { .array($0.map(\.json)) } ?? .null] } }
    let values = try items.asArray().map { Item(value: $0, spec: itemSpec) }
    return try violationOr { ["items": .array(try spec.apply(values, at: at).map(\.json))] }
  }

  // An item holding one raw value; it validates by applying the item spec at its own path.
  struct Item: ValueObject {
    let value: JSON
    let spec: (any ValueSpec)?

    init(value: JSON, spec: (any ValueSpec)?) {
      self.value = value
      self.spec = spec
    }

    init(_ f: Fields) throws(DecodeError) {
      throw DecodeError(type: "", field: "", reason: "a vector item is built, never decoded")
    }

    var json: JSON { value }

    func validated(at path: Path) throws(Violation) -> Item {
      switch (spec, value) {
      case (let spec as TextSpec, .string(let text)): Item(value: .string(try spec.apply(text, at: path) as String), spec: spec)
      case (let spec as ChoiceSpec, .string(let text)): Item(value: .string(try spec.apply(text, at: path) as String), spec: spec)
      case (let spec as NumberSpec, .number(let number)): Item(value: .of(try spec.apply(number.value, at: path) as Double), spec: spec)
      default: self
      }
    }
  }

  static func violationOr(_ body: () throws -> JSON) throws -> JSON {
    do {
      return try body()
    } catch let violation as Violation {
      return ["violation": violation.form]
    }
  }
}
