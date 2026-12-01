import SyncAPI
import SyncCore
import SyncReplica
@testable import SyncStore
import SyncTesting
import Testing

// The store's queries answer by bytes, as SQLite compares text: an index row whose target is a canonically equivalent
// look-alike ("\u{E9}" and "e\u{301}") of the value its row holds is another line than the one the row expects.

struct RepositoriesTests {
  @Test func theRefIndexTellsALookAlikeTargetFromTheOneItsRowNames() throws {
    let store = try Store.inMemory(registry: try Corpus.probeRegistry())
    let replica = try store.firstLaunch(identities: try QueuedIdentities(["ids": ["rp_1"]])).value
    let stamp = try Stamp("5:0:r_aaaaaaaaaaaa")
    let lap = Row(key: RecordKey("lap", "lap00001"),
                  lattice: Lattice(life: Life(.alive, stamp), born: stamp, fields: ["runId": Register("run\u{E9}", stamp)]), seq: 5)
    _ = try store.write(.pullPage) { _ in Planned((), ReplicaBatch(writes: [.replica(replica, .putRow(.product("probe"), lap))])) }
    try store.writer.write { db in try db.execute(sql: "UPDATE set_ref SET target = ?", arguments: [RecordID("rune\u{301}").text]) }
    let index = try store.read { try $0.refIndex() }
    #expect(index.stored != index.expected)
  }

  // A replica's tally is its outbox counted by the state index alone, each state's entries, beside an empty replica's: the
  // index covers the count, so no row of an entry is read and nothing is scanned. Sign out's count of the gestures the
  // unsent entries belong to finds them through the same index and reads each one's row.
  @Test func theTallyCountsTheOutboxByItsStateIndexAlone() throws {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    let entry = { (localId: String, state: EntryState, order: Int64) -> OutboxEntry in
      let n: Int64? = state == .sent || state == .acked ? order : nil
      var entry = OutboxEntry(
        localId: localId, gestureId: String(localId.prefix(1)), lineage: "A", scope: scope, state: state, commitOrder: order, releaseAt: 0,
        stamp: stamp, intent: Intent(n: n, scope: scope, deltas: [Delta(key: RecordKey("lap", RecordID("lap\(1_000 + order)")), lattice: life)]))
      entry.digest = n.map { _ in entry.intent.digest }
      entry.resultSeq = state == .acked ? order : nil
      entry.resultEpoch = state == .acked ? "ep-1" : nil
      return entry
    }
    var bound = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    bound.serverEpoch = "ep-1"
    let outbox = [entry("h/0", .held, 1), entry("g/0", .ready, 2), entry("g/1", .ready, 3), entry("s/0", .sent, 4), entry("a/0", .acked, 5)]
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: bound, outbox: outbox.map(IndexedEntry.init), wholeScopes: true), LoadedReplica(meta: ReplicaMeta(replica: "rp_2", state: .anon), wholeScopes: true),
    ]), registry: try Corpus.probeRegistry())
    let taken = try TransactionsTests.readsRecorded(by: store)
    let tallies = try store.read { tx in try ["rp_1", "rp_2"].map(tx.outboxTally) }
    #expect(tallies == [OutboxTally(held: 1, ready: 2, sent: 1, acked: 1), OutboxTally()])
    let tallied = { (handle: Int) in "SELECT state, COUNT(*) AS entries FROM outbox WHERE replica = \(handle) GROUP BY state" }
    #expect(taken() == ["SELECT handle FROM replica WHERE id = 'rp_1'", tallied(1), "SELECT handle FROM replica WHERE id = 'rp_2'", tallied(2)])
    let gestures = try store.read { tx in try ["rp_1", "rp_2"].map(tx.unsentGestures) }
    #expect(gestures == [2, 0])
    let unsent = { (handle: Int) in "SELECT COUNT(DISTINCT gesture_id) FROM outbox WHERE replica = \(handle) AND state IN ('ready', 'sent')" }
    #expect(taken() == ["SELECT handle FROM replica WHERE id = 'rp_1'", unsent(1), "SELECT handle FROM replica WHERE id = 'rp_2'", unsent(2)])
    let plans = try store.read { tx in try [tallied(1), unsent(1)].map(tx.queryPlan) }
    #expect(plans == [["SEARCH outbox USING COVERING INDEX outbox_state (replica=?)"],
                      ["USE TEMP B-TREE FOR count(DISTINCT)", "SEARCH outbox USING INDEX outbox_state (replica=? AND state=?)"]])
  }

  // A replica holds rows while a view of it, confirmed or staged, holds one.
  @Test func aReplicaHoldsRowsWhileAViewOfItHoldsOne() throws {
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let lap = Row(key: RecordKey("lap", "lap00001"), lattice: Lattice(life: Life(.alive, stamp), born: stamp), seq: 1)
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), confirmed: [.product("probe"): Rows([lap])], wholeScopes: true),
      LoadedReplica(meta: ReplicaMeta(replica: "rp_2", state: .anon), wholeScopes: true),
    ]), registry: try Corpus.probeRegistry())
    #expect(try store.read { tx in try ["rp_1", "rp_2"].map(tx.holdsRows) } == [true, false])
  }
}
