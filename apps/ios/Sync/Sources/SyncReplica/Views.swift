import SyncAPI
import SyncCore

// §7.6 views: a scope's confirmed rows joined with its pending deltas and predictions in commit order, an opted entry's
// only while its projection into the scope is uncovered. `drawn` folds held entries too, `stored` leaves them out; texts
// and predicted serials replace the confirmed values. A view folds only the records its load read, so an entry of many
// records costs a view of one of them that one record's fold.

public struct ViewRecord: Sendable, Hashable {
  public var key: RecordKey
  public var lattice: Lattice
  public var texts: [String: String]
  public var serials: [String: JSON]

  public init(key: RecordKey, lattice: Lattice = Lattice(), texts: [String: String] = [:], serials: [String: JSON] = [:]) {
    self.key = key
    self.lattice = lattice
    self.texts = texts
    self.serials = serials
  }

  public init(_ row: Row) {
    self.init(key: row.key, lattice: row.lattice, texts: row.texts.mapValues(\.text), serials: row.serials)
  }

  public func value(_ field: String) -> JSON? { lattice.fields[field]?.value }

  public var json: JSON {
    var object: JSON.Object = ["t": .string(key.type), "id": key.id.json]
    object["life"] = lattice.life?.json
    object["born"] = lattice.born?.json
    object["f"] = JSON.object(from: lattice.fields) { $0.json }
    object["x"] = JSON.object(from: texts) { .string($0) }
    object["v"] = JSON.object(from: serials) { $0 }
    return .object(object)
  }
}

public struct ScopeView: Sendable {
  public let scope: ScopeRef
  public let mode: ViewMode
  let registry: Registry
  let coverage: Rows
  // An upper bound of the visible records of each type the load counted rather than read (`LoadedReplica.visibleBounds`).
  let visibleBounds: [String: Int]
  // The types this view holds whole as an act's earlier segment left them (`ActViews`), beside what its load read.
  let carriedTypes: Set<String>
  public private(set) var loaded: [RecordKey: ViewRecord]

  // The view of what `replica` loaded; `carried`, a view of the same scope and mode that an act's earlier segment left
  // with nothing written since, gives every record of each type it holds whole, so those types are neither loaded nor
  // folded again.
  public init(_ replica: LoadedReplica, _ scope: ScopeRef, _ mode: ViewMode, registry: Registry, carrying carried: ScopeView? = nil) throws {
    try self.init(replica, scope, mode, registry: registry, carrying: carried, folding: replica.pendingDeltas(in: scope))
  }

  // A reader's view, with §7.6 the pending entries' deltas its load found here in commit order: those the view folded, and
  // a held entry's that a stored view leaves out. They are the read's, so no view an act carries on holds them.
  public static func reading(_ replica: LoadedReplica, _ scope: ScopeRef, _ mode: ViewMode, registry: Registry) throws
    -> (view: ScopeView, pending: [(entry: OutboxEntry, deltas: [Delta])]) {
    let pending = replica.pendingDeltas(in: scope)
    return (try ScopeView(replica, scope, mode, registry: registry, carrying: nil, folding: pending), pending)
  }

  init(_ replica: LoadedReplica, _ scope: ScopeRef, _ mode: ViewMode, registry: Registry, carrying carried: ScopeView?,
       folding pending: [(entry: OutboxEntry, deltas: [Delta])]) throws {
    precondition(carried.map { $0.scope == scope && $0.mode == mode } ?? true, "a view carries a view of its own scope and mode")
    self.scope = scope
    self.mode = mode
    self.registry = registry
    coverage = replica.rows(scope)
    visibleBounds = replica.visibleBounds[scope] ?? [:]
    let carriedTypes = carried?.wholeTypes ?? []
    self.carriedTypes = carriedTypes
    loaded = carried?.loaded.filter { carriedTypes.contains($0.key.type) } ?? [:]
    for (key, row) in coverage.loaded where !carriedTypes.contains(key.type) { loaded[key] = ViewRecord(row) }
    for (entry, deltas) in pending where entry.state != .held || mode == .drawn {
      for delta in deltas where !carriedTypes.contains(delta.key.type) { try fold(delta) }
    }
  }

  // Whether the load read `key`'s row and entries, or the view carries its type, so `record` can answer for it.
  public func covers(_ key: RecordKey) -> Bool {
    coverage.covers(key) || carriedTypes.contains(key.type)
  }

  // Whether the view holds every record of `type`, so `records(ofType:)` can answer for it.
  public func covers(type: String) -> Bool {
    coverage.covers(type: type) || carriedTypes.contains(type)
  }

  // The types the view holds whole by name, which a later segment of an act can carry; a load of every row names none.
  var wholeTypes: Set<String> {
    guard case .some(_, let types, _) = coverage.coverage else { return carriedTypes }
    return carriedTypes.union(types)
  }

  // The folded record, visible or not; nil when no row, delta or prediction names it.
  public func record(_ key: RecordKey) -> ViewRecord? {
    coverage.unloadedReads.require(covers(key), .rows, "\(key) was viewed but its row was not loaded")
    return loaded[key]
  }

  // Every record of a type, visible or not, in record order: by id, the type being one. The sort moves positions, not
  // records.
  public func records(ofType type: String) -> [ViewRecord] {
    coverage.unloadedReads.require(covers(type: type), .rows, "the records of \(type) were viewed but not loaded")
    let records = loaded.values.filter { $0.key.type.utf8.elementsEqual(type.utf8) }
    return records.indices.sorted { records[$0].key.id < records[$1].key.id }.map { records[$0] }
  }

