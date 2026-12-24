import SyncAPI
import SyncCore

// The working copy a planner changes: what an Action loaded of one replica, or of the device, and every write since.
// A copy changes only by `apply`, which records the write, so its writes are the whole batch the store commits. Reading
// or writing a part the load left out is a loader bug, which `unloadedReads` records: the read answers from what was
// loaded, and the store fails the transaction.

// MARK: - One replica

public struct LoadedReplica: Sendable {
  public private(set) var meta: ReplicaMeta
  // The entries the load read and every one written since, in commit order: the whole outbox, or what `entrySelection`
  // names, and then `unreadCommitOrder` is the highest commit order among the entries it left unread, 0 when none.
  private(set) var loadedEntries: [IndexedEntry]
  // The queued entries a push answer's load read only at the records its receipts name, in commit order (§7.7).
  private(set) var loadedExcerpts: [EntryExcerpt]
  let entrySelection: EntrySelection
  let unreadCommitOrder: Int64
  // A numbering load left ready entries unread past the ones it read.
  let leftReadyUnread: Bool
  // The scopes uncovered projections target as the load found them, which a partial load cannot read off its entries.
  let loadedProjectionTargets: [ScopeRef]
  public private(set) var confirmed: [ScopeRef: Rows]
  // By scope, an upper bound of the visible records of each type the load counted (`RowSelection.counts`) as the store
  // found them: its visible confirmed rows and every record an entry touches, together.
  public let visibleBounds: [ScopeRef: [String: Int]]
  public private(set) var staging: [ScopeRef: Staging]
  public private(set) var spent: [ScopeRef: [RecordKey: SpentID]]
  public private(set) var cursors: [ScopeRef: CursorRecord]
  public private(set) var known: [ScopeRef: KnownKind]
  // Every stored notice in the order they were written, those that decode and those that do not (engine.md §7.6); nil
  // when the load did not read them.
  public private(set) var storedNotices: [StoredNotice]?
  // The device rows by product, then by their key's bytes; nil when the load did not read them, for one may hold a photo.
  private(set) var storedDeviceRows: [String: JSON.Object]?
  // K-3 the journal (§7.3 Undo of an act) as the load read it.
  private(set) var loadedJournal: LoadedJournal
  // The inverse requests unsettled as the load found them: each one this transaction settles is reported.
  let loadedUnsettledRequests: [String]
  public private(set) var writes: [StoreWrite] = []
  public private(set) var events: [EngineEvent] = []
  public private(set) var change = StoreChange()
  // Every scope's rows were loaded, so a scope absent from `confirmed` holds none; otherwise reading it is a loader bug.
  public private(set) var wholeScopes: Bool
  // The device's active replica (§7.12): a re-identify of it announces its new id.
  public internal(set) var isActive: Bool
  // Where reads of what the load left out go: the store transaction's, or none outside one, which traps.
  let unloadedReads: UnloadedReads

  // Cursors, known scopes and staging digests are always loaded whole; rows, outbox entries, notices, device rows and the
  // journal as a planner needs, `notices` and `deviceRows` nil when they were not loaded. The rows report their reads to
  // `unloadedReads` too. The entries sort by position, so the sort moves no entry.
  public init(meta: ReplicaMeta, outbox: [IndexedEntry] = [], excerpts: [EntryExcerpt] = [], entries: EntrySelection = .every,
              unreadCommitOrder: Int64 = 0, leftReadyUnread: Bool = false,
              projectionTargets: [ScopeRef] = [], confirmed: [ScopeRef: Rows] = [:], visibleBounds: [ScopeRef: [String: Int]] = [:],
              staging: [ScopeRef: Staging] = [:], spent: [ScopeRef: [RecordKey: SpentID]] = [:], cursors: [ScopeRef: CursorRecord] = [:],
              known: [ScopeRef: KnownKind] = [:], notices: [StoredNotice]? = [], deviceRows: [String: JSON.Object]? = [:],
              journal: LoadedJournal = .whole(Journal()), wholeScopes: Bool, isActive: Bool = false,
              unloadedReads: UnloadedReads = .outsideATransaction) {
    self.meta = meta
    loadedEntries = outbox.indices.sorted { outbox[$0].entry.commitOrder < outbox[$1].entry.commitOrder }.map { outbox[$0] }
    loadedExcerpts = excerpts.sorted { $0.commitOrder < $1.commitOrder }
    entrySelection = entries
    self.unreadCommitOrder = unreadCommitOrder
    self.leftReadyUnread = leftReadyUnread
    loadedProjectionTargets = projectionTargets
    self.confirmed = confirmed.mapValues { $0.reporting(to: unloadedReads) }
    self.visibleBounds = visibleBounds
    self.staging = staging.mapValues { Staging(digest: $0.digest, rows: $0.rows.reporting(to: unloadedReads)) }
    self.spent = spent
    self.cursors = cursors
    self.known = known
    storedNotices = notices
    storedDeviceRows = deviceRows
    loadedJournal = journal
    loadedUnsettledRequests = (journal.readJournal?.inverses ?? []).filter { $0.state != .settled }.map(\.requestId)
    self.wholeScopes = wholeScopes
    self.isActive = isActive
    self.unloadedReads = unloadedReads
  }

  // A replica created in this transaction: it holds nothing yet.
  public static func fresh(_ meta: ReplicaMeta) -> LoadedReplica {
    LoadedReplica(meta: meta, wholeScopes: true)
  }

