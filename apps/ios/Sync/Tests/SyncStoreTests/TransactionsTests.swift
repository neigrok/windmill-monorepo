import Foundation
import SQLite3
import SyncAPI
import SyncCore
import SyncReplica
@testable import SyncStore
import Synchronization
import SyncTesting
import Testing

// The store's Actions under the golden corpus: every client-step vector runs through SQLite, each step as the store's
// transactions over partial loads, and the dumped store must equal the vector's device exactly. What a commit and a
// push result read is named by key, so the same statements answer them whatever the store holds.

@Suite(.overBothForms) struct TransactionsTests {
  static let probe = try! Corpus.probeRegistry()

  static let vectors = try! Corpus.files().filter { Corpus.clientStepFiles.contains($0.path) }.flatMap { try Corpus.vectors(in: $0) }

  @Test(arguments: vectors)
  func everyClientStepVectorHoldsThroughTheStore(_ vector: CorpusVector) throws {
    var stored: StoredDevice?
    let answer = try ClientSteps.run(vector.input, registry: Self.probe) { device, registry, limits, hooks in
      stored = try StoredDevice(seeding: device, registry: registry, limits: limits, deviceHooks: hooks)
      return stored!
    }
    #expect(answer == vector.expect, "\(vector)")
    let store = try #require(stored).store
    let touches = try store.read { try $0.touchIndex() }
    #expect(touches.stored == touches.expected, "\(vector)")
    let acts = try store.read { try $0.actIndex() }
    #expect(acts.stored == acts.expected, "\(vector)")
  }

  static let roadmap = try! Registry(json: Corpus.registryFile("roadmap"))

  // §7.7 joined predictions through SQLite's partial loads: the roadmap vectors of a sub-roadmap the server joins to
  // another, whose settles read the records queued entries carry and whose numbering reads the joined command.
  static let joined = try! Corpus.files().filter { $0.path == "roadmap/client.json" }.flatMap { try Corpus.vectors(in: $0) }
    .filter { $0.name.contains("join") }

  @Test(arguments: joined)
  func aJoinedSubRoadmapsVectorHoldsThroughTheStore(_ vector: CorpusVector) throws {
    let answer = try ClientSteps.run(vector.input, registry: Self.roadmap) { device, registry, limits, hooks in
      try StoredDevice(seeding: device, registry: registry, limits: limits, deviceHooks: hooks)
    }
    #expect(answer == vector.expect, "\(vector)")
  }

  // Steps beyond the corpus, each run through the planners and through the store: the two must agree exactly, and
  // `returns` names what the steps must answer.
  static let beyond: [(name: String, steps: String, returns: [String])] = [
    ("after a re-identify, numbering starts at 1 beside an acked entry that keeps its number", """
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0001", "f": {"title": "a"}}], "deviceNow": 1000},
      {"op": "push", "deviceNow": 1000},
      {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 1000, "epoch": "ep-1", "as": "A", "lastN": 1, "results": [{"n": 1, "s": "ok", "seq": 1}]}}, "deviceNow": 1001},
      {"op": "reidentify", "deviceNow": 1002},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0002", "f": {"title": "b"}}], "deviceNow": 1003},
      {"op": "push", "deviceNow": 1004}
      """, ["intents.0.n=1"]),
    ("an epoch change in a push answer re-identifies, and numbering starts again at 1", """
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0001", "f": {"title": "a"}}], "deviceNow": 1000},
      {"op": "push", "deviceNow": 1000},
      {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 1000, "epoch": "ep-2", "as": "A", "lastN": 1, "results": [{"n": 1, "s": "ok", "seq": 1}]}}, "deviceNow": 1001},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0002", "f": {"title": "b"}}], "deviceNow": 1003},
      {"op": "push", "deviceNow": 1004}
      """, ["intents.0.n=1"]),
    ("a sign-in while the bound replica is paused throws: it re-authenticates or signs out first", """
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0001", "f": {"title": "a"}}], "deviceNow": 1000},
      {"op": "push", "deviceNow": 1000},
      {"op": "pushResponse", "response": {"status": 401, "body": {"serverTime": 1000, "epoch": "ep-1", "error": "unauthenticated"}}, "deviceNow": 1001},
      {"op": "signIn", "account": "A", "holdsRecords": {"probe": true}, "deviceNow": 1002}
      """, ["throws"]),
    ("a gesture id already in the outbox throws, and the entry holding it stays", """
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0001", "f": {"title": "first"}}], "opts": {"gestureId": "x", "hold": true}, "deviceNow": 1000},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0002", "f": {"title": "second"}}], "opts": {"gestureId": "x"}, "deviceNow": 1001}
      """, ["committed", "throws"]),
    ("an atomic gesture changing one record twice throws: one intent holds one delta per record", """
      {"op": "commit", "scope": "self/overlay/b_00000001", "changes": [{"op": "write", "t": "mark", "id": "tag1", "x": {"memo": "one"}},
        {"op": "write", "t": "mark", "id": "tag1", "x": {"memo": "two"}}], "opts": {"atomic": true}, "deviceNow": 1000}
      """, ["throws"]),
    ("an orphan's refusal folds its held-back dependent into its origin's notice, which keeps its place before a later one", """
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0009", "f": {"title": "Thirteen char"}}], "deviceNow": 5000},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0011", "f": {"title": "Thirteen chaR"}}], "deviceNow": 5000},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "update", "t": "card", "id": "card0009", "f": {"title": "Fixed"}},
        {"op": "create", "t": "card", "id": "card0010", "f": {"title": "Fourth"}}], "opts": {"atomic": true}, "deviceNow": 5001},
      {"op": "push", "deviceNow": 5002},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "update", "t": "card", "id": "card0010", "f": {"title": "Edited"}}], "deviceNow": 5003},
      {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 5004, "epoch": "ep-1", "as": "A", "lastN": 3, "results": [
        {"n": 1, "s": "refused", "code": "invalid"}, {"n": 2, "s": "refused", "code": "invalid"}, {"n": 3, "s": "refused", "code": "unknown-record"}]}},
       "deviceNow": 5004}
      """, []),
    ("a device row outside the product's declared rows throws", """
      {"op": "commit", "scope": "self/probe", "changes": [], "opts": {"local": {"café": 1}}, "deviceNow": 1000}
      """, ["throws"]),
  ]

