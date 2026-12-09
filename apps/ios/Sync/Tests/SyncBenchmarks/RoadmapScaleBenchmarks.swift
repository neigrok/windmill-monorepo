import Foundation
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncReplica
import SyncStore
import SyncTesting
import Synchronization
import Testing

extension Benchmarks {
  @Suite(.enabled(if: ProcessInfo.processInfo.environment["SYNC_ROADMAP_SCALE_FIXTURES"] != nil,
                 "SYNC_ROADMAP_SCALE_FIXTURES names the generated probe fixtures"))
  struct RoadmapScale {
    static let scenarios = ProcessInfo.processInfo.environment["SYNC_ROADMAP_SCALE_SCENARIO"].map { [$0] } ?? ["large", "many", "pending"]

    @Test func pendingAdoptionPlan() throws {
      let directory = try #require(ProcessInfo.processInfo.environment["SYNC_ROADMAP_SCALE_FIXTURES"])
      let file = URL(fileURLWithPath: directory).appendingPathComponent("pending-entries.json")
      let entries = try JSON(parsing: [UInt8](Data(contentsOf: file))).asArray().map(OutboxEntry.init(json:))
      var device = LoadedDevice(meta: DeviceMeta(), active: "rp_scale", replicas: [
        LoadedReplica(meta: ReplicaMeta(replica: "rp_scale", state: .anon), outbox: entries.map(IndexedEntry.init), wholeScopes: true),
      ])
      let lifecycle = try ReplicaLifecycle(registry: Corpus.probeRegistry())
      let identities = try QueuedIdentities(["ids": []])
      let began = ContinuousClock.now
      let result = try lifecycle.signIn(&device, account: "A", holdsRecords: [:], decisions: [:], counted: [:], identities: identities)
      let elapsed = Bench.ms(ContinuousClock.now - began)
      let expected = entries.map { entry in var adopted = entry; adopted.lineage = "A"; return adopted }
      #expect(result == SignIn(complete: true, due: []))
      #expect(device.activeReplica.outbox == expected)
      #expect(device.batch.writes.compactMap { write -> OutboxEntry? in
        if case .replica(_, .putEntry(let entry)) = write { return entry }
        return nil
      } == expected)
      Bench.report("roadmap scale · pending · adoption plan", [("ms", String(elapsed)), ("entries", String(entries.count)),
        ("coverage", "pure lifecycle plan; database writes excluded"),
        ("sourceHead", ProcessInfo.processInfo.environment["SYNC_BENCH_SOURCE_HEAD"] ?? "unspecified")])
    }

    @Test(arguments: scenarios)
    func deviceCopy(_ scenario: String) async throws {
      let directory = try #require(ProcessInfo.processInfo.environment["SYNC_ROADMAP_SCALE_FIXTURES"])
      let manifest = try JSON(parsing: [UInt8](Data(contentsOf: URL(fileURLWithPath: directory).appendingPathComponent("manifest.json"))))
      let expected = try Int(manifest.member("scenarios").member(scenario).member("deviceRecords").asInteger())
      let pendingCount = try Int(manifest.member("scenarios").member(scenario).member("pendingEntries").asInteger())
      let boards = try Int(manifest.member("scenarios").member(scenario).member("boards").asInteger())
      let sourceHead = ProcessInfo.processInfo.environment["SYNC_BENCH_SOURCE_HEAD"] ?? "unspecified"
      let registry = try Corpus.probeRegistry()
      let source = URL(fileURLWithPath: directory).appendingPathComponent("\(scenario).json")
      let state = try ServerState(json: JSON(parsing: [UInt8](Data(contentsOf: source))))
      let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: state), clock: SystemClock())
      let scope = try ScopeRef(json: manifest.member("tree"))
      try await Bench.inDirectory { directory in
        let path = directory.appending(path: "roadmap.sqlite")
        let keys = Phone.Keys()
        let writers = ScaleWriterSamples()
        var phone = try Phone.onDisk(path, registry: registry, transport: network, keys: keys, writerObserver: { writers.record($0) })
        if scenario == "pending" {
          writers.phase = "initialStart"
          await phone.engine.start()
          let file = URL(fileURLWithPath: try #require(ProcessInfo.processInfo.environment["SYNC_ROADMAP_SCALE_FIXTURES"]))
            .appendingPathComponent("pending-entries.json")
          let entries = try JSON(parsing: [UInt8](Data(contentsOf: file))).asArray().map(OutboxEntry.init(json:))
          _ = try phone.store.write(.commit) { tx in
            let id = try tx.activeReplica()
            return Planned((), ReplicaBatch(writes: entries.map { .replica(id, .putEntry($0)) }))
          }
        } else {
          writers.phase = "initialSignIn"
          try await phone.signIn("A", token: network.server.token(for: "A"))
          writers.phase = "firstPull"
          let started = ContinuousClock.now
          let rounds = await phone.pull()
          Bench.report("roadmap scale · \(scenario) · first pull", [
            ("ms", String(Bench.ms(ContinuousClock.now - started))), ("rounds", String(rounds.count)),
            ("transport", "in-process model server"), ("storage", "SQLite WAL FULL"),
            ("coverage", "all owned product, tree and overlay scopes"), ("sourceHead", sourceHead),
          ])
          #expect(try phone.firstPullComplete(scope))
          if scenario == "many" {
            #expect(try phone.engine.read(.product("probe")) { try $0.drawn("board").count } == boards)
            for index in 1...boards {
              let tree = ScopeRef.tree(String(format: "b_%08x", index))
              #expect(try phone.firstPullComplete(tree))
              #expect(try phone.engine.read(tree) { try $0.drawn("tag").count } == 1)
            }
          }
        }

        writers.phase = "open"
        let opened = ContinuousClock.now
        phone = try Phone.onDisk(path, registry: registry, transport: network, keys: keys, writerObserver: { writers.record($0) })
        let openMs = Bench.ms(ContinuousClock.now - opened)
        writers.phase = "read"
        let read = ContinuousClock.now
        let count = try phone.engine.read(scope) { reader in
          try reader.drawn("tag").count + reader.drawn("link").count
        }
        let readMs = Bench.ms(ContinuousClock.now - read)
        #expect(count == expected)
        Bench.report("roadmap scale · \(scenario) · open", [("ms", String(openMs)), ("records", String(count)),
          ("storage", "SQLite WAL FULL"), ("cache", "same-process reopen; OS pages may be warm"), ("sourceHead", sourceHead)])
        Bench.report("roadmap scale · \(scenario) · read", [("ms", String(readMs)), ("records", String(count)), ("sourceHead", sourceHead)])

        writers.phase = "gesture"
        let edited = ContinuousClock.now
        _ = try phone.commit(Gesture(changes: [.update("tag", "step0", ["label": "Edited"])]), in: scope)
        Bench.report("roadmap scale · \(scenario) · gesture", [("ms", String(Bench.ms(ContinuousClock.now - edited))), ("sourceHead", sourceHead)])
        #expect(try phone.engine.read(scope) { try $0.drawn("tag", "step0")?.values["label"] } == "Edited")

        writers.phase = "signIn"
        let signed = ContinuousClock.now
        try await phone.signIn("A", token: network.server.token(for: "A"))
        Bench.report("roadmap scale · \(scenario) · sign in", [("ms", String(Bench.ms(ContinuousClock.now - signed))), ("sourceHead", sourceHead)])
        if scenario == "pending" {
          let before = try phone.store.read { try $0.replica($0.activeReplica())?.outbox.count }
          writers.phase = "firstPull"
          let started = ContinuousClock.now
          let rounds = await phone.pull(only: [.product("probe")])
          Bench.report("roadmap scale · \(scenario) · first pull", [
            ("ms", String(Bench.ms(ContinuousClock.now - started))), ("rounds", String(rounds.count)),
            ("transport", "in-process model server"), ("storage", "SQLite WAL FULL"),
            ("coverage", "empty account product after adoption; queued new tree remains local"), ("sourceHead", sourceHead),
          ])
          #expect(try phone.firstPullComplete(.product("probe")))
          #expect(try phone.store.read { try $0.replica($0.activeReplica())?.outbox.count } == before)
          #expect(try !phone.firstPullComplete(scope))
        }
        #expect(try phone.engine.read(scope) { try $0.drawn("tag").count + $0.drawn("link").count } == expected)
        let pending = try phone.store.read { try $0.replica($0.activeReplica())?.outbox.count }
        #expect(pending == pendingCount + 1)
        writers.report(scenario: scenario, sourceHead: sourceHead)
      }
    }
  }
}