  public var id: String { meta.replica }

  // MARK: Reading

  // Whether the load read every entry, or what its entry selection names.
  var holdsEveryEntry: Bool { entrySelection.all }

  // A step that reads the whole queue over a load of part of it asks its Action to load every entry and plan again.
  func requireEveryEntry() throws(LoadShort) {
    guard holdsEveryEntry else { throw LoadShort() }
  }

  // Whether the load read every entry that touches `key` in `scope`: every entry, or those its read of the record loaded.
  func holdsEntries(touching key: RecordKey, in scope: ScopeRef) -> Bool {
    entrySelection.all || confirmed[scope]?.wasRead(key) == true
  }

  // Every entry, in commit order; reading it after a load of part of the outbox is a loader bug.
  public var outbox: [OutboxEntry] {
    unloadedReads.require(entrySelection.all, .entries, "the whole outbox of \(meta.replica) was read but not loaded")
    return loadedEntries.map(\.entry)
  }

  // Every entry with effects in a scope, in commit order; after a load of part of the outbox, reading a scope it did not
  // load whole is a loader bug.
  public func entries(in scope: ScopeRef) -> [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.scopes.contains(scope), .entries, "the entries of \(scope) were read but not loaded")
    return loadedEntries.map(\.entry).filter { $0.scopes.contains(scope) }
  }

  // The entries that touch any of `records`, in commit order, each once; after a load of part of the outbox, asking for a
  // record whose row it did not read is a loader bug.
  public func entries(touching records: [RecordAddress]) -> [OutboxEntry] {
    for record in records {
      unloadedReads.require(holdsEntries(touching: record.key, in: record.scope), .entries, "the entries touching \(record.key) were read but not loaded")
    }
    let named = Dictionary(grouping: records, by: \.scope).mapValues { Rows.Coverage.some(keys: Set($0.map(\.key)), types: [], empty: false) }
    return loadedEntries.filter { indexed in named.contains { indexed.touches($0.value, in: $0.key) } }.map(\.entry)
  }

  // The entries that touch a record the load read, in commit order: every entry after a load of the whole outbox, and
  // otherwise those that touch a record the rows it read cover. The silent fold searches these, since no other entry
  // changes what those records draw.
  public var entriesTouchingReads: [OutboxEntry] {
    if entrySelection.all { return loadedEntries.map(\.entry) }
    return loadedEntries.filter { indexed in
      indexed.every.keys.contains { scope in confirmed[scope].map { indexed.touches($0.coverage, in: scope) } ?? wholeScopes }
    }.map(\.entry)
  }

  // §7.6 what views fold in `scope`: each entry's deltas there of the records the load read, entry by entry in commit order,
  // an opted entry's only while its projection into the scope is uncovered.
  public func pendingDeltas(in scope: ScopeRef) -> [(entry: OutboxEntry, deltas: [Delta])] {
    let coverage = rows(scope).coverage
    return loadedEntries.compactMap { indexed in
      let deltas = indexed.activeDeltas(in: scope, of: coverage)
      return deltas.isEmpty ? nil : (indexed.entry, deltas)
    }
  }

  // The acked entries, in commit order; reading them after a load that left some unread is a loader bug.
  public var ackedEntries: [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.acked, .entries, "the acked entries of \(meta.replica) were read but not loaded")
    return loadedEntries.map(\.entry).filter { $0.state == .acked }
  }

  // The acked entries with effects in a scope, in commit order: a load of the scope's entries holds them, and so does a
  // load of every acked entry.
  public func ackedEntries(in scope: ScopeRef) -> [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.acked || entrySelection.scopes.contains(scope), .entries,
                          "the acked entries of \(scope) were read but not loaded")
    return loadedEntries.map(\.entry).filter { $0.state == .acked && $0.scopes.contains(scope) }
  }

  // Every entry of each gesture that holds a held entry, in commit order.
  public var heldGestures: [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.heldGestures, .entries, "the held gestures of \(meta.replica) were read but not loaded")
    let entries = loadedEntries.map(\.entry)
    let held = entries.filter { $0.state == .held }.map(\.gestureId)
    return entries.filter { entry in held.contains { $0.utf8.elementsEqual(entry.gestureId.utf8) } }
  }

  // §7.5 step 2: an acked entry of the replica's epoch is covered in a scope whose stored cursor has received `seq` there
  // whole; an opted entry's projection is covered too in a scope the replica knows gone.
  public func covers(_ entry: OutboxEntry, in scope: ScopeRef, at seq: Int64?) -> Bool {
    guard entry.state == .acked, let epoch = entry.resultEpoch, meta.serverEpoch?.utf8.elementsEqual(epoch.utf8) == true else { return false }
    if entry.predictions != nil && known[scope] == .gone { return true }
    guard let seq, let cleanSeq = cursors[scope]?.cleanSeq else { return false }
    return seq <= cleanSeq
  }

  // A legacy entry is covered in its scope; an opted one once each projection is, by its own scope.
  public func covers(_ entry: OutboxEntry) -> Bool {
    guard let predictions = entry.predictions else { return covers(entry, in: entry.scope, at: entry.resultSeq) }
    return predictions.allSatisfy { $0.covered || covers(entry, in: $0.scope, at: $0.resultSeq) }
  }

  // The acked entries with an uncovered effect in `scope` its stored cursor now covers, in commit order; a partial load
  // reads its covered selection.
  public func covered(in scope: ScopeRef) -> [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.covered.contains { $0.scope == scope }, .entries,
                          "the covered entries of \(scope) were read but not loaded")
    return loadedEntries.map(\.entry).filter { entry in
      guard let predictions = entry.predictions else { return entry.scope == scope && covers(entry) }
      return predictions.contains { $0.scope == scope && !$0.covered && covers(entry, in: scope, at: $0.resultSeq) }
    }
  }

  // §7.9 the scopes uncovered projections target, which a bound replica follows, in commit order: read off the outbox when
  // it was loaded whole, else as the load found them.
  public var projectionTargets: [ScopeRef] {
    guard entrySelection.all else {
      unloadedReads.require(entrySelection.projectionTargets, .entries, "the projection targets of \(meta.replica) were read but not loaded")
      return loadedProjectionTargets
    }
    var targets: [ScopeRef] = []
    for projection in loadedEntries.flatMap({ $0.entry.predictions ?? [] }) where !projection.covered && !targets.contains(projection.scope) {
      targets.append(projection.scope)
    }
    return targets
  }

  // §7.4 what numbering reads, in commit order: every entry, or the sent, held and orphan entries and the first ready ones.
  public var numberingEntries: [OutboxEntry] {
    unloadedReads.require(entrySelection.all || entrySelection.numbering != nil, .entries, "the entries numbering reads of \(meta.replica) were read but not loaded")
    return loadedEntries.map(\.entry)
  }

  // The queued entries after `commitOrder` whose deltas, predictions or guards name any of `records`, in commit order: the
  // entries an ACK's accepted versions move (§7.7). A load of part of the outbox reads them by `EntrySelection.records`.
  public func queued(after commitOrder: Int64, naming records: Set<RecordAddress>) -> [OutboxEntry] {
    unloadedReads.require(entrySelection.all || records.isSubset(of: entrySelection.records), .entries, "the entries naming an answer's records were read but not loaded")
    return loadedEntries.filter { indexed in
      let entry = indexed.entry
      guard entry.commitOrder > commitOrder, entry.isQueued else { return false }
      return records.contains { record in
        indexed.every[record.scope]?[record.key] != nil || record.scope == entry.scope && entry.intent.guards.contains { $0.key == record.key }
      }
    }.map(\.entry)
  }

  // The queued entries after `commitOrder` that `queued(after:naming:)` finds, each at `records`, with those the load read
  // only at its receipts' records, in commit order: what an ACK's accepted versions restamp (§7.7).
  public func excerpts(after commitOrder: Int64, at records: Set<RecordAddress>) -> [EntryExcerpt] {
    let whole = queued(after: commitOrder, naming: records).map { EntryExcerpt(of: $0, at: records) }
    let read = loadedExcerpts.filter { $0.commitOrder > commitOrder && $0.names(records) }
    return (whole + read).sorted { $0.commitOrder < $1.commitOrder }
  }

  // The sent entry numbered `n`, which a push result answers.
  public func sentEntry(numbered n: Int64) -> OutboxEntry? {
    unloadedReads.require(entrySelection.all || entrySelection.numbered.contains(n), .entries, "the sent entry \(n) was read but not loaded")
    return loadedEntries.first { $0.entry.state == .sent && $0.entry.n == n }?.entry
  }

  // The entries the load read, or that were written since, by local id.
  public func entry(_ localId: String) -> OutboxEntry? {
    loadedEntries.first { $0.entry.localId.utf8.elementsEqual(localId.utf8) }?.entry
  }

  // An entry the journal names, nil once it ended. A load of the journal reads every one it names; asking for another the
  // load left unread is a loader bug.
  public func named(_ localId: String) -> OutboxEntry? {
    if let entry = entry(localId) { return entry }
    let endedHere = writes.contains { write in
      guard case .replica(_, .deleteEntry(let deleted)) = write else { return false }
      return deleted.isSameID(as: localId)
    }
    unloadedReads.require(entrySelection.all || entrySelection.localIds.contains(localId) || endedHere, .entries, "\(localId) was read but not loaded")
    return nil
  }

  // The records `after` adds or changes over `before`, and the ids it drops.
  static func changes<Record: Hashable>(_ before: [Record], _ after: [Record], id: (Record) -> String) -> (put: [Record], gone: [String]) {
    let previous = Dictionary(before.map { (id($0), $0) }) { first, _ in first }
    let kept = Set(after.map(id))
    return (after.filter { previous[id($0)] != $0 }, before.map(id).filter { !kept.contains($0) })
  }

  // The journal changed through `body`: each act, request and cancellation it adds, changes or drops is one write, and each
  // request the load found unsettled that settles now is reported.
  public mutating func updateJournal<T>(_ body: (inout Journal) throws -> T) rethrows -> T {
    var next = journal
    let value = try body(&next)
    let acts = LoadedReplica.changes(journal.acts, next.acts, id: \.actId)
    let inverses = LoadedReplica.changes(journal.inverses, next.inverses, id: \.requestId)
    let cancellations = LoadedReplica.changes(journal.cancellations, next.cancellations, id: \.inverseActId)
    for request in inverses.put where loadedUnsettledRequests.contains(where: { $0.isSameID(as: request.requestId) }) {
      guard case .settled(_, _, _, let applied, let skipped)? = request.result, journal.request(request.requestId)?.state != .settled else { continue }
      record(.inverseSettled(applied: applied, skipped: skipped, reason: request.skipReason))
    }
    for id in acts.gone { apply(.deleteAct(id)) }
    for act in acts.put { apply(.putAct(act)) }
    for id in inverses.gone { apply(.deleteInverse(id)) }
    for request in inverses.put { apply(.putInverse(request)) }
    for id in cancellations.gone { apply(.deleteCancellation(id)) }
    for cancellation in cancellations.put { apply(.putCancellation(cancellation)) }
    journal = next
    return value
  }

  public func rows(_ scope: ScopeRef) -> Rows {
    if let rows = confirmed[scope] { return rows }
    unloadedReads.require(wholeScopes, .rows, "the rows of \(scope) were read but not loaded")
    return Rows()
  }

  public func spentIDs(_ scope: ScopeRef) -> [RecordKey: SpentID] {
    if let ids = spent[scope] { return ids }
    unloadedReads.require(wholeScopes, .spentIds, "the spent ids of \(scope) were read but not loaded")
    return [:]
  }

  // Reading notices a load did not cover is a loader bug.
  public var notices: [Notice] {
    unloadedReads.require(storedNotices != nil, .notices, "the notices of \(meta.replica) were read but not loaded")
    return (storedNotices ?? []).compactMap(\.read)
  }

  // Reading device rows a load did not cover is a loader bug.
  public var deviceRows: [String: JSON.Object] {
    unloadedReads.require(storedDeviceRows != nil, .deviceRows, "the device rows of \(meta.replica) were read but not loaded")
    return storedDeviceRows ?? [:]
  }

  // The stored notices the load could not decode, which no read shows and no write touches (engine.md §7.6).
  public var unreadNotices: [UnreadNotice] { storedNotices?.compactMap(\.unread) ?? [] }

  // The ids of the notices the person has not dismissed, one that does not decode among them, sorted.
  public var standingNotices: [String] {
    unloadedReads.require(storedNotices != nil, .notices, "the notices of \(meta.replica) were counted but not loaded")
    return (storedNotices ?? []).filter { !$0.isDismissed }.map(\.id).sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }
  }

  // §7.6: one product's notices, but those dismissed (D-17); `unreadNotices` holds the ones no read can decode.
  public func notices(of product: String) -> [Notice] {
    notices.filter { !$0.isDismissed && $0.product.utf8.elementsEqual(product.utf8) }
  }

  // Reading or writing a journal a load did not cover is a loader bug. A push answer's load reads the acts of its entries,
  // and no request or cancellation, since the journal it reads this way holds none.
  public private(set) var journal: Journal {
    get {
      unloadedReads.require(loadedJournal.readJournal != nil, .journal, "the journal of \(meta.replica) was read but not loaded")
      return loadedJournal.readJournal ?? Journal()
    }
    set {
      if case .answering(_, let preimages) = loadedJournal { loadedJournal = .answering(newValue, preimages: preimages) } else { loadedJournal = .whole(newValue) }
    }
  }

  // The preimages a push answer's load read apart from their acts, as this transaction has stepped them, by place.
  var answeredPreimages: [ActPreimage] {
    guard case .answering(_, let preimages) = loadedJournal else { return [] }
    return preimages.values.sorted { $0.place < $1.place }
  }

  // Whether an inverse request of the journal is unsettled, which a load that found none answers without reading the rest.
  var holdsUnsettledRequest: Bool {
    switch loadedJournal {
    case .whole(let journal), .answering(let journal, _): return journal.inverses.contains { $0.state != .settled }
    case .settled: return false
    case .unread:
      unloadedReads.note(.journal, "the journal of \(meta.replica) was read but not loaded")
      return false
    }
  }

  public func cursor(_ scope: ScopeRef) -> CursorRecord? {
    cursors[scope]
  }

  // After every entry the replica holds, read or not, as its outbox stands now.
  public var nextCommitOrder: Int64 { max(unreadCommitOrder, loadedEntries.map(\.entry.commitOrder).max() ?? 0) + 1 }

  // MARK: Writing

  public var batch: ReplicaBatch { ReplicaBatch(writes: writes, events: events, change: change) }

  public mutating func apply(_ write: ReplicaWrite) {
    writes.append(.replica(meta.replica, write))
    note(write)
    switch write {
    case .meta(let meta):
      unloadedReads.invariant(meta.replica.utf8.elementsEqual(self.meta.replica.utf8), "a replica's id changes only by a rename")
      self.meta = meta
    case .rename(let id):
      if isActive { record(.activeReplicaChanged(previous: meta.replica, replica: id)) }
      meta.replica = id
    case .putEntry(let entry):
      unloadedReads.invariant(self.entry(entry.localId).map { $0.commitOrder == entry.commitOrder } ?? true,
                              "\(entry.localId) is another entry's local id, which is unique on the device")
      loadedEntries.removeAll { $0.entry.localId.utf8.elementsEqual(entry.localId.utf8) }
      loadedEntries.insert(IndexedEntry(entry), at: loadedEntries.firstIndex { $0.entry.commitOrder > entry.commitOrder } ?? loadedEntries.endIndex)
    case .patchEntry(let excerpt):
      if let index = loadedEntries.firstIndex(where: { $0.entry.localId.utf8.elementsEqual(excerpt.localId.utf8) }) {
        loadedEntries[index] = IndexedEntry(excerpt.patched(loadedEntries[index].entry))
      } else {
        guard let index = loadedExcerpts.firstIndex(where: { $0.localId.utf8.elementsEqual(excerpt.localId.utf8) }) else {
          unloadedReads.note(.entries, "\(excerpt.localId) was patched but not read")
          break
        }
        loadedExcerpts[index] = excerpt
      }
    case .deleteEntry(let localId): loadedEntries.removeAll { $0.entry.localId.utf8.elementsEqual(localId.utf8) }
    case .putRow(let scope, let row):
      unloadedReads.require(confirmed[scope] != nil || wholeScopes, .rows, "the rows of \(scope) were written but not loaded")
      confirmed[scope, default: Rows()].put(row)
    case .deleteRow(let scope, let key):
      unloadedReads.require(confirmed[scope] != nil || wholeScopes, .rows, "the rows of \(scope) were written but not loaded")
      confirmed[scope, default: Rows()].remove(key)
    case .beginStaging(let scope):
      unloadedReads.invariant(cursors[scope] != nil, "staging of \(scope) begins after its cursor record")
      staging[scope] = Staging()
    case .putStagedRow(let scope, let row):
      guard unloadedReads.invariant(staging[scope] != nil, "\(scope) stages no rows") else { break }
      staging[scope]!.rows.put(row)
    case .deleteStagedRow(let scope, let key):
      guard unloadedReads.invariant(staging[scope] != nil, "\(scope) stages no rows") else { break }
      staging[scope]!.rows.remove(key)
    case .stagingDigest(let scope, let digest):
      guard unloadedReads.invariant(staging[scope] != nil, "\(scope) stages no rows") else { break }
      staging[scope]!.digest = digest
    case .dropStaging(let scope): staging[scope] = nil
    case .swapStaging(let scope):
      guard unloadedReads.invariant(staging[scope] != nil, "\(scope) stages no rows") else { break }
      confirmed[scope] = staging[scope]!.rows
      staging[scope] = nil
    case .putSpent(let scope, let id):
      unloadedReads.require(spent[scope] != nil || wholeScopes, .spentIds, "the spent ids of \(scope) were written but not loaded")
      spent[scope, default: [:]][id.key] = id
    case .putCursor(let scope, let record): cursors[scope] = record
    case .forgetScope(let scope):
      confirmed[scope] = Rows()
      spent[scope] = [:]
      cursors[scope] = nil
      staging[scope] = nil
    case .putKnown(let scope, let kind): known[scope] = kind
    case .deleteKnown(let scope): known[scope] = nil
    case .putAct(let act):
      journal.acts.removeAll { $0.actId.isSameID(as: act.actId) }
      journal.acts.append(act)
    case .deleteAct(let id): journal.acts.removeAll { $0.actId.isSameID(as: id) }
    case .putPreimage(let stored):
      guard case .answering(let read, var preimages) = loadedJournal, preimages[stored.place] != nil else {
        unloadedReads.note(.journal, "a preimage was written apart from its act but not read so")
        break
      }
      loadedJournal = .unread  // the journal lets go of its copy, so the write changes the preimages in place
      preimages[stored.place] = stored
      loadedJournal = .answering(read, preimages: preimages)
    case .putInverse(let request):
      if let index = journal.inverses.firstIndex(where: { $0.requestId.isSameID(as: request.requestId) }) {
        journal.inverses[index] = request
      } else {
        journal.inverses.append(request)
      }
    case .deleteInverse(let id): journal.inverses.removeAll { $0.requestId.isSameID(as: id) }
    case .putCancellation(let cancellation):
      if let index = journal.cancellations.firstIndex(where: { $0.inverseActId.isSameID(as: cancellation.inverseActId) }) {
        journal.cancellations[index] = cancellation
      } else {
        journal.cancellations.append(cancellation)
      }
    case .deleteCancellation(let id): journal.cancellations.removeAll { $0.inverseActId.isSameID(as: id) }
    case .putNotice(let notice):
      if let index = storedNotices?.firstIndex(where: { $0.read?.id.utf8.elementsEqual(notice.id.utf8) == true }) {
        storedNotices?[index] = .read(notice)
      } else {
        storedNotices?.append(.read(notice))
      }
    case .moveNotice(let notice):
      storedNotices?.removeAll { $0.read?.id.utf8.elementsEqual(notice.id.utf8) == true }
      storedNotices?.append(.read(notice))
    case .moveUnreadNotice(let notice), .restoreUnreadNotice(let notice): storedNotices?.append(.unread(notice))
    case .putDeviceRow(let product, let key, let value): storedDeviceRows?[product, default: JSON.Object()][key] = value
    case .deleteDeviceRow(let product, let key): storedDeviceRows?[product]?[key] = nil
    case .deleteDeviceRows(let product): storedDeviceRows?[product] = nil
    case .purgeCaches:
      confirmed = [:]
      spent = [:]
      wholeScopes = true
      cursors = [:]
      staging = [:]
      known = [:]
    }
  }

  public mutating func update(meta change: (inout ReplicaMeta) throws -> Void) rethrows {
    var meta = self.meta
    try change(&meta)
    if meta != self.meta { apply(.meta(meta)) }
  }

  public mutating func update(entry localId: String, _ change: (inout OutboxEntry) throws -> Void) rethrows {
    guard var entry = entry(localId) else {
      unloadedReads.invariant(false, "no entry \(localId)")
      return
    }
    let before = entry
    try change(&entry)
    if entry != before { apply(.putEntry(entry)) }
  }

  // One pass over a whole outbox, retaining each entry's identity, scope and position.
  public mutating func updateEntries(_ update: (inout OutboxEntry) throws -> Void) rethrows {
    unloadedReads.require(entrySelection.all, .entries, "bulk entry updates require the whole outbox")
    for index in loadedEntries.indices {
      let before = loadedEntries[index].entry
      var entry = before
      try update(&entry)
      unloadedReads.invariant(entry.localId.utf8.elementsEqual(before.localId.utf8) && entry.commitOrder == before.commitOrder,
                              "bulk entry updates preserve identity and order")
      guard entry != before else { continue }
      let write = ReplicaWrite.putEntry(entry)
      writes.append(.replica(meta.replica, write))
      note(write, previousEntry: before)
      loadedEntries[index] = IndexedEntry(entry)
    }
  }

  // §7.5 step 2 an acked entry's coverage as it stands: an opted entry's projections each marked covered once its scope
  // covers it, but those in `holding`, joined projections not yet rebased (§7.7), and the entry resolved once wholly
  // covered. True when it resolved.
  @discardableResult
  public mutating func settle(_ localId: String, holding: Set<ScopeRef> = []) throws -> Bool {
    guard let entry = entry(localId) else { return false }
    var marked = entry
    marked.predictions = entry.predictions?.map { projection in
      var projection = projection
      if !holding.contains(projection.scope) && covers(entry, in: projection.scope, at: projection.resultSeq) { projection.covered = true }
      return projection
    }
    if marked.predictions.map({ $0.allSatisfy(\.covered) }) ?? covers(marked) {
      try move(localId, .resolve)
      return true
    }
    if marked != entry { apply(.putEntry(marked)) }
    return false
  }

  // A scope's end, or its leaving the subscription set (§7.5, §7.9): an acked legacy entry of it resolves, and an acked
  // opted entry's projection into it is covered, the entry resolving once every one is.
  public mutating func endProjections(in scope: ScopeRef) throws {
    for entry in ackedEntries(in: scope) {
      guard var predictions = entry.predictions else {
        if entry.scope == scope { try move(entry.localId, .resolve) }
        continue
      }
      for index in predictions.indices where predictions[index].scope == scope { predictions[index].covered = true }
      update(entry: entry.localId) { $0.predictions = predictions }
      try settle(entry.localId)
    }
  }

  // D-17: the product dismisses a notice, which hides it until content folds into it; true iff the replica holds it. A
  // notice the replica does not hold is left alone.
  public mutating func dismiss(notice id: String) -> Bool {
    guard let notice = notices.first(where: { $0.id.utf8.elementsEqual(id.utf8) }) else { return false }
    if !notice.isDismissed { apply(.putNotice(notice.dismissed)) }
    return true
  }

  // §8.1 an entry's move by the machine: a terminal outcome removes it and is reported; a return to ready clears
  // its number and result. `change` is written with the new state, in the same write. An entry the copy does not hold
  // is a planner bug, which throws once a short read is recorded (`UnloadedReads.invariant`).
  @discardableResult
  public mutating func move(_ localId: String, _ event: IntentEvent, to target: IntentNode? = nil,
                            with change: (inout OutboxEntry) -> Void = { _ in }) throws(TransitionError) -> IntentNode {
    guard var entry = entry(localId) else {
      unloadedReads.invariant(false, "no entry \(localId)")
      throw TransitionError(description: "no entry")
    }
    let next = try Machines.intent.transition(from: entry.state, event, to: target)
    switch next {
    case .ended(let outcome):
      apply(.deleteEntry(localId))
      record(.ended(localId: localId, outcome: outcome, event: event, orphanOf: entry.orphanOf))
    case .state(let state):
      entry.state = state
      if state == .ready {
        entry.intent.n = nil
        entry.digest = nil
        entry.resultSeq = nil
        entry.resultEpoch = nil
      }
      change(&entry)
      apply(.putEntry(entry))
    }
    return next
  }

  public mutating func record(_ event: EngineEvent) {
    events.append(event)
  }

  // What a write changes for the views, read before it applies: an entry's records before and after it.
  mutating func note(_ write: ReplicaWrite, previousEntry: OutboxEntry? = nil) {
    switch write {
    case .meta(let meta):
      change.status = true
      change.firstPulls = change.firstPulls || meta.state != self.meta.state
      change.seat = change.seat || isActive && meta.state != self.meta.state
    case .putKnown, .deleteKnown, .putCursor:
      change.status = true
      change.firstPulls = true
    case .putDeviceRow, .deleteDeviceRow, .deleteDeviceRows:
      change.status = true
    case .rename:
      change.replicas = true
      change.seat = change.seat || isActive
    case .purgeCaches:
      change.replicas = true
      change.released = true
    case .putEntry(let entry):
      change.outbox = true
      let previous = previousEntry ?? self.entry(entry.localId)
      for effect in entry.effects() + (previous?.effects() ?? []) { change.touch(effect.scope, effect.deltas.map(\.key)) }
    case .patchEntry(let excerpt):
      change.outbox = true
      for (place, delta) in excerpt.deltas { change.touch(excerpt.scope(of: place), [delta.key]) }
    case .deleteEntry(let localId):
      change.outbox = true
      if let entry = entry(localId) { for effect in entry.effects() { change.touch(effect.scope, effect.deltas.map(\.key)) } }
    case .putRow(let scope, let row): change.touch(scope, [row.key])
    case .deleteRow(let scope, let key): change.touch(scope, [key])
    case .swapStaging(let scope), .forgetScope(let scope):
      change.scopes.insert(scope)
      change.released = true
    case .beginStaging, .dropStaging: change.released = true
    case .putNotice, .moveNotice, .moveUnreadNotice, .restoreUnreadNotice: change.notices = true
    case .putStagedRow, .deleteStagedRow, .stagingDigest, .putSpent: break
    case .putAct, .deleteAct, .putPreimage, .putInverse, .deleteInverse, .putCancellation, .deleteCancellation: change.outbox = true
    }
  }

  // The writes, events and changes so far, handed to the device that holds this replica.
  mutating func drain() -> ReplicaBatch {
    defer {
      writes = []
      events = []
      change = StoreChange()
    }
    return batch
  }
}