  // §2.5 and §7.1: gesture ids are unique on the device, so a given gesture id that a dormant replica's notice or outbox
  // entry carries is malformed on the bound replica too, in the planners and in the store alike, and nothing is written.
  @Test(arguments: [
    #""notices": [{"id": "notice:g/0", "scope": "self/probe", "code": "invalid", "content": {"d": []}, "at": 950}]"#,
    #"""
      "outbox": [{"localId": "g/0", "gestureId": "g", "lineage": "A", "scope": "self/probe", "state": "ready", "commitOrder": 1,
        "releaseAt": 0, "stamp": "900:0:r_aaaaaaaaaaaa", "intent": {"scope": "self/probe", "gestureId": "g", "d": [{"t": "card",
        "id": "card0009", "born": "900:0:r_aaaaaaaaaaaa", "life": ["alive", "900:0:r_aaaaaaaaaaaa"]}]}}]
      """#,
  ])
  func aGestureIdAnotherReplicaCarriesIsMalformed(_ dormantHolds: String) throws {
    let meta = { (replica: String, state: String, account: String) in
      """
      {"replica": "\(replica)", "state": "\(state)", "account": "\(account)", "nextN": 1, "hlc": {"ms": 0, "counter": 0},
       "hlcHigh": "0:0:", "admittedHigh": "0:0:", "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1",
       "ackThrough": 0, "authPaused": false}
      """
    }
    let seeded = try LoadedDevice(json: try JSON(parsing: """
      {"active": "rp_00000000000000000000000000000002", "replicas": [
        {"meta": \(meta("rp_00000000000000000000000000000001", "dormant", "A")), \(dormantHolds)},
        {"meta": \(meta("rp_00000000000000000000000000000002", "bound", "B"))}]}
      """), registry: Self.probe)
    let commit = try JSON(parsing: #"""
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0010", "f": {"title": "Ten"}}],
       "opts": {"gestureId": "g"}, "deviceNow": 1000}
      """#)
    var planned = PlannedDevice(seeded, registry: Self.probe, limits: Limits())
    var stored = try StoredDevice(seeding: seeded, registry: Self.probe, limits: Limits())
    let taken = CommitFailure.malformed("the gesture id g is taken")
    #expect(try [Self.failure(of: commit, on: &planned), Self.failure(of: commit, on: &stored)] == [taken, taken])
    #expect(try stored.dump() == seeded.json)
    #expect(try planned.dump() == seeded.json)
  }

  // The `CommitFailure` a step throws, nil when it throws none.
  static func failure<Device: ClientDevice>(of step: JSON, on device: inout Device) throws -> CommitFailure? {
    var context = StepContext(registry: probe, identities: try QueuedIdentities([:]), actor: try Stamp.Actor(ClientSteps.actor))
    do {
      _ = try ClientSteps.perform(step, on: &device, context: &context)
      return nil
    } catch let failure as CommitFailure {
      return failure
    }
  }

  // A commit reads what it touches by key: the ids it mints once drawn, the entries that touch the records it reads, the
  // held gestures when it retires, and the commit orders above what it read; a delete and an edit of a capped type read
  // the one record, not the type; a push result's `ok` reads its own entry, and an epoch the replica already holds reads
  // no entry. None reads a device row (§7.3), and each finds its replica's handle by id once. Every statement searches an
  // index but each commit's read of the one row of `device`, and none reads more for a fuller store.
  @Test func aCommitAndAPushResultReadByKeyWhateverTheStoreHolds() throws {
    let runs = try [0, 40].map(Self.readsOfACommitAndAResult)
    #expect(runs[0].reads == runs[1].reads)
    #expect(runs.flatMap(\.scans) == Array(repeating: "SCAN device", count: 6))
    let device = "SELECT fork_guard, pending_sign_in, replica.id AS active FROM device JOIN replica ON replica.handle = device.active_replica"
    let replica = #"SELECT * FROM replica WHERE id = 'rp_1'"#
    let active = "SELECT active_replica FROM device WHERE id = 1"
    let handle = #"SELECT handle FROM replica WHERE id = 'rp_1'"#
    let cursors = "SELECT * FROM cursor WHERE replica = 1"
    let known = "SELECT scope, kind FROM known_scope WHERE replica = 1"
    let confirmed = #"SELECT id FROM row_set WHERE replica = 1 AND scope = 'self/probe' AND role = 'confirmed'"#
    let anyRow = "SELECT EXISTS (SELECT 1 FROM set_row WHERE row_set = 1)"
    let spent = #"SELECT type, id, born, seq FROM spent WHERE replica = 1 AND scope = 'self/probe'"#
    let row = { (type: String, id: String) in
      #"SELECT row FROM set_row WHERE row_set = 1 AND type = '"# + type + #"' AND id = '""# + id + #""'"#
    }
    let touching = { (type: String, id: String) in
      "SELECT outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)\n"
        + #"WHERE outbox_touch.scope = 'self/probe' AND outbox_touch.type = '"# + type + #"' AND outbox_touch.id = '""# + id
        + #""' AND outbox.replica = 1"#
    }
    let carried = { (gestureId: String) -> [String] in
      let journal: String = """
        SELECT EXISTS (SELECT 1 FROM reversible_act WHERE act_id = '\(gestureId)') OR EXISTS (SELECT 1 FROM inverse_request WHERE request_id = '\(gestureId)')
          OR EXISTS (SELECT 1 FROM inverse_request WHERE inverse_act_id = '\(gestureId)') OR EXISTS (SELECT 1 FROM cancellation WHERE inverse_act_id = '\(gestureId)')
        """
      return [#"SELECT EXISTS (SELECT 1 FROM outbox WHERE gesture_id = '"# + gestureId + "')",
              #"SELECT id FROM notice WHERE id >= 'notice:"# + gestureId + #"/' AND id < 'notice:"# + gestureId + "0'", journal]
    }
    let heldGestures = "SELECT gesture.local_id FROM outbox AS held JOIN outbox AS gesture USING (gesture_id)\n"
      + "WHERE held.replica = 1 AND held.state = 'held' AND gesture.replica = 1"
    let above = { (count: Int) in "SELECT local_id, commit_order FROM outbox WHERE replica = 1 ORDER BY commit_order DESC LIMIT \(count)" }
    let entry = { (localId: String) in "SELECT * FROM outbox WHERE local_id IN ('\(localId)')" }
    let mint: [String] = [
      device, replica, replica, cursors, confirmed, anyRow, spent, above(1), known, active,
      replica, cursors, confirmed, row("lap", "0123456789ABCDEF"), anyRow, spent, touching("lap", "0123456789ABCDEF"), above(1), known,
      active,
    ]
    let result: [String] = [
      replica, replica, cursors, "SELECT local_id FROM outbox WHERE replica = 1 AND state = 'sent' AND n = 1", above(2), entry("s0/0"), known,
      active, handle,
    ]
    let heldDelete: [String] = [
      device, replica, replica, cursors, confirmed, row("card", "card0001"), anyRow, spent, touching("card", "card0001"),
      above(1), known, active,
    ]
    let retiring: [String] = [
      device, replica, replica, cursors, confirmed, row("card", "card0001"), anyRow, spent, touching("card", "card0001"),
      heldGestures, above(2), entry("g2/0"), known, active,
    ]
    let expected: [[String]] = [
      mint + carried("g1") + [handle], result, [replica, replica, cursors, above(1), known, active],
      heldDelete + carried("g2") + [handle], retiring + carried("g3") + [handle],
    ]
    #expect(runs[0].reads == expected)
  }

  // The statements that read, of a commit minting a lap, of the `ok` of the entry numbered 1, of the epoch the replica
  // holds, and of a held delete of a card and an edit that retires it, in a bound replica that holds a card, `others`
  // confirmed laps, and `others` sent entries beside the one numbered 1; and the table scans their query plans hold.
  static func readsOfACommitAndAResult(_ others: Int) throws -> (reads: [[String]], scans: [String]) {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let laps = (0..<others).map { Row(key: RecordKey("lap", RecordID("lap\(1000 + $0)")), lattice: life, seq: Int64($0 + 1)) }
    let card = Row(key: RecordKey("card", "card0001"), lattice: life, seq: Int64(others + 1))
    let sent = (0...others).map { index in
      var entry = OutboxEntry(
        localId: "s\(index)/0", gestureId: "s\(index)", lineage: "A", scope: scope, state: .sent, commitOrder: Int64(index + 1),
        releaseAt: 0, stamp: stamp, intent: Intent(n: Int64(index + 1), scope: scope, deltas: [Delta(key: RecordKey("lap", RecordID("sent\(index)")), lattice: life)]))
      entry.digest = entry.intent.digest
      return entry
    }
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: sent.map(IndexedEntry.init), confirmed: [scope: Rows(laps + [card])], wholeScopes: true),
    ]), registry: Self.probe)
    let taken = try Self.readsRecorded(by: store)
    let instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1")
    let identities = try QueuedIdentities(["draws": .array((0..<16).map { JSON($0) })])
    var applying = instance
    let apply = { (step: PushStep) in
      _ = try store.apply(step, replica: "rp_1", instance: &applying, timing: .steady(send: 5000, recv: 5000), identities: try QueuedIdentities([:]))
    }
    _ = try store.commit(Gesture(changes: [.create("lap", ["runId": "run00001", "weight": 5])]), in: scope, instance: instance,
                         identities: identities)
    let commit = taken()
    try apply(.results(ResultBatch(replica: "rp_1", results: [try PushResult(json: ["n": 1, "s": "ok", "seq": 2])], lastN: 1, epoch: "ep-1", isLast: false)))
    let result = taken()
    try apply(.epoch("ep-1"))
    let epoch = taken()
    _ = try store.commit(Gesture(changes: [.delete("card", "card0001")], hold: true), in: scope, instance: instance, identities: identities)
    let heldDelete = taken()
    _ = try store.commit(Gesture(changes: [.update("card", "card0001", ["title": "Kept"])], retire: [RecordRef(type: "card", id: "card0001")]),
                         in: scope, instance: instance, identities: identities)
    let reads = [commit, result, epoch, heldDelete, taken()]
    let plans = try store.read { tx in try reads.joined().flatMap(tx.queryPlan) }
    return (reads, plans.filter { $0.hasPrefix("SCAN") && $0 != "SCAN CONSTANT ROW" })
  }

  // An answer reads no device row, which may hold a photo, until the product's result hook asks for one: its load is then
  // short, and a second one reads all an answer may, so the hook finds any row it asks for.
  @Test func anAnswerLoadsTheDeviceRowsOnceItsProductsHookAsksForOne() throws {
    let hooks = DeviceHooks(commandResultWrites: { command, _, _, row in
      command.name == "probe.start" ? [DeviceWrite(key: "rack", value: ["after": row("rack") ?? .null])] : []
    })
    let store = try StoreMaker.inMemory(registry: Self.probe, deviceHooks: hooks)
    _ = try store.write(.firstLaunch) { _ in Planned((), try StoreTests.seed()) }
    let rows = [DeviceWrite(key: "picture:photo001", value: "a photo"), DeviceWrite(key: "rack", value: 1)]
    let gestures = [
      Gesture(changes: [.update("card", "card0001", ["title": "Two"])], local: rows, gestureId: "edit"),
      Gesture(changes: [], command: Command(name: "probe.predictDay", args: [:]), gestureId: "predict"),
      Gesture(changes: [], command: Command(name: "probe.start", args: ["id": "run00001", "startedAt": 5000, "join": true]), gestureId: "start"),
    ]
    let taken = try Self.readsRecorded(by: store)
    var instance = StoreTests.at(5000)

    let reads = try gestures.enumerated().map { index, gesture in
      _ = try store.commit(gesture, in: StoreTests.scope, instance: instance, identities: try StoreTests.none())
      _ = try store.number(at: 5010)
      _ = taken()
      let n = Int64(index + 1)
      let answer = ResultBatch(replica: "rp_1", results: [try PushResult(json: ["n": JSON(n), "s": "ok", "seq": JSON(n + 1)])], lastN: n, epoch: "ep-1", isLast: true)
      _ = try store.apply(.results(answer), replica: "rp_1", instance: &instance, timing: .steady(send: 5010, recv: 5020), identities: try StoreTests.none())
      return taken()
    }

    let replica = "SELECT * FROM replica WHERE id = 'rp_1'", cursors = "SELECT * FROM cursor WHERE replica = 1"
    let rest = ["SELECT scope, kind FROM known_scope WHERE replica = 1", "SELECT active_replica FROM device WHERE id = 1"]
    let load = { (n: Int, entry: String) in
      [replica, replica, cursors, "SELECT local_id FROM outbox WHERE replica = 1 AND state = 'sent' AND n = \(n)",
       "SELECT local_id, commit_order FROM outbox WHERE replica = 1 ORDER BY commit_order DESC LIMIT 2",
       "SELECT * FROM outbox WHERE local_id IN ('\(entry)')"] + rest
    }
    let everything = [replica, cursors, "SELECT local_id FROM outbox WHERE replica = 1 ORDER BY commit_order",
                      "SELECT * FROM outbox WHERE local_id IN ('edit/0', 'predict/0')", rest[0],
                      "SELECT product, key, value FROM device_row WHERE replica = 1", rest[1]]
    let write = ["SELECT handle FROM replica WHERE id = 'rp_1'"]
    #expect(reads == [load(1, "edit/0") + write, load(2, "predict/0") + write, load(3, "start/0") + everything + write])
    #expect(try store.read { try $0.device(rows: true).activeReplica.deviceRows.all } == ["probe": ["picture:photo001": "a photo", "rack": ["after": 1]]])
  }

  // §7.3 the release timer finds when the next hold is due, and leaving the app releases every hold, through the outbox's
  // state index: the timer decodes no entry, the release the held gestures' entries alone, and each reads the same beside
  // 0 or 10,000 unsent entries.
  @Test func releasingEveryHoldReadsTheHeldEntriesAlone() throws {
    let runs = try [0, 10_000].map(Self.readsOfReleasingEveryHold)
    #expect(runs[0] == runs[1])
    let device = "SELECT fork_guard, pending_sign_in, replica.id AS active FROM device JOIN replica ON replica.handle = device.active_replica"
    let load = [device, #"SELECT * FROM replica WHERE id = 'rp_1'"#, "SELECT * FROM cursor WHERE replica = 1",
                "SELECT gesture.local_id FROM outbox AS held JOIN outbox AS gesture USING (gesture_id)\n"
                  + "WHERE held.replica = 1 AND held.state = 'held' AND gesture.replica = 1"]
    let above = { (count: Int) in "SELECT local_id, commit_order FROM outbox WHERE replica = 1 ORDER BY commit_order DESC LIMIT \(count)" }
    let rest = ["SELECT scope, kind FROM known_scope WHERE replica = 1", "SELECT active_replica FROM device WHERE id = 1"]
    let due = #"SELECT MIN(release_at) FROM outbox WHERE replica = (SELECT handle FROM replica WHERE id = 'rp_1') AND state = 'held'"#
    #expect(runs[0] == [[due], load + [above(1)] + rest, [due],
                        load + [above(2), "SELECT * FROM outbox WHERE local_id IN ('held/0')"] + rest + [#"SELECT handle FROM replica WHERE id = 'rp_1'"#]])
  }

  // The statements that read, of the release timer's wait and of releasing every hold, with none held and then with one
  // held delete, in a bound replica that holds a card and `unsent` ready entries.
  static func readsOfReleasingEveryHold(_ unsent: Int) throws -> [[String]] {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let ready = (0..<unsent).map { index in
      OutboxEntry(localId: "u\(index)/0", gestureId: "u\(index)", lineage: "A", scope: scope, state: .ready, commitOrder: Int64(index + 1),
                  releaseAt: 0, stamp: stamp,
                  intent: Intent(scope: scope, deltas: [Delta(key: RecordKey("lap", RecordID("lap\(10_000 + index)")), lattice: life)]))
    }
    let card = Row(key: RecordKey("card", "card0001"), lattice: life, seq: 1)
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: ready.map(IndexedEntry.init), confirmed: [scope: Rows([card])], wholeScopes: true),
    ]), registry: Self.probe)
    let instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1")
    let taken = try Self.readsRecorded(by: store)
    #expect(try store.read { tx in try tx.nextRelease(of: "rp_1") } == nil)
    let noneDue = taken()
    #expect(try store.releaseAll().value == false)
    let noneHeld = taken()
    _ = try store.commit(Gesture(changes: [.delete("card", "card0001")], hold: true, gestureId: "held"), in: scope, instance: instance,
                         identities: try QueuedIdentities([:]))
    _ = taken()
    #expect(try store.read { tx in try tx.nextRelease(of: "rp_1") } == 5000 + Limits().holdMs)
    let oneDue = taken()
    #expect(try store.releaseAll().value)
    let oneHeld = taken()
    #expect(try store.read { tx in try tx.outboxTally(of: "rp_1") } == OutboxTally(ready: unsent + 1))
    return [noneDue, noneHeld, oneDue, oneHeld]
  }

  // §7.1 step 8: a create of a capped type bounds the type's visible records from the indexes and reads no other record of
  // it while the bound and the create stay within the cap, the same beside 0 or 10,000 unsent entries that each change a
  // confirmed card, and the bound searches indexes alone; one the bound would take past the cap reads the type whole, and
  // is refused as before.
  @Test func aCappedCreateCountsTheTypeWithoutReadingIt() throws {
    let runs = try [0, 10_000].map { try Self.readsOfACappedCreate(besideEntriesOf: ["card0001"], unsent: $0) }
    let replica = #"SELECT * FROM replica WHERE id = 'rp_1'"#
    let cursors = "SELECT * FROM cursor WHERE replica = 1"
    let confirmed = #"SELECT id FROM row_set WHERE replica = 1 AND scope = 'self/probe' AND role = 'confirmed'"#
    let created = #"SELECT row FROM set_row WHERE row_set = 1 AND type = 'card' AND id = '"card0009"'"#
    let anyRow = "SELECT EXISTS (SELECT 1 FROM set_row WHERE row_set = 1)"
    let bound = """
      SELECT COUNT(*) FROM (
        SELECT set_row.id FROM row_set JOIN set_row ON set_row.row_set = row_set.id
        WHERE row_set.replica = 1 AND row_set.scope = 'self/probe' AND row_set.role = 'confirmed' AND set_row.type = 'card' AND set_row.visible
        UNION
        SELECT id FROM outbox_touch WHERE scope = 'self/probe' AND type = 'card')
      """
    let spent = #"SELECT type, id, born, seq FROM spent WHERE replica = 1 AND scope = 'self/probe'"#
    let touchingCreated = "SELECT outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)\n"
      + #"WHERE outbox_touch.scope = 'self/probe' AND outbox_touch.type = 'card' AND outbox_touch.id = '"card0009"' AND outbox.replica = 1"#
    let above = { (count: Int) in "SELECT local_id, commit_order FROM outbox WHERE replica = 1 ORDER BY commit_order DESC LIMIT \(count)" }
    let known = "SELECT scope, kind FROM known_scope WHERE replica = 1"
    let active = "SELECT active_replica FROM device WHERE id = 1"
    let carried = [
      "SELECT EXISTS (SELECT 1 FROM outbox WHERE gesture_id = 'made')", "SELECT id FROM notice WHERE id >= 'notice:made/' AND id < 'notice:made0'",
      """
      SELECT EXISTS (SELECT 1 FROM reversible_act WHERE act_id = 'made') OR EXISTS (SELECT 1 FROM inverse_request WHERE request_id = 'made')
        OR EXISTS (SELECT 1 FROM inverse_request WHERE inverse_act_id = 'made') OR EXISTS (SELECT 1 FROM cancellation WHERE inverse_act_id = 'made')
      """,
    ]
    let load = [replica, cursors, confirmed, created, anyRow, bound, spent, touchingCreated, above(1), known]
    let withinCap = ["SELECT fork_guard, pending_sign_in, replica.id AS active FROM device JOIN replica ON replica.handle = device.active_replica",
                     replica] + carried + load + [active, #"SELECT handle FROM replica WHERE id = 'rp_1'"#]
    #expect(runs.map(\.reads) == [withinCap, withinCap])
    #expect(runs.map(\.scans) == [[], []])
    let atCap = try Self.readsOfACappedCreate(besideEntriesOf: ["card0002", "card0003"], unsent: 2)
    #expect(atCap.outcome == .refused(.cap, detail: ["type": "card", "cap": 3]))
    let whole = [replica, cursors, confirmed, created, "SELECT row FROM set_row WHERE row_set = 1 AND type = 'card'", anyRow, spent,
                 touchingCreated, "SELECT DISTINCT outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)\n"
                   + "WHERE outbox_touch.scope = 'self/probe' AND outbox_touch.type = 'card' AND outbox.replica = 1",
                 above(3), "SELECT * FROM outbox WHERE local_id IN ('u0/0', 'u1/0')", known, active]
    #expect(Array(atCap.reads.suffix(whole.count)) == whole)
    #expect(atCap.reads.filter { $0 == bound }.count == 1)
  }

  // The statements that read, of a create of a card given its id, in a bound replica that holds one confirmed card and
  // `unsent` ready entries, each a live write of the next card `touched` names; the table scans their query plans hold
  // but the one device row's, the bound's merged ids being no table; and the create's outcome.
  static func readsOfACappedCreate(besideEntriesOf touched: [String], unsent: Int) throws -> (reads: [String], scans: [String], outcome: CommitOutcome) {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let ready = (0..<unsent).map { index in
      OutboxEntry(localId: "u\(index)/0", gestureId: "u\(index)", lineage: "A", scope: scope, state: .ready, commitOrder: Int64(index + 1),
                  releaseAt: 0, stamp: stamp,
                  intent: Intent(scope: scope, deltas: [Delta(key: RecordKey("card", RecordID(touched[index % touched.count])), lattice: life)]))
    }
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: ready.map(IndexedEntry.init), confirmed: [scope: Rows([Row(key: RecordKey("card", "card0001"), lattice: life, seq: 1)])],
                    wholeScopes: true),
    ]), registry: Self.probe)
    let taken = try Self.readsRecorded(by: store)
    let outcome = try store.commit(Gesture(changes: [.create("card", id: .given("card0009"), ["title": "Nine"])], gestureId: "made"), in: scope,
                                   instance: Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1"),
                                   identities: try QueuedIdentities([:]))
    let reads = taken()
    let plans = try store.read { tx in try reads.flatMap(tx.queryPlan) }
    return (reads, plans.filter { $0.hasPrefix("SCAN") && !["SCAN CONSTANT ROW", "SCAN device", "SCAN (subquery-2)"].contains($0) }, outcome.value)
  }

  // The SELECTs `store` runs from now on, with their arguments, each handed over once by the function this answers.
  static func readsRecorded(by store: Store) throws -> () -> [String] {
    let statements = Mutex<[String]>([])
    try store.writer.write { db in
      db.trace { event in
        guard case .statement(let statement) = event, statement.sql.hasPrefix("SELECT") else { return }
        statements.withLock { $0.append(statement.expandedSQL) }
      }
    }
    return {
      statements.withLock { recorded in
        defer { recorded = [] }
        return recorded
      }
    }
  }

  // §7.5 step 3: a frame reads of the outbox only what its rules need, never every entry, the same beside 0 or 40 unsent entries.
  @Test func aFrameReadsOfTheOutboxOnlyWhatItsRulesNeed() throws {
    let runs = try [0, 40].map(Self.framesBeside)
    #expect(runs[0].reads == runs[1].reads)
    #expect(runs.map(\.outcomes) == Array(repeating: ["applied", "pull self/probe", "ignored tree/b_00000001", "gone"], count: 2))
    let unsent: [String] = (0..<40).map { (index: Int) -> String in "u\(index)/0" }
    let besideUnsent: [String] = ["b/0"] + unsent
    #expect(runs.map(\.outbox) == [["b/0"], besideUnsent])
    let touching: (String, String?) -> String = { type, id in
      let record: String = id.map { (id: String) -> String in " AND outbox_touch.id = '\"\(id)\"'" } ?? ""
      return """
        SELECT \(id == nil ? "DISTINCT " : "")outbox.local_id FROM outbox_touch JOIN outbox USING (local_id)
        WHERE outbox_touch.scope = 'self/probe' AND outbox_touch.type = '\(type)'\(record) AND outbox.replica = 1
        """
    }
    let covered: (Int) -> [String] = { seq in
      let unprojected: String = """
        SELECT local_id FROM outbox WHERE replica = 1 AND scope = 'self/probe' AND state = 'acked' AND result_epoch = 'ep-1' AND result_seq <= \(seq)
          AND predictions IS NULL
        ORDER BY commit_order LIMIT 33
        """
      let projected: String = """
        SELECT outbox.local_id FROM outbox_projection JOIN outbox USING (local_id)
        WHERE outbox_projection.scope = 'self/probe' AND outbox_projection.covered = 0 AND outbox_projection.result_seq <= \(seq)
          AND outbox.replica = 1 AND outbox.state = 'acked' AND outbox.result_epoch = 'ep-1'
        ORDER BY outbox.commit_order LIMIT 33
        """
      let joined: String = """
        SELECT EXISTS (SELECT 1 FROM outbox_projection JOIN outbox USING (local_id)
          WHERE outbox_projection.scope = 'self/probe' AND outbox_projection.covered = 0 AND outbox_projection.result_seq <= \(seq)
            AND outbox.replica = 1 AND outbox.state = 'acked' AND outbox.result_epoch = 'ep-1' AND outbox.write_targets IS NOT NULL)
        """
      return [unprojected, projected, joined]
    }
    let scope: (String) -> [String] = { scope in
      let entries: String = "SELECT local_id FROM outbox WHERE replica = 1 AND scope = '\(scope)'"
      let projections: String =
        "SELECT outbox.local_id FROM outbox_projection JOIN outbox USING (local_id) WHERE outbox_projection.scope = '\(scope)' AND outbox.replica = 1"
      return [entries, projections]
    }
    let targets: String = """
      SELECT outbox_projection.scope FROM outbox_projection JOIN outbox USING (local_id)
      WHERE outbox_projection.covered = 0 AND outbox.replica = 1
      ORDER BY outbox.commit_order, outbox_projection.scope <> outbox.scope, outbox_projection.scope
      """
    let above: (Int) -> String = { count in "SELECT local_id, commit_order FROM outbox WHERE replica = 1 ORDER BY commit_order DESC LIMIT \(count)" }
    let entries: ([String]) -> String = { localIds in
      "SELECT * FROM outbox WHERE local_id IN (" + localIds.map { "'\($0)'" }.joined(separator: ", ") + ")"
    }
    let settling: [String] = [touching("card", "card0009"), touching("board", nil), targets, above(3), entries(["a/0", "b/0"])] + covered(6)
    let pastAGap: [String] = [touching("card", "card0010"), touching("board", nil), targets, above(2), entries(["b/0"])] + covered(9)
    let notFound: [String] = [touching("board", "b_00000001"), touching("board", nil), targets, above(2), entries(["b/0"])]
      + scope("tree/b_00000001") + scope("self/overlay/b_00000001")
    let gone: [String] = [touching("board", nil), targets, above(3), entries(["b/0", "t/0"])] + scope("tree/b_00000002")
      + scope("self/overlay/b_00000002")
    let expected: [[String]] = [settling, pastAGap, notFound, gone].map { (reads: [String]) -> [String] in reads.sorted() }
    #expect(runs[0].reads == expected)
  }

  // A settling change, a change past a gap, a not-found whose board's create waits, a gone: their outbox reads and outcomes, the outbox after.
  static func framesBeside(_ unsent: Int) throws -> (reads: [[String]], outcomes: [String], outbox: [String]) {
    let product = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let entry = { (localId: String, scope: ScopeRef, order: Int64, key: RecordKey, n: Int64?, resultSeq: Int64?) in
      var entry = OutboxEntry(
        localId: localId, gestureId: String(localId.dropLast(2)), lineage: "A", scope: scope, state: n == nil ? .ready : .acked,
        commitOrder: order, releaseAt: 0, stamp: stamp, intent: Intent(n: n, scope: scope, deltas: [Delta(key: key, lattice: life)]))
      entry.digest = n.map { _ in entry.intent.digest }
      entry.resultSeq = resultSeq
      entry.resultEpoch = resultSeq.map { _ in "ep-1" }
      return entry
    }
    let outbox = [
      entry("a/0", product, 1, RecordKey("day", "2026-09-01"), 1, 6),
      entry("t/0", .tree("b_00000002"), 2, RecordKey("tag", "tag-1"), 2, 2),
      entry("b/0", product, 3, RecordKey("board", "b_00000001"), nil, nil),
    ] + (0..<unsent).map { entry("u\($0)/0", product, Int64(4 + $0), RecordKey("lap", RecordID("lap\(1_000 + $0)")), nil, nil) }
    let board = Row(key: RecordKey("board", "b_00000002"), lattice: life, seq: 1)
    let booted = { (seq: Int64, rows: [Row]) in
      CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: seq).text, digest: ScopeDigest(rows: rows.map(\.json)), booted: true)
    }
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: outbox.map(IndexedEntry.init), confirmed: [product: Rows([board])],
                    cursors: [product: booted(5, [board]), .tree("b_00000002"): booted(1, [])], wholeScopes: true),
    ]), registry: Self.probe)
    let card = { (id: String, seq: Int64) in Row(key: RecordKey("card", RecordID(id)), lattice: life, seq: seq) }
    let change = { (row: Row, digested: [Row]) in
      try LiveFrame(json: [
        "op": "change", "as": "A", "scope": product.json, "epoch": "ep-1", "seq": JSON(row.seq), "rows": [row.json],
        "digest": .string(ScopeDigest(rows: digested.map(\.json)).hex),
      ])
    }
    let frames = [
      try change(card("card0009", 6), [board, card("card0009", 6)]), try change(card("card0010", 9), []),
      LiveFrame.notFound(.tree("b_00000001"), servedAs: "A"), .gone(.tree("b_00000002"), servedAs: "A"),
    ]
    let taken = try Self.readsRecorded(by: store)
    var reads: [[String]] = []
    var outcomes: [String] = []
    for frame in frames {
      let applied = try #require(try store.apply(
        frame, replica: "rp_1", subscribed: .own(Subscriptions(products: ["probe"], opened: [])), settling: 32,
        instance: Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1")).value)
      reads.append(taken().filter { $0.contains("outbox") }.sorted())
      outcomes.append(([applied.outcome.rawValue] + applied.next.map(\.text) + (applied.unsettled ? ["unsettled"] : [])).joined(separator: " "))
    }
    let left = try store.read { try $0.device(rows: true).activeReplica.outbox.map(\.localId) }
    return (reads, outcomes, left)
  }

  // §2.5 a reconcile, a pull's plan, engine start and a sign-in's begin and cancel read of the outbox what they decide by,
  // never every entry: the same statements beside 0 or 1,000 unsent entries.
  @Test func theLifecycleAndAPullsPlanReadTheSameWhateverIsQueued() throws {
    let runs = try [0, 1_000].map(Self.lifecycleBeside)
    #expect(runs[0] == runs[1])
    #expect(!runs[1].joined().contains { $0.contains("'u") })
  }

  // The statements that read of the outbox in a reconcile, a pull's plan of the set apart and engine start in a bound
  // replica whose board b_00000001 waits for its create, and in a sign-in's begin and cancel in an anon one, each beside
  // `unsent` ready laps.
  static func lifecycleBeside(_ unsent: Int) throws -> [[String]] {
    let product = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let life = Lattice(life: Life(.alive, stamp), born: stamp)
    let entry = { (localId: String, order: Int64, key: RecordKey, n: Int64?) in
      var entry = OutboxEntry(localId: localId, gestureId: String(localId.dropLast(2)), lineage: "A", scope: product, state: n == nil ? .ready : .acked,
                              commitOrder: order, releaseAt: 0, stamp: stamp, intent: Intent(n: n, scope: product, deltas: [Delta(key: key, lattice: life)]))
      entry.digest = n.map { _ in entry.intent.digest }
      entry.resultSeq = n.map { _ in 6 }
      entry.resultEpoch = n.map { _ in "ep-1" }
      return entry
    }
    let laps = (0..<unsent).map { entry("u\($0)/0", Int64(3 + $0), RecordKey("lap", RecordID("lap\(1_000 + $0)")), nil) }
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let board = Row(key: RecordKey("board", "b_00000002"), lattice: life, seq: 1)
    let booted = { (seq: Int64, rows: [Row]) in
      CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: seq).text, digest: ScopeDigest(rows: rows.map(\.json)), booted: true)
    }
    let bound = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(forkGuard: "fg-1"), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: ([entry("a/0", 1, RecordKey("day", "2026-09-01"), 1), entry("b/0", 2, RecordKey("board", "b_00000001"), nil)]
                                         + laps).map(IndexedEntry.init),
                    confirmed: [product: Rows([board])], cursors: [product: booted(5, [board]), .tree("b_00000002"): booted(1, [])], wholeScopes: true),
    ]), registry: Self.probe)
    let anon = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_2", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_2", state: .anon), outbox: laps.map(IndexedEntry.init), wholeScopes: true),
    ]), registry: Self.probe)
    let (fromBound, fromAnon) = (try Self.readsRecorded(by: bound), try Self.readsRecorded(by: anon))
    let ofTheOutbox = { (taken: () -> [String]) in taken().filter { $0.contains("outbox") }.sorted() }
    var reads: [[String]] = []

    let set = try bound.reconcile(.own(Subscriptions(products: ["probe"], opened: []))).value
    #expect(set == [product, .tree("b_00000001"), .overlay("b_00000001"), .tree("b_00000002"), .overlay("b_00000002")])
    reads.append(ofTheOutbox(fromBound))
    let plan = try #require(try bound.pullPlan(set, replica: "rp_1", joined: .apart(turn: false)))
    #expect(plan.request?.scopes.map(\.scope) == [product, .tree("b_00000002"), .overlay("b_00000002")])
    #expect(plan.later.isEmpty && plan.waiting == [.tree("b_00000001"), .overlay("b_00000001")] && !plan.joinedAlone)
    reads.append(ofTheOutbox(fromBound))
    var instance = Self.instance(5000)
    let started = try bound.start(backup: .held("fg-1"), instance: &instance, identities: try QueuedIdentities(["actors": ["r_bbbbbbbbbbbb"]])).value
    #expect(started.actor == (try Stamp.Actor("r_bbbbbbbbbbbb")) && !started.reidentified && started.forkGuard == "fg-1" && started.pendingSignIn == nil)
    reads.append(ofTheOutbox(fromBound))
    #expect(try bound.read { try $0.device(rows: true).activeReplica.outbox.count } == 2 + unsent)

    _ = try anon.beginSignIn(account: "A")
    #expect(try anon.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
    reads.append(ofTheOutbox(fromAnon))
    #expect(try anon.cancelSignIn(account: "A").value == "A")
    #expect(try anon.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    reads.append(ofTheOutbox(fromAnon))
    return reads
  }

  // §7.5 step 2 under E-7: a settling slice finds an acked entry's uncovered projection through the projection index, past
  // any number of entries whose projection there is covered already, so a covered marker never starves one that is not.
  // Marking it covered is the slice's work though its entry still waits on its tree; the reads are the same beside 0 or 40
  // covered entries.
  @Test func aSettlingSliceReachesAnUncoveredProjectionPastCoveredOnes() throws {
    let runs = try [0, 40].map(Self.settlingBeside)
    #expect(runs[0].reads == runs[1].reads)
    #expect(runs.map(\.settled) == [[1, 0], [1, 0]])
    let tree = ScopeRef.tree("b_00000001")
    let projections: [Projection] = [Projection(scope: .product("probe"), resultSeq: 1, covered: true), Projection(scope: tree, resultSeq: 9)]
    #expect(runs.map(\.projections) == [projections, projections])
  }

  // Two slices of `self/probe` beside `covered` acked opted entries covered there already, then the entry whose projection
  // there its cursor now covers: what each resolved, the outbox reads, and that entry's projections after.
  static func settlingBeside(_ covered: Int) throws -> (reads: [String], settled: [Int], projections: [Projection]) {
    let product = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let entry = { (localId: String, order: Int64, coveredHere: Bool) in
      var entry = OutboxEntry(
        localId: localId, gestureId: String(localId.dropLast(2)), lineage: "A", scope: product, state: .acked, commitOrder: order,
        releaseAt: 0, stamp: stamp, intent: Intent(n: order, scope: product, command: Command(name: "probe.capture", args: [:])),
        predictions: [Projection(scope: product, resultSeq: 1, covered: coveredHere), Projection(scope: .tree("b_00000001"), resultSeq: 9)])
      entry.digest = entry.intent.digest
      entry.resultSeq = 1
      entry.resultEpoch = "ep-1"
      return entry
    }
    let coveredEntries: [OutboxEntry] = (0..<covered).map { (index: Int) -> OutboxEntry in entry("c\(index)/0", Int64(index + 1), true) }
    let outbox: [OutboxEntry] = coveredEntries + [entry("x/0", Int64(covered + 1), false)]
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: outbox.map(IndexedEntry.init), cursors: [product: CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 1).text, booted: true)],
                    wholeScopes: true),
    ]), registry: Self.probe)
    let taken = try Self.readsRecorded(by: store)
    let settled = try (0..<2).map { _ in try #require(try store.settle(product, replica: "rp_1", count: 1).value).resolved }
    let reads = taken().filter { $0.contains("outbox") }
    let projections = try store.read { try $0.device(rows: true).activeReplica.entry("x/0")?.predictions ?? [] }
    return (reads, settled, projections)
  }

  // §7.5 step 2: a settling slice reads none of the journal, nor the entries its acts name, so a slice holds the writer for
  // its entries alone, whatever acts are journaled beside them. Here an act names an acked entry the slice does not cover.
  @Test func aSettlingSliceReadsNoneOfTheJournal() throws {
    let product = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let entry = { (localId: String, order: Int64, covered: Bool) in
      var entry = OutboxEntry(
        localId: localId, gestureId: String(localId.dropLast(2)), lineage: "A", scope: product, state: .acked, commitOrder: order,
        releaseAt: 0, stamp: stamp, intent: Intent(n: order, scope: product, command: Command(name: "probe.capture", args: [:])),
        predictions: [Projection(scope: product, resultSeq: 1, covered: covered), Projection(scope: .tree("b_00000001"), resultSeq: 9)])
      entry.digest = entry.intent.digest
      entry.resultSeq = 1
      entry.resultEpoch = "ep-1"
      return entry
    }
    let act = ReversibleAct(actId: "act", sourceEntries: [JournalSource(localId: "act/0", originScope: product, recipes: [], preimages: [])])
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [entry("act/0", 1, true), entry("x/0", 2, false)].map(IndexedEntry.init),
                    cursors: [product: CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 1).text, booted: true)],
                    journal: .whole(Journal(acts: [act])), wholeScopes: true),
    ]), registry: Self.probe)
    let taken = try Self.readsRecorded(by: store)
    let settled = try #require(try store.settle(product, replica: "rp_1", count: 1).value)
    let reads = taken()
    #expect(settled.resolved == 1 && !settled.left)
    #expect(!reads.contains { $0.contains("reversible_act") || $0.contains("act_preimage") || $0.contains("act_source") || $0.contains("'act/0'") })
    #expect(try store.read { try $0.device(rows: true).activeReplica.journal.acts } == [act])
  }

  // §7.5 steps 2–3: a page chunk or a frame reads the journal only where it may end a scope. A frame or a chunk of rows that
  // ends none reads no act, nor the entries the journal's acts name; the chunk whose dead board ends its tree reads the
  // journal whole and takes that tree's values out of it, as the planners do over the whole replica.
  @Test func aPageChunkOrAFrameReadsTheJournalOnlyWhereItEndsAScope() throws {
    let product = ScopeRef.product("probe")
    let tree = ScopeRef.tree("b_00000002")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let alive = Lattice(life: Life(.alive, stamp), born: stamp)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    var tagged = OutboxEntry(
      localId: "act/0", gestureId: "act", lineage: "A", scope: tree, state: .acked, commitOrder: 1, releaseAt: 0, stamp: stamp,
      intent: Intent(n: 1, scope: tree, deltas: [Delta(key: RecordKey("tag", "tag-1"), lattice: alive)]))
    tagged.digest = tagged.intent.digest
    tagged.resultSeq = 4
    tagged.resultEpoch = "ep-1"
    let act = ReversibleAct(actId: "act", sourceEntries: [JournalSource(localId: "act/0", originScope: tree, recipes: [], preimages: [])])
    let board = Row(key: RecordKey("board", "b_00000002"), lattice: alive, seq: 1)
    let cursor = Cursor(epoch: "ep-1", mode: .live, seq: 1).text
    let seeded = LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [IndexedEntry(tagged)], confirmed: [product: Rows([board])],
                    cursors: [product: CursorRecord(cursor: cursor, digest: ScopeDigest(rows: [board.json]), booted: true),
                              tree: CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 2).text, booted: true)],
                    journal: .whole(Journal(acts: [act])), wholeScopes: true),
    ])
    let stored = try StoredDevice(seeding: seeded, registry: Self.probe, limits: Limits())
    var planned = PlannedDevice(seeded, registry: Self.probe, limits: Limits())
    let card = Row(key: RecordKey("card", "card0009"), lattice: alive, seq: 2)
    let dead = Row(key: board.key, lattice: Lattice(life: Life(.dead, try Stamp("2000:0:r_aaaaaaaaaaaa")), born: stamp), seq: 3)
    let page = PullPage(scope: product, body: .rows(RowsPage(
      rows: [card, dead], cursor: Cursor(epoch: "ep-1", mode: .live, seq: 3).text, more: false, seq: 3,
      digest: ScopeDigest(rows: [card.json]))))
    let steps: [PullStep] = [.page(page, requested: cursor, chunk: PageChunk(rows: 0..<1, isLast: false)),
                             .page(page, requested: cursor, chunk: PageChunk(rows: 1..<2, isLast: true))]
    let instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1")
    let tag = Row(key: RecordKey("tag", "tag-2"), lattice: alive, seq: 3)
    let frame = try LiveFrame(json: [
      "op": "change", "as": "A", "scope": tree.json, "epoch": "ep-1", "seq": 3, "rows": [tag.json], "digest": .string(ScopeDigest(rows: [tag.json]).hex),
    ])
    let taken = try Self.readsRecorded(by: stored.store)
    var reads: [[String]] = []
    let framed = try #require(try stored.store.apply(frame, replica: "rp_1", subscribed: .given([product, tree]), settling: .max, instance: instance).value)
    #expect(framed.outcome == .applied)
    reads.append(taken().filter { read in ["reversible_act", "act_preimage", "act_source", "'act/0'"].contains { read.contains($0) } })
    _ = try planned.apply(frame, subscribed: [product, tree], instance: instance)
    for step in steps {
      var applying = instance
      _ = try #require(try stored.store.apply(step, replica: "rp_1", account: "A", subscribed: .given([product, tree]), instance: &applying,
                                              timing: .steady(send: 5000, recv: 5000), identities: try QueuedIdentities([:])).value)
      reads.append(taken().filter { read in ["reversible_act", "act_preimage", "act_source", "'act/0'"].contains { read.contains($0) } })
      applying = instance
      _ = try planned.apply(step, subscribed: [product, tree], instance: &applying, timing: .steady(send: 5000, recv: 5000),
                            identities: try QueuedIdentities([:]))
    }
    #expect(reads[0].isEmpty && reads[1].isEmpty)
    #expect(reads[2].contains { $0.contains("reversible_act") })
    #expect(try stored.activeReplica().journal.acts.map { $0.sourceEntries.map(\.unavailable) } == [[true]])
    #expect(try stored.dump() == planned.dump())
  }

  // §7.5 step 2 beside the journal, a row a chunk: each undo vector, and each roadmap vector, that pulls, again with every
  // page applied one row a transaction, so the chunk of a dead board ends its tree beside journaled acts and reads the
  // journal whole while every other chunk reads none of it, through the store, which must agree exactly with the planners
  // over the whole replica.
  static let pulling = (vectors.filter { $0.file.hasPrefix("undo/") }.map { ($0, probe) }
    + (try! Corpus.files().filter { $0.path == "roadmap/client.json" }.flatMap { try Corpus.vectors(in: $0) }).map { ($0, roadmap) })
    .filter { $0.0.input.jcsText.contains("\"pullResponse\"") }

  @Test func thePullingVectorsHoldATreeEndBesideJournaledActs() {
    #expect(Self.pulling.contains { $0.0.name == "a tree that dies takes its values out of the journal, and its sources become unavailable" })
  }

  @Test(arguments: pulling.indices)
  func aPullingVectorAppliedARowAChunkHoldsThroughTheStore(_ index: Int) throws {
    let (vector, registry) = Self.pulling[index]
    var input = try vector.input.asObject()
    input["steps"] = .array(try input.member("steps").asArray().map { (step: JSON) throws -> JSON in
      guard try step.member("op").asString() == "pullResponse" else { return step }
      var chunked = try step.asObject()
      chunked["chunk"] = 1
      return .object(chunked)
    })
    let planned = try ClientSteps.run(.object(input), registry: registry) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let stored = try ClientSteps.run(.object(input), registry: registry) { try StoredDevice(seeding: $0, registry: $1, limits: $2, deviceHooks: $3) }
    #expect(stored == planned, "\(vector)")
  }

  // §7.5 steps 2–3 beside an Undo of a tree's act: the undo vector whose tree dies, ended instead by a frame or a pull of a
  // row a chunk, while the Undo's request waits on its tree slot, after that slot is answered and after the request
  // settles, and a frame in the tree that ends nothing. Each reads the Undo's result before and after its answer, through
  // the store, which must agree exactly with the planners over the whole replica.
  static let treeEnds: [(name: String, input: JSON)] = {
    let base = vectors.first { $0.name == "a tree that dies takes its values out of the journal, and its sources become unavailable" }!
    let steps = try! base.input.member("steps").asArray()
    let born = "1000:0:r_aaaaaaaaaaaa", later = "9500:0:r_bbbbbbbbbbbb"
    let deadBoard: JSON = ["t": "board", "id": "b_00000001", "life": ["dead", .string(later)], "born": .string(born), "seq": 4]
    let tag: JSON = ["t": "tag", "id": "elm", "life": ["alive", .string(later)], "born": .string(later), "f": ["label": ["Elm", .string(later)]], "seq": 4]
    let frame = { (body: JSON) -> JSON in ["op": "frame", "deviceNow": 9500, "frame": body] }
    let change = { (scope: String, rows: [JSON]) -> JSON in
      frame(["op": "change", "as": "A", "scope": .string(scope), "epoch": "ep-1", "seq": 4, "rows": .array(rows),
             "digest": .string(String(repeating: "0", count: 64))])
    }
    let read: JSON = ["op": "readInverseResult", "requestId": "g3"]
    let (treeAnswer, productPush, productAnswer) = (steps[10], steps[11], steps[12])
    var chunked = try! steps[15].asObject()
    chunked["chunk"] = 1
    let waiting = Array(steps[0...9])
    let cases: [(String, [JSON])] = [
      ("a frame's dead board ends the tree while the Undo waits on its slot there", waiting + [change("self/probe", [deadBoard]), read, treeAnswer, read]),
      ("a gone frame ends the tree while the Undo waits on its slot there",
       waiting + [frame(["op": "gone", "as": "A", "scope": "tree/b_00000001"]), read, treeAnswer, read]),
      ("a not-found frame ends the tree while the Undo waits on its slot there",
       waiting + [frame(["op": "not-found", "as": "A", "scope": "tree/b_00000001"]), read]),
      ("a frame of a tag in the tree ends nothing while the Undo waits on its slot there",
       waiting + [change("tree/b_00000001", [tag]), read, treeAnswer, read]),
      ("a frame's dead board ends the tree once its slot is answered and the product slot is sent",
       Array(steps[0...11]) + [change("self/probe", [deadBoard]), read, productAnswer, read]),
      ("a frame's dead board ends the tree after the Undo settles", Array(steps[0...12]) + [change("self/probe", [deadBoard]), read]),
      ("a pull of a row a chunk ends the tree while the Undo waits on its slot there", waiting + [steps[14], .object(chunked), read, treeAnswer, read]),
      ("a frame's dead board ends the tree after its slot is answered, before the product slot's answer",
       waiting + [treeAnswer, productPush, change("self/probe", [deadBoard]), read, productAnswer, read]),
    ]
    return cases.map { name, steps in
      var input = try! base.input.asObject()
      input["steps"] = .array(steps)
      return (name, .object(input))
    }
  }()

  @Test(arguments: treeEnds.indices)
  func aFrameOrAChunkEndingATreeBesideAnUndoHoldsThroughTheStore(_ index: Int) throws {
    let (name, input) = Self.treeEnds[index]
    let planned = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let stored = try ClientSteps.run(input, registry: Self.probe) { try StoredDevice(seeding: $0, registry: $1, limits: $2, deviceHooks: $3) }
    #expect(stored == planned, "\(name)")
  }

  // §7.5 step 2 beside the journal: each undo vector again with every pull page settling one entry as it stores its cursor
  // and the rest in slices of one, run through the planners and through the store, which must agree exactly; the Undo
  // after a slice finds its act's history as the planners do.
  static let journaled = vectors.filter { $0.file.hasPrefix("undo/") && $0.input.jcsText.contains("\"pullResponse\"") }

  @Test(arguments: journaled)
  func anUndoVectorSettlingInSlicesHoldsThroughTheStore(_ vector: CorpusVector) throws {
    var input = try vector.input.asObject()
    input["steps"] = .array(try input.member("steps").asArray().map { (step: JSON) throws -> JSON in
      guard try step.member("op").asString() == "pullResponse" else { return step }
      var sliced = try step.asObject()
      sliced["settle"] = 1
      return .object(sliced)
    })
    let planned = try ClientSteps.run(.object(input), registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let stored = try ClientSteps.run(.object(input), registry: Self.probe) { try StoredDevice(seeding: $0, registry: $1, limits: $2, deviceHooks: $3) }
    #expect(stored == planned, "\(vector)")
  }

  // §7.7 joined predictions settled in slices alone: each joined sub-roadmap vector again with every page leaving the
  // entries its cursor covers to settling slices of one, so each joined projection is rebased by a slice's read of the
  // records queued entries write, through the store, which must agree exactly with the planners settling as the vector
  // does.
  @Test(arguments: joined)
  func aJoinedSubRoadmapSettledInSlicesAloneHoldsThroughTheStore(_ vector: CorpusVector) throws {
    var input = try vector.input.asObject()
    input["steps"] = .array(try input.member("steps").asArray().map { (step: JSON) throws -> JSON in
      guard try step.member("op").asString() == "pullResponse" else { return step }
      var sliced = try step.asObject()
      sliced["settle"] = 1
      return .object(sliced)
    })
    let planned = try ClientSteps.run(.object(input), registry: Self.roadmap) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let stored = try ClientSteps.run(.object(input), registry: Self.roadmap) {
      try StoredDevice(seeding: $0, registry: $1, limits: $2, deviceHooks: $3, settlesInSlicesAlone: true)
    }
    #expect(stored == planned, "\(vector)")
  }

  // Settling slices beside the rest of the journal: an inverse request still waiting, a held entry, and the ready entry
  // of the request's inverse act, beside an act whose sources two acked entries are. The slices resolve the acked
  // entries one at a time and leave the others queued, and the journal stays exactly as it was, the request waiting.
  @Test func settlingSlicesLeaveAWaitingRequestAndItsInverseEntryAsTheyWere() throws {
    let product = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let entry = { (localId: String, order: Int64, state: EntryState) in
      var entry = OutboxEntry(
        localId: localId, gestureId: String(localId.dropLast(2)), lineage: "A", scope: product, state: state, commitOrder: order,
        releaseAt: state == .held ? 99_999_999 : 0, stamp: stamp,
        intent: Intent(n: state == .acked ? order : nil, scope: product, command: Command(name: "probe.capture", args: [:])))
      if state == .acked {
        entry.digest = entry.intent.digest
        entry.resultSeq = 1
        entry.resultEpoch = "ep-1"
      }
      return entry
    }
    var inverse = entry("inv/0", 4, .ready)
    inverse.inverseOf = "req"
    let act = ReversibleAct(actId: "a", sourceEntries: ["a/0", "b/0", "h/0"].map {
      JournalSource(localId: $0, originScope: product, recipes: [], preimages: [])
    })
    let request = try InverseRequest(json: [
      "version": 1, "requestId": "req", "sourceActId": "a", "inverseActId": "inv", "state": "waiting", "requestedAt": 1,
      "slots": [["localId": "inv/0", "commitOrder": 4, "originScope": product.json, "recipe": ["kind": "withdrawn", "command": "probe.capture"], "state": "waiting"]],
    ])
    let journal = Journal(acts: [act], inverses: [request])
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [entry("a/0", 1, .acked), entry("b/0", 2, .acked), entry("h/0", 3, .held), inverse].map(IndexedEntry.init),
                    cursors: [product: CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 5).text, booted: true)],
                    journal: .whole(journal), wholeScopes: true),
    ]), registry: Self.probe)
    let first = try #require(try store.settle(product, replica: "rp_1", count: 1).value)
    let second = try #require(try store.settle(product, replica: "rp_1", count: 1).value)
    let after = try store.read { try $0.device(rows: true).activeReplica }
    #expect(first.resolved == 1 && first.left && second.resolved == 1 && !second.left)
    #expect(after.outbox.map(\.localId) == ["h/0", "inv/0"])
    #expect(after.journal == journal)
    #expect(after.journal.inverses.map(\.state) == [.waiting])
  }

  // A commit whose gesture mints any number of ids loads the replica twice: once for what the gesture names, and once
  // more with every id it drew.
  @Test func aCommitMintingAnyNumberOfIdsLoadsTheReplicaTwice() throws {
    let loads = try [1, 5, 20].map { count -> Int in
      let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
        LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true),
      ]), registry: Self.probe)
      let taken = try Self.readsRecorded(by: store)
      let laps = (0..<count).map { _ in Change.create("lap", ["runId": "run00001", "weight": 5]) }
      let outcome = try store.commit(
        Gesture(changes: laps), in: .product("probe"), instance: Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 5000, appVersion: "1"),
        identities: try QueuedIdentities(["draws": .array((0..<(16 * count)).map { JSON($0 % 62) })])).value
      guard case .committed(let receipt) = outcome else { return -1 }
      #expect(Set(receipt.ids).count == count)
      return taken().filter { $0.hasPrefix("SELECT * FROM cursor") }.count
    }
    #expect(loads == [2, 2, 2])
  }

  // A commit reads of the journal its inverse requests alone while none is unsettled: an act journaled beside it, and the
  // entry the act names, stay unread, so the commit costs the same whatever the journal holds.
  @Test func aCommitReadsTheJournalWholeOnlyWhereAnInverseRequestIsUnsettled() throws {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let card = Row(key: RecordKey("card", "card0001"), lattice: Lattice(life: Life(.alive, stamp), born: stamp), seq: 1)
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), confirmed: [scope: Rows([card])], wholeScopes: true),
    ]), registry: Self.probe)
    let day = RecordAddress(scope: scope, key: RecordKey("day", "2026-09-01"))
    let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.createdRecord(restoreCommand: "probe.restore", record: day)])])
    let act = try store.commitAct(instance: Self.instance(5000), identities: try QueuedIdentities([:]), prepare: { _, _ in
      (ActRequest(scopes: [scope], gestureId: "act", undo: undo), ())
    }, segment: { _, _, _, _ in Gesture(changes: [.put("day", day.key.id, present: true, ["score": 1])]) })
    guard case .committed? = act.value.outcome else {
      Issue.record("the act was not journaled")
      return
    }
    let taken = try Self.readsRecorded(by: store)
    _ = try store.commit(Gesture(changes: [.update("card", "card0001", ["title": "Read"])], gestureId: "read"), in: scope,
                         instance: Self.instance(5001), identities: try QueuedIdentities([:]))
    let reads = taken()
    #expect(reads.contains("SELECT request FROM inverse_request WHERE replica = 1 ORDER BY request_id"))
    #expect(!reads.contains { $0.hasPrefix("SELECT act FROM reversible_act") || $0.hasPrefix("SELECT receipt FROM cancellation") })
    #expect(!reads.contains { $0.contains("'act/0'") })
  }

  // An act's staging writes inside a savepoint the act rolls back, so what a staged part ended is stored again when the
  // act commits, and each entry the staging wrote is read again as stored: a part that retires a held removal ends it,
  // and folds the entry that carried its life, again as the act commits.
  @Test func anActEndsAgainWhatItsStagingEndedAndRolledBack() throws {
    let scope = ScopeRef.product("probe")
    let day: RecordID = "2026-09-01"
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true),
    ]), registry: Self.probe)
    let gestures = [Gesture(changes: [.put("day", day, present: true, ["score": 1])], gestureId: "made"),
                    Gesture(changes: [.delete("day", day)], hold: true, gestureId: "held"),
                    Gesture(changes: [.put("day", day, present: nil, ["score": 2])], gestureId: "carried")]
    for (index, gesture) in gestures.enumerated() {
      _ = try store.commit(gesture, in: scope, instance: Self.instance(5000 + Int64(index)), identities: try QueuedIdentities([:]))
    }
    let retiring = Gesture(changes: [.put("day", day, present: true, ["score": 3])], retire: [RecordRef(type: "day", id: day)], gestureId: "act")
    var staged: [String] = []
    let act = try store.commitAct(instance: Self.instance(5010), identities: try QueuedIdentities([:]),
                                  prepare: { (tx: StoreTransaction, staging: ActStaging) throws -> (ActRequest?, Void) in
      let refused = try staging.stage(retiring, in: scope)
      #expect(refused == nil)
      staged = try tx.replica("rp_1")!.outbox.map(\.localId)
      return (ActRequest(scopes: [scope], gestureId: "act"), ())
    }, segment: { _, _, _, _ in retiring })
    guard case .committed(let receipt)? = act.value.outcome else {
      Issue.record("the act did not commit")
      return
    }
    #expect(staged == ["made/0", "staged/0"])
    #expect(receipt.retired == ["held"])
    #expect(try store.read { tx in try tx.replica("rp_1")!.outbox.map(\.localId) } == ["made/0", "act/0"])
  }

  // A transaction holds each entry it decodes, and one it writes it decodes again as written, then holds: a savepoint that
  // rolls back, by its answer or by a throw, drops what it wrote, so the entry reads as the savepoint found it. A savepoint
  // inside another drops only its own writes, and an outer one rolled back drops what an inner one kept.
  @Test func aSavepointRolledBackForgetsTheEntriesWrittenInsideIt() throws {
    let scope = ScopeRef.product("probe")
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true),
    ]), registry: Self.probe)
    for (index, day) in ["2026-09-01", "2026-09-02"].enumerated() {
      _ = try store.commit(Gesture(changes: [.put("day", RecordID(day), present: true, ["score": 1])], gestureId: "g\(index)"), in: scope,
                           instance: Self.instance(5000 + Int64(index)), identities: try QueuedIdentities([:]))
    }
    struct Thrown: Error {}
    _ = try store.write(.commit) { tx in
      let releaseAt = { (localId: String) throws -> Int64 in try tx.replica("rp_1")!.entry(localId)!.releaseAt }
      let rewrite = { (localId: String, releaseAt: Int64) throws in
        var replica = try tx.replica("rp_1")!
        replica.update(entry: localId) { $0.releaseAt = releaseAt }
        try BatchWriter(tx).apply(replica.batch)
      }
      let first = try releaseAt("g0/0"), second = try releaseAt("g1/0")
      try tx.inSavepoint {
        try rewrite("g0/0", 7)
        #expect(try releaseAt("g0/0") == 7)
        return .rollback
      }
      #expect(try releaseAt("g0/0") == first)
      #expect(throws: Thrown.self) {
        try tx.inSavepoint {
          try rewrite("g0/0", 8)
          #expect(try releaseAt("g0/0") == 8)
          throw Thrown()
        }
      }
      #expect(try releaseAt("g0/0") == first)
      try tx.inSavepoint {
        try rewrite("g0/0", 9)
        try tx.inSavepoint {
          try rewrite("g1/0", 10)
          #expect(try releaseAt("g1/0") == 10)
          return .rollback
        }
        #expect(try [releaseAt("g0/0"), releaseAt("g1/0")] == [9, second])
        return .commit
      }
      #expect(try [releaseAt("g0/0"), releaseAt("g1/0")] == [9, second])
      try tx.inSavepoint {
        try tx.inSavepoint {
          try rewrite("g1/0", 11)
          return .commit
        }
        #expect(try releaseAt("g1/0") == 11)
        return .rollback
      }
      #expect(try [releaseAt("g0/0"), releaseAt("g1/0")] == [9, second])
      return Planned((), ReplicaBatch())
    }
  }

  // A load reads an entry's row only when its transaction holds no copy: a whole type an entry of many records touches
  // finds that entry's row once, however many loads read the type, and once more after the transaction writes it.
  @Test func aTransactionReadsAnEntrysRowOnceUntilItWritesIt() throws {
    let scope = ScopeRef.product("probe")
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true),
    ]), registry: Self.probe)
    let days = (1...5).map { Change.put("day", RecordID("2026-09-0\($0)"), present: true, ["score": 1]) }
    _ = try store.commit(Gesture(changes: days, atomic: true, gestureId: "plant"), in: scope, instance: Self.instance(5000), identities: try QueuedIdentities([:]))
    let taken = try Self.readsRecorded(by: store)
    let loaded = try store.write(.commit) { tx in
      let load = { () throws -> LoadedReplica in try tx.replica("rp_1", reads: [scope: RowSelection(types: ["day"])], entries: EntrySelection())! }
      var read = try (0..<3).map { _ in try load().entriesTouchingReads.map(\.localId) }
      var replica = try load()
      replica.update(entry: "plant/0") { $0.releaseAt = 7 }
      try BatchWriter(tx).apply(replica.batch)
      read += try (0..<3).map { _ in try load().entriesTouchingReads.map(\.localId) }
      return Planned(read, ReplicaBatch())
    }.value
    #expect(loaded == Array(repeating: ["plant/0"], count: 6))
    #expect(taken().filter { $0 == "SELECT * FROM outbox WHERE local_id IN ('plant/0')" }.count == 2)
  }

  // A retire folds every dependent of the removal it ends, as over the whole replica: here a command whose prediction
  // carries the removal's life folds, and with it a later entry reached only through what that prediction creates, a card
  // the entry changes or a run its lap names, which no record the retire reads touches. The commit reads every entry
  // once its fold reaches that far, beside a change of a capped type or alone.
  @Test(arguments: ["beside a change of a capped type", "alone", "alone, a later lap naming a predicted run"])
  func aRetireFoldsWhatAFoldedPredictionReachesAsOverTheWholeReplica(_ shape: String) throws {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let card = Row(key: RecordKey("card", "card0001"), lattice: Lattice(life: Life(.alive, stamp), born: stamp, fields: [
      "title": Register("One", stamp), "tier": Register("draft", stamp)]), seq: 1, rc: 1, ru: 1)
    let day = Row(key: RecordKey("day", "2026-09-01"), lattice: Lattice(life: Life(.alive, stamp), fields: ["score": Register(1, stamp)]),
                  seq: 2, rc: 2, ru: 2)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.hlc = HLC(ms: 1000)
    var whole = LoadedReplica(meta: meta, confirmed: [scope: Rows([card, day])], wholeScopes: true)
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [whole]), registry: Self.probe)
    let planner = CommitPlanner(registry: Self.probe)
    let naming = shape.hasSuffix("predicted run")
    let created: Change = naming ? .create("run", id: .given("run00009"), ["startedAt": 5000])
      : .create("card", id: .given("card0009"), ["title": "Nine", "tier": "draft"])
    let later: Change = naming ? .create("lap", id: .given("lapaaaa9"), ["runId": "run00009", "weight": 5])
      : .update("card", "card0009", ["tier": "done"])
    let beside: [Change] = shape.hasPrefix("beside") ? [.update("card", "card0001", ["tier": "review"])] : []
    let gestures: [Gesture] = [
      Gesture(changes: [.put("day", "2026-09-01", present: false)], hold: true, gestureId: "removal"),
      Gesture(changes: [], command: Command(name: "probe.copy", args: ["src": "b_00000001", "dst": "b_00000002"]),
              predict: [.put("day", "2026-09-01", present: nil, ["score": 2]), created], gestureId: "command"),
      Gesture(changes: [later], gestureId: "later"),
      Gesture(changes: beside, retire: [RecordRef(type: "day", id: "2026-09-01")], gestureId: "retiring"),
    ]
    for (index, gesture) in gestures.enumerated() {
      let instance = Self.instance(5000 + Int64(index))
      let written = Result { try store.commit(gesture, in: scope, instance: instance, identities: try QueuedIdentities([:])).value }
      let decided = Result { try planner.commit(gesture, in: scope, to: &whole, as: instance, identities: try QueuedIdentities([:]), gestureIdTaken: false) }
      #expect(Self.agree(written, decided), "\(shape), \(gesture.gestureId!)")
      #expect(try store.read { try $0.device(rows: true).activeReplica.json } == whole.json, "\(shape), \(gesture.gestureId!)")
    }
    #expect(whole.outbox.map(\.localId) == (beside.isEmpty ? [] : ["retiring/0"]))
  }

  // The store's Actions, each over what it loads, decide as the planners over the whole replica and leave the same
  // replica: commits that mint, a draw now and then repeating an id the replica holds; that hold removals, carry a held
  // removal's life in a put that keeps presence, and retire a held removal while changing other records; numbering,
  // results, acks, the epoch the replica holds, Undo and releases.
  @Test func theStoreDecidesAsThePlannersOverTheWholeReplica() throws {
    var random = SeededRandom.fromEnvironment()
    let (commits, pushes, hold) = (CommitPlanner(registry: Self.probe), PushPlanner(registry: Self.probe), Hold(registry: Self.probe))
    let scope = ScopeRef.product("probe")
    let alphabet = Array("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz")
    var whole = try Self.replicaOfRecords()
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [whole]), registry: Self.probe)
    var (folds, redraws, seq) = (0, 0, Int64(100))
    for step in 0..<300 {
      let deviceNow = 5000 + Int64(step) * 10
      var (storeInstance, wholeInstance) = (Self.instance(deviceNow), Self.instance(deviceNow))
      let timing = Timing.steady(send: deviceNow, recv: deviceNow)
      let none = { try QueuedIdentities([:]) }
      let action: String
      let agreed: Bool
      switch random.below(100) {
      case ..<55:
        var gesture = try Self.commitGesture(&random, over: whole)
        gesture.gestureId = "step\(step)"
        let held = Set(whole.rows(scope).all.map(\.key) + whole.outbox.flatMap { $0.deltas(in: scope) }.map(\.key))
        let repeated = random.chance(0.4) ? random.pick(held.filter { $0.id.string?.count == 16 }.sorted()) : nil
        let draws = JSON.array(((repeated?.id.string.map { Array($0) } ?? []).map { alphabet.firstIndex(of: $0)! }
          + (0..<256).map { _ in random.below(62) }).map { JSON($0) })
        let written = Result { try store.commit(gesture, in: scope, instance: storeInstance, identities: try QueuedIdentities(["draws": draws])) }
        let decided = Result {
          try commits.commit(gesture, in: scope, to: &whole, as: wholeInstance, identities: try QueuedIdentities(["draws": draws]), gestureIdTaken: false)
        }
        action = gesture.retire.isEmpty ? "commit" : "retiring commit"
        agreed = Self.agree(written.map(\.value), decided)
        if case .success(let written) = written, written.events.contains(where: { if case .ended(_, _, .silentFold, _) = $0 { true } else { false } }) {
          folds += 1
        }
        guard case .success(.committed(let receipt)) = decided else { break }
        let minted = zip(gesture.changes, receipt.ids).compactMap { change, id in change.id == nil ? id.map { RecordKey(change.type, $0) } : nil }
        #expect(held.isDisjoint(with: minted), "seed \(random.seed), step \(step)")
        if let repeated, minted.first?.type == repeated.type { redraws += 1 }
      case ..<68:
        action = "number"
        agreed = Self.agree(Result { try store.number(at: deviceNow).value }, Result { try pushes.number(&whole, at: deviceNow) })
      case ..<82:
        let sent = whole.outbox.filter { $0.state == .sent }.sorted { $0.n! < $1.n! }
        guard !sent.isEmpty else { continue }
        let answered = Array(sent.prefix(1 + random.below(min(3, sent.count))))
        let verdicts = try answered.map { entry -> PushResult in
          seq += 1
          return try PushResult(json: random.chance(0.75) ? ["n": JSON(entry.n!), "s": "ok", "seq": JSON(seq)]
            : ["n": JSON(entry.n!), "s": "refused", "code": .string(random.pick(["stale", "invalid", "clock-skew"]))])
        }
        let result = PushStep.results(ResultBatch(replica: "rp_1", results: verdicts, lastN: sent.map { $0.n! }.max()!, epoch: "ep-1", isLast: false))
        action = "results"
        agreed = Self.agree(
          Result { try store.apply(result, replica: "rp_1", instance: &storeInstance, timing: timing, identities: try none()).value },
          Result { () -> String? in
            try pushes.apply(result, to: &whole, instance: &wholeInstance, timing: timing, identities: try none())
            return whole.id
          })
      case ..<88:
        let ack = PushStep.results(ResultBatch(replica: "rp_1", results: [], lastN: whole.meta.nextN - 1, epoch: "ep-1", isLast: true))
        action = "ack"
        agreed = Self.agree(
          Result { try store.apply(ack, replica: "rp_1", instance: &storeInstance, timing: timing, identities: try none()).value },
          Result { () -> String? in
            try pushes.apply(ack, to: &whole, instance: &wholeInstance, timing: timing, identities: try none())
            return whole.id
          })
      case ..<91:
        action = "epoch"
        agreed = Self.agree(
          Result { try store.apply(.epoch("ep-1"), replica: "rp_1", instance: &storeInstance, timing: timing, identities: try none()).value },
          Result { () -> String? in
            try pushes.apply(.epoch("ep-1"), to: &whole, instance: &wholeInstance, timing: timing, identities: try none())
            return whole.id
          })
      case ..<97:
        let held = whole.outbox.filter { $0.state == .held }
        guard let gestureId = held.isEmpty ? nil : random.pick(held).gestureId else { continue }
        action = "undo"
        agreed = Self.agree(Result { try store.undo(gestureId).value }, Result { try hold.undo(gestureId, in: &whole) })
      default:
        action = "release all"
        agreed = Self.agree(Result { try store.releaseAll().value }, Result { try hold.releaseAll(in: &whole) })
      }
      #expect(agreed, "seed \(random.seed), step \(step), \(action)")
      let held = try store.read { try $0.device(rows: true).activeReplica.json }
      #expect(held == whole.json, "seed \(random.seed), step \(step), \(action)")
      if !agreed || held != whole.json { break }
    }
    #expect(folds > 0, "seed \(random.seed): no retire folded a carrier")
    #expect(redraws > 0, "seed \(random.seed): no draw was taken")
  }

  // Two answers to one step agree: equal values, or failures alike.
  static func agree<Value: Equatable>(_ stored: Result<Value, any Error>, _ planned: Result<Value, any Error>) -> Bool {
    switch (stored, planned) {
    case (.success(let stored), .success(let planned)): stored == planned
    case (.failure(let stored), .failure(let planned)): "\(stored)" == "\(planned)"
    default: false
    }
  }

  // A bound replica of A in epoch ep-1 holding two cards, a run, two of its laps and a day.
  static func replicaOfRecords() throws -> LoadedReplica {
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let alive = { (type: String, id: String, fields: [String: Register], seq: Int64) in
      Row(key: RecordKey(type, RecordID(id)), lattice: Lattice(life: Life(.alive, stamp), born: stamp, fields: fields), seq: seq, rc: seq, ru: seq)
    }
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.hlc = HLC(ms: 1000)
    meta.serverEpoch = "ep-1"
    return LoadedReplica(meta: meta, confirmed: [.product("probe"): Rows([
      alive("card", "card0001", ["title": Register("One", stamp), "tier": Register("draft", stamp)], 1),
      alive("card", "card0002", ["title": Register("Two", stamp), "tier": Register("draft", stamp)], 2),
      alive("run", "run0000000000001", [:], 3),
      alive("lap", "lap0000000000001", ["runId": Register("run0000000000001", stamp)], 4),
      alive("lap", "lap0000000000002", ["runId": Register("run0000000000001", stamp)], 5),
      Row(key: RecordKey("day", "2026-09-01"), lattice: Lattice(life: Life(.alive, stamp), fields: ["score": Register(1, stamp)]), seq: 6, rc: 6, ru: 6),
    ])], wholeScopes: true)
  }

  // A gesture over `whole`. While it holds a day's removal it may retire, most often a put carrying that removal's life
  // if none does yet, and else a gesture retiring the removal while it changes other records; now and then a retire of
  // another held removal, or a held removal alone; otherwise up to three changes, held or atomic now and then.
  static func commitGesture(_ random: inout SeededRandom, over whole: LoadedReplica) throws -> Gesture {
    let keys = whole.rows(.product("probe")).all.map(\.key) + whole.outbox.flatMap { $0.deltas(in: .product("probe")) }.map(\.key)
    let ids = { (type: String) in Array(Set(keys.filter { $0.type == type }.map(\.id))).sorted() }
    let changes = { (random: inout SeededRandom, count: Int) -> [Change] in
      var seen: Set<RecordKey> = []
      return (0..<count).map { _ in Self.change(&random, ids: ids) }.filter { change in change.id.map { seen.insert(RecordKey(change.type, $0)).inserted } ?? true }
    }
    let retiring = { (random: inout SeededRandom, removed: RecordKey) -> Gesture in
      let others = changes(&random, Int.random(in: 1...2, using: &random)).filter { change in change.id.map { RecordKey(change.type, $0) != removed } ?? true }
      return Gesture(changes: others, retire: [RecordRef(type: removed.type, id: removed.id)])
    }
    let retirable = whole.outbox.filter { $0.state == .held && !$0.intent.deltas.isEmpty && $0.intent.deltas.allSatisfy(\.removes) }
    if let removal = retirable.first(where: { $0.intent.deltas.contains { $0.key.type == "day" } }), random.chance(0.7) {
      let day = removal.intent.deltas.first { $0.key.type == "day" }!.key
      guard whole.outbox.contains(where: { $0.commitOrder > removal.commitOrder && $0.state != .held && $0.deltas(in: .product("probe")).contains { $0.key == day } }) else {
        return Gesture(changes: [.put("day", day.id, present: nil, ["score": JSON(random.below(11))])])
      }
      return retiring(&random, day)
    }
    if !retirable.isEmpty && random.chance(0.3) { return retiring(&random, random.pick(retirable.flatMap(\.intent.deltas)).key) }
    if random.chance(0.25) {
      let drawn = try ScopeView(whole, .product("probe"), .drawn, registry: Self.probe)
      let days = ["2026-09-01", "2026-09-02"].map { RecordKey("day", RecordID($0)) }.filter { drawn.record($0)?.lattice.life?.isAlive == true }
      let removal: Change = if let day = days.first, random.chance(0.6) {
        .put("day", day.id, present: false)
      } else if random.chance(0.5) {
        .delete("card", random.pick(ids("card")))
      } else {
        .delete("lap", random.pick(ids("lap")))
      }
      return Gesture(changes: [removal], hold: true)
    }
    return Gesture(changes: changes(&random, Int.random(in: 1...3, using: &random)), atomic: random.chance(0.2), hold: random.chance(0.3))
  }

  static func change(_ random: inout SeededRandom, ids: (String) -> [RecordID]) -> Change {
    let day = RecordID(random.pick(["2026-09-01", "2026-09-02"]))
    switch random.below(10) {
    case 0, 1: return .create("lap", ["runId": random.pick(ids("run")).json, "weight": JSON(random.below(100))])
    case 2: return .create("run", ["label": "r"])
    case 3: return .create("card", ["title": "Minted", "tier": "draft"])
    case 4: return .update("card", random.pick(ids("card")), ["tier": .string(random.pick(["draft", "review", "done"]))])
    case 5: return .delete("card", random.pick(ids("card")))
    case 6: return .put("day", day, present: false)
    case 7: return .put("day", day, present: true, ["score": JSON(random.below(11))])
    case 8: return .delete("lap", random.pick(ids("lap")))
    default: return .update("lap", random.pick(ids("lap")), ["weight": JSON(random.below(100))])
    }
  }

  static func instance(_ deviceNow: Int64) -> Instance {
    Instance(actor: try! Stamp.Actor(ClientSteps.actor), deviceNow: deviceNow, appVersion: "1")
  }

  // §7.1 step 4: a retire folds the dependents of the held removal it ends, which touch the removed record, though the
  // retiring gesture changes another: the put that carried the removal's life is left empty and ends undone, as over the
  // whole replica.
  @Test func aRetireFoldsTheDependentsOfARecordTheGestureDoesNotChange() throws {
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.hlc = HLC(ms: 1000)
    let day = Row(key: RecordKey("day", "2026-09-01"), lattice: Lattice(life: Life(.alive, stamp), fields: ["score": Register(1, stamp)]), seq: 1, rc: 1, ru: 1)
    var whole = LoadedReplica(meta: meta, confirmed: [.product("probe"): Rows([day])], wholeScopes: true)
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [whole]), registry: Self.probe)
    let gestures = [
      Gesture(changes: [.put("day", "2026-09-01", present: false)], hold: true, gestureId: "held"),
      Gesture(changes: [.put("day", "2026-09-01", present: nil, ["score": 5])], gestureId: "carrier"),
      Gesture(changes: [.put("day", "2026-09-02", present: true, ["score": 2])], retire: [RecordRef(type: "day", id: "2026-09-01")],
              gestureId: "retiring"),
    ]
    for (step, gesture) in gestures.enumerated() {
      let stored = try store.commit(gesture, in: .product("probe"), instance: Self.instance(5000 + Int64(step)), identities: try QueuedIdentities([:]))
      let planned = try CommitPlanner(registry: Self.probe).commit(
        gesture, in: .product("probe"), to: &whole, as: Self.instance(5000 + Int64(step)), identities: try QueuedIdentities([:]), gestureIdTaken: false)
      #expect(stored.value == planned, "step \(step)")
      #expect(try store.read { try $0.device(rows: true).activeReplica.json } == whole.json, "step \(step)")
    }
    #expect(whole.outbox.map(\.localId) == ["retiring/0"])
  }

  // §7.1 step 7: a minted gesture id another gesture holds is drawn again, whether that gesture's entry is one the commit
  // loads, or one it leaves unread, or a later intent of it alone, or its notice: the commit goes on under the next id,
  // and the other gesture keeps its own.
  @Test(arguments: ["an entry the commit loads", "an entry the commit leaves unread", "a later intent", "a notice"])
  func aMintedGestureIdAnotherGestureHoldsIsDrawnAgain(_ holder: String) throws {
    let scope = ScopeRef.product("probe")
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    let run = Row(key: RecordKey("run", "run00001"), lattice: Lattice(life: Life(.alive, stamp), born: stamp), seq: 1, rc: 1, ru: 1)
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.hlc = HLC(ms: 1000)
    let entry = OutboxEntry(
      localId: holder == "a later intent" ? "g1/1" : "g1/0", gestureId: "g1", lineage: "A", scope: scope, state: .ready, commitOrder: 1,
      releaseAt: 0, stamp: stamp, intent: Intent(scope: scope, deltas: [Delta(key: run.key, lattice: Lattice(fields: ["label": Register("X", stamp)]))],
                                                  gestureId: "g1"))
    let notice = Notice(id: "notice:g1/0", product: "probe", scope: scope, code: .invalid, detail: nil, content: NoticeContent(), at: 900)
    let replica = holder == "a notice"
      ? LoadedReplica(meta: meta, confirmed: [scope: Rows([run])], notices: [.read(notice)], wholeScopes: true)
      : LoadedReplica(meta: meta, outbox: [IndexedEntry(entry)], confirmed: [scope: Rows([run])], wholeScopes: true)
    let store = try StoreMaker.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [replica]), registry: Self.probe)
    let change: Change = holder == "an entry the commit loads" ? .update("run", "run00001", ["label": "Y"]) : .put("day", "2026-09-02", present: true, ["score": 3])
    let outcome = try store.commit(Gesture(changes: [change], hold: true), in: scope, instance: Self.instance(5000), identities: try QueuedIdentities([:])).value
    guard case .committed(let receipt) = outcome else { throw VectorError("\(outcome)") }
    #expect([receipt.gestureId] + receipt.localIds == ["g2", "g2/0"])
    let held = { try store.read { try $0.device(rows: true).activeReplica } }
    #expect(try held().outbox.map(\.localId) == replica.outbox.map(\.localId) + ["g2/0"])
    #expect(try store.undo("g2").value)
    #expect(try [held().outbox.map(\.json), held().notices.map(\.storedJSON)] == [replica.outbox.map(\.json), replica.notices.map(\.storedJSON)])
  }

  // §7.1: an error the read-and-commit body throws of its own is none of the three failures: the store's commit
  // rethrows it unchanged, and nothing is written.
  @Test func theBodysOwnErrorPassesThroughTheCommitAndNothingIsWritten() throws {
    struct Declined: Error, Equatable {}
    let device = try LoadedDevice(json: try JSON(parsing: """
      {"active": "rp_00000000000000000000000000000001", "replicas": [{"meta": {"replica": "rp_00000000000000000000000000000001",
        "state": "bound", "account": "A", "nextN": 1, "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:",
        "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]}
      """), registry: Self.probe)
    let store = try StoreMaker.inMemory(holding: device, registry: Self.probe)
    let instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: 1000, appVersion: "1")
    let identities = try QueuedIdentities([:])
    #expect(throws: Declined()) {
      try store.commit(in: .product("probe"), instance: instance, identities: identities) { _ -> (Gesture?, Void) in
        throw Declined()
      }
    }
    #expect(try store.read { try $0.device(rows: true).json } == device.json)
  }

  // D-17: dismissing a notice the active replica does not hold answers false: it neither throws nor writes.
  @Test func dismissingANoticeTheActiveReplicaDoesNotHoldChangesNothing() throws {
    let device = try LoadedDevice(json: try JSON(parsing: """
      {"active": "rp_00000000000000000000000000000001", "replicas": [{"meta": {"replica": "rp_00000000000000000000000000000001",
        "state": "bound", "account": "A", "nextN": 1, "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:",
        "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]}
      """), registry: Self.probe)
    let store = try StoreMaker.inMemory(holding: device, registry: Self.probe)
    let written = try store.dismissNotice("notice:g1/0")
    #expect(written.value == false)
    #expect(written.change == StoreChange())
    #expect(try store.read { try $0.device(rows: true).json } == device.json)
  }

  // §2.4 One registry a product: a hello whose `registry` is no string names none. The store answers the stop and writes
  // nothing, no offset sample either.
  @Test func aHelloNamingItsRegistryByNoStringStopsTheReplicaAndWritesNothing() throws {
    let device = try LoadedDevice(json: try JSON(parsing: """
      {"active": "rp_00000000000000000000000000000001", "replicas": [{"meta": {"replica": "rp_00000000000000000000000000000001",
        "state": "bound", "account": "A", "nextN": 1, "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:",
        "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]}
      """), registry: Self.probe)
    let store = try StoreMaker.inMemory(holding: device, registry: Self.probe)

    let hello = try HelloResponse(json: ["serverTime": 9000, "epoch": "ep-1", "as": "A", "schema": 1, "minSchema": 1, "registry": 17])
    let written = try store.hear(.ok(hello), timing: .steady(send: 5000, recv: 5010))

    #expect(written.value == .stopped(.registryMissing(expected: "probe")))
    #expect(written.change == StoreChange())
    #expect(try store.read { try $0.device(rows: true).json } == device.json)
  }

  @Test(arguments: beyond.indices)
  func beyondTheCorpusThePlannersAndTheStoreAgree(_ index: Int) throws {
    let (name, steps, returns) = Self.beyond[index]
    let input = try JSON(parsing: """
      {"ids": ["rp_00000000000000000000000000000002"], "actors": ["r_bbbbbbbbbbbb"],
       "device": {"active": "rp_00000000000000000000000000000001", "replicas": [{"meta": {"replica": "rp_00000000000000000000000000000001",
         "state": "bound", "account": "A", "nextN": 1, "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:",
         "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]},
       "steps": [\(steps)]}
      """)
    let planned = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let stored = try ClientSteps.run(input, registry: Self.probe) { try StoredDevice(seeding: $0, registry: $1, limits: $2, deviceHooks: $3) }
    #expect(stored == planned, "\(name)")
    let answers = try planned.member("returns").asArray()
    for (position, expected) in returns.enumerated() {
      let answer = answers[answers.count - returns.count + position]
      switch expected {
      case "throws": #expect(answer == ["throws": true], "\(name)")
      case "committed": #expect(answer["localIds"] != nil, "\(name)")
      default: #expect(try answer["intents"]?.asArray().first?["n"] == 1, "\(name)")
      }
    }
  }
}

// A corpus device held in an in-memory SQLite store, every step one or more of the store's transactions.
struct StoredDevice: ClientDevice {
  let store: Store
  var events: [EngineEvent] = []
  // A page's transaction settles none of the entries its cursor covers, leaving every one to the settling slices.
  var settlesInSlicesAlone = false

  init(seeding device: LoadedDevice, registry: Registry, limits: Limits, deviceHooks: DeviceHooks = .none,
       settlesInSlicesAlone: Bool = false) throws {
    store = try StoreMaker.inMemory(holding: device, registry: registry, limits: limits, deviceHooks: deviceHooks)
    self.settlesInSlicesAlone = settlesInSlicesAlone
  }

  mutating func take<Value>(_ written: Written<Value>) -> Value {
    events += written.events
    return written.value
  }

  func active() throws -> String { try store.read { try $0.activeReplica() } }

  func activeReplica() throws -> LoadedReplica { try store.read { try $0.device(rows: true) }.activeReplica }

  mutating func commit(_ gesture: Gesture?, in scope: ScopeRef, instance: Instance, identities: IdentitySource) throws -> CommitOutcome? {
    take(try store.commit(in: scope, instance: instance, identities: identities) { _ in (gesture, ()) }).outcome
  }

  mutating func commitAct(_ segments: [ScopedGesture]?, undo: ActUndo?, instance: Instance, identities: IdentitySource) throws -> ActCommitOutcome? {
    let written = try store.commitAct(instance: instance, identities: identities, prepare: { _, _ in
      (segments.map { ActRequest(scopes: $0.map(\.scope), hold: $0.contains { $0.gesture.hold }, undo: undo) }, segments)
    }, segment: { values, index, _, _ in values![index].gesture })
    events += written.events
    return written.value.outcome
  }

  mutating func requestInverse(_ actId: String, slots: [ActUndo.Segment]?, instance: Instance, identities: IdentitySource) throws -> InverseResult {
    take(try store.requestInverse(actId, replacing: slots, instance: instance, identities: identities))
  }

  func readInverseResult(_ requestId: String) throws -> InverseResult { try store.readInverseResult(requestId) }
  mutating func releaseReversibleAct(_ actId: String) throws -> Bool { take(try store.releaseReversibleAct(actId)) }

  mutating func release(_ localId: String) throws -> Bool { take(try store.release(localId)) }
  mutating func releaseAll() throws { _ = take(try store.releaseAll()) }
  mutating func releaseDue(at deviceNow: Int64) throws { take(try store.releaseDue(at: deviceNow)) }
  mutating func undo(_ gestureId: String) throws -> Bool { take(try store.undo(gestureId)) }
  mutating func dismiss(_ noticeId: String) throws -> Bool { take(try store.dismissNotice(noticeId)) }
  func notices(of product: String) throws -> (notices: [Notice], unread: Int) {
    let replica = try store.read { try $0.device() }.activeReplica
    return (replica.notices(of: product), replica.unreadNotices.count)
  }
  mutating func push(limit: Int?, at deviceNow: Int64) throws -> PushRequest? { take(try store.number(limit: limit, at: deviceNow)) }

  mutating func apply(_ step: PushStep, instance: inout Instance, timing: Timing, identities: IdentitySource) throws {
    _ = take(try store.apply(step, replica: try active(), instance: &instance, timing: timing, identities: identities))
  }

  // The engine's own hello transaction; the device holds no credential beside the vector's, so an answer handled as a 401
  // pauses the replica in the next.
  mutating func hello(_ answer: Answer<HelloResponse>, timing: Timing) throws -> HelloStop? {
    switch take(try store.hear(answer, timing: timing)) {
    case .stopped(let stop):
      return stop
    case .unauthenticated:
      take(try store.write(.authPause) { tx in
        guard var replica = try tx.replica(try tx.activeReplica()) else { throw VectorError("no active replica to pause") }
        replica.update { $0.authPaused = true }
        return Planned((), replica.batch)
      })
      return nil
    case .heard:
      return nil
    }
  }

  mutating func start(backup: BackupCopy, instance: inout Instance, identities: IdentitySource) throws -> EngineStart {
    take(try store.start(backup: backup, instance: &instance, identities: identities))
  }

  mutating func pullRequest(_ scopes: [ScopeRef]) throws -> PullRequest? { try store.pullPlan(scopes, replica: active())!.request }

  mutating func apply(_ step: PullStep, subscribed: [ScopeRef], instance: inout Instance, timing: Timing,
                      identities: IdentitySource) throws -> (outcome: PageOutcome?, unsettled: Bool) {
    let replica = try activeReplica().meta
    var step = step
    if settlesInSlicesAlone, case .page(let page, let requested, let chunk) = step {
      step = .page(page, requested: requested, chunk: PageChunk(rows: chunk.rows, isLast: chunk.isLast, settles: 0))
    }
    let applied = take(try store.apply(step, replica: replica.replica, account: replica.account, subscribed: .given(subscribed),
                                       instance: &instance, timing: timing, identities: identities))
    guard let applied else { throw VectorError("the store dropped a step of the active replica") }
    return (applied.outcome, applied.unsettled)
  }

  mutating func settle(_ scope: ScopeRef, count: Int) throws -> Bool {
    guard let settled = take(try store.settle(scope, replica: active(), count: count)) else {
      throw VectorError("the store dropped a slice of the active replica")
    }
    return settled.left
  }

  mutating func releaseJoined(_ scope: ScopeRef) throws -> Bool {
    take(try store.releaseJoined(scope, replica: active()))
  }

  mutating func apply(_ frame: LiveFrame, subscribed: [ScopeRef], instance: Instance) throws -> FrameOutcome {
    take(try store.apply(frame, replica: active(), subscribed: .given(subscribed), settling: .max, instance: instance))!.outcome
  }

  mutating func subscribe(_ scope: ScopeRef) throws -> SubscribeOutcome { take(try store.subscribe(scope)) }
  mutating func reconcile(_ set: SubscriptionSet) throws -> [ScopeRef] { take(try store.reconcile(set)) }

  mutating func signIn(account: String, holdsRecords: [String: Bool], decisions: [String: LineageAnswer],
                       counted: [String: [String]], identities: IdentitySource) throws -> SignIn {
    take(try store.signIn(account: account, holdsRecords: holdsRecords, decisions: decisions, counted: counted, identities: identities))
  }

  mutating func beginSignIn(account: String) throws { take(try store.beginSignIn(account: account)) }
  mutating func cancelSignIn(account: String) throws -> String { take(try store.cancelSignIn(account: account)) }

  mutating func signOut(choice: SignOutChoice?, counted: [String]?, identities: IdentitySource) throws -> SignOut {
    take(try store.signOut(choice: choice, counted: counted, identities: identities))
  }

  mutating func discardUnsent(_ replica: String) throws { take(try store.discardDormant(replica)) }

  mutating func reidentify(instance: inout Instance, identities: IdentitySource) throws {
    take(try store.reidentify(instance: &instance, identities: identities))
  }

  mutating func changeEpoch(to epoch: String, instance: inout Instance, identities: IdentitySource) throws {
    take(try store.changeEpoch(to: epoch, instance: &instance, identities: identities))
  }

  func anonCount(of product: String, in replica: String) throws -> [String: Int] { try store.anonCount(of: product, in: replica) }
  func dump() throws -> JSON { try store.read { try $0.device(rows: true).json } }
}

extension StoreTransaction {
  // SQLite's plan for `sql`, a line per step: which tables it searches through an index, and which it scans.
  func queryPlan(_ sql: String) throws -> [String] {
    let statement = try db.makeStatement(sql: "EXPLAIN QUERY PLAN \(sql)")
    var steps: [String] = []
    while sqlite3_step(statement.sqliteStatement) == SQLITE_ROW {
      steps.append(String(cString: sqlite3_column_text(statement.sqliteStatement, 3)))
    }
    return steps
  }
}
