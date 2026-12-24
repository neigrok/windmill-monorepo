import Foundation
import GRDB
import SyncAPI
import SyncCore
import SyncReplica

// `StoreTransaction`: an open transaction as the rest of the engine sees it, naming no GRDB type and no handle. Its loaders
// build the working copies planners change; its queries serve the readers. Each finds a replica by its id once, then
// reads by its handle. The cursors, staging digests, known scopes and device rows of a replica are always loaded whole,
// its device rows decoded once a transaction;
// rows only as a planner's read set names them, and outbox entries whole or as its entry selection names them, each
// found by its local id and decoded and indexed by record once a transaction. The journal loads whole, with the entries
// it names, for a planner that reads it; a commit's load reads its inverse requests and the rest only where one is
// unsettled; a reader's load leaves it, so a read costs the same whatever the journal holds. A legacy entry is found in a
// scope by its own columns, an opted one by its projections (`outbox_projection`).

// The active replica's row and the account it is bound to, accounts compared byte for byte (§9.1).
public struct ActiveSeat: Hashable, Sendable {
  let handle: Int64
  let account: [UInt8]?

  init(handle: Int64, account: String?) {
    self.handle = handle
    self.account = account.map { Array($0.utf8) }
  }
}

public struct StoreTransaction {
  let db: Database
  let registry: Registry
  // How a push result restamps a later entry over this SQLite (`RestampWrite`).
  var restampWrite = RestampWrite.whole
  // Each outbox entry decoded and indexed by record, by its local id's bytes.
  let decodedEntries = Decoded<[UInt8], IndexedEntry>()
  // Each replica's device rows, decoded whole.
  let decodedDeviceRows = Decoded<ReplicaHandle, [String: JSON.Object]>()
  // What this transaction's planners read that their loads left out (`StoreError.unloaded`).
  var unloadedReads = UnloadedReads()

  // A planner's work in this transaction, failed as `StoreError.unloaded` once any planner read what its load left out,
  // whatever the work answered or threw, so nothing it planned is written. What it loaded traps on such a read after.
  func failingOnUnloadedReads<T>(_ work: () throws -> T) throws -> T {
    defer { unloadedReads.close() }
    let value: T
    do {
      value = try work()
    } catch {
      try checkLoads()
      throw error
    }
    try checkLoads()
    return value
  }

  // `work` over this transaction, its loads reporting apart: a read of what they left out fails `work` alone, as
  // `StoreError.unloaded`, and the rest of the transaction stands, as it would beside any error `work` throws.
  public func isolatingUnloadedReads<T>(_ work: (StoreTransaction) throws -> T) throws -> T {
    var isolated = self
    isolated.unloadedReads = UnloadedReads()
    return try isolated.failingOnUnloadedReads { try work(isolated) }
  }

  // Throws `StoreError.unloaded` once any planner read what its load left out.
  func checkLoads() throws {
    if let part = unloadedReads.part { throw StoreError.unloaded(part) }
  }

  // MARK: Device and replicas

  public func deviceMeta() throws -> (meta: DeviceMeta, active: String)? {
    guard let device = try GRDB.Row.fetchOne(db, sql: """
      SELECT fork_guard, pending_sign_in, replica.id AS active FROM device JOIN replica ON replica.handle = device.active_replica
      """) else { return nil }
    return (DeviceMeta(forkGuard: device["fork_guard"], pendingSignIn: device["pending_sign_in"]), device["active"])
  }

  public func activeReplica() throws -> String {
    guard let device = try deviceMeta() else { throw StoreError.noDevice }
    return device.active
  }

  // §7.12 the active replica's handle, which a re-identify leaves alone, and the account it is bound to. A handle a deleted
  // replica held is given to the next replica, so the engine counts each change of the seat rather than keep this.
  public func activeSeat() throws -> ActiveSeat {
    guard let seat = try GRDB.Row.fetchOne(db, sql: """
      SELECT replica.handle, replica.account FROM device JOIN replica ON replica.handle = device.active_replica
      """) else { throw StoreError.noDevice }
    return ActiveSeat(handle: seat["handle"], account: seat["account"])
  }

  public func replicaIDs() throws -> [String] {
    try String.fetchAll(db, sql: "SELECT id FROM replica ORDER BY handle")
  }

  // One replica with the rows `reads` names and the outbox entries `entries` names; `notices` loads its notices too, and
  // `journal` what it names of the journal, with the entries that names. The device rows come whole, for a planner. One may
  // hold a photo, so a read leaves them and asks for those it needs by key (`deviceRow`, `deviceRows(_:product:prefix:)`).
  public func replica(_ id: String, reads: [ScopeRef: RowSelection] = [:], entries selection: EntrySelection = .every,
                      notices: Bool = false, deviceRows: Bool = true, journal readsJournal: JournalSelection = .whole) throws -> LoadedReplica? {
    guard let (handle, meta, journaled) = try record(of: id) else { return nil }
    let answering: Set<RecordAddress>? = if case .answering(let records) = readsJournal, journaled, try !holdsRequests(handle) { records } else { nil }
    let journal = try answering == nil ? self.journal(of: handle, readsJournal, journaled: journaled) : .unread
    var entries = selection
    entries.localIds.formUnion(journal.namedLocalIds)
    var reads = reads
    // §7.5 step 2: a settle that covers a joined projection (§7.7 joined predictions) reads the records queued entries write
    // in its scope, with those entries, so it rebases them; any other settle reads nothing more.
    for covered in selection.covered where !selection.all {
      let queued = try joinedQueuedKeys(of: handle, covered)
      if !queued.isEmpty { reads[covered.scope] = (reads[covered.scope] ?? RowSelection()).union(RowSelection(keys: queued)) }
    }
    let cursors = try cursors(of: handle)
    var confirmed: [ScopeRef: Rows] = [:]
    var visibleBounds: [ScopeRef: [String: Int]] = [:]
    var spent: [ScopeRef: [RecordKey: SpentID]] = [:]
    for (scope, selection) in reads {
      confirmed[scope] = try rows(.confirmed, of: handle, in: scope, selection)
      for type in selection.counts { visibleBounds[scope, default: [:]][type] = try visibleBound(of: type, of: handle, in: scope) }
      spent[scope] = try spentIDs(of: handle, in: scope)
    }
    var staging: [ScopeRef: Staging] = [:]
    for (scope, digest) in cursors.staging {
      staging[scope] = Staging(digest: digest, rows: try rows(.staging, of: handle, in: scope, reads[scope] ?? RowSelection()))
    }
    var outbox = try self.outbox(of: handle, entries, touching: reads)
    var loadedJournal = journal
    if let answering {
      let answered = outbox.read.map(\.entry).filter { $0.state == .sent && $0.n.map(entries.numbered.contains) == true }
      let acts = try self.acts(of: handle, sourcing: answered.map(\.localId))
      let read = Journal(acts: acts)
      entries.localIds.formUnion(read.namedLocalIds)
      outbox = try self.outbox(of: handle, entries, touching: reads)
      let rows = try preimages(of: handle, at: answering, besides: Set(acts.map(\.actId)))
      loadedJournal = .answering(read, preimages: Dictionary(rows.map { ($0.place, $0) }) { first, _ in first })
    }
    let stored = notices ? try self.notices(of: handle) : nil
    return LoadedReplica(
      meta: meta, outbox: outbox.read, excerpts: try outbox.excerpted.map { try excerpt($0.localId, at: entries.records, guarded: $0.guarded) }, entries: entries,
      unreadCommitOrder: outbox.unreadCommitOrder, leftReadyUnread: outbox.leftReadyUnread,
      projectionTargets: entries.projectionTargets ? try projectionTargets(of: handle) : [], confirmed: confirmed,
      visibleBounds: visibleBounds, staging: staging, spent: spent, cursors: cursors.records, known: try known(of: handle),
      notices: stored, deviceRows: deviceRows ? try self.deviceRows(of: handle) : nil, journal: loadedJournal, wholeScopes: false,
      isActive: try isActive(handle), unloadedReads: unloadedReads)
  }

