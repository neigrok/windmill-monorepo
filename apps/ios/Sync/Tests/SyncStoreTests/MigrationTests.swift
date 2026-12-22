import Foundation
import GRDB
import SyncAPI
import SyncCore
import SyncReplica
@testable import SyncStore
import SyncTesting
import Testing

// §2.5 a store a released build wrote opens at the newest schema with every record reading as that build read it. Each
// fixture in Fixtures/<schema> is a store of a schema a TestFlight build held, as a SQL dump: v2 written by the engine at
// 7c144a07a, v6 at f1e62f246, each from a corpus vector's end state, beside the device that build read back from it
// (`device(rows: true)`). Each migration is one transaction and the reindex after them another, and a store killed in
// either opens again from where it stood.

struct MigrationTests {
  static let probe = try! Corpus.probeRegistry()
  static let directory = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("Fixtures")
  static let migrations = ["v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8", "v9"]

  static func fixtures() throws -> [String] {
    try ["v2", "v6"].flatMap { schema in
      try FileManager.default.contentsOfDirectory(atPath: directory.appendingPathComponent(schema).path)
        .filter { $0.hasSuffix(".sql") }.sorted().map { "\(schema)/\($0.dropLast(4))" }
    }
  }

  // The fixture's store written at `path`, and the device its build read from it.
  static func restore(_ fixture: String, to path: String) throws -> JSON {
    let dump = try String(contentsOf: directory.appendingPathComponent("\(fixture).sql"), encoding: .utf8)
    let queue = try DatabaseQueue(path: path)
    try queue.writeWithoutTransaction { try $0.execute(sql: dump) }
    try queue.close()
    return try JSON(parsing: [UInt8](Data(contentsOf: directory.appendingPathComponent("\(fixture).json"))))
  }

  static func applied(at path: String) throws -> [String] {
    let queue = try DatabaseQueue(path: path)
    defer { try? queue.close() }
    return try queue.read { try String.fetchAll($0, sql: "SELECT identifier FROM grdb_migrations ORDER BY identifier") }
  }

  // The store reads every record as its build did, and its indexes stand as its entries and acts say, nothing left to take in.
  static func expectWhole(_ store: Store, reading read: JSON, _ fixture: String) throws {
    #expect(try store.read { try $0.device(rows: true).json } == read, "\(fixture)")
    let touches = try store.read { try $0.touchIndex() }
    #expect(touches.stored == touches.expected, "\(fixture)")
    let acts = try store.read { try $0.actIndex() }
    #expect(acts.stored == acts.expected, "\(fixture)")
    #expect(acts.untaken == 0, "\(fixture)")
  }

  @Test(arguments: try fixtures())
  func aReleasedStoreOpensWithEveryRecordReadingAsItsBuildReadIt(_ fixture: String) throws {
    try StoreTests.inFreshDirectory { path in
      let read = try Self.restore(fixture, to: path)
      try Self.expectWhole(try Store(path: path, registry: Self.probe), reading: read, fixture)
      #expect(try Self.applied(at: path) == Self.migrations)
    }
  }

  // A migration killed before it commits leaves the store at the schema before it, killed in v7 with its acts still
  // whole in journal_act; the next open runs it again.
  @Test(arguments: ["v6/redo-of-a-cancellation", "v6/capture-guards", "v6/unsent-acts-in-two-replicas", "v2/held-back-edit"], ["v7", "v8", "v9"])
  func aMigrationKilledBeforeItCommitsRunsAgainAtTheNextOpen(_ fixture: String, _ killed: String) throws {
    try StoreTests.inFreshDirectory { path in
      let read = try Self.restore(fixture, to: path)
      let killing = CrashPoints { if $0 == .open(killed) { throw StoreTests.Killed() } }
      #expect(throws: StoreTests.Killed.self) { try Store(path: path, registry: Self.probe, crashPoints: killing) }
      #expect(try Self.applied(at: path) == Array(Self.migrations.prefix { $0 != killed }))
      try Self.expectWhole(try Store(path: path, registry: Self.probe), reading: read, fixture)
    }
  }