// MARK: - The device

// D-3 the device database: its meta, the active replica, and the replicas an Action loaded.
public struct LoadedDevice: Sendable {
  public private(set) var meta: DeviceMeta
  public private(set) var active: String
  public private(set) var replicas: [LoadedReplica]
  public private(set) var writes: [StoreWrite] = []
  public private(set) var events: [EngineEvent] = []
  public private(set) var change = StoreChange()

  public init(meta: DeviceMeta, active: String, replicas: [LoadedReplica]) {
    self.meta = meta
    self.active = active
    self.replicas = replicas.map { replica in
      var marked = replica
      marked.isActive = replica.id.utf8.elementsEqual(active.utf8)
      return marked
    }
  }

  // §8.2 a store's first launch: its one replica, active from the start, so no change of the active replica is announced.
  public static func launching(_ meta: ReplicaMeta) -> LoadedDevice {
    var device = LoadedDevice(meta: DeviceMeta(), active: meta.replica, replicas: [])
    device.add(meta)
    device.writes.append(.device(DeviceMeta(), active: meta.replica))
    return device
  }

  public func replica(_ id: String) -> LoadedReplica? {
    replicas.first { $0.id.utf8.elementsEqual(id.utf8) }
  }

  public var activeReplica: LoadedReplica {
    guard let replica = replica(active) else { preconditionFailure("the active replica \(active) was not loaded") }
    return replica
  }