  public var all: [ViewRecord] {
    coverage.unloadedReads.require(coverage.coverage == .all, .rows, "every record was viewed but not every row was loaded")
    return loaded.values.sorted { $0.key < $1.key }
  }

  // §7.6 visible(r): a singleton always; a type with life while alive; otherwise by `visibleWhen`, or any field set.
  // A record of a type the registry does not know is never visible.
  public func isVisible(_ record: ViewRecord) -> Bool {
    Visibility.of(record.key.type, registry: registry, life: record.lattice.life) { name in
      record.texts[name].map(JSON.string) ?? record.value(name)
    } anySet: { !record.lattice.fields.isEmpty || !record.texts.isEmpty }
  }

  // capCount(t) over this view.
  public func visibleCount(_ type: String) -> Int {
    coverage.unloadedReads.require(covers(type: type), .rows, "the records of \(type) were viewed but not loaded")
    return loaded.values.count { $0.key.type.utf8.elementsEqual(type.utf8) && isVisible($0) }
  }

  public mutating func fold(_ written: Delta) throws {
    loaded[written.key] = try folding(written, into: loaded[written.key])
  }

  // One delta folded into a record of this view as conformance leaves it (§7.4): the lattice join, and its texts and
  // predicted serials replacing the record's. A field or text the registry does not declare, which a write queued under
  // an older registry may hold, is never drawn, so it never meets the one a confirmed row keeps.
  public func folding(_ written: Delta, into record: ViewRecord?) throws -> ViewRecord {
    let delta = registry.declared(written)
    let current = record ?? ViewRecord(key: delta.key)
    var next = current
    next.lattice = try Join.record(registry.type(delta.key.type), current.lattice, delta.lattice)
    for (name, write) in delta.texts { next.texts[name] = write.text }
    for (name, value) in delta.serials { next.serials[name] = value }
    return next
  }
}

// The views an act carries from one of its segments to the next inside its one transaction (§7.1, ordered local acts):
// of each scope, the drawn and stored views its last segment there planned over, with that segment's entries folded in.
// Nothing but the act's own segments writes between two of them, so a carried view holds each type it holds whole as a
// fresh load and fold would, and the act's next segment there reads those types from it rather than loading and folding
// them again: each segment of a large planting folds its own records, not those of every segment before it. A segment
// that retires or supersedes reads those types afresh and leaves its scope nothing to carry, and one whose entries reach
// another scope takes that scope's views away.
public final class ActViews {
  var carried: [ScopeRef: (drawn: ScopeView, stored: ScopeView)] = [:]

  public init() {}

  // The types the act's views hold whole in `scope`, which its next segment there does not load.
  public func types(in scope: ScopeRef) -> Set<String> {
    carried[scope]?.stored.wholeTypes ?? []
  }

  // The views a segment in `scope` plans over `replica` through, nil where it carries none. A segment that ends entries
  // carries none, so the types its load left out for the carry are read: it stops for them (`UnreadRows`) and plans
  // again over a load that read them.
  func views(for scope: ScopeRef, ending: Bool, over replica: LoadedReplica, draws: [Draw]) throws -> (drawn: ScopeView, stored: ScopeView)? {
    guard ending else { return carried[scope] }
    let unread = types(in: scope).filter { !replica.rows(scope).covers(type: $0) }.sorted()
    guard unread.isEmpty else { throw UnreadRows(types: unread, draws: draws) }
    return nil
  }

  // A segment committed `entries` in `scope` over `drawn` and `stored`: they are carried with its deltas folded in, or,
  // where it ended entries of the act's scope, nothing is.
  func committed(_ entries: [OutboxEntry], in scope: ScopeRef, over drawn: ScopeView, _ stored: ScopeView, ended: Bool) throws {
    for entry in entries { for other in entry.scopes where other != scope { carried[other] = nil } }
    guard !ended else {
      carried[scope] = nil
      return
    }
    var (drawn, stored) = (drawn, stored)
    let whole = drawn.wholeTypes
    for entry in entries {
      for delta in IndexedEntry(entry).activeDeltas(in: scope, of: .all) where whole.contains(delta.key.type) {
        try drawn.fold(delta)
        if entry.state != .held { try stored.fold(delta) }
      }
    }
    carried[scope] = (drawn, stored)
  }
}

// §7.6 visible(r), shared by views and rows: `value` reads a field's value, `anySet` says whether any field is set.
public enum Visibility {
  public static func of(_ row: Row, registry: Registry) -> Bool {
    of(row.key.type, registry: registry, life: row.lattice.life) { name in
      row.texts[name].map { JSON.string($0.text) } ?? row.lattice.fields[name]?.value
    } anySet: { !row.lattice.fields.isEmpty || !row.texts.isEmpty }
  }

  public static func of(_ type: String, registry: Registry, life: Life?, value: (String) -> JSON?, anySet: () -> Bool) -> Bool {
    guard let def = registry.type(type) else { return false }
    if def.identity == .singleton { return true }
    if def.life { return life?.isAlive ?? false }
    guard let fields = def.visibleWhen else { return anySet() }
    return fields.contains { name in
      guard let value = value(name) else { return false }
      if case .text? = def.field(name)?.kind, case .string(let text) = value { return !TextWhitespace.isBlank(text) }
      return !value.isNull && value != ""
    }
  }
}