  // K-3 what `selection` names of a replica's journal, each record by its id; `journaled` is the replica row's word that
  // the journal holds any.
  func journal(of handle: ReplicaHandle, _ selection: JournalSelection, journaled: Bool) throws -> LoadedJournal {
    guard selection != .unread else { return .unread }
    guard journaled else { return .whole(Journal()) }
    let records = { (table: String, column: String, id: String) throws -> [JSON] in
      try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT \(column) FROM \(table) WHERE replica = ? ORDER BY \(id)"), arguments: [handle.value])
        .map { (record: GRDB.Row) throws -> JSON in try Blob.json(record[column]) }
    }
    let inverses = try records("inverse_request", "request", "request_id").map { (json: JSON) throws -> InverseRequest in try InverseRequest(json: json, unknown: .ignored) }
    if selection == .whereUnsettled && inverses.allSatisfy({ $0.state == .settled }) { return .settled }
    return .whole(Journal(
      acts: try acts(try String.fetchAll(db.cachedStatement(sql: "SELECT act_id FROM reversible_act WHERE replica = ? ORDER BY act_id"),
                                         arguments: [handle.value])),
      inverses: inverses,
      cancellations: try records("cancellation", "receipt", "inverse_act_id").map { (json: JSON) throws -> CancellationReceipt in
        try CancellationReceipt(json: json, unknown: .ignored)
      }))
  }