  public var anon: LoadedReplica? { replicas.first { $0.meta.state == .anon } }

  // §2.5: an outbox entry, a notice, a reversible act, an inverse request or a cancellation of any replica on the device
  // carries the gesture id.
  public func carries(gestureId: String) -> Bool {
    replicas.contains { replica in
      replica.outbox.contains { $0.gestureId.utf8.elementsEqual(gestureId.utf8) }
        || (replica.notices.map(\.id) + replica.unreadNotices.compactMap(\.id)).contains {
          Notice.gestureId(ofNotice: $0)?.utf8.elementsEqual(gestureId.utf8) == true
        }
        || replica.journal.carries(gestureId: gestureId)
    }
  }

  public func dormant(of account: String) -> LoadedReplica? {
    replicas.first { $0.meta.state == .dormant && $0.meta.account?.utf8.elementsEqual(account.utf8) == true }
  }

  // Runs a replica planner on one replica; its writes and events join the device's in order. A re-identify inside it
  // keeps the device's active replica pointing at it: the store names the active replica by its handle (§2.5).
  @discardableResult
  public mutating func modify<T>(_ id: String, _ body: (inout LoadedReplica) throws -> T) rethrows -> T {
    guard let index = replicas.firstIndex(where: { $0.id.utf8.elementsEqual(id.utf8) }) else { preconditionFailure("no replica \(id)") }
    defer {
      let batch = replicas[index].drain()
      writes += batch.writes
      events += batch.events
      change.merge(batch.change)
      if replicas[index].isActive { active = replicas[index].id }
    }
    return try body(&replicas[index])
  }