extension Benchmarks {
  // §7.4 a signed-in flush as an account's roadmaps grow: the account holds 1, 10 or 50 boards, each governing a tree and
  // its overlay that the phone follows, synced, on disk. Each round changes a tag in one tree and marks it done in that
  // tree's overlay, then leaves the app and flushes, as the app does once it leaves the front: the sender's rounds until
  // nothing is left to send, each transaction of the flush timed apart. Each measure beside 10 and 50 boards is held to
  // the same measure beside one.
  @Suite struct AccountRoadmaps {
    static let warmUp = 5
    static let rounds = 20
    static let growth = 2.0
    static let slackMs = 0.5

    @Test func aFlushBesideTheAccountsRoadmaps() async throws {
      let registry = try Corpus.probeRegistry()
      var besideOne: [String: Samples] = [:]
      for boards in [1, 10, 50] {
        try await Bench.inDirectory { directory in
          let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                                   clock: SystemClock())
          let times = TransactionTimes()
          let phone = try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network,
                                       crashPoints: times.crashPoints)
          try await phone.signIn("writer", token: network.server.token(for: "writer"))
          let trees: [String] = (1...boards).map { String(format: "b_%08x", $0) }
          try phone.commit(Gesture(changes: trees.map { .create("board", id: .given(RecordID($0))) }, atomic: true), in: .product("probe"))
          for tree in trees { try phone.commit(Gesture(changes: [.create("tag", id: .given("step"), ["label": "Step"])]), in: .tree(tree)) }
          await phone.sync()
          await phone.sync()
          for tree in trees {
            guard try phone.firstPullComplete(.tree(tree)), try phone.firstPullComplete(.overlay(tree)),
                  try phone.engine.read(.tree(tree), { try $0.confirmed("tag", "step") != nil }) else {
              throw BenchError("the phone does not follow \(tree) and its overlay with its step confirmed")
            }
          }

          let beside = "beside \(boards) roadmaps"
          var flush = Samples("flush · a change and a mark, sent · \(beside)")
          var transactions: [TxName: Samples] = [:]
          for round in 0..<(Self.warmUp + Self.rounds) {
            let tree = trees[round % trees.count]
            try phone.commit(Gesture(changes: [.update("tag", "step", ["label": .string("Round \(round)")])]), in: .tree(tree))
            try phone.commit(Gesture(changes: [.write("mark", "step", ["done": .bool(round % 2 == 0)])]), in: .overlay(tree))
            times.reset()
            try await flush.time {
              try phone.engine.leave()
              await phone.engine.flushOnLeave()
            }
            guard try phone.store.read({ tx in try tx.outboxTally(of: tx.activeReplica()) }).ready == 0 else {
              throw BenchError("the flush left an entry unsent")
            }
            if round >= Self.warmUp {
              for tx in TxName.allCases where tx != .commit {
                transactions[tx, default: Samples("flush · transaction \(tx.rawValue) · \(beside)")].add(contentsOf: times.durations(of: tx, as: ""))
              }
            }
            phone.engine.foreground()
            await phone.pull()
          }
          let measures = [("flush", flush.afterWarmUp(Self.warmUp))]
            + transactions.sorted { $0.key.rawValue < $1.key.rawValue }.filter { !$0.value.ms.isEmpty }.map { ($0.key.rawValue, $0.value) }
          for (name, measure) in measures {
            guard let still = besideOne[name] else {
              besideOne[name] = measure
              measure.report()
              continue
            }
            #expect(!measure.report(growthBudget: Self.growth, slackMs: Self.slackMs, from: still), "\(measure.measure) grows with the account's roadmaps")
          }
        }
      }
    }
  }
}

