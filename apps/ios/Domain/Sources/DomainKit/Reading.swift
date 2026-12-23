import SyncAPI
import SyncCore

// §7.1 what a load reads through, valid only inside the one run or read that made it.
public struct Reader {
  public let moment: Moment
  public let scope: ScopeRef
  let source: any ScopeReader
  let registry: Registry

  package init(_ source: any ScopeReader, scope: ScopeRef, moment: Moment, registry: Registry) {
    self.source = source
    self.scope = scope
    self.moment = moment
    self.registry = registry
  }

  public var replica: String { (source as? any CommitContext)?.replica ?? "" }
  public var actor: String { (source as? any CommitContext)?.actor ?? "" }
  public var isAnonymous: Bool { source.isAnonymous }
  public func commands() throws -> [QueuedCommand] { try (source as? any CommitContext)?.commands() ?? [] }
  public func devices(prefix: String) throws -> JSON.Object { try source.devices(prefix: prefix) }
  public func checkpoint() throws -> ScopeCheckpoint { try source.checkpoint() }
  public func confirmed<E: Entity>(_ type: E.Type, _ id: ID<E>) throws -> Record? {
    try repository(type).checkScope()
    return try source.confirmed(E.type, id.record)
  }

  // The server's copy of a text field, whose `rev` a write typed over that text names as its base (engine §6.11).
  public func confirmedText<E: Entity>(_ id: ID<E>, _ field: String) throws -> TextState? {
    try repository(E.self).checkScope()
    return try source.confirmedText(E.type, id.record, field)
  }

  // The gestures that wrote a record signed out, oldest first, none of which was ever sent: a save that says them all
  // supersedes them (engine §7.1 step 4). None once signed in.
  public func unsentWrites<E: Entity>(_ id: ID<E>) throws -> [String] {
    try repository(E.self).checkScope()
    return isAnonymous ? try source.unsentWrites(E.type, id.record) : []
  }

  public func repository<E: Entity>(_ type: E.Type) -> Repository<E> {
    Repository(source: source, registry: registry, scope: scope)
  }

  // Every record of the scope as a view folds it, visible or not, in record order (its type, then its id, by bytes): the
  // engine's records (ER-3), each with its registers' stamps and its confirmed row's `seq`.
  public func records(in view: ViewMode) throws -> [Record] {
    let types = registry.types.map(\.name).filter { registry.lives($0, in: scope) }
    return try types.sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }.flatMap { try source.records($0, in: view) }
  }

  // A `device/<product>` row of the scope's product (engine §2.5).
  public func device(_ key: String) throws -> JSON? {
    try source.device(key)
  }

  // Engine §7.9, for the reader's scope. A read that asserts absence waits for it.
  public func firstPullComplete() throws -> Bool {
    try source.firstPullComplete()
  }

  // Whether the copy holds every record its log does, so a record it lacks is gone rather than not yet arrived: the
  // device's own copy signed out, which no server feeds, or one whose first pull has ended and whose log stands clean.
  public func caughtUpWithItsLog() throws -> Bool {
    try isAnonymous || (firstPullComplete() && checkpoint().cleanSeq != nil)
  }
}

// §7.2 the records of one entity type. The view is always explicit: `stored` decides, `drawn` draws (INV-9).
public struct Repository<E: Entity> {
  let source: any ScopeReader
  let registry: Registry
  let scope: ScopeRef

  func checkScope() throws {
    guard EntityFacts(E.self).scope.map({ $0 == scope }) ?? true, registry.lives(E.type, in: scope) else {
      throw CommitFailure.malformed("\(E.type) is no type of \(scope)")
    }
  }

  public func find(_ id: ID<E>, in view: ViewMode) throws -> E? {
    guard let record = try record(id.record, in: view), record.isVisible else { return nil }
    return try E(Fields(record))
  }

  public func all(in view: ViewMode) throws -> [E] {
    try checkScope()
    return try Repository.decode(view == .drawn ? source.drawn(E.type) : source.stored(E.type))
  }

  // Through the engine's indexed read (ER-12): the cost follows the children, not the type.
  public func children<P: Entity>(of parent: ID<P>, via field: String, in view: ViewMode) throws -> [E] {
    try checkScope()
    let records = view == .drawn
      ? try source.drawn(E.type, where: field, is: parent.record)
      : try source.stored(E.type, where: field, is: parent.record)
    return try Repository.decode(records)
  }

  public func capacity() throws -> Capacity {
    try checkScope()
    return Capacity(of: E.self, stored: try source.stored(E.type), registry: registry)
  }

  public func record(_ id: ID<E>, in view: ViewMode) throws -> Record? { try record(id.record, in: view) }