  public var batch: ReplicaBatch { ReplicaBatch(writes: writes, events: events, change: change) }

  // A change of the active replica is announced (§7.12).
  public mutating func setMeta(_ meta: DeviceMeta, active: String) {
    guard meta != self.meta || !active.utf8.elementsEqual(self.active.utf8) else { return }
    if !active.utf8.elementsEqual(self.active.utf8) {
      events.append(.activeReplicaChanged(previous: self.active, replica: active))
      change.seat = true
      for index in replicas.indices { replicas[index].isActive = replicas[index].id.utf8.elementsEqual(active.utf8) }
    }
    self.meta = meta
    self.active = active
    writes.append(.device(meta, active: active))
    change.replicas = true
  }

  public mutating func add(_ meta: ReplicaMeta) {
    writes.append(.createReplica(meta))
    var fresh = LoadedReplica.fresh(meta)
    fresh.isActive = meta.replica.utf8.elementsEqual(active.utf8)
    replicas.append(fresh)
    change.replicas = true
  }

  public mutating func remove(_ id: String) {
    writes.append(.deleteReplica(id))
    replicas.removeAll { $0.id.utf8.elementsEqual(id.utf8) }
    change.replicas = true
    change.released = true
  }

  public mutating func record(_ event: EngineEvent) {
    events.append(event)
  }
}