final class ScaleWriterSamples: Sendable {
  struct State {
    var phase = "initialOpen"
    var samples: [String: [WriterTiming]] = [:]
  }
  let state = Mutex(State())

  var phase: String {
    get { state.withLock { $0.phase } }
    set { state.withLock { $0.phase = newValue } }
  }

  func record(_ timing: WriterTiming) {
    state.withLock { state in
      let key = [state.phase, timing.operation.rawValue, timing.outcome.rawValue].joined(separator: "/")
      state.samples[key, default: []].append(timing)
    }
  }

  func report(scenario: String, sourceHead: String) {
    let groups = state.withLock { $0.samples }
    #expect(groups["gesture/commit/success"]?.count == 1)
    #expect(groups["firstPull/engine/success"]?.isEmpty == false)
    for key in groups.keys.sorted() {
      let labels = key.split(separator: "/").map(String.init)
      let samples = groups[key]!
      var held = Samples("held"), queue = Samples("queue")
      for sample in samples { held.add(sample.held); queue.add(sample.queue) }
      var fields = [("phase", labels[0]), ("operation", labels[1]), ("outcome", labels[2]), ("count", String(samples.count)),
        ("sourceHead", sourceHead), ("coverage", "engine writer lock; excludes fixture loading; queue and hold timed separately")]
      for (name, values) in [("held", held), ("queue", queue)] {
        fields += [(name + "MaxMs", String(values.ms.max()!)), (name + "P50Ms", String(values.percentile(50))),
                   (name + "P95Ms", String(values.percentile(95))), (name + "P99Ms", String(values.percentile(99))),
                   (name + "SamplesMs", "[" + values.ms.map { String($0) }.joined(separator: ",") + "]")]
      }
      Bench.report("roadmap scale · \(scenario) · writer", fields)
    }
  }
}