  // Every record of a view, visible or not, in id order: the engine's folded records (ER-3).
  public func records(in view: ViewMode) throws -> [Record] {
    try checkScope()
    return try source.records(E.type, in: view)
  }

  // Engine §2.5, §7.5: what the device keeps of a derived record deleted elsewhere once its row is gone, a record in
  // neither view; nil for any other id. A revival (§8.1) takes this born.
  public func spentBorn(_ id: ID<E>) throws -> Stamp? {
    try checkScope()
    return try source.spentBorn(E.type, id.record)
  }

  // Engine §2.5: the `seq` of the dead row that spent id came from, the order in which the server took the delete; nil
  // for any other id, and for a spent id that keeps none.
  public func spentSeq(_ id: ID<E>) throws -> Int64? {
    try checkScope()
    return try source.spentSeq(E.type, id.record)
  }

  // The visible records, decoded in `all`'s order: an `Ordered` type by its key then its id, any other by its id. A record
  // that does not decode is a schema fault, surfaced, never skipped.
  public static func decode(_ records: some Sequence<Record>) throws(DecodeError) -> [E] {
    var entities: [E] = []
    for record in ordered(records.filter(\.isVisible)) {
      entities.append(try E(Fields(record)))
    }
    return entities
  }

  // §7.5: top → none; below(x) → x; bottom → the last member in `stored` order, a held one included, or none.
  func anchor(_ placement: Placement, orderField: String) throws -> RecordID? {
    try checkScope()
    switch placement {
    case .top: return nil
    case .below(let above): return above
    case .bottom: return Repository.ordered(try source.stored(E.type).filter(\.isVisible), by: orderField).last?.id
    }
  }

  // The record of a view, visible or not: the engine's folded record (ER-3).
  func record(_ id: RecordID, in view: ViewMode) throws -> Record? {
    try checkScope()
    return view == .drawn ? try source.drawn(E.type, id) : try source.stored(E.type, id)
  }

  static func ordered(_ records: [Record]) -> [Record] {
    guard let orderField = (E.self as? any Ordered.Type)?.orderField else { return records.sorted { $0.id < $1.id } }
    return ordered(records, by: orderField)
  }

  // Engine D-25: a list sorts by `(key, id)`, keys by their bytes; an unset key sorts as "".
  static func ordered(_ records: [Record], by orderField: String) -> [Record] {
    let key = { (record: Record) -> [UInt8] in
      guard case .string(let key)? = record.values[orderField] else { return [] }
      return Array(key.utf8)
    }
    return records.sorted { a, b in
      let (keyA, keyB) = (key(a), key(b))
      guard keyA == keyB else { return keyA.lexicographicallyPrecedes(keyB) }
      return a.id < b.id
    }
  }
}

extension Repository where E: Ordered {
  // §7.5 the member a new one lands below at a placement, resolved in the load phase.
  public func anchor(_ placement: Placement) throws -> RecordID? {
    try anchor(placement, orderField: E.orderField)
  }
}

// §7.3 how full a capped type is: `used` counts the visible `stored` records, so a record inside its delete window keeps
// its slot, as the engine's commit-time check counts it.
public struct Capacity: Equatable, Sendable {
  public let type: String, used: Int, cap: Int

  public init<E: Entity>(of: E.Type, stored: some Collection<Record>, registry: Registry) {
    guard let cap = registry.type(E.type)?.cap else { preconditionFailure("\(E.type) has no cap in the registry") }
    type = E.type
    used = stored.filter { $0.isVisible && $0.type.utf8.elementsEqual(E.type.utf8) }.count
    self.cap = cap
  }

  // The UI's "full" line.
  public var isFull: Bool { used >= cap }

  // The engine's growth rule (engine §6.1 step 12): a plan whose creates of the type less its removals of it, `growth`,
  // raise `used` past `cap` is refused `cap`, about `subject`, the first record it creates.
  public func refusal(growing growth: Int, subject: RecordRef?) -> Refused? {
    guard growth > 0, used + growth > cap else { return nil }
    return Refused(.cap, subject: subject, detail: ["type": .string(type), "cap": JSON(cap)], path: .predicted)
  }
}

// §7.5 where a new member of an ordered list goes.
public enum Placement: Hashable, Sendable {
  case top, below(RecordID), bottom
}

// An engine whose readers do not answer these fails the read that asks; a requirement of `ScopeReader` takes their place.
extension ScopeReader {
  func confirmedText(_ type: String, _ id: RecordID, _ field: String) throws -> TextState? {
    throw CommitFailure.malformed("the engine's reader answers no confirmed text of \(type).\(field)")
  }

  func unsentWrites(_ type: String, _ id: RecordID) throws -> [String] {
    throw CommitFailure.malformed("the engine's reader answers no unsent writes of \(type)")
  }
}