  // The acts of `actIds`, in their order, each its head with every source's preimages in their places.
  func acts(_ actIds: [String]) throws -> [ReversibleAct] {
    try actIds.map { actId in
      guard let head = try Data.fetchOne(db.cachedStatement(sql: "SELECT act FROM reversible_act WHERE act_id = ?"), arguments: [actId]) else {
        throw StoreError.corrupt("act \(actId)")
      }
      var act = try ReversibleAct(json: Blob.json(head), unknown: .ignored)
      var preimages: [String: [Preimage]] = [:]
      for record in try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT local_id, preimage FROM act_preimage WHERE act_id = ? ORDER BY local_id, ordinal"),
                                          arguments: [actId]) {
        preimages[record["local_id"], default: []].append(try Preimage(json: Blob.json(record["preimage"]), unknown: .ignored))
      }
      for index in act.sourceEntries.indices { act.sourceEntries[index].preimages = preimages[act.sourceEntries[index].localId] ?? [] }
      return act
    }
  }

  // The acts any of `localIds` is a source of, found through `act_source`, in act id order.
  func acts(of handle: ReplicaHandle, sourcing localIds: [String]) throws -> [ReversibleAct] {
    var actIds: Set<String> = []
    for localId in localIds {
      actIds.formUnion(try String.fetchAll(db.cachedStatement(sql: """
        SELECT act_source.act_id FROM act_source JOIN reversible_act USING (act_id) WHERE act_source.local_id = ? AND reversible_act.replica = ?
        """), arguments: [localId, handle.value]))
    }
    return try acts(actIds.sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) })
  }

  // Each preimage of an act but `besides` that reads one of `records`, found through `act_preimage`'s record index, with
  // the commit order of its source entry while that entry stands.
  func preimages(of handle: ReplicaHandle, at records: Set<RecordAddress>, besides actIds: Set<String>) throws -> [ActPreimage] {
    var found: [ActPreimage] = []
    for record in records {
      for row in try GRDB.Row.fetchAll(db.cachedStatement(sql: """
        SELECT act_preimage.act_id, act_preimage.local_id, act_preimage.ordinal, act_preimage.preimage, outbox.commit_order
        FROM act_preimage JOIN reversible_act USING (act_id) LEFT JOIN outbox ON outbox.local_id = act_preimage.local_id
        WHERE act_preimage.scope = ? AND act_preimage.type = ? AND act_preimage.id = ? AND reversible_act.replica = ?
        ORDER BY act_preimage.act_id, act_preimage.local_id, act_preimage.ordinal
        """), arguments: [record.scope.text, record.key.type, record.key.id.text, handle.value]) where !actIds.contains(row["act_id"]) {
        found.append(ActPreimage(actId: row["act_id"], localId: row["local_id"], ordinal: row["ordinal"], sourceCommitOrder: row["commit_order"],
                                 preimage: try Preimage(json: Blob.json(row["preimage"]), unknown: .ignored)))
      }
    }
    return found
  }

  // Whether the replica's journal holds an inverse request or a cancellation, which a push answer reads it whole for.
  func holdsRequests(_ handle: ReplicaHandle) throws -> Bool {
    try Bool.fetchOne(db.cachedStatement(sql: """
      SELECT EXISTS (SELECT 1 FROM inverse_request WHERE replica = ?1) OR EXISTS (SELECT 1 FROM cancellation WHERE replica = ?1)
      """), arguments: [handle.value]) == true
  }

  // Every replica with its notices and what `entries` names of its outbox: what the lifecycle planners read. `rows` loads
  // every row and every entry too.
  public func device(rows: Bool = false, entries: EntrySelection = .every) throws -> LoadedDevice {
    guard let device = try deviceMeta() else { throw StoreError.noDevice }
    let replicas = try replicaIDs().map { id in
      rows ? try wholeReplica(id) : try replica(id, entries: entries, notices: true)!
    }
    return LoadedDevice(meta: device.meta, active: device.active, replicas: replicas)
  }

  // Everything one replica holds, every row included.
  func wholeReplica(_ id: String) throws -> LoadedReplica {
    guard let (handle, meta, journaled) = try record(of: id) else { throw StoreError.noReplica(id) }
    let cursors = try cursors(of: handle)
    var confirmed: [ScopeRef: Rows] = [:]
    for (scope, rows) in try Dictionary(grouping: allRows(.confirmed, of: handle), by: \.scope) { confirmed[scope] = Rows(rows.map(\.row)) }
    var staging: [ScopeRef: Staging] = [:]
    let staged = try Dictionary(grouping: allRows(.staging, of: handle), by: \.scope)
    for (scope, digest) in cursors.staging { staging[scope] = Staging(digest: digest, rows: Rows((staged[scope] ?? []).map(\.row))) }
    var spent: [ScopeRef: [RecordKey: SpentID]] = [:]
    for record in try GRDB.Row.fetchAll(db, sql: "SELECT scope, type, id, born, seq FROM spent WHERE replica = ?", arguments: [handle.value]) {
      let id = try spentID(record)
      spent[try ScopeRef(record["scope"] as String), default: [:]][id.key] = id
    }
    let stored = try notices(of: handle)
    return LoadedReplica(
      meta: meta, outbox: try outbox(of: handle), confirmed: confirmed, staging: staging, spent: spent, cursors: cursors.records,
      known: try known(of: handle), notices: stored, deviceRows: try deviceRows(of: handle),
      journal: try journal(of: handle, .whole, journaled: journaled), wholeScopes: true, isActive: try isActive(handle),
      unloadedReads: unloadedReads)
  }

  public func holdsScope(_ scope: ScopeRef, in id: String) throws -> Bool {
    guard let (handle, _, _) = try record(of: id) else { throw StoreError.noReplica(id) }
    for table in ["row_set", "spent", "cursor", "known_scope", "outbox"] {
      let active = table == "row_set" ? " AND role IS NOT NULL" : ""
      if try Bool.fetchOne(db, sql: "SELECT EXISTS(SELECT 1 FROM \(table) WHERE replica = ? AND scope = ?\(active))",
                          arguments: [handle.value, scope.text]) == true { return true }
    }
    return try Bool.fetchOne(db, sql: """
      SELECT EXISTS(SELECT 1 FROM outbox_projection JOIN outbox USING (local_id) WHERE outbox_projection.scope = ? AND outbox.replica = ?)
      """, arguments: [scope.text, handle.value]) == true
  }

  public func meta(of id: String) throws -> ReplicaMeta? {
    try record(of: id)?.meta
  }

  // The replica's entries in each state, counted from the outbox's state index (`outbox_state`), which covers the count:
  // no row of an entry is read, at any size of the outbox. The index is written with each entry, in its transaction.
  public func outboxTally(of id: String) throws -> OutboxTally {
    guard let handle = try handle(of: id) else { throw StoreError.noReplica(id) }
    var counts: [EntryState: Int] = [:]
    for record in try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT state, COUNT(*) AS entries FROM outbox WHERE replica = ? GROUP BY state"),
                                        arguments: [handle.value]) {
      guard let state = EntryState(rawValue: record["state"]) else { throw StoreError.corrupt("entry state") }
      counts[state] = record["entries"]
    }
    return OutboxTally(held: counts[.held] ?? 0, ready: counts[.ready] ?? 0, sent: counts[.sent] ?? 0, acked: counts[.acked] ?? 0)
  }

  // When the replica's next held entry is due for release, nil while none is held: the release timer's wait, found through
  // the outbox's state index, no entry decoded.
  public func nextRelease(of id: String) throws -> Int64? {
    try Int64.fetchOne(db.cachedStatement(sql: """
      SELECT MIN(release_at) FROM outbox WHERE replica = (SELECT handle FROM replica WHERE id = ?) AND state = 'held'
      """), arguments: [id])
  }

  // The records the replica's queued entries write in the scope `covered` settles, while an acked command with a write map
  // has a projection there this settle covers; none otherwise, read through the projection index alone.
  func joinedQueuedKeys(of handle: ReplicaHandle, _ covered: CoveredEntries) throws -> Set<RecordKey> {
    let joined = try Bool.fetchOne(db.cachedStatement(sql: """
      SELECT EXISTS (SELECT 1 FROM outbox_projection JOIN outbox USING (local_id)
        WHERE outbox_projection.scope = ? AND outbox_projection.covered = 0 AND outbox_projection.result_seq <= ?
          AND outbox.replica = ? AND outbox.state = 'acked' AND outbox.result_epoch = ? AND outbox.write_targets IS NOT NULL)
      """), arguments: [covered.scope.text, covered.cleanSeq, handle.value, covered.epoch]) == true
    return joined ? try queuedKeys(of: handle, in: covered.scope) : []
  }

  // The records the replica's queued entries, held or ready, write in `scope`, found through `outbox_touch`.
  func queuedKeys(of handle: ReplicaHandle, in scope: ScopeRef) throws -> Set<RecordKey> {
    let rows = try GRDB.Row.fetchAll(db.cachedStatement(sql: """
      SELECT DISTINCT outbox_touch.type, outbox_touch.id FROM outbox_touch JOIN outbox USING (local_id)
      WHERE outbox_touch.scope = ? AND outbox.replica = ? AND outbox.state IN ('held', 'ready')
      """), arguments: [scope.text, handle.value])
    return Set(try rows.map { RecordKey($0["type"] as String, try RecordID(text: $0["id"])) })
  }

  // §7.7 joined predictions: the rows of each joined scope a push answer names that its queued entries write, in the
  // scope its minted record governed or in the joined one, so the acknowledgement that finds the joined projection covered
  // rebases it.
  public func joinedReads(of id: String, _ scopes: [(minted: ScopeRef, joined: ScopeRef)]) throws -> [ScopeRef: RowSelection] {
    guard !scopes.isEmpty, let handle = try handle(of: id) else { return [:] }
    var reads: [ScopeRef: RowSelection] = [:]
    for (minted, joined) in scopes {
      let keys = try queuedKeys(of: handle, in: minted).union(queuedKeys(of: handle, in: joined))
      reads[joined] = (reads[joined] ?? RowSelection()).union(RowSelection(keys: keys))
    }
    return reads
  }

  // How many gestures the replica's unsent entries, ready or sent, belong to: each one found through the state index, and
  // its gesture id read from its row, no entry decoded.
  public func unsentGestures(of id: String) throws -> Int {
    guard let handle = try handle(of: id) else { throw StoreError.noReplica(id) }
    return try Int.fetchOne(db.cachedStatement(sql: """
      SELECT COUNT(DISTINCT gesture_id) FROM outbox WHERE replica = ? AND state IN ('ready', 'sent')
      """), arguments: [handle.value]) ?? 0
  }

  // The replica of `id`: its handle, which every other table names it by, and its meta.
  func record(of id: String) throws -> (handle: ReplicaHandle, meta: ReplicaMeta, journaled: Bool)? {
    guard let record = try GRDB.Row.fetchOne(db.cachedStatement(sql: "SELECT * FROM replica WHERE id = ?"), arguments: [id]) else { return nil }
    guard let state = ReplicaMeta.State(rawValue: record["state"]) else { throw StoreError.corrupt("replica state") }
    var meta = ReplicaMeta(replica: id, state: state, account: record["account"])
    meta.nextN = record["next_n"]
    guard let counter = UInt32(exactly: record["hlc_counter"] as Int64) else { throw StoreError.corrupt("hlc counter") }
    meta.hlc = HLC(ms: record["hlc_ms"], counter: counter)
    meta.hlcHigh = try Stamp(record["hlc_high"] as String)
    meta.admittedHigh = try Stamp(record["admitted_high"] as String)
    meta.serverOffsetMs = record["server_offset_ms"]
    meta.offset = ServerOffset(
      samples: try Blob.json(record["offset_samples"]).asArray().map { try ServerOffset.Sample(json: $0, unknown: .ignored) },
      clockReading: try (record["clock_reading"] as Data?).map { try ClockReading(json: Blob.json($0), unknown: .ignored) })
    meta.serverEpoch = record["server_epoch"]
    meta.ackThrough = record["ack_through"]
    meta.authPaused = record["auth_paused"]
    return (ReplicaHandle(value: record["handle"]), meta, record["journaled"])
  }

  func isActive(_ handle: ReplicaHandle) throws -> Bool {
    try Int64.fetchOne(db.cachedStatement(sql: "SELECT active_replica FROM device WHERE id = 1")) == handle.value
  }

  func outbox(of handle: ReplicaHandle) throws -> [IndexedEntry] {
    try entries(String.fetchAll(db.cachedStatement(sql: "SELECT local_id FROM outbox WHERE replica = ? ORDER BY commit_order"),
                                arguments: [handle.value]))
  }

  // The entries `selection` names, each found through an index by its local id alone; the queued entries only the records
  // a push answer names name, which it reads at those records alone (`excerpt`) where it restamps in place, and whole
  // otherwise; and the highest commit order among those left unread whole, above every one read.
  func outbox(of handle: ReplicaHandle, _ selection: EntrySelection, touching reads: [ScopeRef: RowSelection]) throws
    -> (read: [IndexedEntry], excerpted: [(localId: String, guarded: Bool)], unreadCommitOrder: Int64, leftReadyUnread: Bool) {
    if selection.all { return (try outbox(of: handle), [], 0, false) }
    var named: [[UInt8]: (localId: String, queued: Bool, guarded: Bool)] = [:]
    for record in selection.records {
      for table in ["outbox_touch", "outbox_guard"] {
        for row in try GRDB.Row.fetchAll(db.cachedStatement(sql: """
          SELECT outbox.local_id, outbox.state IN ('held', 'ready') AS queued FROM \(table) JOIN outbox USING (local_id)
          WHERE \(table).scope = ? AND \(table).type = ? AND \(table).id = ? AND outbox.replica = ?
          """), arguments: [record.scope.text, record.key.type, record.key.id.text, handle.value]) {
          let localId: String = row["local_id"]
          let guarded = table == "outbox_guard" || named[Array(localId.utf8)]?.guarded == true
          named[Array(localId.utf8)] = (localId, row["queued"], guarded)
        }
      }
    }
    var queries: [(sql: String, arguments: StatementArguments)] = []
    var leftReadyUnread = false
    var read: [[UInt8]: String] = [:]
    if let numbering = selection.numbering {
      queries.append(("SELECT local_id FROM outbox WHERE replica = ? AND state IN ('sent', 'held')", [handle.value]))
      queries.append(("SELECT local_id FROM outbox WHERE replica = ? AND orphan_of IS NOT NULL", [handle.value]))
      // §7.4 a request ends at its first command entry, which goes or is held back, so numbering reads the ready entries
      // through that one, `numbering` at most; a walk past them finds the load short and plans over every entry.
      let next: [GRDB.Row]
      do {
        next = try GRDB.Row.fetchAll(db.cachedStatement(sql: """
          SELECT local_id, json_type(CAST(intent AS TEXT), '$.cmd') IS NOT NULL AS command FROM outbox
          WHERE replica = ? AND state = 'ready' ORDER BY commit_order LIMIT ?
          """), arguments: [handle.value, numbering + 1])
      } catch let error as DatabaseError where error.isMalformedJSON {
        throw StoreError.corrupt("a ready entry's intent")
      }
      let through = next.prefix(numbering).firstIndex { $0["command"] as Bool }.map { $0 + 1 } ?? min(next.count, numbering)
      let ready = next.prefix(through).map { $0["local_id"] as String }
      leftReadyUnread = next.count > through
      for localId in ready { read[Array(localId.utf8)] = localId }
      // §7.7 joined predictions: an acked command with a retained target and a projection no cursor covers yet holds back
      // the ready entries that carry what it predicted there, so numbering reads those that touch a record a ready entry
      // it reads touches.
      if !ready.isEmpty {
        queries.append(("""
          SELECT DISTINCT outbox.local_id FROM outbox_touch AS ready CROSS JOIN outbox_touch AS acked
            ON acked.scope = ready.scope AND acked.type = ready.type AND acked.id = ready.id
          CROSS JOIN outbox ON outbox.local_id = acked.local_id
          WHERE ready.local_id IN (SELECT value FROM json_each(?)) AND outbox.replica = ? AND outbox.state = 'acked'
            AND outbox.write_targets IS NOT NULL
            AND EXISTS (SELECT 1 FROM outbox_projection WHERE outbox_projection.local_id = outbox.local_id AND outbox_projection.covered = 0)
          """, [JSON.array(ready.map { .string($0) }).jcsText, handle.value]))
      }
    }
    for (scope, rows) in reads {
      if rows.all { queries += Self.entries(in: scope, of: handle) }
      for key in rows.keys {
        queries.append(("""
          SELECT outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)
          WHERE outbox_touch.scope = ? AND outbox_touch.type = ? AND outbox_touch.id = ? AND outbox.replica = ?
          """, [scope.text, key.type, key.id.text, handle.value]))
      }
      for type in rows.types {
        queries.append(("""
          SELECT DISTINCT outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)
          WHERE outbox_touch.scope = ? AND outbox_touch.type = ? AND outbox.replica = ?
          """, [scope.text, type, handle.value]))
      }
    }
    if selection.heldGestures {
      queries.append(("""
        SELECT gesture.local_id FROM outbox AS held JOIN outbox AS gesture USING (gesture_id)
        WHERE held.replica = ?1 AND held.state = 'held' AND gesture.replica = ?1
        """, [handle.value]))
    }
    if selection.acked {
      queries.append(("SELECT local_id FROM outbox WHERE replica = ? AND state = 'acked'", [handle.value]))
    }
    for localId in selection.localIds {
      queries.append(("SELECT local_id FROM outbox WHERE replica = ? AND local_id = ?", [handle.value, localId]))
    }
    for n in selection.numbered {
      queries.append(("SELECT local_id FROM outbox WHERE replica = ? AND state = 'sent' AND n = ?", [handle.value, n]))
    }
    for covered in selection.covered {
      queries.append(("""
        SELECT local_id FROM outbox WHERE replica = ? AND scope = ? AND state = 'acked' AND result_epoch = ? AND result_seq <= ?
          AND predictions IS NULL
        ORDER BY commit_order LIMIT ?
        """, [handle.value, covered.scope.text, covered.epoch, covered.cleanSeq, covered.limit]))
      queries.append(("""
        SELECT outbox.local_id FROM outbox_projection JOIN outbox USING (local_id)
        WHERE outbox_projection.scope = ? AND outbox_projection.covered = 0 AND outbox_projection.result_seq <= ?
          AND outbox.replica = ? AND outbox.state = 'acked' AND outbox.result_epoch = ?
        ORDER BY outbox.commit_order LIMIT ?
        """, [covered.scope.text, covered.cleanSeq, handle.value, covered.epoch, covered.limit]))
    }
    for scope in selection.scopes { queries += Self.entries(in: scope, of: handle) }
    for query in queries {
      for localId in try String.fetchAll(db.cachedStatement(sql: query.sql), arguments: query.arguments) {
        read[Array(localId.utf8)] = localId
      }
    }
    var excerpted: [(localId: String, guarded: Bool)] = []
    for (bytes, found) in named where read[bytes] == nil {
      if found.queued && restampWrite == .inPlace { excerpted.append((found.localId, found.guarded)) } else { read[bytes] = found.localId }
    }
    let highest = try GRDB.Row.fetchAll(
      db.cachedStatement(sql: "SELECT local_id, commit_order FROM outbox WHERE replica = ? ORDER BY commit_order DESC LIMIT ?"),
      arguments: [handle.value, read.count + 1])
    let unread = highest.first { read[Array(($0["local_id"] as String).utf8)] == nil }
    return (try entries(Array(read.values)), excerpted, unread?["commit_order"] ?? 0, leftReadyUnread)
  }

  // §7.7 a queued entry as an ACK restamps it, read at `records` alone: SQLite's JSON functions walk its stored deltas and
  // guards and return those whose scope, type and id, or for an id that is not a string its scope and type, one of the
  // records has, and only those are decoded, each kept where the record matches whole; its guards only where the guard
  // index says one names a record (`guarded`). The entry is never decoded; one whose stored blobs SQLite cannot parse, or
  // whose deltas or guards do not decode, is corrupt.
  func excerpt(_ localId: String, at records: Set<RecordAddress>, guarded: Bool) throws -> EntryExcerpt {
    do {
      guard let head = try GRDB.Row.fetchOne(db.cachedStatement(sql: "SELECT local_id, commit_order, scope, stamp FROM outbox WHERE local_id = ?"),
                                             arguments: [localId]) else { throw StoreError.corrupt("outbox entry \(localId)") }
      let separator = "\u{1F}"
      let exact = JSON.array(records.compactMap { record in record.key.id.string.map { .string([record.scope.text, record.key.type, $0].joined(separator: separator)) } })
      let typed = JSON.array(records.filter { $0.key.id.string == nil }.map { .string([$0.scope.text, $0.key.type].joined(separator: separator)) })
      let matches = { (scope: String, value: String) in """
        ((\(scope) || char(31) || (\(value) ->> '$.t') || char(31) || (\(value) ->> '$.id')) IN (SELECT value FROM json_each(?2))
          OR (\(scope) || char(31) || (\(value) ->> '$.t')) IN (SELECT value FROM json_each(?3)))
        """ }
      let scopes = try String.fetchAll(db.cachedStatement(sql: """
        SELECT p.value ->> '$.scope' FROM outbox, json_each(CAST(outbox.predictions AS TEXT)) AS p WHERE outbox.local_id = ? ORDER BY CAST(p.key AS INTEGER)
        """), arguments: [localId]).map { try ScopeRef($0) }
      let arguments: StatementArguments = [localId, exact.jcsText, typed.jcsText]
      let scope = try ScopeRef(head["scope"] as String)
      var deltas: [DeltaPlace: Delta] = [:]
      for row in try GRDB.Row.fetchAll(db.cachedStatement(sql: """
        SELECT 0 AS part, 0 AS projection, CAST(d.key AS INTEGER) AS at, d.value AS item
          FROM outbox, json_each(CAST(outbox.intent AS TEXT), '$.d') AS d WHERE outbox.local_id = ?1 AND \(matches("outbox.scope", "d.value"))
        UNION ALL
        SELECT 1, 0, CAST(d.key AS INTEGER), d.value
          FROM outbox, json_each(CAST(outbox.predict AS TEXT)) AS d WHERE outbox.local_id = ?1 AND \(matches("outbox.scope", "d.value"))
        UNION ALL
        SELECT 2, CAST(p.key AS INTEGER), CAST(d.key AS INTEGER), d.value
          FROM outbox, json_each(CAST(outbox.predictions AS TEXT)) AS p, json_each(p.value, '$.d') AS d
          WHERE outbox.local_id = ?1 AND \(matches("(p.value ->> '$.scope')", "d.value"))
        """), arguments: arguments) {
        let place: DeltaPlace = switch row["part"] as Int {
        case 0: .intent(row["at"])
        case 1: .predict(row["at"])
        default: .projection(row["projection"], row["at"])
        }
        let delta = try Delta(json: JSON(parsing: row["item"] as String))
        let written = if case .projection(let p, _) = place { scopes[p] } else { scope }
        if records.contains(RecordAddress(scope: written, key: delta.key)) { deltas[place] = delta }
      }
      var guards: [Int: Guard] = [:]
      for row in !guarded ? [] : try GRDB.Row.fetchAll(db.cachedStatement(sql: """
        SELECT CAST(g.key AS INTEGER) AS at, g.value AS item
          FROM outbox, json_each(CAST(outbox.intent AS TEXT), '$.guard') AS g WHERE outbox.local_id = ?1 AND \(matches("outbox.scope", "g.value"))
        """), arguments: arguments) {
        let guarded = try Guard(json: JSON(parsing: row["item"] as String))
        if records.contains(RecordAddress(scope: scope, key: guarded.key)) { guards[row["at"]] = guarded }
      }
      return EntryExcerpt(localId: localId, commitOrder: head["commit_order"], scope: scope, stamp: try Stamp(head["stamp"] as String),
                          projectionScopes: scopes, deltas: deltas, guards: guards)
    } catch let error as DatabaseError where !error.isMalformedJSON {
      throw error
    } catch {
      throw StoreError.corrupt("outbox entry \(localId)")
    }
  }

  // Every entry with effects in `scope`, by its local id: a legacy entry of it, and an opted entry projecting into it.
  static func entries(in scope: ScopeRef, of handle: ReplicaHandle) -> [(sql: String, arguments: StatementArguments)] {
    [("SELECT local_id FROM outbox WHERE replica = ? AND scope = ?", [handle.value, scope.text]),
     ("SELECT outbox.local_id FROM outbox_projection JOIN outbox USING (local_id) WHERE outbox_projection.scope = ? AND outbox.replica = ?",
      [scope.text, handle.value])]
  }

  // §7.9 the scopes uncovered projections target, in commit order and each entry's projection order, each once.
  func projectionTargets(of handle: ReplicaHandle) throws -> [ScopeRef] {
    let scopes = try String.fetchAll(db.cachedStatement(sql: """
      SELECT outbox_projection.scope FROM outbox_projection JOIN outbox USING (local_id)
      WHERE outbox_projection.covered = 0 AND outbox.replica = ?
      ORDER BY outbox.commit_order, outbox_projection.scope <> outbox.scope, outbox_projection.scope
      """), arguments: [handle.value])
    var targets: [ScopeRef] = []
    for scope in try scopes.map(ScopeRef.init) where !targets.contains(scope) { targets.append(scope) }
    return targets
  }

  // The entries of `localIds`, in their order, as their rows store them, each decoded and indexed once a transaction: the
  // rows of those the transaction holds no copy of are read together, a few hundred a statement, through a cursor, whose
  // row finds a column by its name in the statement's index rather than by comparing every column's name. A row that
  // does not decode is corrupt.
  func entries(_ localIds: [String]) throws -> [IndexedEntry] {
    let unheld = localIds.filter { decodedEntries.held(Array($0.utf8)) == nil }.sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }
    for chunk in stride(from: 0, to: unheld.count, by: 500).map({ unheld[$0..<min($0 + 500, unheld.count)] }) {
      let marks = Array(repeating: "?", count: chunk.count).joined(separator: ", ")
      let records = try GRDB.Row.fetchCursor(db, sql: "SELECT * FROM outbox WHERE local_id IN (\(marks))", arguments: StatementArguments(Array(chunk)))
      while let record = try records.next() {
        guard let entry = try? IndexedEntry(decode(record)) else { throw StoreError.corrupt("outbox entry \(record["local_id"] as String)") }
        decodedEntries.hold(entry, as: Array(entry.entry.localId.utf8))
      }
    }
    return try localIds.map { localId in
      guard let entry = decodedEntries.held(Array(localId.utf8)) else { throw StoreError.corrupt("outbox entry \(localId)") }
      return entry
    }
  }

  // `body` in a savepoint of the transaction, which commits or rolls back as `body` answers, and rolls back when it throws;
  // a rollback drops every entry and device row the transaction holds that was written inside it. Every savepoint runs
  // through here.
  func inSavepoint(_ body: () throws -> Database.TransactionCompletion) throws {
    let marks = (entries: decodedEntries.mark, deviceRows: decodedDeviceRows.mark)
    let rollBack = {
      decodedEntries.rolledBack(to: marks.entries)
      decodedDeviceRows.rolledBack(to: marks.deviceRows)
    }
    var completion = Database.TransactionCompletion.rollback
    do {
      try db.inSavepoint {
        completion = try body()
        return completion
      }
    } catch {
      rollBack()
      throw error
    }
    if completion == .rollback { rollBack() }
  }

  func decode(_ record: GRDB.Row) throws -> OutboxEntry {
    guard let state = EntryState(rawValue: record["state"]) else { throw StoreError.corrupt("entry state") }
    let baseTexts = try (record["base_texts"] as Data?).map { try Blob.json($0).asObject().members } ?? []
    var entry = OutboxEntry(
      localId: record["local_id"], gestureId: record["gesture_id"], lineage: record["lineage"],
      scope: try ScopeRef(record["scope"] as String), state: state, commitOrder: record["commit_order"],
      releaseAt: record["release_at"], stamp: try Stamp(record["stamp"] as String), intent: try Intent(json: Blob.json(record["intent"])),
      predict: try (record["predict"] as Data?).map { try Blob.json($0).asArray().map { try Delta(json: $0) } } ?? [],
      predictions: try (record["predictions"] as Data?).map { try Blob.json($0).asArray().map { try Projection(json: $0, unknown: .ignored) } },
      baseTexts: Dictionary(uniqueKeysWithValues: try baseTexts.map { (try TextRef(text: $0.key), try $0.value.asString()) }))
    entry.acceptedEffects = try (record["accepted_effects"] as Data?).map { try Blob.json($0).asArray().map { try EffectReceipt(json: $0) } }
    entry.digest = (record["digest"] as Data?).map(Blob.hex)
    entry.resultSeq = record["result_seq"]
    entry.resultEpoch = record["result_epoch"]
    entry.orphanOf = record["orphan_of"]
    entry.writeTargets = try (record["write_targets"] as Data?).map { try Blob.json($0).asArray().map { try WriteTarget(json: $0) } }
    entry.inverseOf = record["inverse_of"]
    return entry
  }

  // Each scope's cursor and staging digest, read through a row cursor as entries are.
  func cursors(of handle: ReplicaHandle) throws -> (records: [ScopeRef: CursorRecord], staging: [ScopeRef: ScopeDigest]) {
    var records: [ScopeRef: CursorRecord] = [:]
    var staging: [ScopeRef: ScopeDigest] = [:]
    let found = try GRDB.Row.fetchCursor(db.cachedStatement(sql: "SELECT * FROM cursor WHERE replica = ?"), arguments: [handle.value])
    while let record = try found.next() {
      let scope = try ScopeRef(record["scope"] as String)
      records[scope] = CursorRecord(
        cursor: record["cursor"], digest: try ScopeDigest(bytes: [UInt8](record["digest"] as Data)), booted: record["booted"],
        behind: record["behind"], mismatchReset: record["mismatch_reset"], digestStop: record["digest_stop"])
      if let digest = record["staging_digest"] as Data? { staging[scope] = try ScopeDigest(bytes: [UInt8](digest)) }
    }
    return (records, staging)
  }

  func known(of handle: ReplicaHandle) throws -> [ScopeRef: KnownKind] {
    var known: [ScopeRef: KnownKind] = [:]
    for record in try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT scope, kind FROM known_scope WHERE replica = ?"),
                                        arguments: [handle.value]) {
      guard let kind = KnownKind(rawValue: record["kind"]) else { throw StoreError.corrupt("known-scope kind") }
      known[try ScopeRef(record["scope"] as String)] = kind
    }
    return known
  }

  // In the order they were written. A row whose scope, detail or content does not decode, or whose scope belongs to no product
  // the registry declares, is unread (engine.md §7.6): it keeps its place, with its stored form where its blobs are JSON, and only
  // a sign-in's move touches it, moving it as it is stored.
  func notices(of handle: ReplicaHandle) throws -> [StoredNotice] {
    var notices: [StoredNotice] = []
    for record in try GRDB.Row.fetchAll(db, sql: "SELECT * FROM notice WHERE replica = ? ORDER BY rowid", arguments: [handle.value]) {
      let detail = { try (record["detail"] as Data?).map(Blob.json) }, content = { try Blob.json(record["content"]) }
      do {
        let scope = try ScopeRef(record["scope"] as String)
        guard let product = registry.product(of: scope) else { throw StoreError.corrupt("notice of no product") }
        notices.append(.read(Notice(
          id: record["id"], product: product, scope: scope, code: RefusalCode(record["code"] as String),
          detail: try detail(), content: try NoticeContent(json: content()), at: record["at"], isDismissed: record["dismissed"])))
      } catch {
        let stored = { () throws -> JSON in
          var object: JSON.Object = ["id": .string(record["id"]), "scope": .string(record["scope"]), "code": .string(record["code"]),
                                     "content": try content(), "at": JSON(record["at"] as Int64)]
          object["detail"] = try detail()
          object["dismissed"] = record["dismissed"] as Bool ? true : nil
          return .object(object)
        }
        notices.append(.unread(UnreadNotice(id: record["id"], stored: try? stored())))
      }
    }
    return notices
  }

  // A replica's device rows by product, read and decoded once a transaction until it writes them.
  func deviceRows(of handle: ReplicaHandle) throws -> [String: JSON.Object] {
    if let rows = decodedDeviceRows.held(handle) { return rows }
    var rows: [String: JSON.Object] = [:]
    for record in try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT product, key, value FROM device_row WHERE replica = ?"),
                                        arguments: [handle.value]) {
      rows[record["product"], default: JSON.Object()][record["key"]] = try Blob.json(record["value"])
    }
    decodedDeviceRows.hold(rows, as: handle)
    return rows
  }

  // §2.5: an outbox entry or a notice of any replica on the device carries the gesture id, whose local ids are
  // `<gestureId>/<k>` and notice ids `notice:<localId>`. The notices are those whose ids begin `notice:<gestureId>/`, a
  // range of the text key, which ends before `notice:<gestureId>0` since "0" is the byte after "/".
  public func carries(gestureId: String) throws -> Bool {
    if try Bool.fetchOne(db, sql: "SELECT EXISTS (SELECT 1 FROM outbox WHERE gesture_id = ?)", arguments: [gestureId]) == true {
      return true
    }
    let noticed = try String.fetchAll(db, sql: "SELECT id FROM notice WHERE id >= ? AND id < ?",
                                      arguments: ["notice:\(gestureId)/", "notice:\(gestureId)0"])
    if noticed.contains(where: { Notice.gestureId(ofNotice: $0)?.utf8.elementsEqual(gestureId.utf8) == true }) { return true }
    return try Bool.fetchOne(db, sql: """
      SELECT EXISTS (SELECT 1 FROM reversible_act WHERE act_id = ?1) OR EXISTS (SELECT 1 FROM inverse_request WHERE request_id = ?1)
        OR EXISTS (SELECT 1 FROM inverse_request WHERE inverse_act_id = ?1) OR EXISTS (SELECT 1 FROM cancellation WHERE inverse_act_id = ?1)
      """, arguments: [gestureId]) == true
  }

  // §7.6: the records of `type` in `scope` that the replica's entries touch, a held entry's only `withHeld`, in id order.
  public func touched(_ replica: String, in scope: ScopeRef, type: String, withHeld: Bool) throws -> [RecordKey] {
    guard let handle = try handle(of: replica) else { throw StoreError.noReplica(replica) }
    let ids = try String.fetchAll(db, sql: """
      SELECT DISTINCT outbox_touch.id FROM outbox_touch JOIN outbox USING (local_id)
      WHERE outbox.replica = ? AND outbox_touch.scope = ? AND outbox_touch.type = ? AND (? OR outbox.state <> 'held')
      """, arguments: [handle.value, scope.text, type, withHeld])
    return try ids.map { RecordKey(type, try RecordID(text: $0)) }.sorted()
  }

  // A row of `device/<product>`, found by its key's bytes as SQLite compares text.
  public func deviceRow(_ replica: String, product: String, key: String) throws -> JSON? {
    guard let handle = try handle(of: replica) else { throw StoreError.noReplica(replica) }
    return try Data.fetchOne(db, sql: "SELECT value FROM device_row WHERE replica = ? AND product = ? AND key = ?",
                             arguments: [handle.value, product, key]).map(Blob.json)
  }

  // The rows of `device/<product>` whose key begins with `prefix`: a range of the index, which ends where `prefix` is
  // followed by U+10FFFF, the highest scalar there is.
  public func deviceRows(_ replica: String, product: String, prefix: String) throws -> JSON.Object {
    guard let handle = try handle(of: replica) else { throw StoreError.noReplica(replica) }
    let rows = try GRDB.Row.fetchAll(db, sql: "SELECT key, value FROM device_row WHERE replica = ? AND product = ? AND key >= ? AND key < ?",
                                     arguments: [handle.value, product, prefix, prefix + "\u{10FFFF}"])
    return JSON.Object(uniqueKeysWithValues: try rows.map { ($0["key"], try Blob.json($0["value"])) })
  }

  func handle(of id: String) throws -> ReplicaHandle? {
    try Int64.fetchOne(db.cachedStatement(sql: "SELECT handle FROM replica WHERE id = ?"), arguments: [id]).map(ReplicaHandle.init)
  }

  func spentIDs(of handle: ReplicaHandle, in scope: ScopeRef) throws -> [RecordKey: SpentID] {
    let records = try GRDB.Row.fetchAll(db.cachedStatement(sql: "SELECT type, id, born, seq FROM spent WHERE replica = ? AND scope = ?"),
                                        arguments: [handle.value, scope.text])
    return Dictionary(uniqueKeysWithValues: try records.map(spentID).map { ($0.key, $0) })
  }

  func spentID(_ record: GRDB.Row) throws -> SpentID {
    SpentID(key: RecordKey(record["type"], try RecordID(text: record["id"])), born: try Stamp(record["born"] as String), seq: record["seq"])
  }

  // MARK: Rows

  // An upper bound of the records of `type` a view of `scope` shows, from the indexes alone, no row or entry read: a record
  // a view shows is a visible confirmed row or one an entry touches, since a record no entry touches is its confirmed row.
  // The entries are every replica's, which only loosens the bound, so the count reads `outbox_touch`'s key and no entry:
  // a merge of two ordered index ranges that steps once over each touch of the type, and decodes nothing.
  func visibleBound(of type: String, of handle: ReplicaHandle, in scope: ScopeRef) throws -> Int {
    try Int.fetchOne(db.cachedStatement(sql: """
      SELECT COUNT(*) FROM (
        SELECT set_row.id FROM row_set JOIN set_row ON set_row.row_set = row_set.id
        WHERE row_set.replica = ?1 AND row_set.scope = ?2 AND row_set.role = 'confirmed' AND set_row.type = ?3 AND set_row.visible
        UNION
        SELECT id FROM outbox_touch WHERE scope = ?2 AND type = ?3)
      """), arguments: [handle.value, scope.text, type])!
  }

  // The row set of `role` of a scope, nil when the scope holds none.
  func rowSet(_ role: RowRole, of handle: ReplicaHandle, in scope: ScopeRef) throws -> RowSetID? {
    try Int64.fetchOne(db.cachedStatement(sql: "SELECT id FROM row_set WHERE replica = ? AND scope = ? AND role = ?"),
                       arguments: [handle.value, scope.text, role.rawValue]).map(RowSetID.init)
  }

  // A scope's rows as a selection names them: every row, or some records and some whole types, with whether the
  // scope holds any row at all.
  func rows(_ role: RowRole, of handle: ReplicaHandle, in scope: ScopeRef, _ selection: RowSelection) throws -> Rows {
    guard let set = try rowSet(role, of: handle, in: scope) else {
      return selection.all ? Rows() : Rows(loaded: [], keys: selection.keys, types: selection.types, empty: true)
    }
    if selection.all {
      return Rows(try Data.fetchAll(db, sql: "SELECT row FROM set_row WHERE row_set = ?", arguments: [set.value]).map(Blob.row))
    }
    var loaded: [SyncCore.Row] = []
    for key in selection.keys {
      if let row = try row(in: set, key) { loaded.append(row) }
    }
    for type in selection.types {
      let records = try Data.fetchAll(db.cachedStatement(sql: "SELECT row FROM set_row WHERE row_set = ? AND type = ?"),
                                      arguments: [set.value, type])
      loaded += try records.map(Blob.row).filter { !selection.keys.contains($0.key) }
    }
    let empty = try !Bool.fetchOne(db.cachedStatement(sql: "SELECT EXISTS (SELECT 1 FROM set_row WHERE row_set = ?)"),
                                   arguments: [set.value])!
    return Rows(loaded: loaded, keys: selection.keys, types: selection.types, empty: empty)
  }

  // A pull page loads every row it carries by key, so the lookup is prepared once per connection.
  func row(in set: RowSetID, _ key: RecordKey) throws -> SyncCore.Row? {
    try Data.fetchOne(db.cachedStatement(sql: "SELECT row FROM set_row WHERE row_set = ? AND type = ? AND id = ?"),
                      arguments: [set.value, key.type, key.id.text]).map(Blob.row)
  }

  func allRows(_ role: RowRole, of handle: ReplicaHandle) throws -> [(scope: ScopeRef, row: SyncCore.Row)] {
    try GRDB.Row.fetchAll(db, sql: """
      SELECT row_set.scope, set_row.row FROM row_set JOIN set_row ON set_row.row_set = row_set.id
      WHERE row_set.replica = ? AND row_set.role = ?
      """, arguments: [handle.value, role.rawValue]).map { record in
      (try ScopeRef(record["scope"] as String), try Blob.row(record["row"]))
    }
  }

  // ER-12: the confirmed records of a type whose top-level ref `field` names `target`, in id-byte order.
  public func referencing(_ replica: String, in scope: ScopeRef, type: String, field: String, target: RecordID) throws -> [RecordKey] {
    guard registry.type(type)?.field(field)?.ref != nil else { throw StoreError.notARefField(type: type, field: field) }
    guard let handle = try handle(of: replica) else { throw StoreError.noReplica(replica) }
    guard let set = try rowSet(.confirmed, of: handle, in: scope) else { return [] }
    let ids = try String.fetchAll(db, sql: """
      SELECT id FROM set_ref WHERE row_set = ? AND type = ? AND field = ? AND target = ?
      """, arguments: [set.value, type, field, target.text])
    return try ids.map { RecordKey(type, try RecordID(text: $0)) }.sorted()
  }

  // The ref index as it stands and as the rows say it must be, as JSON lines: equal whenever the batch writer kept it true.
  public func refIndex() throws -> (stored: [JSON], expected: [JSON]) {
    let stored = try GRDB.Row.fetchAll(db, sql: "SELECT * FROM set_ref").map { record -> JSON in
      .array([JSON(record["row_set"] as Int64)] + ["type", "field", "target", "id"].map { .string(record[$0] as String) })
    }
    var expected: [JSON] = []
    for record in try GRDB.Row.fetchAll(db, sql: "SELECT row_set, row FROM set_row") {
      let row = try Blob.row(record["row"])
      for (field, target) in BatchWriter.references(of: row, registry: registry) {
        expected.append(.array([JSON(record["row_set"] as Int64)] + [row.key.type, field, target.text, row.key.id.text].map { .string($0) }))
      }
    }
    return (stored.sorted { $0.jcsPrecedes($1) }, expected.sorted { $0.jcsPrecedes($1) })
  }

  // The rows no view reads, left for the sweep (§2.5): how many, in the row sets that hold no role.
  public func releasedRows() throws -> Int {
    try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM set_row JOIN row_set ON row_set.id = set_row.row_set WHERE row_set.role IS NULL")!
  }

  // The outbox's touch, guard and projection indexes as they stand and as the entries say they must be, as JSON lines:
  // equal whenever the batch writer kept them true.
  public func touchIndex() throws -> (stored: [JSON], expected: [JSON]) {
    let touches = try GRDB.Row.fetchAll(db, sql: "SELECT * FROM outbox_touch").map { record -> JSON in
      .array(["local_id", "scope", "type", "id"].map { .string(record[$0] as String) })
    }
    let guards = try GRDB.Row.fetchAll(db, sql: "SELECT * FROM outbox_guard").map { record -> JSON in
      .array(["guard"] + ["local_id", "scope", "type", "id"].map { .string(record[$0] as String) })
    }
    let projections = try GRDB.Row.fetchAll(db, sql: "SELECT * FROM outbox_projection").map { record -> JSON in
      [.string(record["local_id"]), .string(record["scope"]), (record["result_seq"] as Int64?).map { JSON($0) } ?? .null,
       .bool(record["covered"])]
    }
    var expected: [JSON] = []
    for entry in try GRDB.Row.fetchAll(db, sql: "SELECT * FROM outbox").map(decode) {
      for effect in entry.effects() {
        for key in Set(effect.deltas.map(\.key)) {
          expected.append(.array([entry.localId, effect.scope.text, key.type, key.id.text].map { .string($0) }))
        }
      }
      for key in Set(entry.intent.guards.map(\.key)) {
        expected.append(.array(["guard", entry.localId, entry.scope.text, key.type, key.id.text].map { .string($0) }))
      }
      for projection in entry.predictions ?? [] {
        expected.append([.string(entry.localId), projection.scope.json, projection.resultSeq.map { JSON($0) } ?? .null, .bool(projection.covered)])
      }
    }
    return ((touches + guards + projections).sorted { $0.jcsPrecedes($1) }, expected.sorted { $0.jcsPrecedes($1) })
  }

  // The journal's act index (each act's sources, and the record and place of each preimage) as it stands and as the acts
  // say it must be, as JSON lines.
  public func actIndex() throws -> (stored: [JSON], expected: [JSON]) {
    let sources = try GRDB.Row.fetchAll(db, sql: "SELECT * FROM act_source").map { record -> JSON in
      .array(["source", record["act_id"] as String, record["local_id"] as String].map { .string($0) })
    }
    let preimages = try GRDB.Row.fetchAll(db, sql: "SELECT act_id, local_id, ordinal, scope, type, id FROM act_preimage").map { record -> JSON in
      .array([.string(record["act_id"]), .string(record["local_id"]), JSON(record["ordinal"] as Int64)] + ["scope", "type", "id"].map { .string(record[$0] as String) })
    }
    var expected: [JSON] = []
    for act in try acts(try String.fetchAll(db, sql: "SELECT act_id FROM reversible_act")) {
      for source in act.sourceEntries {
        expected.append(.array(["source", act.actId, source.localId].map { .string($0) }))
        for (ordinal, preimage) in source.preimages.enumerated() {
          let address = preimage.target.address
          expected.append(.array([.string(act.actId), .string(source.localId), JSON(Int64(ordinal))]
            + [address.scope.text, address.key.type, address.key.id.text].map { .string($0) }))
        }
      }
    }
    return ((sources + preimages).sorted { $0.jcsPrecedes($1) }, expected.sorted { $0.jcsPrecedes($1) })
  }
}

