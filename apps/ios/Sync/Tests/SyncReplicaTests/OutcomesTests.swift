import SyncAPI
import SyncCore
import SyncModelServer
@testable import SyncReplica
import SyncTesting
import Testing

// §7.7 write map step 1 beyond the corpus: a join rewrites the called id in device rows through the product's hook
// (the probe's device rows name no ids), and in the guards and base texts of records keyed by it; and the restamp rule
// in a write map ticks in the receiving instance's actor. §11.2 property 8
// against the model server: clock-skew recovery terminates.

struct OutcomesTests {
  static let probe = try! Corpus.probeRegistry()

  // A push answer's steps in order, as the sender records them.
  static func receive(_ answer: Answer<PushResponse>, to request: PushRequest, by planner: PushPlanner, in replica: inout LoadedReplica,
                      instance: inout Instance, timing: Timing, identities: IdentitySource) throws {
    for step in steps(answer, to: request, by: planner, batch: 16) {
      try planner.apply(step, to: &replica, instance: &instance, timing: timing, identities: identities)
    }
  }

  // A push answer's steps, its result batches of `size` each.
  static func steps(_ answer: Answer<PushResponse>, to request: PushRequest, by planner: PushPlanner, batch size: Int) -> [PushStep] {
    var steps = planner.steps(for: answer, to: request)
    var taken: [PushStep] = []
    while let step = steps.next(sizes: WriterSlices(.fixed(.init(resultsPerBatch: size)))) { taken.append(step) }
    return taken
  }

  // §7.4 what a push answer's step reads: a batch of oks with receipts its own entries and those naming a record a receipt
  // names, and of the journal what the answer names; a write map, a refusal or another epoch every entry and the whole
  // journal; a sample the entries its oks answer, and of the journal what its answer names.
  @Test func aPushAnswerReadsWhatItsReceiptsName() throws {
    let meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    var held = meta
    held.serverEpoch = "ep-1"
    let receipt: JSON = ["windmillKit": ["v": 1, "effects": [
      ["scope": "self/probe", "beforeSeq": 3, "seq": 4, "rows": [
        ["t": "day", "id": "3000-01-01", "beforeRowSeq": .null, "rowSeq": 4, "slots": []],
        ["t": "day", "id": "3000-01-02", "beforeRowSeq": .null, "rowSeq": 4, "slots": []],
      ]],
    ]]]
    let ok = { (n: Int64, detail: JSON?) throws -> PushResult in
      var result: JSON.Object = ["n": JSON(n), "s": "ok", "seq": 4]
      result["detail"] = detail
      return try PushResult(json: .object(result))
    }
    let day = { (id: String) in RecordAddress(scope: .product("probe"), key: RecordKey("day", RecordID(id))) }
    let batch = { (results: [PushResult], epoch: String) in PushStep.results(ResultBatch(replica: "rp_1", results: results, lastN: 2, epoch: epoch, isLast: true)) }

    let answered = batch([try ok(1, receipt), try ok(2, nil)], "ep-1")
    #expect(answered.entries(of: held) == EntrySelection(numbered: [1, 2], records: [day("3000-01-01"), day("3000-01-02")]))
    #expect(answered.journal(of: held) == .answering([day("3000-01-01"), day("3000-01-02")]))
    let mapped = try PushResult(json: ["n": 1, "s": "ok", "seq": 4, "write": [["t": "day", "id": "3000-01-01", "from": "3000-01-09"]]])
    for every in [batch([mapped], "ep-1"), batch([try PushResult(json: ["n": 1, "s": "refused", "code": "conflict"])], "ep-1"), batch([try ok(1, receipt)], "ep-2")] {
      #expect(every.entries(of: held) == .every)
      #expect(every.journal(of: held) == .whole)
    }
    let checking = try PushResponse(json: ["serverTime": 5000, "epoch": "ep-1", "lastN": 1, "results": [["n": 1, "s": "ok", "seq": 4, "detail": receipt]]])
    let sample = PushStep.sample(serverTime: 5000, checking: checking)
    #expect(sample.entries(of: held) == EntrySelection(numbered: [1]))
    #expect(sample.journal(of: held) == .answering([]))
  }

  @Test(arguments: [false, true])
  func localCommandRefusalCommitsItsProductReceipt(malformed: Bool) throws {
    var instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    let identities = try QueuedIdentities([:])
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    let start = Gesture(changes: [], command: Command(name: "probe.start", args: ["id": "runmine1", "startedAt": 5000, "join": true]),
      predict: [.create("run", id: .given("runmine1"), ["startedAt": 5000])], local: [DeviceWrite(key: "rack", value: ["deliveries": 0])], gestureId: "start")
    _ = try CommitPlanner(registry: Self.probe).commit(start, in: .product("probe"), to: &replica, as: instance, identities: identities, gestureIdTaken: false)
    let planner = PushPlanner(registry: Self.probe, hooks: DeviceHooks(commandResultWrites: { _, result, _, row in
      guard case .refused(let code) = result.verdict else { return [] }
      return [DeviceWrite(key: "rack", value: ["deliveries": JSON(((try? row("rack")?["deliveries"]?.asInteger()) ?? 0) + 1), "code": code.json])]
    }))
    _ = try #require(try planner.number(&replica, at: 5000))
    try planner.apply(.refuseLocally(n: 1, malformed: malformed), to: &replica, instance: &instance,
      timing: .steady(send: 5000, recv: 5010), identities: identities)
    #expect(replica.outbox.isEmpty)
    #expect(replica.deviceRows.row(DeviceRowKey("probe", "rack")) == ["deliveries": 1, "code": (malformed ? RefusalCode.invalid : .tooLarge).json])
    #expect(replica.notices.map(\.code) == [malformed ? .invalid : .tooLarge])
  }