// MARK: - The whole-store JSON form (corpus/README.md "Client steps")

extension LoadedReplica {
  public init(json: JSON, registry: Registry) throws {
    let object = try json.asObject()
    let scoped = { (name: String) throws -> [(ScopeRef, JSON)] in
      try (object[name]?.asObject().members ?? []).map { (try ScopeRef($0.key), $0.value) }
    }
    var staging: [ScopeRef: Staging] = [:]
    for (scope, staged) in try scoped("staging") {
      staging[scope] = Staging(
        digest: try ScopeDigest(hex: staged.member("digest").asString()),
        rows: Rows(try staged.member("rows").asArray().map { try Row(json: $0) }))
    }
    // A stored notice that does not decode is kept apart, as stored (§7.6).
    let notices = try (object["notices"]?.asArray() ?? []).map { stored -> StoredNotice in
      guard let notice = try? Notice(json: stored, registry: registry) else {
        return .unread(UnreadNotice(id: try? stored["id"]?.asString(), stored: stored))
      }
      return .read(notice)
    }
    self.init(
      meta: try ReplicaMeta(json: object.member("meta")),
      outbox: try object["outbox"]?.asArray().map { IndexedEntry(try OutboxEntry(json: $0)) } ?? [],
      confirmed: Dictionary(uniqueKeysWithValues: try scoped("confirmed").map { ($0.0, Rows(try $0.1.asArray().map { try Row(json: $0) })) }),
      staging: staging,
      spent: Dictionary(uniqueKeysWithValues: try scoped("spentIds").map { scope, ids in
        (scope, Dictionary(uniqueKeysWithValues: try ids.asArray().map { try SpentID(json: $0) }.map { ($0.key, $0) }))
      }),
      cursors: Dictionary(uniqueKeysWithValues: try scoped("cursors").map { ($0.0, try CursorRecord(json: $0.1)) }),
      known: Dictionary(uniqueKeysWithValues: try scoped("known").map { scope, kind in
        guard let known = KnownKind(rawValue: try kind.asString()) else { throw JSONError.shape("not a known-scope kind") }
        return (scope, known)
      }),
      notices: notices, deviceRows: try JSON.map(object["device"]) { try $0.asObject() },
      journal: .whole(Journal(
        acts: try (object["journal"]?.asArray() ?? []).map { (act: JSON) throws -> ReversibleAct in try ReversibleAct(json: act) },
        inverses: try (object["inverses"]?.asArray() ?? []).map { (request: JSON) throws -> InverseRequest in try InverseRequest(json: request) },
        cancellations: try (object["cancellations"]?.asArray() ?? []).map { (receipt: JSON) throws -> CancellationReceipt in
          try CancellationReceipt(json: receipt)
        })),
      wholeScopes: true)
  }

