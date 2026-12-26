import Foundation
import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization
import SyncTesting
import Testing

// Every Action is one transaction: killed before its commit it never happened, killed after it, it did. A store
// reopened after a kill at any step holds exactly the Actions that committed, and replaying the rest reaches the state
// an unkilled run reaches.

@Suite(.overBothForms) struct StoreTests {
  static let probe = try! Corpus.probeRegistry()
  static let scope = ScopeRef.product("probe")
  static let actor = try! Stamp.Actor("r_aaaaaaaaaaaa")

  struct Killed: Error {}

  // One Action of a scenario, run against a store.
  struct Step: Sendable {
    let name: String
    let run: @Sendable (Store) throws -> Void
  }

  static func at(_ deviceNow: Int64) -> Instance { Instance(actor: actor, deviceNow: deviceNow, appVersion: "1") }
  static func none() throws -> QueuedIdentities { try QueuedIdentities([:]) }

  // A bound replica of A holding card0001, confirmed at seq 1 under a live cursor.
  static func seed() throws -> ReplicaBatch {
    let row = try Row(json: JSON(parsing: """
      {"t":"card","id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
       "f":{"title":["One","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1000,"ru":1000}
      """))
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let cursor = CursorRecord(cursor: Cursor(epoch: "ep-1", mode: .live, seq: 1).text, digest: row.digest, booted: true)
    let device = LoadedDevice(meta: DeviceMeta(forkGuard: "fg-1"), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, confirmed: [scope: Rows([row])], cursors: [scope: cursor], wholeScopes: true),
    ])
    return ReplicaBatch(building: device)
  }

  static func commit(_ name: String, at deviceNow: Int64, _ gesture: Gesture) -> Step {
    Step(name: name) { store in _ = try store.commit(gesture, in: scope, instance: at(deviceNow), identities: try none()) }
  }

  static func push(_ step: PushStep, at deviceNow: Int64) -> Step {
    Step(name: "\(step)") { store in
      var instance = at(deviceNow)
      _ = try store.apply(step, replica: "rp_1", instance: &instance, timing: .steady(send: deviceNow, recv: deviceNow), identities: try none())
    }
  }

  static func result(_ n: Int64, seq: Int64) throws -> PushResult {
    try PushResult(json: ["n": JSON(n), "s": "ok", "seq": JSON(seq)])
  }

  // Commits, held and not, Undo, the release timer, numbering, and a push answer's sample, results and ack.
  static func sending() throws -> [Step] {
    [
      commit("update", at: 5000, Gesture(changes: [.update("card", "card0001", ["title": "Two"])], gestureId: "u1")),
      commit("create", at: 5001, Gesture(changes: [.create("card", id: .given("card0002"), ["title": "New"])], gestureId: "c2")),
      commit("held delete", at: 5002, Gesture(changes: [.delete("card", "card0001")], hold: true, gestureId: "d1")),
      Step(name: "undo") { store in _ = try store.undo("d1") },
      commit("held delete again", at: 5003, Gesture(changes: [.delete("card", "card0001")], hold: true, gestureId: "d2")),
      Step(name: "release timer") { store in _ = try store.releaseDue(at: 5003 + Constants.holdMs) },
      Step(name: "number") { store in _ = try store.number(at: 14_000) },
      push(.sample(serverTime: 14_100), at: 14_050),
      push(.results(ResultBatch(replica: "rp_1", results: [try result(1, seq: 2)], lastN: 2, epoch: "ep-1", isLast: false)), at: 14_050),
      push(.results(ResultBatch(replica: "rp_1", results: [try result(2, seq: 3)], lastN: 2, epoch: "ep-1", isLast: true)), at: 14_050),
      push(.epoch("ep-1"), at: 14_050),
    ]
  }

  // A boot over confirmed rows fills staging, chunk by chunk, the page that turns the cursor live swaps it in, and the
  // acked entries it covers resolve; the sweep deletes the rows the swap replaced.
  static func pulling() throws -> [Step] {
    let bootCursor = Cursor(epoch: "ep-2", mode: .boot, seq: 2, key: RecordKey("card", "card0004"), asOf: 3).text
    let row = { (id: String, seq: Int64) throws -> JSON in
      try JSON(parsing: """
        {"t":"card","id":"\(id)","life":["alive","\(seq)000:0:r_aaaaaaaaaaaa"],"born":"\(seq)000:0:r_aaaaaaaaaaaa","seq":\(seq),"rc":\(seq),"ru":\(seq)}
        """)
    }
    let rows = [try row("card0002", 1), try row("card0004", 2), try row("card0003", 3)]
    let digest = ScopeDigest(rows: rows)
    let first = try PullPage(json: ["scope": "self/probe", "kind": "rows", "rows": [rows[0], rows[1]], "cursor": .string(bootCursor), "more": true,
                                "seq": 3, "digest": .string(digest.hex)])
    let last = try PullPage(json: ["scope": "self/probe", "kind": "rows", "rows": [rows[2]],
                               "cursor": .string(Cursor(epoch: "ep-2", mode: .live, seq: 3).text), "more": false, "seq": 3,
                               "digest": .string(digest.hex)])
    let pull = { (step: PullStep, replica: String) in
      Step(name: "\(step)") { store in
        var instance = at(20_000)
        _ = try store.apply(step, replica: replica, account: "A", subscribed: .given([scope]), instance: &instance,
                            timing: .steady(send: 20_000, recv: 20_000),
                            identities: try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]]))
      }
    }
    return try sending() + [
      pull(.epoch("ep-2"), "rp_1"),
      pull(.page(first, requested: nil, chunk: PageChunk(rows: 0..<1, isLast: false)), "rp_2"),
      pull(.page(first, requested: nil, chunk: PageChunk(rows: 1..<2, isLast: true)), "rp_2"),
      pull(.page(last, requested: bootCursor, chunk: .whole(last, settles: .max)), "rp_2"),
      Step(name: "sweep") { store in _ = try store.sweep(limit: 1) },
    ]
  }

  // Sign-out with unsent entries, Keep, and sign-in again as A: the dormant replica is rebound.
  static func lifecycle() throws -> [Step] {
    let identities: @Sendable () throws -> QueuedIdentities = { try QueuedIdentities(["ids": ["rp_anon"]]) }
    return [
      commit("create", at: 5001, Gesture(changes: [.create("card", id: .given("card0002"), ["title": "New"])], gestureId: "c2")),
      Step(name: "sign-out count") { store in _ = try store.signOut(choice: nil, counted: nil, identities: try identities()) },
      Step(name: "sign-out keep") { store in _ = try store.signOut(choice: .keep, counted: nil, identities: try identities()) },
      commit("anon create", at: 6000, Gesture(changes: [.create("card", id: .given("card0003"), ["title": "Anon"])], gestureId: "a1")),
      Step(name: "sign-in begin") { store in _ = try store.beginSignIn(account: "A") },
      Step(name: "sign-in complete") { store in
        _ = try store.signIn(account: "A", holdsRecords: ["probe": true], decisions: ["probe": .add], counted: [:], identities: try none())
      },
    ]
  }

  @Test(arguments: ["sending", "pulling", "lifecycle"])
  func aStoreKilledAtAnyStepHoldsExactlyWhatCommitted(_ scenario: String) throws {
    let steps = try scenario == "sending" ? Self.sending() : scenario == "pulling" ? Self.pulling() : Self.lifecycle()
    let states = try Self.states(after: steps)
    #expect(Set(states).count > steps.count / 2, "\(scenario): most steps change the store")
    for point in 0..<(2 * steps.count) {
      let step = point / 2
      let committed = point % 2 == 1
      try Self.inFreshDirectory { path in
        let seeded = try StoreMaker.open(path: path, registry: Self.probe)
        _ = try seeded.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
        let killing = try StoreMaker.open(path: path, registry: Self.probe, crashPoints: .killing(at: point))
        for index in 0...step {
          do {
            try steps[index].run(killing)
          } catch is Killed {
            break
          }
        }
        let reopened = try StoreMaker.open(path: path, registry: Self.probe)
        let held = try reopened.read { try $0.device(rows: true).json }
        #expect(held == states[committed ? step + 1 : step], "\(scenario): killed \(committed ? "after" : "before") \(steps[step].name)")
        for index in (committed ? step + 1 : step)..<steps.count { try steps[index].run(reopened) }
        #expect(try reopened.read { try $0.device(rows: true).json } == states.last, "\(scenario): replayed after \(steps[step].name)")
      }
    }
  }

  // The store's state before the first step and after each one, run without kills.
  static func states(after steps: [Step]) throws -> [JSON] {
    let store = try StoreMaker.inMemory(registry: probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try seed()) }
    var states = [try store.read { try $0.device(rows: true).json }]
    for step in steps {
      try step.run(store)
      states.append(try store.read { try $0.device(rows: true).json })
    }
    return states
  }

  static func inFreshDirectory(_ body: (String) throws -> Void) throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    try body(directory.appendingPathComponent("sync.sqlite").path)
  }

  @Test func aKillBeforeTheCommitRollsTheActionBackAndOneAfterItKeepsIt() throws {
    for (point, kept) in [(CrashPoint.beforeCommit(.commit), false), (.afterCommit(.commit), true)] {
      let store = try StoreMaker.inMemory(registry: Self.probe, crashPoints: CrashPoints { if $0 == point { throw Killed() } })
      _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
      #expect(throws: Killed.self) {
        try store.commit(Gesture(changes: [.update("card", "card0001", ["title": "Two"])]), in: Self.scope, instance: Self.at(5000),
                         identities: try QueuedIdentities([:]))
      }
      #expect(try store.read { try $0.device(rows: true).activeReplica.outbox.count } == (kept ? 1 : 0))
    }
  }

  // A planner that reads or writes a part of the replica its load left out fails its transaction with that part, whether
  // it goes on to plan a write or throws: nothing it planned is written, and the next transaction commits.
  @Test(arguments: ["row", "view", "row write", "spent ids", "entries", "notices", "device row", "device rows", "journal"])
  func aPlannerReadingWhatItsLoadLeftOutFailsItsTransaction(_ read: String) throws {
    struct PlannerFault: Error {}
    let store = try StoreMaker.inMemory(registry: Self.probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    let before = try store.read { try $0.device(rows: true).json }
    let unread = RecordKey("card", "card0002")
    let plan = { (shortRead: Bool, fault: Bool) throws -> Written<Void> in
      try store.write(.settle) { tx in
        var replica = try #require(try tx.replica("rp_1", reads: [Self.scope: RowSelection(keys: [RecordKey("card", "card0001")])],
                                                  entries: EntrySelection(), journal: .unread))
        if shortRead {
          switch read {
          case "row": _ = replica.rows(Self.scope).row(unread)
          case "view": _ = try ScopeView(replica, Self.scope, .stored, registry: Self.probe).record(unread)
          case "row write": replica.apply(.deleteRow(.tree("b_00000001"), unread))
          case "spent ids": _ = replica.spentIDs(.tree("b_00000001"))
          case "entries": _ = replica.outbox
          case "notices": _ = replica.notices
          case "device row": _ = replica.deviceRows.row(DeviceRowKey("probe", "rack"))
          case "device rows": _ = replica.deviceRows.rows(of: "probe")
          default: _ = replica.journal
          }
        }
        replica.apply(.putDeviceRow(product: "probe", key: "planned", "yes"))
        if fault { throw PlannerFault() }
        return Planned((), replica.batch)
      }
    }
    let part: LoadedPart = switch read {
    case "row", "view", "row write": .rows
    case "spent ids": .spentIds
    case "entries": .entries
    case "notices": .notices
    case "device row", "device rows": .deviceRows
    default: .journal
    }
    #expect(throws: StoreError.unloaded(part)) { try plan(true, false) }
    #expect(throws: StoreError.unloaded(part)) { try plan(true, true) }
    #expect(try store.read { try $0.device(rows: true).json } == before)
    #expect(Store.failureKind(StoreError.unloaded(part)) == "unloaded")
    _ = try plan(false, false)
    #expect(try store.read { try $0.device(rows: true).activeReplica.deviceRows.all } == ["probe": ["planned": "yes"]])
  }

  // A read that reads what its load left out fails as a write does, and the next read answers.
  @Test func aReadOfWhatItsLoadLeftOutFails() throws {
    let store = try StoreMaker.inMemory(registry: Self.probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    #expect(throws: StoreError.unloaded(.journal)) {
      try store.read { tx in try #require(try tx.replica("rp_1", entries: EntrySelection(), journal: .unread)).journal.acts.count }
    }
    #expect(try store.read { tx in try #require(try tx.replica("rp_1")).journal.acts.count } == 0)
  }

  // Once a short read is recorded, a working-copy invariant the answer from what was loaded can break steps aside: the
  // planner's next step does nothing or throws, the process lives, and the write fails `unloaded` with nothing written.
  @Test(arguments: ["move", "update", "put entry", "meta", "begin staging", "put staged row", "delete staged row", "staging digest",
                    "swap staging", "update entries"])
  func anInvariantAShortReadBrokeFailsTheWriteAsUnloaded(_ step: String) throws {
    let store = try StoreMaker.inMemory(registry: Self.probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    _ = try store.commit(Gesture(changes: [.update("card", "card0001", ["title": "X"])], gestureId: "g1"), in: Self.scope,
                         instance: Self.at(5000), identities: try Self.none())
    let before = try store.read { try $0.device(rows: true).json }
    let staged = Self.scope
    #expect(throws: StoreError.unloaded(.entries)) {
      try store.write(.settle) { tx in
        let held = step == "put entry" || step == "update entries" ? EntrySelection(localIds: ["g1/0"]) : EntrySelection()
        var replica = try #require(try tx.replica("rp_1", entries: held, journal: .unread))
        let known = replica.outbox.first?.localId ?? "g1/0"
        switch step {
        case "move": try replica.move(known, .release)
        case "update": replica.update(entry: known) { $0.releaseAt = 1 }
        case "put entry":
          var other = try #require(replica.entry(known))
          other.commitOrder += 100
          replica.apply(.putEntry(other))
        case "meta":
          var meta = replica.meta
          meta.replica = "rp_9"
          replica.apply(.meta(meta))
        case "begin staging": replica.apply(.beginStaging(.tree("b_00000001")))
        case "put staged row": replica.apply(.putStagedRow(staged, Row(key: RecordKey("card", "card0002"), seq: 1)))
        case "delete staged row": replica.apply(.deleteStagedRow(staged, RecordKey("card", "card0001")))
        case "staging digest": replica.apply(.stagingDigest(staged, .zero))
        case "swap staging": replica.apply(.swapStaging(staged))
        default: replica.updateEntries { $0.localId = "g2/0" }
        }
        replica.apply(.putDeviceRow(product: "probe", key: "planned", "yes"))
        return Planned((), replica.batch)
      }
    }
    #expect(try store.read { try $0.device(rows: true).json } == before)
  }

  // With no short read recorded, a broken invariant of the working copy is a planner bug, and traps.
  @Test func anInvariantBrokenWithNoShortReadTraps() async {
    await #expect(processExitsWith: .failure) {
      let store = try StoreMaker.inMemory(registry: StoreTests.probe)
      _ = try store.write(.firstLaunch) { _ in Planned((), try StoreTests.seed()) }
      _ = try? store.write(.settle) { tx in
        var replica = try #require(try tx.replica("rp_1", journal: .unread))
        try replica.move("g9/0", .release)
        return Planned((), replica.batch)
      }
    }
  }

  // Work isolated inside a transaction fails alone on a read of what its loads left out, as it would on any error it
  // throws, and the rest of the transaction answers.
  @Test func isolatedWorkFailsAloneOnWhatItsLoadLeftOut() throws {
    let store = try StoreMaker.inMemory(registry: Self.probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    let (isolated, rest) = try store.read { tx in
      let isolated = Result { try tx.isolatingUnloadedReads { try #require(try $0.replica("rp_1", journal: .unread)).journal.acts.count } }
      return (isolated, try #require(try tx.replica("rp_1")).journal.acts.count)
    }
    #expect(throws: StoreError.unloaded(.journal)) { try isolated.get() }
    #expect(rest == 0)
  }

  // A partial load that leaves its transaction has no transaction left to fail: reading what it did not load traps.
  @Test func aPartialLoadThatLeftItsTransactionTrapsOnWhatItDidNotLoad() async throws {
    let store = try StoreMaker.inMemory(registry: Self.probe)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    #expect(try store.read { try #require(try $0.replica("rp_1", journal: .unread)) }.meta.replica == "rp_1")
    await #expect(processExitsWith: .failure) {
      let store = try StoreMaker.inMemory(registry: StoreTests.probe)
      _ = try store.write(.firstLaunch) { _ in Planned((), try StoreTests.seed()) }
      _ = try store.read { try $0.replica("rp_1", journal: .unread)! }.journal
    }
  }

  // A command that no longer fits a request ends as it is numbered, and its product's result hook reads any device row
  // there too. The plan that found its load short leaves nothing: one notice, no number given out, no tick of the clock.
  @Test func aResultHookReadsAnyRowOfItsProductWhereNumberingEndsItsCommand() throws {
    let hooks = DeviceHooks(commandResultWrites: { _, _, _, row in [DeviceWrite(key: "rack", value: ["after": row("rack") ?? .null])] })
    try Self.inFreshDirectory { path in
      let store = try StoreMaker.open(path: path, registry: Self.probe, deviceHooks: hooks)
      _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
      let predict = Gesture(changes: [], command: Command(name: "probe.predictDay", args: [:]), local: [DeviceWrite(key: "rack", value: 1)], gestureId: "predict")
      _ = try store.commit(predict, in: Self.scope, instance: Self.at(5000), identities: try Self.none())
      let committed = try store.read { try $0.device().activeReplica.meta }

      let narrow = try StoreMaker.open(path: path, registry: Self.probe, limits: Limits(pushMaxBytes: 100), deviceHooks: hooks)
      #expect(try narrow.number(at: 5010).value == nil)

      let replica = try narrow.read { try $0.device(rows: true).activeReplica }
      #expect(replica.meta == committed)
      #expect(replica.notices.map { "\($0.id) \($0.code)" } == ["notice:predict/0 too-large"])
      #expect(replica.deviceRows.all == ["probe": ["rack": ["after": 1]]])
    }
  }

  // §7.7 write map step 1: an answer that moves an id is applied over every device row, any of which may name it.
  @Test func anAnswerThatMovesAnIdMovesTheRowsThatNameItThoughItsLoadLeftThemOut() throws {
    let hooks = DeviceHooks(renameKey: { _, key, _, from, to in key == "picture:\(from.description)" ? "picture:\(to.description)" : key })
    let store = try StoreMaker.inMemory(registry: Self.probe, deviceHooks: hooks)
    _ = try store.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
    let start = Gesture(changes: [], command: Command(name: "probe.start", args: ["id": "runmine1", "startedAt": 5000, "join": true]),
                        predict: [.create("run", id: .given("runmine1"), ["startedAt": 5000])],
                        local: [DeviceWrite(key: "picture:runmine1", value: ["lap": 1]), DeviceWrite(key: "rack", value: ["lap": 2])])
    _ = try store.commit(start, in: Self.scope, instance: Self.at(5000), identities: try Self.none())
    _ = try store.number(at: 5010)
    let joined = try PushResult(json: ["n": 1, "s": "ok", "seq": 2, "write": [["t": "run", "id": "runtheir", "from": "runmine1", "born": "4000:0:srv"]]])
    try Self.push(.results(ResultBatch(replica: "rp_1", results: [joined], lastN: 1, epoch: "ep-1", isLast: true)), at: 5020).run(store)
    #expect(try store.read { try $0.device(rows: true).activeReplica.deviceRows.all } == ["probe": ["picture:runtheir": ["lap": 1], "rack": ["lap": 2]]])
  }

  @Test(arguments: [false, true])
  func changedEpochSuccessesAndTheirProductWritesCommitTogetherAcrossSlices(committed: Bool) throws {
    let hooks = DeviceHooks(commandResultWrites: { _, result, _, row in
      let status: JSON = if case .ok = result.verdict { "ok" } else { "refused" }
      return [DeviceWrite(key: "rack", value: .array(((try? row("rack")?.asArray()) ?? []) + [status]))]
    })
    try Self.inFreshDirectory { path in
      let seed = try StoreMaker.open(path: path, registry: Self.probe, deviceHooks: hooks)
      _ = try seed.write(.firstLaunch) { _ in Planned((), try Self.seed()) }
      _ = try seed.commit(Gesture(changes: (1...2).map { .put("day", RecordID("2026-09-0\($0)"), present: true, ["score": JSON($0)]) }, gestureId: "days"),
        in: Self.scope, instance: Self.at(5000), identities: try Self.none())
      _ = try seed.commit(Gesture(changes: [], command: Command(name: "probe.start", args: ["id": "run00001", "startedAt": 5000, "join": true]),
        predict: [.create("run", id: .given("run00001"), ["startedAt": 5000])], gestureId: "start"),
        in: Self.scope, instance: Self.at(5001), identities: try Self.none())
      let request = try #require(try seed.number(at: 5010).value)
      let before = try seed.read { try $0.device(rows: true).json }
      let answer = try PushResponse(json: ["as": "A", "epoch": "ep-2", "serverTime": 5020, "lastN": 3, "results": [
        ["n": 1, "s": "ok", "seq": 1], ["n": 2, "s": "refused", "code": "invalid"],
        ["n": 3, "s": "ok", "seq": 2, "write": [["t": "run", "id": "run00001", "born": "5020:0:srv"]]],
      ]])
      var steps = PushPlanner(registry: Self.probe).steps(for: .ok(answer), to: request)
      let sizes = WriterSlices(.fixed(.init(resultsPerBatch: 1)))
      _ = steps.next(sizes: sizes)
      let resultStep = steps.next(sizes: sizes)
      let first = try #require(resultStep)
      let point: CrashPoint = committed ? .afterCommit(.results) : .beforeCommit(.results)
      let killing = try StoreMaker.open(path: path, registry: Self.probe, crashPoints: CrashPoints { if $0 == point { throw Killed() } }, deviceHooks: hooks)
      let identities = { try QueuedIdentities(["ids": ["rp_2"], "actors": ["r_bbbbbbbbbbbb"]]) }
      var instance = Self.at(5020)
      #expect(throws: Killed.self) {
        try killing.apply(first, replica: "rp_1", instance: &instance, timing: .steady(send: 5010, recv: 5020), identities: identities())
      }
      let reopened = try StoreMaker.open(path: path, registry: Self.probe, deviceHooks: hooks)
      if !committed {
        #expect(try reopened.read { try $0.device(rows: true).json } == before)
        _ = try reopened.apply(first, replica: "rp_1", instance: &instance, timing: .steady(send: 5010, recv: 5020), identities: identities())
      }
      while let step = steps.next(sizes: sizes) {
        _ = try reopened.apply(step, replica: "rp_1", instance: &instance, timing: .steady(send: 5010, recv: 5020), identities: try Self.none())
      }
      let replica = try reopened.read { try $0.device(rows: true).activeReplica }
      #expect(replica.outbox.map { "\($0.localId) \($0.state.rawValue) \($0.resultEpoch ?? "-")" }
        == ["days/0 acked ep-2", "days/1 ready -", "start/0 acked ep-2"])
      #expect((replica.id, replica.meta.serverEpoch, replica.meta.nextN, replica.meta.ackThrough) == ("rp_2", "ep-2", 1, 0))
      #expect(replica.cursors[Self.scope]?.cursor == nil)
      #expect(replica.deviceRows.row(DeviceRowKey("probe", "rack")) == ["ok"])
      #expect(replica.notices.isEmpty)
      #expect(replica.entry("start/0")?.writeTargets == [WriteTarget(key: RecordKey("run", "run00001"), from: "run00001", born: try Stamp("5020:0:srv"))])
      #expect(try reopened.number(at: 5030).value?.intents.map(\.gestureId) == ["days"])
    }
  }
}

extension CrashPoints {
  // Kills at the `point`-th crash point of a commit the store reaches, counting from 0: before a commit at even points,
  // after it at odd ones, one transaction per step.
  static func killing(at point: Int) -> CrashPoints {
    let reached = Mutex(-1)
    return CrashPoints { reachedPoint in
      guard reachedPoint.isCommit else { return }
      let count = reached.withLock { count in
        count += 1
        return count
      }
      if count == point { throw StoreTests.Killed() }
    }
  }
}