  // The reindex killed before it commits leaves v7 applied with every act still in journal_act and every entry named in
  // outbox_reindex; the next open takes them in.
  @Test(arguments: ["v6/redo-of-a-cancellation", "v6/capture-guards", "v6/unsent-acts-in-two-replicas", "v2/held-back-edit"])
  func aReindexKilledBeforeItCommitsTakesEverythingInAtTheNextOpen(_ fixture: String) throws {
    try StoreTests.inFreshDirectory { path in
      let read = try Self.restore(fixture, to: path)
      let killing = CrashPoints { if $0 == .open("reindex") { throw StoreTests.Killed() } }
      #expect(throws: StoreTests.Killed.self) { try Store(path: path, registry: Self.probe, crashPoints: killing) }
      #expect(try Self.applied(at: path) == Self.migrations)
      let queue = try DatabaseQueue(path: path)
      let left = try queue.read { db in
        (acts: try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM journal_act")!, split: try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM reversible_act")!,
         marked: try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM outbox_reindex")!, entries: try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM outbox")!)
      }
      try queue.close()
      #expect(left.split == 0 && left.marked == left.entries, "\(fixture)")
      try Self.expectWhole(try Store(path: path, registry: Self.probe), reading: read, fixture)
    }
  }

  // One record the open cannot decode, here an entry and an act of v6 in the dormant replica, is left as it stands and
  // counted: the store opens, every other entry gets its guard rows, and the next open finds the same two again.
  @Test func aRecordTheOpenCannotDecodeIsLeftAndTheRestTakenIn() throws {
    try StoreTests.inFreshDirectory { path in
      _ = try Self.restore("v6/dormant-replica", to: path)
      let queue = try DatabaseQueue(path: path)
      try queue.write { db in
        try db.execute(sql: "UPDATE outbox SET intent = X'7B' WHERE local_id = 'before-B/0'")
        try db.execute(sql: "INSERT INTO journal_act (act_id, replica, act) VALUES ('broken', 2, X'7B')")
      }
      try queue.close()
      let store = try Store(path: path, registry: Self.probe)
      #expect(store.unreadAtOpen == 2)
      let left = try store.writer.read { db in
        (marked: try String.fetchAll(db, sql: "SELECT local_id FROM outbox_reindex"), acts: try String.fetchAll(db, sql: "SELECT act_id FROM journal_act"),
         guarded: try String.fetchAll(db, sql: "SELECT DISTINCT local_id FROM outbox_guard ORDER BY local_id"),
         expected: try GRDB.Row.fetchAll(db, sql: "SELECT local_id, intent FROM outbox WHERE local_id <> 'before-B/0' ORDER BY local_id").filter { row in
           try !Intent(json: Blob.json(row["intent"])).guards.isEmpty
         }.map { $0["local_id"] as String })
      }
      #expect(left.marked == ["before-B/0"])
      #expect(left.acts == ["broken"])
      #expect(!left.expected.isEmpty && left.guarded == left.expected)
      #expect(try Store(path: path, registry: Self.probe).unreadAtOpen == 2)
    }
  }

  // A build of v6 over the newest store and back. At the newest schema the phone journals act `kept` and commits a
  // guarded edit; then a v6 build journals act `old` and writes the guarded entry twice, as its numbering and its ACK
  // would, with its own statements (`BuildOfV6`): the act whole in journal_act, which is all a v6 build reads of the
  // journal, the entry with no guard rows, and the journal flag over journal_act alone. A
  // v6 build cannot Undo `kept`, since it reads no act of v7: the planner over what it reads answers unavailable. Back
  // at v7 the open takes in what v6 wrote, every act, preimage and guard reads whole, and the Undo of each act answers as
  // it does on a phone that never left v7. That holds because v6 sends nothing here: an act's source that v6 answers has
  // a history v7 cannot prove, and its Undo skips (`DowngradeTests`).
  @Test func aStoreOpenedByABuildOfV6AndBackReadsEveryActPreimageAndGuardWhole() throws {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let cards = ["card0001", "card0002", "card0003"].map { id in
      Row(key: RecordKey("card", RecordID(id)), lattice: Lattice(life: Life(.alive, stamp), born: stamp, fields: ["title": Register("Old", stamp)]), seq: 1)
    }
    let seeded = LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), confirmed: [scope: Rows(cards)], wholeScopes: true),
    ])
    let title = { (id: String) in Target(RecordAddress(scope: scope, key: RecordKey("card", RecordID(id))), .field("title")) }
    let act = { (store: Store, gestureId: String, card: String, at: Int64) throws in
      let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: [RestoreTarget(target: title(card))])])])
      let written = try store.commitAct(instance: StoreTests.at(at), identities: try QueuedIdentities([:]), prepare: { _, _ in
        (ActRequest(scopes: [scope], gestureId: gestureId, undo: undo), ())
      }, segment: { _, _, _, _ in Gesture(changes: [.update("card", RecordID(card), ["title": .string("New \(gestureId)")])]) })
      guard case .committed? = written.value.outcome else { throw VectorError("act \(gestureId) did not commit") }
    }
    let guarded = Gesture(changes: [.update("card", "card0003", ["title": "Guarded"])], guards: [RegisterRef(type: "card", id: "card0003", field: "title")],
                          gestureId: "guarded")
    let phone = { (store: Store) throws in
      try act(store, "kept", "card0001", 5000)
      _ = try store.commit(guarded, in: scope, instance: StoreTests.at(5001), identities: try QueuedIdentities([:]))
      try act(store, "old", "card0002", 5002)
    }
    let undo = { (store: Store, actId: String, at: Int64) throws -> InverseResult in
      try store.requestInverse(actId, instance: StoreTests.at(at), identities: try QueuedIdentities([:])).value
    }

    let neverLeft = try Store.inMemory(holding: seeded, registry: Self.probe)
    try phone(neverLeft)
    let before = try neverLeft.read { try $0.device(rows: true).json }
    let keptUndone = try undo(neverLeft, "kept", 6000)
    let oldUndone = try undo(neverLeft, "old", 6001)
    let undone = try neverLeft.read { try $0.device(rows: true).json }

    try StoreTests.inFreshDirectory { path in
      do {
        let store = try Store(path: path, registry: Self.probe)
        _ = try store.write(.firstLaunch) { _ in Planned((), ReplicaBatch(building: seeded)) }
        try phone(store)
      }
      let queue = try DatabaseQueue(path: path)
      let v6Journal = try queue.write { db -> [ReversibleAct] in
        let old = try #require(try LoadedDevice(json: before, registry: Self.probe).activeReplica.journal.acts.first { $0.actId == "old" })
        try db.execute(sql: "DELETE FROM reversible_act WHERE act_id = 'old'")
        try db.execute(sql: "INSERT INTO journal_act (act_id, replica, act) VALUES ('old', 1, ?)", arguments: [Data(old.json.jcs)])
        let entry = try #require(try LoadedDevice(json: before, registry: Self.probe).activeReplica.outbox.first { $0.gestureId == "guarded" })
        try db.execute(sql: "DELETE FROM outbox_guard")
        try BuildOfV6.put(entry, replica: 1, in: db)
        try BuildOfV6.put(entry, replica: 1, in: db)
        try db.execute(sql: """
          UPDATE replica SET journaled = (EXISTS (SELECT 1 FROM journal_act WHERE replica = handle)
            OR EXISTS (SELECT 1 FROM inverse_request WHERE replica = handle) OR EXISTS (SELECT 1 FROM cancellation WHERE replica = handle))
          """)
        return try String.fetchAll(db, sql: "SELECT act FROM journal_act").map { try ReversibleAct(json: JSON(parsing: Array($0.utf8))) }
      }
      try queue.close()
      #expect(v6Journal.map(\.actId) == ["old"])
      var readByV6 = try LoadedDevice(json: before, registry: Self.probe)
      readByV6.modify("rp_1") { $0.apply(.deleteAct("kept")) }
      var v6 = PlannedDevice(readByV6, registry: Self.probe, limits: Limits())
      let keptAtV6 = try v6.requestInverse("kept", slots: nil, instance: StoreTests.at(6000), identities: try QueuedIdentities([:]))
      guard case .unavailable(nil, _) = keptAtV6 else {
        Issue.record("a build of v6 answered \(keptAtV6) to the Undo of an act it cannot read")
        return
      }

      let back = try Store(path: path, registry: Self.probe)
      #expect(try back.read { try $0.device(rows: true).json } == before)
      let touches = try back.read { try $0.touchIndex() }
      #expect(touches.stored == touches.expected)
      #expect(touches.stored.contains(where: { $0.jcsText.hasPrefix(#"["guard","guarded/0""#) }))
      let acts = try back.read { try $0.actIndex() }
      #expect(acts.stored == acts.expected)
      #expect(acts.untaken == 0)
      #expect(try undo(back, "kept", 6000) == keptUndone)
      #expect(try undo(back, "old", 6001) == oldUndone)
      #expect(try back.read { try $0.device(rows: true).json } == undone)
    }
  }
  // A store of v7, whose outbox triggers insert OR IGNORE, opens at v8; then a build of v6 over it writes an entry again,
  // as its numbering does, with the same upsert: the triggers mark the entry for the next open of a newer build once and
  // leave a standing mark alone, so the upsert, whose conflict policy SQLite applies to the triggers' inserts, never
  // meets one. Back at the newest schema the open takes the entry in, its guard rows written and its mark cleared.
  @Test func aBuildOfV6WritesAnEntryAgainOverTheNewestStore() throws {
    let scope = ScopeRef.product("probe")
    try StoreTests.inFreshDirectory { path in
      var entry = try { () throws -> OutboxEntry in
        let store = try Store(path: path, registry: Self.probe)
        _ = try store.write(.firstLaunch) { _ in Planned((), try StoreTests.seed()) }
        let guarded = Gesture(changes: [.update("card", "card0001", ["title": "Guarded"])], guards: [RegisterRef(type: "card", id: "card0001", field: "title")],
                              gestureId: "guarded")
        _ = try store.commit(guarded, in: scope, instance: StoreTests.at(5000), identities: try StoreTests.none())
        return try #require(try store.read { try $0.replica($0.activeReplica()) }?.outbox.first)
      }()
      let queue = try DatabaseQueue(path: path)
      try queue.write { db in
        try db.execute(sql: "DROP TRIGGER outbox_written; DROP TRIGGER outbox_rewritten; DELETE FROM grdb_migrations WHERE identifier = 'v8'")
        try db.execute(sql: """
          CREATE TRIGGER outbox_written AFTER INSERT ON outbox
            BEGIN INSERT OR IGNORE INTO outbox_reindex (local_id) VALUES (new.local_id); END;
          CREATE TRIGGER outbox_rewritten AFTER UPDATE OF intent ON outbox
            BEGIN INSERT OR IGNORE INTO outbox_reindex (local_id) VALUES (new.local_id); END;
          """)
      }
      #expect(try queue.read { try String.fetchOne($0, sql: "SELECT sql FROM sqlite_master WHERE name = 'outbox_rewritten'") }?.contains("OR IGNORE") == true)
      try queue.close()
      _ = try Store(path: path, registry: Self.probe)
      #expect(try Self.applied(at: path) == Self.migrations)
      let v6 = try DatabaseQueue(path: path)
      try v6.write { db in
        try db.execute(sql: "DELETE FROM outbox_guard")
        try BuildOfV6.put(entry, replica: 1, in: db)
        entry.state = .sent
        entry.intent.n = 1
        entry.digest = entry.intent.digest
        try BuildOfV6.put(entry, replica: 1, in: db)
      }
      try v6.close()
      let back = try Store(path: path, registry: Self.probe)
      let touches = try back.read { try $0.touchIndex() }
      #expect(touches.stored == touches.expected)
      #expect(touches.stored.contains(where: { $0.jcsText.hasPrefix(#"["guard","guarded/0""#) }))
      #expect(try back.read { try $0.actIndex().untaken } == 0)
      #expect(try back.read { try $0.replica($0.activeReplica()) }?.outbox.map(\.state) == [.sent])
    }
  }
}