  // Empty parts are left out; rows sort by record, the outbox by commit order, notices in the order they were written.
  public var json: JSON {
    var object: JSON.Object = ["meta": meta.json]
    let byScope = { (map: [ScopeRef: JSON]) -> JSON? in
      map.isEmpty ? nil : .object(JSON.Object(uniqueKeysWithValues: map.map { ($0.key.text, $0.value) }))
    }
    object["confirmed"] = byScope(confirmed.compactMapValues { $0.all.isEmpty ? nil : .array($0.all.map(\.json)) })
    object["spentIds"] = byScope(spent.compactMapValues { $0.isEmpty ? nil : .array($0.values.sorted { $0.key < $1.key }.map(\.json)) })
    object["cursors"] = byScope(cursors.mapValues(\.json))
    object["staging"] = byScope(staging.mapValues { ["digest": .string($0.digest.hex), "rows": .array($0.rows.all.map(\.json))] })
    object["known"] = byScope(known.mapValues { .string($0.rawValue) })
    object["outbox"] = outbox.isEmpty ? nil : .array(outbox.map(\.json))
    let notices = (storedNotices ?? []).compactMap { $0.read?.storedJSON ?? $0.unread?.stored }
    object["notices"] = notices.isEmpty ? nil : .array(notices)
    let device = deviceRows.compactMapValues { $0.isEmpty ? nil : JSON.object($0) }
    object["device"] = JSON.object(from: device) { $0 }
    let stored = journal.json
    object["journal"] = stored.acts.isEmpty ? nil : .array(stored.acts)
    object["inverses"] = stored.inverses.isEmpty ? nil : .array(stored.inverses)
    object["cancellations"] = stored.cancellations.isEmpty ? nil : .array(stored.cancellations)
    return .object(object)
  }
}

extension LoadedDevice {
  public init(json: JSON, registry: Registry) throws {
    self.init(
      meta: try DeviceMeta(json: json["meta"]),
      active: try json.member("active").asString(),
      replicas: try json.member("replicas").asArray().map { try LoadedReplica(json: $0, registry: registry) })
  }

  public var json: JSON {
    var object: JSON.Object = [
      "active": .string(active),
      "replicas": .array(replicas.sorted { $0.id.utf8.lexicographicallyPrecedes($1.id.utf8) }.map(\.json)),
    ]
    if meta != DeviceMeta() { object["meta"] = meta.json }
    return .object(object)
  }
}
