import GRDB
import SyncAPI
import SyncCore
import SyncModelServer
import SyncReplica
@testable import SyncStore
import SyncTesting
import Testing

// engine.md §7.8 Downgrades, with a server: a phone of v7 journals an act whose source is still unsent, then a build of v6
// runs over its store, pushes and pulls. That build reads no act of v7, so it answers the source and records no attempt
// for it. Here the phase of v6 is the engine with the act out of its journal, as v6 reads it, and the outbox's marks left
// as v6's writes leave them; the next open of v7 is the store's reindex. The act's source then has a history this phone
// cannot prove, so its Undo skips the target `history-changed` and restores nothing, where a phone that never left v7
// restores it.
struct DowngradeTests {
  static let probe = ScopeRef.product("probe")

  func undo(afterAPushByV6 downgraded: Bool) async throws -> (result: InverseResult, title: String, violations: [String]) {
    let simulator = await Simulator(seed: 1, registry: try Corpus.probeRegistry(), phones: [
      .init("phone", account: "A", signedIn: true), .init("other", account: "A", signedIn: true),
    ], faults: false)
    await simulator.perform(.commit(Self.probe, Gesture(changes: [.create("card", id: .given("card000b"), ["title": "Other", "tier": "draft"])])), on: 1)
    await simulator.perform(.send(.deliver, PushFaults()), on: 1)
    await simulator.perform(.pull(.deliver), on: 0)
    let title = Target(RecordAddress(scope: Self.probe, key: RecordKey("card", "card000b")), .field("title"))
    let undo = ActUndo(segments: [.init(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: [RestoreTarget(target: title)])])])
    await simulator.perform(.optedAct(Self.probe, Gesture(changes: [.update("card", "card000b", ["title": "Mine"])]), undo), on: 0)
    let store = await simulator.device(0).store
    let act = try #require(try store.read { tx in try tx.replica(tx.activeReplica())!.journal.acts.first })
    if downgraded { try await store.writer.write { try $0.execute(sql: "DELETE FROM reversible_act WHERE act_id = ?", arguments: [act.actId]) } }
    await simulator.perform(.send(.deliver, PushFaults()), on: 0)
    await simulator.perform(.pull(.deliver), on: 0)
    if downgraded {
      try await store.writer.write { db in
        for source in act.sourceEntries { try db.execute(sql: "INSERT OR IGNORE INTO outbox_reindex (local_id) VALUES (?)", arguments: [source.localId]) }
        let writer = BatchWriter(StoreTransaction(db: db, registry: store.registry))
        try writer.put(act, in: ReplicaHandle(value: try #require(try Int64.fetchOne(db, sql: "SELECT handle FROM replica WHERE state = 'bound'"))))
        #expect(try writer.reindex() == 0)
      }
    }
    let asked = try await simulator.device(0).engine.requestInverse(act.actId)
    await simulator.perform(.send(.deliver, PushFaults()), on: 0)
    await simulator.perform(.pull(.deliver), on: 0)
    await simulator.quiesce()
    guard case .pending(let requestId, _, _) = asked else { throw VectorError("the Undo was not reserved: \(asked)") }
    let shown = try store.read { try $0.device(rows: true).json.jcsText }
    return (try store.readInverseResult(requestId), shown.contains(#""Mine""#) ? "Mine" : "Other", await simulator.report().violations)
  }

  @Test func anUndoAfterABuildOfV6AnsweredItsSourceSkipsWhatItCannotProve() async throws {
    let neverLeft = try await undo(afterAPushByV6: false)
    guard case .settled(_, _, _, let applied, let skipped) = neverLeft.result else { throw VectorError("\(neverLeft.result)") }
    #expect((applied, skipped, neverLeft.title, neverLeft.violations) == (1, 0, "Other", []))
    let roundTrip = try await undo(afterAPushByV6: true)
    guard case .settled(_, _, _, let appliedBack, let skippedBack) = roundTrip.result else { throw VectorError("\(roundTrip.result)") }
    #expect((appliedBack, skippedBack, roundTrip.title, roundTrip.violations) == (0, 1, "Mine", []))
  }
}