  @Test func aJoinRewritesTheCalledIdInDeviceRowsThroughTheProductHook() throws {
    let rewrite: DeviceValueRewrite = { product, key, value, type, from, to in
      guard product == "probe", key == "rack", type == "run", value["run"] == from.json else { return value }
      return ["run": to.json]
    }
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    let identities = try QueuedIdentities([:])
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    let start = Gesture(
      changes: [], command: Command(name: "probe.start", args: ["id": "runmine1", "startedAt": 5000, "join": true]),
      predict: [.create("run", id: .given("runmine1"), ["startedAt": 5000])], local: [DeviceWrite(key: "rack", value: ["run": "runmine1"])],
      gestureId: "start")
    _ = try CommitPlanner(registry: Self.probe).commit(start, in: .product("probe"), to: &replica, as: instance, identities: identities,
                                                        gestureIdTaken: false)
    let planner = PushPlanner(registry: Self.probe, hooks: DeviceHooks(rewriteValue: rewrite))
    let request = try #require(try planner.number(&replica, at: 5000))
    let joined = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1,
      "results": [["n": 1, "s": "ok", "seq": 3, "write": [["t": "run", "id": "runtheir", "from": "runmine1", "born": "4000:0:srv"]]]],
    ])
    var receiving = instance
    try Self.receive(.ok(joined), to: request, by: planner, in: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010),
                     identities: identities)
    #expect(replica.deviceRows.row(DeviceRowKey("probe", "rack")) == ["run": "runtheir"])
    #expect(replica.outbox.first?.predict.first?.key == RecordKey("run", "runtheir"))

    let end = Gesture(changes: [], command: Command(name: "probe.end", args: ["runId": "runtheir", "endedAt": 5020]),
      predict: [.update("run", "runtheir", ["endedAt": 5020])], gestureId: "end")
    _ = try CommitPlanner(registry: Self.probe).commit(end, in: .product("probe"), to: &replica, as: receiving,
      identities: identities, gestureIdTaken: false)
    let endRequest = try #require(try planner.number(&replica, at: 5020))
    let ended = try PushResponse(json: ["serverTime": 5020, "epoch": "ep-1", "as": "A", "lastN": 2,
      "results": [["n": 2, "s": "ok", "seq": 4, "write": [["t": "run", "id": "runtheir", "f": ["endedAt": "5020:0:srv"]]]]]])
    try Self.receive(.ok(ended), to: endRequest, by: planner, in: &replica, instance: &receiving, timing: .steady(send: 5020, recv: 5020), identities: identities)
    try ReplicaLifecycle(registry: Self.probe).changeEpoch(to: "ep-2", in: &replica, instance: &receiving,
      identities: try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]]))
    let replayRequest = try #require(try planner.number(&replica, at: 5030))
    let replayed = try PushResponse(json: ["serverTime": 5030, "epoch": "ep-2", "as": "A", "lastN": 1,
      "results": [["n": 1, "s": "ok", "seq": 1, "write": [["t": "run", "id": "runmine1", "born": "5030:0:srv"]]]]])
    try Self.receive(.ok(replayed), to: replayRequest, by: planner, in: &replica, instance: &receiving, timing: .steady(send: 5030, recv: 5030), identities: identities)
    #expect(replica.deviceRows.row(DeviceRowKey("probe", "rack")) == ["run": "runmine1"])
    #expect(replica.entry("end/0")?.intent.command?.args["runId"] == "runmine1")
    #expect(replica.entry("end/0")?.writeTargets == [WriteTarget(key: RecordKey("run", "runmine1"), from: "runmine1")])
  }

  // §7.3 Device rows: the values the journal keeps of a row an Undo takes back follow the hook's rewrite, so the row still
  // reads what the act wrote and the Undo puts it back.
  @Test func aJoinRewritesTheJournaledDeviceRowsAlike() throws {
    let rewrite: DeviceValueRewrite = { product, key, value, type, from, to in
      guard product == "probe", key == "rack", type == "run", value["run"] == from.json else { return value }
      return ["run": to.json]
    }
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    let identities = try QueuedIdentities([:])
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    let start = Gesture(
      changes: [], command: Command(name: "probe.start", args: ["id": "runmine1", "startedAt": 5000, "join": true]),
      predict: [.create("run", id: .given("runmine1"), ["startedAt": 5000])], local: [DeviceWrite(key: "rack", value: ["run": "runmine1"])],
      gestureId: "start")
    _ = try CommitPlanner(registry: Self.probe).commit(start, in: .product("probe"), to: &replica, as: instance, identities: identities,
                                                        gestureIdTaken: false)
    let kept = JournaledRow(product: "probe", key: "rack", before: .null, written: ["run": "runmine1"])
    replica.updateJournal { $0.acts.append(ReversibleAct(actId: "act", sourceEntries: [], local: [kept])) }
    let planner = PushPlanner(registry: Self.probe, hooks: DeviceHooks(rewriteValue: rewrite))
    let request = try #require(try planner.number(&replica, at: 5000))
    let joined = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1,
      "results": [["n": 1, "s": "ok", "seq": 3, "write": [["t": "run", "id": "runtheir", "from": "runmine1", "born": "4000:0:srv"]]]],
    ])
    var receiving = instance
    try Self.receive(.ok(joined), to: request, by: planner, in: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010),
                     identities: identities)
    #expect(replica.deviceRows.row(DeviceRowKey("probe", "rack")) == ["run": "runtheir"])
    #expect(replica.journal.act("act")?.local == [JournaledRow(product: "probe", key: "rack", before: .null, written: ["run": "runtheir"])])
  }

  // A join moves the rows keyed by the id it mapped to the key the product's hook answers, or drops them where it answers
  // none; of two rows moving to one key the first by key takes it, a row already under a key one moves to stays, every
  // other row keeps its key, and the journal follows each moved row and loses the rows that went.
  @Test func aJoinMovesTheRowsKeyedByTheIdItMappedThroughTheProductHook() throws {
    let rename: DeviceKeyRename = { product, key, type, from, to in
      guard product == "probe", type == "run" else { return key }
      switch key {
      case "picture:\(from.description)", "picture:\(from.description)-a": return "picture:\(to.description)"
      case "picture:\(from.description)-b": return nil
      case "picture:\(from.description)-c": return "picture:\(to.description)-c"
      default: return key
      }
    }
    let replica = try Self.joinedStart(hooks: DeviceHooks(renameKey: rename), rows: [
      "picture:runmine1": ["lap": 2], "picture:runmine1-a": ["lap": 3], "picture:runmine1-b": ["lap": 4], "picture:runmine1-c": ["lap": 5],
      "picture:runtheir-c": ["lap": 1], "picture:other001": ["lap": 9]])
    #expect(replica.deviceRows.all["probe"] == ["picture:runtheir": ["lap": 2], "picture:runtheir-c": ["lap": 1], "picture:other001": ["lap": 9]])
    #expect(replica.journal.act("act")?.local == [JournaledRow(product: "probe", key: "picture:runtheir", before: .null, written: ["lap": 2])])
  }

  // A row moved onto a key a row holds becomes what the product's merge hook answers, and its journaled rows go with it.
  @Test func aJoinMergesARowMovedOntoAKeyARowHoldsThroughTheProductHook() throws {
    let hooks = DeviceHooks(renameKey: { _, key, _, from, to in key == "picture:\(from.description)" ? "picture:\(to.description)" : key },
                            mergeRow: { _, _, kept, moved in ["laps": [kept["lap"] ?? .null, moved["lap"] ?? .null]] })
    let replica = try Self.joinedStart(hooks: hooks, rows: ["picture:runmine1": ["lap": 2], "picture:runtheir": ["lap": 1]])
    #expect(replica.deviceRows.all["probe"] == ["picture:runtheir": ["laps": [1, 2]]])
    #expect(replica.journal.act("act")?.local == [])
  }

  @Test func aJoinRefusesAKeyTheProductDeclaresNoRowFor() throws {
    let rename: DeviceKeyRename = { _, key, _, from, _ in key == "picture:\(from.description)" ? "nowhere:\(from.description)" : key }
    #expect(throws: CommitFailure.self) { try Self.joinedStart(hooks: DeviceHooks(renameKey: rename), rows: ["picture:runmine1": ["lap": 2]]) }
  }

  // A start of `runmine1` committed with `rows`, the act journaling those keyed by it, then answered as joined to `runtheir`.
  static func joinedStart(hooks: DeviceHooks, rows: JSON.Object) throws -> LoadedReplica {
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    let identities = try QueuedIdentities([:])
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    let start = Gesture(
      changes: [], command: Command(name: "probe.start", args: ["id": "runmine1", "startedAt": 5000, "join": true]),
      predict: [.create("run", id: .given("runmine1"), ["startedAt": 5000])],
      local: rows.members.map { DeviceWrite(key: $0.key, value: $0.value) }, gestureId: "start")
    _ = try CommitPlanner(registry: probe).commit(start, in: .product("probe"), to: &replica, as: instance, identities: identities,
                                                  gestureIdTaken: false)
    let kept = rows.members.filter { $0.key.hasPrefix("picture:runmine1") }
      .map { JournaledRow(product: "probe", key: $0.key, before: .null, written: $0.value) }
    replica.updateJournal { $0.acts.append(ReversibleAct(actId: "act", sourceEntries: [], local: kept)) }
    let planner = PushPlanner(registry: probe, hooks: hooks)
    let request = try #require(try planner.number(&replica, at: 5000))
    let joined = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1,
      "results": [["n": 1, "s": "ok", "seq": 3, "write": [["t": "run", "id": "runtheir", "from": "runmine1", "born": "4000:0:srv"]]]],
    ])
    var receiving = instance
    try receive(.ok(joined), to: request, by: planner, in: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010),
                identities: identities)
    return replica
  }

  @Test(arguments: ["run00001", "run00002"])
  func retainedAliasesReuseTheFirstRecoveredTarget(_ recovered: String) throws {
    let planner = PushPlanner(registry: Self.probe)
    let commits = CommitPlanner(registry: Self.probe)
    var instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    let none = try QueuedIdentities([:])
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    for (index, id) in ["run00002", "run00003"].enumerated() {
      let gesture = Gesture(changes: [], command: Command(name: "probe.start", args: ["id": .string(id), "startedAt": 5000, "join": true]),
        predict: [.create("run", id: .given(RecordID(id)), ["startedAt": 5000])], gestureId: "start\(index)")
      _ = try commits.commit(gesture, in: .product("probe"), to: &replica, as: instance, identities: none, gestureIdTaken: false)
      let request = try #require(try planner.number(&replica, at: 5000))
      let response = try PushResponse(json: ["serverTime": 5000, "epoch": "ep-1", "as": "A", "lastN": JSON(index + 1),
        "results": [["n": JSON(index + 1), "s": "ok", "seq": 1,
          "write": [["t": "run", "from": .string(id), "id": "run00001", "born": "4000:0:srv"]]]]])
      try Self.receive(.ok(response), to: request, by: planner, in: &replica, instance: &instance, timing: .steady(send: 5000, recv: 5000), identities: none)
    }
    #expect(replica.outbox.compactMap { $0.intent.command?.args["id"] } == ["run00002", "run00003"])
    _ = try commits.commit(Gesture(changes: [.delete("run", "run00001")], gestureId: "delete"), in: .product("probe"),
      to: &replica, as: instance, identities: none, gestureIdTaken: false)
    try ReplicaLifecycle(registry: Self.probe).changeEpoch(to: "ep-2", in: &replica, instance: &instance,
      identities: try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]]))
    let request = try #require(try planner.number(&replica, at: 5010))
    var map: JSON.Object = ["t": "run", "id": .string(recovered), "born": "5010:0:srv"]
    if recovered != "run00002" { map["from"] = "run00002" }
    let response = try PushResponse(json: ["serverTime": 5010, "epoch": "ep-2", "as": "A", "lastN": 1,
      "results": [["n": 1, "s": "ok", "seq": 1, "write": [.object(map)]]]])
    try Self.receive(.ok(response), to: request, by: planner, in: &replica, instance: &instance, timing: .steady(send: 5010, recv: 5010), identities: none)
    let later = try #require(replica.entry("start1/0"))
    #expect(later.intent.command?.args["id"] == .string(recovered))
    #expect(later.writeTargets == [WriteTarget(key: RecordKey("run", RecordID(recovered)), from: RecordID(recovered), born: try Stamp("4000:0:srv"))])
    #expect(replica.entry("delete/0")?.intent.deltas.first?.key == RecordKey("run", RecordID(recovered)))
    #expect(replica.notices.isEmpty)
    let replay = try #require(try planner.number(&replica, at: 5020))
    #expect(replay.intents.map(\.command) == [Command(name: "probe.start", args: ["id": .string(recovered), "startedAt": 5000, "join": true])])
  }

  // §7.4: a replica with no epoch yet takes the answer's before its first result batch, so a death between batches leaves
  // no result recorded in an epoch the replica never took (§7.5 step 1).
  @Test func aReplicaWithNoEpochTakesTheAnswersBeforeItsFirstResult() throws {
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    let days = (1...2).map { Change.put("day", RecordID("2026-09-0\($0)"), present: true, ["score": JSON($0)]) }
    _ = try CommitPlanner(registry: Self.probe).commit(Gesture(changes: days, gestureId: "g1"), in: .product("probe"), to: &replica,
                                                         as: instance, identities: try QueuedIdentities([:]), gestureIdTaken: false)
    let planner = PushPlanner(registry: Self.probe)
    let request = try #require(try planner.number(&replica, at: 5000))
    let answer = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-7", "as": "A", "lastN": 2, "results": [["n": 1, "s": "ok", "seq": 1], ["n": 2, "s": "ok", "seq": 2]],
    ])
    let steps = Self.steps(.ok(answer), to: request, by: planner, batch: 1)
    let first = try #require(steps.firstIndex { if case .results = $0 { true } else { false } })
    var receiving = instance
    for step in steps[...first] {
      try planner.apply(step, to: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010), identities: try QueuedIdentities([:]))
    }
    #expect(replica.meta.serverEpoch == "ep-7")
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue) \($0.resultEpoch ?? "-")" } == ["g1/0 acked ep-7", "g1/1 sent -"])
    #expect(replica.meta.ackThrough == 0)
  }

  // An entry acked by the first result batch returns to ready when the server is restored after a process death.
  @Test func anEntryAckedByTheFirstBatchReturnsToReadyWhenTheServerIsRestored() throws {
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    _ = try CommitPlanner(registry: Self.probe).commit(
      Gesture(changes: [.put("day", RecordID("2026-09-01"), present: true, ["score": JSON(1)])], gestureId: "g1"), in: .product("probe"),
      to: &replica, as: instance, identities: try QueuedIdentities([:]), gestureIdTaken: false)
    let pushes = PushPlanner(registry: Self.probe)
    let request = try #require(try pushes.number(&replica, at: 5000))
    let answer = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1, "results": [["n": 1, "s": "ok", "seq": 1]],
    ])
    var receiving = instance
    for step in Self.steps(.ok(answer), to: request, by: pushes, batch: 1) {
      try pushes.apply(step, to: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010), identities: try QueuedIdentities([:]))
    }
    try PageApplier(registry: Self.probe).apply(
      .epoch("ep-2"), to: &replica, subscribed: [], instance: &receiving, timing: .steady(send: 6000, recv: 6010),
      identities: try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]]))
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue)" } == ["g1/0 ready"])
    #expect(replica.meta.serverEpoch == "ep-2")
  }

  // §7.7 step 1.5 on the model server: a receipt replay leaves a born 400 s fast that the delete's skew recovery lowers.
  @Test func aReceiptReplayLeavesASkewedBornThatTheDeletesRecoveryLowers() throws {
    var state = ServerState(epoch: "ep-1")
    state.product = ["receipts": ["acct:A/probe": ["run00009": "run00009"]]]
    var server = ModelServer(registry: Self.probe, rules: ProbeServerRules(), state: state)
    var serverNow: Int64 = 5_000
    let deviceNow = serverNow + 400_000
    var instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: deviceNow, appVersion: "1")
    let identities = try QueuedIdentities([:])
    let commits = CommitPlanner(registry: Self.probe)
    let pushes = PushPlanner(registry: Self.probe)
    var replica = LoadedReplica.fresh(ReplicaMeta(replica: "rp_00000000000000000000000000000001", state: .bound, account: "A"))
    var refusals: [String] = []
    let round = { (replica: inout LoadedReplica, instance: inout Instance) throws in
      guard let request = try pushes.number(&replica, at: instance.deviceNow) else { return }
      serverNow += 10
      let reply = server.push(request.json, credential: .account("A"), at: serverNow)
      let answer: Answer<PushResponse> = reply.status == 200
        ? .ok(try PushResponse(json: reply.body)) : .failed(try HTTPFailure(status: reply.status, body: reply.body))
      if case .ok(let response) = answer {
        for result in response.results where result.verdict == .refused(.clockSkew) {
          refusals += replica.outbox.filter { $0.state == .sent && $0.n == result.n }.map(\.gestureId)
        }
      }
      try Self.receive(answer, to: request, by: pushes, in: &replica, instance: &instance,
                       timing: .steady(send: instance.deviceNow, recv: instance.deviceNow), identities: identities)
    }
    let start = Gesture(
      changes: [], command: Command(name: "probe.start", args: ["id": "run00009", "startedAt": JSON(deviceNow), "join": true]),
      predict: [.create("run", id: .given("run00009"), ["startedAt": JSON(deviceNow)])], gestureId: "start")
    _ = try commits.commit(start, in: .product("probe"), to: &replica, as: instance, identities: identities, gestureIdTaken: false)
    for _ in 0..<2 { try round(&replica, &instance) }
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue)" } == ["start/0 acked"])
    let predicted = try #require(replica.outbox.first?.predict.first?.lattice.born)
    #expect(predicted == (try Stamp("405000:0:r_aaaaaaaaaaaa")))
    let delete = Gesture(changes: [.delete("run", "run00009")], gestureId: "delete")
    _ = try commits.commit(delete, in: .product("probe"), to: &replica, as: instance, identities: identities, gestureIdTaken: false)
    #expect(replica.outbox.last?.intent.deltas.first?.lattice.born == predicted)
    for _ in 0..<4 { try round(&replica, &instance) }
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue)" } == ["start/0 acked", "delete/0 acked"])
    #expect(refusals == ["delete"])
    #expect(replica.outbox.last?.intent.deltas.first?.lattice
      == Lattice(life: Life(.dead, try Stamp("5020:1:r_aaaaaaaaaaaa")), born: try Stamp("5020:0:r_aaaaaaaaaaaa")))
  }

  // §7.4: a replica with no epoch takes the answer's with the first result it records; a batch that records none takes none.
  @Test func aBatchThatRecordsNoResultTakesNoEpoch() throws {
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    var replica = LoadedReplica(meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"), wholeScopes: true)
    _ = try CommitPlanner(registry: Self.probe).commit(
      Gesture(changes: [.put("day", RecordID("2026-09-01"), present: true, ["score": JSON(1)])], gestureId: "g1"), in: .product("probe"),
      to: &replica, as: instance, identities: try QueuedIdentities([:]), gestureIdTaken: false)
    replica.update { $0.nextN = 2 }
    let planner = PushPlanner(registry: Self.probe)
    let request = try #require(try planner.number(&replica, at: 5000))
    let answer = try PushResponse(json: [
      "serverTime": 5010, "epoch": "ep-7", "as": "A", "lastN": 2, "results": [["n": 1, "s": "ok", "seq": 1], ["n": 2, "s": "ok", "seq": 2]],
    ])
    var receiving = instance
    var epochs: [String?] = []
    for step in Self.steps(.ok(answer), to: request, by: planner, batch: 1) {
      try planner.apply(step, to: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010), identities: try QueuedIdentities([:]))
      if case .results = step { epochs.append(replica.meta.serverEpoch) }
    }
    #expect(epochs == [nil, "ep-7"])
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue) \($0.resultEpoch ?? "-")" } == ["g1/0 acked ep-7"])
  }

  // §7.4: without older acknowledgements, a changed epoch keeps all successes atomically before resetting numbering.
  @Test func anOkFromARestoredEpochKeepsSuccessesAcrossResultSlices() throws {
    let instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    var replica = LoadedReplica(
      meta: ReplicaMeta(replica: "rp_1", state: .bound, account: "A"),
      cursors: [.product("probe"): CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 10).text, booted: true)], wholeScopes: true)
    replica.update { $0.serverEpoch = "ep-1" }
    _ = try CommitPlanner(registry: Self.probe).commit(
      Gesture(changes: (1...2).map { .put("day", RecordID("2026-09-0\($0)"), present: true, ["score": JSON($0)]) }, gestureId: "g1"), in: .product("probe"),
      to: &replica, as: instance, identities: try QueuedIdentities([:]), gestureIdTaken: false)
    let planner = PushPlanner(registry: Self.probe)
    let request = try #require(try planner.number(&replica, at: 5000))
    let answer = try PushResponse(json: ["serverTime": 5010, "epoch": "ep-2", "as": "A", "lastN": 2,
      "results": [["n": 1, "s": "ok", "seq": 3], ["n": 2, "s": "ok", "seq": 4]]])
    var receiving = instance
    let identities = try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]])
    for step in Self.steps(.ok(answer), to: request, by: planner, batch: 1) {
      try planner.apply(step, to: &replica, instance: &receiving, timing: .steady(send: 5000, recv: 5010), identities: identities)
    }
    #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue) \($0.resultEpoch ?? "-")" } == ["g1/0 acked ep-2", "g1/1 acked ep-2"])
    #expect((replica.id, replica.meta.serverEpoch, replica.meta.nextN, replica.meta.ackThrough) == ("rp_2", "ep-2", 1, 0))
    #expect(replica.cursors[.product("probe")]?.cursor == nil)
  }

  // §7.4: an answer with no results is one batch, the last. It carries none of the results its lastN says the server
  // holds, so ackThrough, which lets the server prune them, stays.
  @Test func anAnswerWithNoResultsLeavesAckThroughWhereItWas() throws {
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    var replica = LoadedReplica(meta: meta, wholeScopes: true)
    let planner = PushPlanner(registry: Self.probe)
    let answer = try PushResponse(json: ["serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 3, "results": []])
    let steps = Self.steps(.ok(answer), to: PushRequest(replica: "rp_1", account: "A", ackThrough: 0, intents: []), by: planner, batch: 16)
    #expect(steps == [
      .sample(serverTime: 5010, checking: answer), .results(ResultBatch(replica: "rp_1", results: [], lastN: 3, epoch: "ep-1", isLast: true)),
    ])
    var instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: 5000, appVersion: "1")
    for step in steps {
      try planner.apply(step, to: &replica, instance: &instance, timing: .steady(send: 5000, recv: 5010), identities: try QueuedIdentities([:]))
    }
    #expect(replica.meta.ackThrough == 0)
    #expect(replica.meta.serverEpoch == "ep-1")
  }

  // §7.7 the restamp rule in a write map: a queued write of a register the map names takes a fresh tick of the clock of
  // the instance receiving the result, in its own actor, though another instance (an earlier process) committed it.
  @Test func aWriteMapRestampsAQueuedWriteInTheReceivingInstancesActor() throws {
    let input = try JSON(parsing: """
      {"device": {"active": "rp_1", "replicas": [{"meta": {"replica": "rp_1", "state": "bound", "account": "A", "nextN": 1,
        "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:", "serverOffsetMs": 0, "offsetSamples": [],
        "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]},
       "steps": [
         {"op": "commit", "scope": "self/probe", "changes": [], "opts": {"cmd": {"name": "probe.start", "args": {"id": "run00009", "startedAt": 5000, "join": true}},
            "predict": [{"op": "create", "t": "run", "id": "run00009", "f": {"startedAt": 5000}}], "gestureId": "start"}, "deviceNow": 5000},
         {"op": "push", "deviceNow": 5000},
         {"op": "commit", "scope": "self/probe", "changes": [{"op": "update", "t": "run", "id": "run00009", "f": {"label": "Mine"}}],
            "opts": {"gestureId": "label"}, "deviceNow": 5001},
         {"op": "pushResponse", "actor": "r_bbbbbbbbbbbb", "response": {"status": 200, "body": {"serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1,
            "results": [{"n": 1, "s": "ok", "seq": 1, "write": [{"t": "run", "id": "run00009", "born": "5008:0:srv", "f": {"label": "5008:0:srv"}}]}]}},
          "deviceNow": 5010},
         {"op": "push", "deviceNow": 5011}
       ]}
      """)
    let returns = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
      .member("returns").asArray()
    #expect(returns[4] == ["replica": "rp_1", "account": "A", "ackThrough": 1, "intents": [[
      "n": 2, "scope": "self/probe", "gestureId": "label",
      "d": [["t": "run", "id": "run00009", "born": "5008:0:srv", "f": ["label": ["Mine", "5010:0:r_bbbbbbbbbbbb"]]]],
    ]]])
  }

  // A join of tagA into tagB in the tree a command wrote: the queued link keyed [tagA, tagX] resends with its guard on
  // [tagB, tagX], and the overlay's mark, whose key names the tag of its own tree, resends as tagB. Refused base-unknown,
  // it falls back to the text it was edited from, which follows its key.
  @Test func aJoinRekeysGuardsAndBaseTextsOfRecordsKeyedByTheCalledId() throws {
    let zero = String(repeating: "0", count: 64)
    let input = try JSON(parsing: """
      {"device": {"active": "rp_1", "replicas": [{"meta": {"replica": "rp_1", "state": "bound", "account": "A", "nextN": 1,
        "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:", "serverOffsetMs": 0, "offsetSamples": [],
        "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}, "confirmed": {
          "tree/b_00000001": [{"t": "link", "id": ["tagA", "tagX"], "seq": 1, "rc": 1, "ru": 1, "life": ["alive", "1:0:srv"], "f": {"strength": [1, "1:0:srv"]}}],
          "self/overlay/b_00000001": [{"t": "mark", "id": "tagA", "seq": 1, "rc": 1, "ru": 1, "x": {"memo": {"text": "old", "rev": 1, "merged": false}}}]},
        "cursors": {"tree/b_00000001": {"cursor": null, "digest": "\(zero)", "booted": false},
                    "self/overlay/b_00000001": {"cursor": null, "digest": "\(zero)", "booted": false}}}]},
       "steps": [
         {"op": "commit", "scope": "tree/b_00000001", "changes": [], "opts": {"cmd": {"name": "probe.captureTree", "args": {}}}, "deviceNow": 5000},
         {"op": "push", "deviceNow": 5000},
         {"op": "commit", "scope": "tree/b_00000001", "changes": [{"op": "put", "t": "link", "id": ["tagA", "tagX"], "f": {"strength": 2}}],
            "opts": {"guard": [{"t": "link", "id": ["tagA", "tagX"], "field": "strength"}]}, "deviceNow": 5001},
         {"op": "commit", "scope": "self/overlay/b_00000001", "changes": [{"op": "write", "t": "mark", "id": "tagA", "x": {"memo": "old!"}}], "deviceNow": 5002},
         {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 5010, "epoch": "ep-1", "as": "A", "lastN": 1,
            "results": [{"n": 1, "s": "ok", "seq": 2, "write": [{"t": "tag", "id": "tagB", "from": "tagA"}],
              "detail": {"windmillKit": {"v": 1, "effects": [{"scope": "tree/b_00000001", "beforeSeq": 1, "seq": 2, "rows": []}]}}}]}},
          "deviceNow": 5010},
         {"op": "push", "deviceNow": 5011},
         {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 5012, "epoch": "ep-1", "as": "A", "lastN": 3,
            "results": [{"n": 2, "s": "ok", "seq": 2}, {"n": 3, "s": "refused", "code": "base-unknown"}]}}, "deviceNow": 5012},
         {"op": "push", "deviceNow": 5013}
       ]}
      """)
    let returns = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
      .member("returns").asArray()
    let link = try returns[5].member("intents").asArray()[0]
    #expect(try link.member("guard") == [["t": "link", "id": ["tagB", "tagX"], "field": "strength", "stamp": "1:0:srv"]])
    #expect(try link.member("d").asArray()[0].member("id") == ["tagB", "tagX"])
    let mark = try returns[7].member("intents").asArray()[0].member("d").asArray()[0]
    let expected: JSON = ["t": "mark", "id": "tagB", "x": ["memo": ["text": "old!", "base": ["text": "old"]]]]
    #expect(mark == expected)
  }

  // §7.7 step 3: card0009's create is refused, so the atomic g3/0 that edits it is an orphan whose held-back dependent,
  // g4/0's edit of the card g3/0 creates, waits. g2/0's refusal writes its notice; then the orphan's refusal folds g4/0
  // into g1/0's notice, which keeps its place before g2/0's.
  @Test func anOrphansRefusalFoldsIntoItsOriginsNoticeWhereItStands() throws {
    let input = try JSON(parsing: """
      {"device": {"active": "rp_1", "replicas": [{"meta": {"replica": "rp_1", "state": "bound", "account": "A", "nextN": 1,
        "hlc": {"ms": 0, "counter": 0}, "hlcHigh": "0:0:", "admittedHigh": "0:0:", "serverOffsetMs": 0, "offsetSamples": [],
        "serverEpoch": "ep-1", "ackThrough": 0, "authPaused": false}}]},
       "steps": [
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0009", "f": {"title": "Thirteen char"}}], "deviceNow": 5000},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "create", "t": "card", "id": "card0011", "f": {"title": "Thirteen chaR"}}], "deviceNow": 5000},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "update", "t": "card", "id": "card0009", "f": {"title": "Fixed"}},
        {"op": "create", "t": "card", "id": "card0010", "f": {"title": "Fourth"}}], "opts": {"atomic": true}, "deviceNow": 5001},
      {"op": "push", "deviceNow": 5002},
      {"op": "commit", "scope": "self/probe", "changes": [{"op": "update", "t": "card", "id": "card0010", "f": {"title": "Edited"}}], "deviceNow": 5003},
      {"op": "pushResponse", "response": {"status": 200, "body": {"serverTime": 5004, "epoch": "ep-1", "as": "A", "lastN": 3, "results": [
        {"n": 1, "s": "refused", "code": "invalid"}, {"n": 2, "s": "refused", "code": "invalid"}, {"n": 3, "s": "refused", "code": "unknown-record"}]}},
       "deviceNow": 5004}
       ]}
      """)
    let device = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }.member("device")
    let card = { (id: String, born: String, title: String, stamp: String, creates: Bool) -> JSON in
      var delta: JSON.Object = ["t": "card", "id": .string(id), "born": .string("\(born):r_aaaaaaaaaaaa"),
                                "f": ["title": [.string(title), .string("\(stamp):r_aaaaaaaaaaaa")]]]
      delta["life"] = creates ? ["alive", .string("\(born):r_aaaaaaaaaaaa")] : nil
      return .object(delta)
    }
    #expect(try device.member("replicas").asArray()[0].member("notices") == [
      ["id": "notice:g1/0", "scope": "self/probe", "code": "invalid", "at": 5004, "content": [
        "d": [card("card0009", "5000:0", "Thirteen char", "5000:0", true)],
        "dependents": [
          ["d": [card("card0009", "5000:0", "Fixed", "5001:0", false), card("card0010", "5001:0", "Fourth", "5001:0", true)], "scope": "self/probe"],
          ["d": [card("card0010", "5001:0", "Edited", "5003:0", false)], "scope": "self/probe"],
        ],
      ]],
      ["id": "notice:g2/0", "scope": "self/probe", "code": "invalid", "at": 5004, "content": [
        "d": [card("card0011", "5000:1", "Thirteen chaR", "5000:1", true)],
      ]],
    ])
  }

  // §7.4 and §7.7: an orphan back in ready that no longer fits a request alone is refused too-large at numbering as an
  // orphan's refusal ends it: into its origin's notice, which shows again, with no notice of its own. The entries it held
  // back lose their dependent parts to that notice too; g4/0, left empty, ends, while g3/0 keeps its independent day,
  // which nothing holds back any more, and is numbered in the same pass.
  @Test func anOrphanThatOutgrowsARequestEndsInItsOriginsNotice() throws {
    let long = String(repeating: "x", count: 400)
    let at = { (stamp: String) in "\(stamp):0:r_aaaaaaaaaaaa" }
    let created = { (id: String, title: String, stamp: String) -> JSON in
      ["t": "card", "id": .string(id), "born": .string(at(stamp)), "life": ["alive", .string(at(stamp))],
       "f": ["title": [.string(title), .string(at(stamp))]]]
    }
    let edited = { (title: String, stamp: String) -> JSON in
      ["t": "card", "id": "card0010", "born": .string(at("5001")), "f": ["title": [.string(title), .string(at(stamp))]]]
    }
    let day: JSON = ["t": "day", "id": "2026-09-01", "life": ["alive", .string(at("5003"))], "f": ["score": [1, .string(at("5003"))]]]
    let entry = { (k: Int, deltas: [JSON], stamp: String, orphanOf: String?) -> JSON in
      var entry: JSON.Object = [
        "localId": .string("g\(k)/0"), "gestureId": .string("g\(k)"), "lineage": "A", "scope": "self/probe", "state": "ready",
        "commitOrder": JSON(k), "releaseAt": 0, "stamp": .string(at(stamp)),
        "intent": ["scope": "self/probe", "d": .array(deltas), "gestureId": .string("g\(k)")],
      ]
      entry["orphanOf"] = orphanOf.map { .string($0) }
      return .object(entry)
    }
    let meta: JSON = [
      "replica": "rp_1", "state": "bound", "account": "A", "nextN": 3, "hlc": ["ms": 5004, "counter": 0],
      "hlcHigh": .string(at("5004")), "admittedHigh": "0:0:", "serverOffsetMs": 0, "offsetSamples": [], "serverEpoch": "ep-1",
      "ackThrough": 0, "authPaused": false,
    ]
    let origin: JSON = [
      "id": "notice:g1/0", "scope": "self/probe", "code": "invalid", "at": 5002, "dismissed": true,
      "content": ["d": [created("card0009", "One", "5000")], "dependents": [["d": [created("card0010", "Two", "5001")]]]],
    ]
    let input: JSON = [
      "device": ["active": "rp_1", "replicas": [[
        "meta": meta, "notices": [origin],
        "outbox": [
          entry(2, [created("card0010", long, "5001")], "5001", "g1/0"), entry(3, [edited("Edited", "5003"), day], "5003", nil),
          entry(4, [edited("Again", "5004")], "5004", nil),
        ],
      ]]],
      "steps": [["op": "push", "deviceNow": 5005]],
      "limits": ["PUSH_MAX_BYTES": 400],
    ]
    let answer = try ClientSteps.run(input, registry: Self.probe) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) }
    let intent: JSON = ["n": 3, "scope": "self/probe", "d": [day], "gestureId": "g3"]
    var numbered = try entry(3, [day], "5003", nil).asObject()
    numbered["state"] = "sent"
    numbered["intent"] = intent
    numbered["n"] = 3
    numbered["digest"] = .string(try Intent(json: intent).digest)
    var after = try meta.asObject()
    after["nextN"] = 4
    #expect(answer == [
      "returns": [["replica": "rp_1", "account": "A", "ackThrough": 0, "intents": [intent]]],
      "device": ["active": "rp_1", "replicas": [[
        "meta": .object(after), "outbox": [.object(numbered)],
        "notices": [[
          "id": "notice:g1/0", "scope": "self/probe", "code": "invalid", "at": 5002,
          "content": ["d": [created("card0009", "One", "5000")], "dependents": [
            ["d": [created("card0010", "Two", "5001")]], ["d": [edited("Edited", "5003")], "scope": "self/probe"],
            ["d": [edited("Again", "5004")], "scope": "self/probe"],
          ]],
        ]],
      ]]],
      "ended": [
        ["localId": "g2/0", "outcome": "refused", "event": "outgrown", "orphanOf": "g1/0"],
        ["localId": "g4/0", "outcome": "refused", "event": "fold", "orphanOf": "g1/0"],
      ],
    ])
  }

  // §11.2 property 8 (INV-14): a device an hour or more ahead of the model server creates, edits and deletes records,
  // holds creates and keyed puts, undoes and retires them, sends creates the server refuses `invalid` and atomic entries
  // that depend on them in part, while 409s and restores under a new epoch return its numbered entries to ready. With
  // the server clock held still, every entry is acked or ends, and none needs a second clock-skew recovery.
  @Test func clockSkewRecoveryTerminates() throws {
    var random = SeededRandom.fromEnvironment()
    let serverNow: Int64 = 1_000_000
    let product = ScopeRef.product("probe")
    let days: [RecordID] = ["2026-09-01", "2026-09-02", "2026-09-03"]
    let commits = CommitPlanner(registry: Self.probe)
    let hold = Hold(registry: Self.probe)
    let pushes = PushPlanner(registry: Self.probe)
    var tally = (undone: 0, retired: 0, folded: 0, orphans: 0, orphansAdmitted: 0, recovered: 0)
    for run in 0..<500 {
      let context = "seed \(random.seed), run \(run)"
      var server = ModelServer(registry: Self.probe, rules: ProbeServerRules(), state: ServerState(epoch: "ep-0"))
      var replica = LoadedReplica.fresh(ReplicaMeta(replica: "rp_00000000000000000000000000000001", state: .bound, account: "A"))
      let deviceNow = serverNow + 3_600_000 + Int64.random(in: 0..<3_600_000, using: &random)
      var instance = Instance(actor: try Stamp.Actor("r_aaaaaaaaaaaa"), deviceNow: deviceNow, appVersion: "1")
      let identities = SeededIdentities(random)
      var epochs = 0
      var skews: [String: Int] = [:]
      let serve = { (server: inout ModelServer, request: PushRequest) throws -> Answer<PushResponse> in
        let reply = server.push(request.json, credential: .account("A"), at: serverNow)
        return reply.status == 200 ? .ok(try PushResponse(json: reply.body)) : .failed(try HTTPFailure(status: reply.status, body: reply.body))
      }
      let answer = { (replica: inout LoadedReplica, instance: inout Instance, request: PushRequest, answer: Answer<PushResponse>) throws in
        if case .ok(let response) = answer,
           replica.meta.serverEpoch.map({ $0.utf8.elementsEqual(response.epoch.utf8) }) != false {
          for result in response.results where result.verdict == .refused(.clockSkew) {
            guard let entry = replica.outbox.first(where: { $0.state == .sent && $0.n == result.n }) else { continue }
            skews[entry.localId, default: 0] += 1
          }
        }
        try Self.receive(answer, to: request, by: pushes, in: &replica, instance: &instance,
                         timing: .steady(send: deviceNow, recv: deviceNow), identities: identities)
      }
      let commit = { (replica: inout LoadedReplica, gesture: Gesture) throws -> CommitReceipt? in
        guard case .committed(let receipt) = try commits.commit(gesture, in: product, to: &replica, as: instance, identities: identities, gestureIdTaken: false)
        else { return nil }
        return receipt
      }

      for _ in 0..<30 {
        let view = try ScopeView(replica, product, .drawn, registry: Self.probe)
        let stored = try ScopeView(replica, product, .stored, registry: Self.probe)
        let alive = view.all.filter { $0.lattice.life?.isAlive == true }
        let cards = alive.filter { $0.key.type == "card" }
        let storedCards = stored.records(ofType: "card").filter { $0.lattice.life?.isAlive == true }
        let held = replica.outbox.filter { $0.state == .held }
        let heldDays = held.filter { $0.intent.deltas.count == 1 && $0.intent.deltas[0].key.type == "day" && $0.intent.deltas[0].removes }
        switch Int.random(in: 0..<12, using: &random) {
        case 0 where storedCards.count < 3:
          let title = random.chance(0.3) ? "Thirteen char" : "card \(replica.nextCommitOrder)"
          _ = try commit(&replica, Gesture(changes: [.create("card", ["title": .string(title)])], hold: random.chance(0.4)))
        case 1:
          _ = try commit(&replica, Gesture(changes: [.create("board")], hold: random.chance(0.3)))
        case 2 where alive.contains { $0.key.type != "day" }:
          let record = random.pick(alive.filter { $0.key.type != "day" })
          _ = try commit(&replica, Gesture(changes: [.delete(record.key.type, record.key.id)], hold: random.chance(0.5)))
        case 3 where !cards.isEmpty:
          _ = try commit(&replica, Gesture(changes: [.update("card", random.pick(cards).key.id, ["title": "renamed"])]))
        case 4:
          let day = random.pick(days)
          let removes = alive.contains { $0.key == RecordKey("day", day) } && random.chance(0.5)
          let values: [String: JSON] = random.chance(0.7) ? ["score": JSON(Int.random(in: 0...10, using: &random))] : [:]
          _ = try commit(&replica, Gesture(changes: [.put("day", day, present: !removes, values)], hold: removes || random.chance(0.4)))
        case 5 where !heldDays.isEmpty:
          let day = random.pick(heldDays).intent.deltas[0].key.id
          let retiring = Gesture(
            changes: [.put("day", day, present: true, ["score": JSON(Int.random(in: 0...10, using: &random))])],
            retire: [RecordRef(type: "day", id: day)])
          tally.retired += try commit(&replica, retiring)?.retired.count ?? 0
        case 6 where !held.isEmpty:
          if try hold.undo(random.pick(held).gestureId, in: &replica) { tally.undone += 1 }
        case 7:
          try hold.releaseAll(in: &replica)
        case 8 where !cards.isEmpty && storedCards.count < 3:
          let card = random.pick(cards).key.id
          let touch: Change = random.chance(0.5) ? .delete("card", card) : .update("card", card, ["body": "edited"])
          _ = try commit(&replica, Gesture(changes: [touch, .create("card", ["title": "new"])], atomic: true, hold: random.chance(0.2)))
        default:
          guard let request = try pushes.number(&replica, at: deviceNow) else { continue }
          switch Int.random(in: 0..<4, using: &random) {
          case 0:
            try answer(&replica, &instance, request, .failed(HTTPFailure(status: 409, error: "gap", serverTime: serverNow, epoch: server.state.epoch, servedAs: "A")))
          case 1:
            _ = try serve(&server, request)
          case 2:
            epochs += 1
            var restored = server.state
            restored.epoch = "ep-\(epochs)"
            server.restore(restored)
            try answer(&replica, &instance, request, try serve(&server, request))
          default:
            try answer(&replica, &instance, request, try serve(&server, request))
          }
        }
      }

      try hold.releaseAll(in: &replica)
      for _ in 0..<40 {
        guard let request = try pushes.number(&replica, at: deviceNow) else { break }
        try answer(&replica, &instance, request, try serve(&server, request))
      }
      #expect(replica.outbox.filter { $0.state != .acked }.map { "\($0.localId) \($0.state)" } == [],
              "\(context): every entry is acked or ends with the server clock held still")
      #expect(skews.filter { $0.value > 1 }.map(\.key).sorted() == [], "\(context): no entry needs two clock-skew recoveries")
      tally.recovered += skews.count
      for case .ended(_, _, let event, let orphanOf) in replica.events {
        if event == .silentFold { tally.folded += 1 }
        if event == .refuse && orphanOf != nil { tally.orphans += 1 }
      }
      tally.orphansAdmitted += replica.outbox.filter { $0.orphanOf != nil && $0.state == .acked }.count
    }
    let seed = "seed \(random.seed)"
    #expect(tally.undone > 150, "\(seed): only \(tally.undone) held gestures were undone")
    #expect(tally.retired > 20, "\(seed): only \(tally.retired) held gestures were retired")
    #expect(tally.folded > 25, "\(seed): only \(tally.folded) entries folded silently")
    #expect(tally.recovered > 300, "\(seed): only \(tally.recovered) entries recovered from clock-skew")
    #expect(tally.orphans > 30, "\(seed): only \(tally.orphans) orphans were refused")
    #expect(tally.orphansAdmitted > 15, "\(seed): only \(tally.orphansAdmitted) orphans were admitted")
  }

  // §7.7 a receipt's versions restamp an opted command's predictions and every later queued entry in one write an entry,
  // exactly as moving each register and following each move through every later entry one at a time does: over random
  // later entries that carry the command's borns and lives, write registers of their own the receipt names, and guard
  // fields at the command's stamps or their own, beside a receipt replayed before.
  @Test func aReceiptRestampsAsOneMoveAtATimeDoes() throws {
    var random = SeededRandom.fromEnvironment()
    let planner = PushPlanner(registry: Self.probe)
    let scope = ScopeRef.product("probe")
    let days: [RecordKey] = ["2026-09-01", "2026-09-02", "2026-09-03"].map { RecordKey("day", RecordID($0)) }
    let stamp = { (ms: Int) in try! Stamp("\(ms):0:r_aaaaaaaaaaaa") }
    let instance = Instance(actor: try Stamp.Actor("r_bbbbbbbbbbbb"), deviceNow: 9000, appVersion: "1")
    var moved = 0
    for round in 0..<300 {
      let written = stamp(1000)
      let delta = { (key: RecordKey, at: Stamp, born: Stamp?) -> Delta in
        Delta(key: key, lattice: Lattice(life: Life(random.chance(0.8) ? .alive : .dead, at), born: born, fields: ["score": Register(JSON(random.below(9)), at)]))
      }
      let made = days.filter { _ in random.chance(0.7) }.map { delta($0, written, written) }
      var command = OutboxEntry(localId: "c/0", gestureId: "c", lineage: "A", scope: scope, state: .acked, commitOrder: 1, releaseAt: 0, stamp: written,
                                intent: Intent(n: 1, scope: scope, deltas: made), predictions: [Projection(scope: scope, deltas: made)])
      command.resultSeq = 5
      var outbox = [command]
      for index in 1...4 {
        let own = stamp(2000 + 100 * index)
        let carried = [written, own] + outbox.dropFirst().map(\.stamp)
        let deltas = days.filter { _ in random.chance(0.5) }.map { key in delta(key, random.pick(carried), random.chance(0.6) ? written : nil) }
        let guards = days.filter { _ in random.chance(0.4) }.map { Guard(key: $0, field: "score", stamp: random.pick(carried)) }
        var entry = OutboxEntry(localId: "l\(index)/0", gestureId: "l\(index)", lineage: "A", scope: scope,
                                state: random.pick([.held, .ready, .ready, .sent]), commitOrder: Int64(1 + index), releaseAt: 0, stamp: own,
                                intent: Intent(scope: scope, deltas: deltas, guards: guards))
        if entry.state == .sent { entry.intent.n = Int64(1 + index) }
        outbox.append(entry)
      }
      let slots: [EffectSlot.Slot] = [.born, .life, .field("score")]
      let versions = days.filter { _ in random.chance(0.8) }.map { key in
        PushPlanner.AcceptedVersion(scope: scope, key: key, slots: slots.filter { _ in random.chance(0.7) }.map { EffectSlot($0, .stamp(stamp(3000 + random.below(50)))) })
      }
      let previous = random.chance(0.3) ? [EffectReceipt(scope: scope, beforeSeq: nil, seq: 4, rows: days.map { key in
        EffectRow(key: key, beforeRowSeq: nil, rowSeq: 4, slots: [EffectSlot(.life, .stamp(random.pick([written, stamp(2100)])))])
      })] : []
      var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
      meta.hlc = HLC(ms: 1000)
      let start = LoadedReplica(meta: meta, outbox: outbox.map(IndexedEntry.init), wholeScopes: true)
      var once = start, oneAtATime = start
      planner.applyAccepted(versions, previous: previous, of: "c/0", in: &once, instance: instance)
      Self.restampedOneAtATime(versions, previous: previous, of: "c/0", in: &oneAtATime, instance: instance)
      #expect(once.outbox == oneAtATime.outbox && once.meta == oneAtATime.meta, "seed \(random.seed), round \(round)")
      moved += once.outbox == start.outbox ? 0 : 1
    }
    #expect(moved > 200, "seed \(random.seed): only \(moved) receipts moved anything")
  }

  // The receipt's restamp one register at a time, as §7.7 states it: each move of the command's prediction and each
  // follow reach the entries after it at once, then each later entry's own registers move in turn.
  static func restampedOneAtATime(_ versions: [PushPlanner.AcceptedVersion], previous: [EffectReceipt], of commandId: String,
                                  in replica: inout LoadedReplica, instance: Instance) {
    guard let command = replica.entry(commandId) else { return }
    let stamps = versions.flatMap { $0.slots.compactMap { if case .stamp(let stamp) = $0.version { stamp } else { nil } } }
    replica.update { meta in
      meta.observe(stamps)
      meta.admit(stamps)
    }
    let own = replica.outbox.filter { $0.commitOrder > command.commitOrder && $0.isQueued }.map { (entry: OutboxEntry) -> (String, [Restamp.Register]) in
      (entry.localId, Restamp.parts(of: entry).flatMap { part, scope -> [Restamp.Register] in
        let delta = Restamp.delta(part, of: entry)
        guard let version = versions.first(where: { $0.scope == scope && $0.key == delta.key }) else { return [] }
        return version.slots.compactMap { slot -> Restamp.Register? in
          switch slot.slot {
          case .life: delta.lattice.life.flatMap { $0.stamp >= entry.stamp ? Restamp.Register(part: part, register: .life) : nil }
          case .field(let name): delta.lattice.fields[name].flatMap { $0.stamp >= entry.stamp ? Restamp.Register(part: part, register: .field(name)) : nil }
          case .born, .text: nil
          }
        }
      })
    }
    for version in versions {
      let earlier = previous.first { $0.scope == version.scope }?.rows.first { $0.key == version.key }
        .map { PushPlanner.AcceptedVersion(scope: version.scope, key: version.key, slots: $0.slots) }
      let ordinary = version.scope == command.scope ? command.intent.deltas.filter { $0.key == version.key } : []
      for slot in version.slots {
        guard case .stamp(let n) = slot.version else { continue }
        let register: Restamp.Register.Name = if case .field(let name) = slot.slot { .field(name) } else { .life }
        for o in ([earlier?.stamp(of: slot.slot)] + ordinary.map { $0.stamp(of: slot.slot) }).compactMap({ $0 }) {
          follow(register, of: version.key, in: version.scope, after: commandId, from: o, to: n, createsRecord: slot.slot == .born, in: &replica)
        }
        let predicted = Restamp.parts(of: replica.entry(commandId)!).filter { item in
          if case .intent = item.part { return false }
          return item.scope == version.scope && Restamp.delta(item.part, of: replica.entry(commandId)!).key == version.key
        }.map(\.part)
        for part in predicted {
          guard slot.slot == .born else {
            move(Restamp.Register(part: part, register: register), of: commandId, to: n, in: &replica)
            continue
          }
          var delta = Restamp.delta(part, of: replica.entry(commandId)!)
          guard let old = delta.lattice.born else { continue }
          delta.lattice.born = n
          if let life = delta.lattice.life, life.isAlive, life.stamp == old { delta.lattice.life = Life(.alive, n) }
          replica.update(entry: commandId) { Restamp.replace(part, of: &$0, with: delta) }
          follow(.life, of: version.key, in: version.scope, after: commandId, from: old, to: n, createsRecord: true, in: &replica)
        }
      }
    }
    var clock = replica.meta.hlc
    for (localId, registers) in own where !registers.isEmpty {
      let n = clock.tick(physNow: replica.meta.physNow(deviceNow: instance.deviceNow), actor: instance.actor)
      for register in registers { move(register, of: localId, to: n, in: &replica) }
      replica.update { $0.hlcHigh = max($0.hlcHigh, n) }
    }
    replica.update { $0.hlc = clock }
  }

  static func move(_ register: Restamp.Register, of localId: String, to n: Stamp, in replica: inout LoadedReplica) {
    guard let entry = replica.entry(localId) else { return }
    var delta = Restamp.delta(register.part, of: entry)
    let o: Stamp
    var createsRecord = false
    switch register.register {
    case .life:
      guard let life = delta.lattice.life, life.stamp != n else { return }
      o = life.stamp
      createsRecord = life.isAlive && delta.lattice.born == o
      delta.lattice.life = Life(life.state, n)
      if createsRecord { delta.lattice.born = n }
    case .field(let name):
      guard let current = delta.lattice.fields[name], current.stamp != n else { return }
      o = current.stamp
      delta.lattice.fields[name] = Register(current.value, n)
    }
    replica.update(entry: localId) { Restamp.replace(register.part, of: &$0, with: delta) }
    follow(register.register, of: delta.key, in: Restamp.scope(of: register.part, in: entry), after: localId, from: o, to: n,
           createsRecord: createsRecord, in: &replica)
  }

  static func follow(_ register: Restamp.Register.Name, of key: RecordKey, in scope: ScopeRef, after localId: String, from o: Stamp,
                     to n: Stamp, createsRecord: Bool, in replica: inout LoadedReplica) {
    guard o != n, let entry = replica.entry(localId) else { return }
    let step = { (delta: inout Delta) in
      guard delta.key == key else { return }
      if createsRecord && delta.lattice.born == o { delta.lattice.born = n }
      if let life = delta.lattice.life, life.stamp == o { delta.lattice.life = Life(life.state, n) }
    }
    for other in replica.outbox where other.commitOrder > entry.commitOrder && other.isQueued {
      replica.update(entry: other.localId) { other in
        switch register {
        case .life:
          if other.scope == scope {
            for index in other.intent.deltas.indices { step(&other.intent.deltas[index]) }
            for index in other.predict.indices { step(&other.predict[index]) }
          }
          for p in other.predictions?.indices ?? 0..<0 where other.predictions![p].scope == scope {
            for index in other.predictions![p].deltas.indices { step(&other.predictions![p].deltas[index]) }
          }
        case .field(let name) where other.scope == scope:
          for index in other.intent.guards.indices
          where other.intent.guards[index].key == key && other.intent.guards[index].field == name && other.intent.guards[index].stamp == o {
            other.intent.guards[index].stamp = n
          }
        case .field:
          break
        }
      }
    }
  }
}

// Every new identity a property run mints, drawn from its seeded stream: record ids, and counted gesture ids, replica
// ids and actors.
final class SeededIdentities: IdentitySource {
  var random: SeededRandom
  var counts = (gestures: 0, replicas: 1, actors: 0)

  init(_ random: SeededRandom) {
    self.random = random
  }

  func draw(below bound: Int) throws -> Int { Int.random(in: 0..<bound, using: &random) }

  func gestureID() throws -> String {
    counts.gestures += 1
    return "g\(counts.gestures)"
  }

  func replicaID() throws -> String {
    counts.replicas += 1
    return "rp_" + String(repeating: "0", count: 32 - String(counts.replicas).count) + String(counts.replicas)
  }

  func actor() throws -> Stamp.Actor {
    counts.actors += 1
    return try Stamp.Actor("r_" + String(repeating: "c", count: 12 - String(counts.actors).count) + String(counts.actors))
  }

  func forkGuard() throws -> String { "fg_\(counts.replicas)" }
}