// The unit of work's identity map: what a transaction decoded from the store, by its key, so it decodes a stored thing
// once however many of its loads read it. Inside a transaction a stored thing changes only by the transaction's own
// writes, since SQLite gives it the database alone (the writer) or one snapshot (a read), and every write of what a map
// holds goes through the transaction's `BatchWriter`, which marks it written: its copy is dropped, and the next load
// decodes it as written and holds that. A savepoint that rolls back (`StoreTransaction.inSavepoint`) drops every copy
// written since it began, so what the map answers is the store as it stands, never an older copy. It lives and dies with
// its transaction.
final class Decoded<Key: Hashable, Value> {
  private var copies: [Key: Value] = [:]
  // Every key the transaction wrote, in the order it wrote them, which a savepoint marks as it begins.
  private var written: [Key] = []

  func held(_ key: Key) -> Value? {
    copies[key]
  }

  func hold(_ value: Value, as key: Key) {
    copies[key] = value
  }

  func wrote(_ key: Key) {
    copies[key] = nil
    written.append(key)
  }

  // Where a savepoint begins: the writes it may undo come after it.
  var mark: Int { written.count }

  // A savepoint that began at `mark` rolled back: everything written since may stand as it did before, so none is held.
  func rolledBack(to mark: Int) {
    for key in written[mark...] { copies[key] = nil }
    written.removeSubrange(mark...)
  }
}

// How many of a replica's entries stand in each state.
public struct OutboxTally: Sendable, Hashable {
  public let held: Int
  public let ready: Int
  public let sent: Int
  public let acked: Int

  public init(held: Int = 0, ready: Int = 0, sent: Int = 0, acked: Int = 0) {
    self.held = held
    self.ready = ready
    self.sent = sent
    self.acked = acked
  }

  public var isEmpty: Bool { held + ready + sent + acked == 0 }
}

extension DatabaseError {
  // SQLite's JSON functions found a stored blob that is not JSON: the store's record is corrupt, not SQLite.
  var isMalformedJSON: Bool { resultCode == .SQLITE_ERROR && message?.contains("malformed JSON") == true }
}

public enum StoreError: Error, Hashable, CustomStringConvertible {
  case noDevice
  case noReplica(String)
  case corrupt(String)
  case notARefField(type: String, field: String)
  case localIdTaken(String)
  // A planner read a part of a replica its load left out, a loader bug: the transaction failed and wrote nothing.
  case unloaded(LoadedPart)

  public var description: String {
    switch self {
    case .noDevice: "the store holds no device row; run its first launch"
    case .noReplica(let id): "the store holds no replica \(id)"
    case .corrupt(let column): "the store holds an unreadable \(column)"
    case .notARefField(let type, let field): "\(type).\(field) is not a top-level ref field"
    case .localIdTaken(let localId): "another entry or notice holds the local id \(localId), which is unique on the device"
    case .unloaded(let part): "a planner read the \(part.rawValue) its load left out"
    }
  }
}
