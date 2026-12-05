import Foundation
import GRDB
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncReplica
import SyncStore
import SyncTesting
import Synchronization
import Testing

// §7.1: a write costs what it names. A phone that is signed out sends nothing, so every entry it commits stays in the
// outbox, and a plant of many records stays there as entries of 500 records each. Here a probe tree whose tags the
// registry caps at 10,000, as a roadmap caps its steps, stands beside 0, 1, 10 and 20 unsent entries of 250 tags and 250
// links each, on disk and in memory, and each write is timed: a commit of a change to one confirmed tag, which carries
// its life as a domain's change of a step does, a held delete of one, a change to a tag the first unsent entry planted,
// and composed acts of 10 and 100 changes or deletes, each part read, staged and committed as the domain kit runs one,
// opted into Undo. Each measure beside 10 and 20 entries is held to the same measure beside one, taken in the same run:
// a fastest sample past `growth` times that one's, and `slackMs` more, fails the benchmark, since a write that names one
// record does not grow with entries that never touch it.
//
// Beside them, the ACK of a large push with an act journaled behind it (§7.4): N opted births, as one entry of 1,000 or
// 5,000 records or as 1,000 or 5,000 entries of one, then one Delete of all N opted into Undo, which journals N
// preimages, and the push that acknowledges them all. Each of the ACK's transactions holds the store's writer; the
// longest of the births' transactions, the Delete still unsent beside them, is held to WRITER_SLICE_MS (§2.5) for the
// entries of one, since each result batch reads what its receipts name, never the outbox or the act whole, and restamps
// the Delete at those records in place. One entry's own ACK, a plant's or the Delete's, is one transaction, which grows
// with that entry, and is reported. And the births' ACKs beside an unsent Delete at the push bound, about 2 MB.
// And the open of a store of the schema before, v6, holding 10,000 such entries and the Delete's act of 5,000
// preimages: its migration and the reindex that takes the act in.
extension Benchmarks {
  @Suite struct UnsentOutbox {
    static let tree = ScopeRef.tree("b_00000001")
    static let board = RecordID("b_00000001")
    static let standing = 500
    static let warmUp = 5
    static let rounds = 20
    static let growth = 2.0
    static let slackMs = 0.25

    // The probe's registry with its tags capped as a roadmap's steps are, and its links as a roadmap's links.
    static func registry() throws -> Registry {
      var probe = try Corpus.registryFile("probe").asObject()
      let caps: [String: Int] = ["tag": 10_000, "link": 20_000]
      probe["types"] = .array(try probe.member("types").asArray().map { (type: JSON) throws -> JSON in
        var object = try type.asObject()
        if let cap = caps[try object.member("type").asString()] { object["cap"] = JSON(cap) }
        return .object(object)
      })
      return try Registry(json: .object(probe))
    }

    static func address(_ tag: RecordID) -> RecordAddress {
      RecordAddress(scope: tree, key: RecordKey("tag", tag))
    }

    // One unsent entry of 500 records: 250 tags, each led to by one link, the first from a confirmed tag.
    static func plant(_ index: Int) -> Gesture {
      let tags: [RecordID] = (0..<250).map { RecordID(String(format: "p%02d-%03d", index, $0)) }
      let links: [Change] = tags.indices.map { (at: Int) -> Change in
        let from = at == 0 ? RecordID("s00000") : tags[(at - 1) / 2]
        return .put("link", RecordID(tuple: [from.description, tags[at].description]), present: true)
      }
      return Gesture(changes: tags.map { .create("tag", id: .given($0), ["label": .string("Planted \($0)")]) } + links, atomic: true)
    }

    // A change of a tag as a domain's change of a step writes it, and its Undo.
    static func change(_ tag: RecordID, to label: String) -> (gesture: Gesture, recipe: ActUndoRecipe) {
      (Gesture(changes: [.revive("tag", tag, ["label": .string(label)])]),
       .fields(restoreCommand: "probe.restoreTree", targets: [RestoreTarget(target: Target(address(tag), .field("label")))]))
    }

    // A held delete of a tag, and its Undo.
    static func delete(_ tag: RecordID) -> (gesture: Gesture, recipe: ActUndoRecipe) {
      (Gesture(changes: [.delete("tag", tag)], hold: true),
       .fields(restoreCommand: "probe.restoreTree", targets: [RestoreTarget(target: Target(address(tag), .life))]))
    }

    // One composed act as the domain kit runs one: each part reads its tag, then stages its segment, which reads the tag
    // again; the act then commits every segment, each read once more, with one Undo carrying every part's recipe. Its
    // gesture id.
    static func act(_ parts: [(tag: RecordID, gesture: Gesture, recipe: ActUndoRecipe)], on phone: Phone, hold: Bool) throws -> String {
      let committed = try phone.engine.commitAct({ (context: any ActContext) throws -> (ActRequest?, Void) in
        for (index, part) in parts.enumerated() {
          if index > 0 { try context.beginPart() }
          _ = try context.inScope(tree) { try $0.drawn("tag", part.tag) }
          try context.finishLoad()
          let refused = try context.stage(tree) { (reader: any CommitContext) throws -> Gesture in
            _ = try reader.drawn("tag", part.tag)
            return part.gesture
          }
          if let refused { throw BenchError("a part was refused \(refused.code)") }
        }
        let undo = ActUndo(segments: parts.indices.map { ActUndo.Segment(index: $0, recipes: [parts[$0].recipe]) })
        return (ActRequest(scopes: Array(repeating: tree, count: parts.count), hold: hold, undo: undo), ())
      }, segment: { (_: Void, index: Int, reader: any CommitContext) throws -> Gesture in
        _ = try reader.drawn("tag", parts[index].tag)
        return parts[index].gesture
      })
      guard case .committed(let receipt)? = committed.outcome else { throw BenchError("an act of \(parts.count) parts did not commit") }
      return receipt.gestureId
    }

    @Test(arguments: ["disk", "memory"])
    func aWriteBesideTheUnsentOutbox(_ storage: String) async throws {
      let registry = try Self.registry()
      try await Bench.inDirectory { directory in
        let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                                 clock: SystemClock())
        let phone = storage == "disk"
          ? try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network)
          : try Phone(store: Store.inMemory(registry: registry), transport: network)
        try await phone.signIn("writer", token: network.server.token(for: "writer"))

        // The board, and the tags the writes name, confirmed before anything is planted.
        let standing: [RecordID] = (0..<Self.standing).map { RecordID(String(format: "s%05d", $0)) }
        try phone.commit(Gesture(changes: [.create("board", id: .given(Self.board))]), in: .product("probe"))
        try phone.commit(Gesture(changes: standing.map { .create("tag", id: .given($0), ["label": .string("Standing \($0)")]) }, atomic: true),
                         in: Self.tree)
        await phone.sync()
        let confirmed = try phone.engine.read(Self.tree) { try $0.confirmed("tag", standing[0]) != nil && $0.drawn("tag").count == Self.standing }
        guard confirmed else { throw BenchError("the standing tags are not confirmed") }

        // Measures beside one unsent entry, which those beside more are held to.
        var besideOne: [String: Samples] = [:]
        func report(_ taken: Samples, as name: String, unsent: Int) {
          switch unsent {
          case 1:
            besideOne[name] = taken
            taken.report()
          case 10, 20:
            guard let still = besideOne[name] else { return taken.report() }
            #expect(!taken.report(growthBudget: Self.growth, slackMs: Self.slackMs, from: still), "\(taken.measure) grows with the unsent outbox")
          default: taken.report()
          }
        }

        var planted = 0
        var round = 0
        for unsent in [0, 1, 10, 20] {
          while planted < unsent {
            try phone.commit(Self.plant(planted), in: Self.tree)
            planted += 1
          }
          let outbox = try phone.store.read { tx in try tx.replica(tx.activeReplica())?.outbox ?? [] }
          guard outbox.filter({ $0.intent.deltas.count == 500 }).count == unsent else { throw BenchError("the outbox does not hold \(unsent) planted entries") }
          let beside = "\(storage), beside \(unsent) unsent of 500"
          // Each round of each measure names tags no earlier round of this outbox named.
          var next = 0
          func tags(_ count: Int) -> [RecordID] {
            defer { next += count }
            return Array(standing[next..<(next + count)])
          }

          var changed = Samples("commit · a change to one record · \(beside)")
          var deleted = Samples("commit · a held delete of one record · \(beside)")
          var plantedChange = Samples("commit · a change to one record an unsent entry planted · \(beside)")
          for index in 0..<(Self.warmUp + Self.rounds) {
            round += 1
            let tag = tags(1)[0]
            try changed.time {
              _ = try phone.engine.commit(Self.tree) { (context: any CommitContext) throws -> (Gesture?, Void) in
                _ = try context.drawn("tag", tag)
                return (Self.change(tag, to: "Changed \(round)").gesture, ())
              }
            }
            let held = try deleted.time {
              try phone.engine.commit(Self.tree) { (context: any CommitContext) throws -> (Gesture?, Void) in
                _ = try context.drawn("tag", tag)
                return (Self.delete(tag).gesture, ())
              }
            }
            guard case .committed(let receipt)? = held.outcome, try phone.engine.cancelHeld(receipt.gestureId) else {
              throw BenchError("a held delete did not commit and undo")
            }
            guard unsent > 0 else { continue }
            let plantedTag = RecordID(String(format: "p00-%03d", index))
            try plantedChange.time {
              _ = try phone.engine.commit(Self.tree) { (context: any CommitContext) throws -> (Gesture?, Void) in
                _ = try context.drawn("tag", plantedTag)
                return (Self.change(plantedTag, to: "Changed \(round)").gesture, ())
              }
            }
          }
          report(changed.afterWarmUp(Self.warmUp), as: "change", unsent: unsent)
          report(deleted.afterWarmUp(Self.warmUp), as: "delete", unsent: unsent)
          if unsent > 0 { report(plantedChange.afterWarmUp(Self.warmUp), as: "planted change", unsent: unsent) }

          // A composed act's time a part, a round of the act a sample.
          for (parts, rounds) in [(10, 5), (100, 3)] {
            var changes = Samples("act · \(parts) changes, a part · \(beside)")
            var deletes = Samples("act · \(parts) held deletes, a part · \(beside)")
            for _ in 0..<(1 + rounds) {
              round += 1
              let named = tags(parts)
              let began = ContinuousClock.now
              let changing = try Self.act(named.map { tag in let made = Self.change(tag, to: "Act \(round)"); return (tag, made.gesture, made.recipe) },
                                          on: phone, hold: false)
              changes.add((ContinuousClock.now - began) / parts)
              #expect(try phone.engine.releaseReversibleAct(changing))
              let deleting = ContinuousClock.now
              let removal = try Self.act(named.map { tag in let made = Self.delete(tag); return (tag, made.gesture, made.recipe) }, on: phone, hold: true)
              deletes.add((ContinuousClock.now - deleting) / parts)
              #expect(try phone.engine.cancelHeld(removal))
              #expect(try phone.engine.releaseReversibleAct(removal))
            }
            report(changes.afterWarmUp(1), as: "act of \(parts) changes", unsent: unsent)
            report(deletes.afterWarmUp(1), as: "act of \(parts) deletes", unsent: unsent)
          }
        }
      }
    }

    // Beside 0, 1,000 and 10,000 separate unsent entries, each a change of one of 1,000 confirmed tags no measure names, on
    // disk: a commit of a change to one confirmed tag, a held delete of one, a create of a tag, and leaving the app with a
    // held delete, which releases it (§7.3). Each measure beside 1,000 and 10,000 is held to the same measure beside none,
    // but the create, which is held to a commit's budget (`CommitLatency.uncontendedBudgetMs`) at every size: step 8
    // counts the capped type by a bound from the store's indexes, far under the cap here, so it reads no other tag and
    // decodes no entry, but the bound steps once over each index row of a tag an entry touches, and so grows with them.
    @Test func aWriteBesideManySeparateEntries() async throws {
      let registry = try Self.registry()
      try await Bench.inDirectory { directory in
        let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                                 clock: SystemClock())
        let phone = try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network)
        try await phone.signIn("writer", token: network.server.token(for: "writer"))

        // The tags the measures name, and the tags the planted entries change, confirmed before anything is planted.
        let standing: [RecordID] = (0..<Self.standing).map { RecordID(String(format: "s%05d", $0)) }
        let changed: [RecordID] = (0..<1_000).map { RecordID(String(format: "r%05d", $0)) }
        try phone.commit(Gesture(changes: [.create("board", id: .given(Self.board))]), in: .product("probe"))
        try phone.commit(Gesture(changes: (standing + changed).map { .create("tag", id: .given($0), ["label": .string("Standing \($0)")]) },
                                 atomic: true), in: Self.tree)
        await phone.sync()
        let confirmed = try phone.engine.read(Self.tree) { try $0.drawn("tag").count == standing.count + changed.count }
        guard confirmed else { throw BenchError("the standing tags are not confirmed") }

        var besideNone: [String: Samples] = [:]
        var planted = 0
        var next = 0
        var round = 0
        for unsent in [0, 1_000, 10_000] {
          while planted < unsent {
            try phone.commit(Self.change(changed[planted % changed.count], to: "Planted \(planted)").gesture, in: Self.tree)
            planted += 1
          }
          let queued = try phone.store.read { tx in try tx.outboxTally(of: tx.activeReplica()) }
          guard queued.ready >= unsent else { throw BenchError("the outbox does not hold \(unsent) unsent entries") }
          let beside = "disk, beside \(unsent) separate unsent"
          var change = Samples("commit · a change to one record · \(beside)")
          var delete = Samples("commit · a held delete of one record · \(beside)")
          var create = Samples("commit · a create of a capped record · \(beside)")
          var leave = Samples("leave · release a held delete · \(beside)")
          for _ in 0..<(Self.warmUp + Self.rounds) {
            round += 1
            let (first, second) = (standing[next], standing[next + 1])
            next += 2
            try change.time {
              _ = try phone.engine.commit(Self.tree) { (context: any CommitContext) throws -> (Gesture?, Void) in
                _ = try context.drawn("tag", first)
                return (Self.change(first, to: "Changed \(round)").gesture, ())
              }
            }
            let held = try delete.time {
              try phone.engine.commit(Self.tree) { (context: any CommitContext) throws -> (Gesture?, Void) in
                _ = try context.drawn("tag", first)
                return (Self.delete(first).gesture, ())
              }
            }
            guard case .committed(let receipt)? = held.outcome, try phone.engine.cancelHeld(receipt.gestureId) else {
              throw BenchError("a held delete did not commit and undo")
            }
            try create.time {
              try phone.commit(Gesture(changes: [.create("tag", id: .given(RecordID(String(format: "c%05d", round))), ["label": "Created"])]),
                               in: Self.tree)
            }
            try phone.commit(Self.delete(second).gesture, in: Self.tree)
            try leave.time { try phone.engine.leave() }
            phone.engine.foreground()
          }
          let created = create.afterWarmUp(Self.warmUp)
          created.report(p95Budget: CommitLatency.uncontendedBudgetMs)
          #expect(created.percentile(95) <= CommitLatency.uncontendedBudgetMs, "\(created.measure) passes a commit's budget")
          for (name, taken) in [("change", change), ("delete", delete), ("leave", leave)] {
            let measure = taken.afterWarmUp(Self.warmUp)
            guard let still = besideNone[name] else {
              besideNone[name] = measure
              measure.report()
              continue
            }
            #expect(!measure.report(growthBudget: Self.growth, slackMs: Self.slackMs, from: still), "\(measure.measure) grows with the unsent outbox")
          }
        }
      }
    }

    // `shape`-`count` on `phone`: `plant` births `count` days in one entry, `births` in `count` entries of one, each opted
    // into Undo and released at once as a planting room lets its act go; then one Delete of them all opted into Undo,
    // which journals `count` preimages. The days, in order.
    static func journaledBirthsAndDelete(_ shape: String, _ count: Int, on phone: Phone) throws -> [RecordID] {
      let scope = ScopeRef.product("probe")
      let days: [RecordID] = (0..<count).map { RecordID(String(format: "%04d-%02d-%02d", 3000 + $0 / 100, 1 + $0 / 10 % 10, 1 + $0 % 10)) }
      let address = { (day: RecordID) in RecordAddress(scope: scope, key: RecordKey("day", day)) }
      func birth(_ born: [RecordID]) throws {
        let recipes: [ActUndoRecipe] = born.map { .createdRecord(restoreCommand: "probe.restore", record: address($0)) }
        let act = try phone.engine.commitAct({ _ in (ActRequest(scopes: [scope], undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: recipes)])), ()) },
                                             segment: { _, _, _ in Gesture(changes: born.map { .put("day", $0, present: true, ["score": 1]) }) })
        guard case .committed(let receipt)? = act.outcome, try phone.engine.releaseReversibleAct(receipt.gestureId) else {
          throw BenchError("a birth did not commit and release")
        }
      }
      if shape == "plant" { try birth(days) } else { for day in days { try birth([day]) } }
      let targets = days.map { RestoreTarget(target: Target(address($0), .life)) }
      let removal = try phone.engine.commitAct({ _ in
        (ActRequest(scopes: [scope], undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: targets)])])), ())
      }, segment: { _, _, _ in Gesture(changes: days.map { .delete("day", $0) }) })
      guard case .committed? = removal.outcome else { throw BenchError("the Delete did not commit") }
      let queued = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }
      guard queued?.outbox.count == (shape == "plant" ? 2 : count + 1),
            queued?.journal.acts.flatMap(\.sourceEntries).flatMap(\.preimages).count == count else {
        throw BenchError("the outbox does not hold the births and the Delete with its \(count) preimages journaled")
      }
      return days
    }

    // `shape`-`count`: `plant` births `count` records in one entry, `births` in `count` entries of one. Each of many
    // entries' ACK holds the writer within WRITER_SLICE_MS; one entry's own ACK may pass it, growing with its deltas alone
    // (engine.md §2.5 The writer), so a plant is reported beside no budget.
    @Test(arguments: ["plant-1000", "plant-5000", "births-1000", "births-5000"])
    func theAckOfALargePushWithAnActJournaled(_ name: String) async throws {
      let parts = name.split(separator: "-")
      let (shape, count) = (String(parts[0]), Int(parts[1])!)
      let registry = try Corpus.probeRegistry()
      try await Bench.inDirectory { directory in
        let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                                 clock: SystemClock())
        let writers = WriterHolds()
        let phone = try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network,
                                     writerObserver: { writers.record($0) })
        try await phone.signIn("writer", token: network.server.token(for: "writer"))
        _ = try Self.journaledBirthsAndDelete(shape, count, on: phone)

        // The births' ACKs first, the sender stepped until the Delete alone is unsent; then the Delete's own.
        _ = writers.take()
        let began = ContinuousClock.now
        sending: while true {
          let unsent = try phone.store.read { tx in try tx.outboxTally(of: tx.activeReplica()) }
          guard unsent.ready + unsent.sent > 1 else { break }
          switch await phone.engine.sender.step() {
          case .again: continue
          case .wait(let ms): try await Task.sleep(for: .milliseconds(ms))
          case .idle, .paused, .stopped, .backoff: break sending
          }
        }
        let births = writers.take()
        await phone.push()
        let took = ContinuousClock.now - began
        let deleteHolds = writers.take()
        let landed = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }
        let preimages = landed?.journal.acts.flatMap(\.sourceEntries).flatMap(\.preimages) ?? []
        guard landed?.outbox.allSatisfy({ $0.state == .acked }) == true, preimages.count == count else {
          throw BenchError("the push did not acknowledge every entry with the Delete still journaled")
        }
        let (longest, slice) = (births.max() ?? .zero, Double(Constants.writerSliceMs))
        let held = shape == "births"
        Bench.report("ack · \(held ? "\(count) entries of one birth" : "one entry of \(count) births"), then the Delete of \(count) journaled",
                     [("ackMs", Bench.format(Bench.ms(took))), ("birthTransactions", "\(births.count)"),
                      ("birthsLongestHoldMs", Bench.format(Bench.ms(longest))),
                      ("birthsOverSlice", "\(births.filter { Bench.ms($0) > slice }.count)"),
                      ("deleteLongestHoldMs", Bench.format(Bench.ms(deleteHolds.max() ?? .zero))),
                      ("preimagesStepped", "\(preimages.filter { $0.rowSeq != nil }.count)/\(preimages.count)")],
                     budget: held ? "births' longest hold ≤ \(Bench.format(slice))" : nil, over: held ? Bench.ms(longest) > slice : nil)
      }
    }

    // The pull after the push of `count` entries of one opted birth and the Delete of them all, journaled (§7.5 step 2):
    // its page stores the cursor that covers every entry, and the settling slices resolve them in commit order. How long
    // the pull took, each of its transactions' holds of the writer by the transaction, and the machine's load average.
    static func pullAfterALargePush(_ count: Int) async throws -> (took: Duration, holds: [TxName?: [Duration]], load: String) {
      let registry = try Corpus.probeRegistry()
      return try await Bench.inDirectory { directory in
        let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                                 clock: SystemClock())
        let writers = WriterHolds()
        let phone = try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network,
                                     crashPoints: writers.crashPoints, writerObserver: { writers.record($0) })
        try await phone.signIn("writer", token: network.server.token(for: "writer"))
        _ = try Self.journaledBirthsAndDelete("births", count, on: phone)
        await phone.push()
        let acked = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }?.outbox ?? []
        guard acked.count == count + 1, acked.allSatisfy({ $0.state == .acked }) else { throw BenchError("the push did not acknowledge every entry") }

        _ = writers.take()
        let began = ContinuousClock.now
        await phone.pull()
        let took = ContinuousClock.now - began
        let left = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }?.outbox.count
        guard left == 0 else { throw BenchError("the pull did not settle every entry") }
        var load = [0.0, 0.0, 0.0]
        _ = getloadavg(&load, 3)
        return (took, writers.takeByTransaction(), load.map { String(format: "%.2f", $0) }.joined(separator: "/"))
      }
    }

    // A settling slice reads the entries it settles and one more, never the journal or the outbox whole, so each slice of
    // the births holds the writer within WRITER_SLICE_MS. The last slice resolves the Delete, whose own read grows with its
    // deltas as its own ACK does (engine.md §2.5 The writer), and is reported beside the page's chunks.
    @Test(arguments: [1_000, 5_000])
    func theSettleOfThePullAfterALargePush(_ count: Int) async throws {
      let pulled = try await Self.pullAfterALargePush(count)
      let slices = pulled.holds[.settle] ?? []
      let chunks = (pulled.holds[.pullPage] ?? []).map(Bench.ms)
      guard let deleteSlice = slices.last else { throw BenchError("the pull settled in no slice") }
      var births = Samples("birthsSlice")
      for held in slices.dropLast() { births.add(held) }
      let (longest, slice) = (births.ms.max() ?? 0, Double(Constants.writerSliceMs))
      Bench.report("settle · the pull after \(count) entries of one birth and the Delete of \(count) journaled", [
        ("pullMs", Bench.format(Bench.ms(pulled.took))), ("slices", "\(slices.count)"), ("birthsSliceP50", Bench.format(births.percentile(50))),
        ("birthsSliceP95", Bench.format(births.percentile(95))), ("birthsLongestSliceMs", Bench.format(longest)),
        ("birthsOverSlice", "\(births.ms.filter { $0 > slice }.count)"), ("deleteSliceMs", Bench.format(Bench.ms(deleteSlice))),
        ("chunks", "\(chunks.count)"), ("longestChunkMs", Bench.format(chunks.max() ?? 0)), ("load", pulled.load),
      ], budget: "births' longest slice ≤ \(Bench.format(slice))", over: longest > slice)
    }

    // A page chunk reads the journal only when its page ends a scope, which rewrites what the journal holds there; a page
    // of births and their deaths ends none, so each chunk holds the writer within WRITER_SLICE_MS beside the Delete's
    // `count` preimages journaled.
    @Test(arguments: [1_000, 5_000])
    func theChunksOfThePullAfterALargePush(_ count: Int) async throws {
      let pulled = try await Self.pullAfterALargePush(count)
      var chunks = Samples("chunk")
      for held in pulled.holds[.pullPage] ?? [] { chunks.add(held) }
      guard let longest = chunks.ms.max() else { throw BenchError("the pull applied no page chunk") }
      let slice = Double(Constants.writerSliceMs)
      Bench.report("chunks · the pull after \(count) entries of one birth and the Delete of \(count) journaled", [
        ("pullMs", Bench.format(Bench.ms(pulled.took))), ("chunks", "\(chunks.ms.count)"), ("chunkP50", Bench.format(chunks.percentile(50))),
        ("chunkP95", Bench.format(chunks.percentile(95))), ("longestChunkMs", Bench.format(longest)),
        ("chunksOverSlice", "\(chunks.ms.filter { $0 > slice }.count)"), ("load", pulled.load),
      ], budget: "longest chunk ≤ \(Bench.format(slice))", over: longest > slice)
    }
  }
}

extension Benchmarks.UnsentOutbox {
  // A later entry at the push bound: about 26,000 days planted in entries of 500 and acknowledged, then 200 opted births,
  // then one atomic Delete of every day, its intent just under PUSH_MAX_BYTES, still unsent. Each birth's receipt names
  // a day the Delete removes, so each result restamps the largest entry the outbox can hold; each of the births'
  // transactions is held to WRITER_SLICE_MS (§2.5), and the machine's load average is printed beside it.
  @Test func theAckOfABirthBesideALaterEntryAtThePushBound() async throws {
    let (planted, births) = (25_800, 200)
    let registry = try Corpus.probeRegistry()
    let scope = ScopeRef.product("probe")
    try await Bench.inDirectory { directory in
      let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                               clock: SystemClock())
      let writers = WriterHolds()
      let phone = try Phone.onDisk(directory.appending(path: "sync.sqlite"), registry: registry, transport: network,
                                   writerObserver: { writers.record($0) })
      try await phone.signIn("writer", token: network.server.token(for: "writer"))
      let days: [RecordID] = (0..<(planted + births)).map { RecordID(String(format: "%04d-%02d-%02d", 3000 + $0 / 100, 1 + $0 / 10 % 10, 1 + $0 % 10)) }
      for start in stride(from: 0, to: planted, by: 500) {
        _ = try phone.commit(Gesture(changes: days[start..<min(start + 500, planted)].map { .put("day", $0, present: true, ["score": 1]) }, atomic: true), in: scope)
      }
      await phone.push()
      for day in days[planted...] {
        let act = try phone.engine.commitAct({ _ in
          (ActRequest(scopes: [scope], undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [
            .createdRecord(restoreCommand: "probe.restore", record: RecordAddress(scope: scope, key: RecordKey("day", day))),
          ])])), ())
        }, segment: { _, _, _ in Gesture(changes: [.put("day", day, present: true, ["score": 1])]) })
        guard case .committed(let receipt)? = act.outcome, try phone.engine.releaseReversibleAct(receipt.gestureId) else {
          throw BenchError("a birth did not commit and release")
        }
      }
      _ = try phone.commit(Gesture(changes: days.map { .delete("day", $0) }, atomic: true), in: scope)
      let bytes = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }?.outbox.map { $0.intent.json.jcs.count }.max() ?? 0

      _ = writers.take()
      sending: while true {
        let unsent = try phone.store.read { tx in try tx.outboxTally(of: tx.activeReplica()) }
        guard unsent.ready + unsent.sent > 1 else { break }
        switch await phone.engine.sender.step() {
        case .again: continue
        case .wait(let ms): try await Task.sleep(for: .milliseconds(ms))
        case .idle, .paused, .stopped, .backoff: break sending
        }
      }
      let holds = writers.take().map(Bench.ms)
      let held = holds.sorted()
      let unsent = try phone.store.read { tx in try tx.outboxTally(of: tx.activeReplica()) }
      guard unsent.ready == 1, unsent.sent == 0, held.count >= births else { throw BenchError("the births were not all acknowledged beside the Delete") }
      var load = [0.0, 0.0, 0.0]
      _ = getloadavg(&load, 3)
      let slice = Double(Constants.writerSliceMs)
      // Each birth's push is its numbering, two offset samples and its result, in that order, so the longest of each four
      // is its result's.
      let results = stride(from: 0, to: holds.count - holds.count % 4, by: 4).map { holds[$0..<$0 + 4].max()! }.sorted()
      Bench.report("ack · \(births) entries of one birth beside an unsent Delete of \(days.count) days, \(Bench.format(bytes: bytes)) of intent", [
        ("transactions", "\(held.count)"), ("resultsP50", Bench.format(results[results.count / 2])),
        ("resultsP95", Bench.format(results[results.count * 95 / 100])),
        ("longestHoldMs", Bench.format(held.last ?? 0)), ("overSlice", "\(held.filter { $0 > slice }.count)"),
        ("load", load.map { String(format: "%.2f", $0) }.joined(separator: "/")),
      ], budget: "longest hold ≤ \(Bench.format(slice))", over: (held.last ?? 0) > slice)
    }
  }

  @Test func theOpenOfAStoreOfTheSchemaBefore() async throws {
    let (entries, preimages) = (10_000, 5_000)
    let registry = try Corpus.probeRegistry()
    let scope = ScopeRef.product("probe")
    try await Bench.inDirectory { directory in
      let path = directory.appending(path: "sync.sqlite")
      let network = SimNetwork(server: ModelServer(registry: registry, rules: ProbeServerRules(), state: ServerState(epoch: "ep-1")),
                               clock: SystemClock())
      let days: [RecordID] = (0..<entries).map { RecordID(String(format: "%04d-%02d-%02d", 3000 + $0 / 100, 1 + $0 / 10 % 10, 1 + $0 % 10)) }
      let address = { (day: RecordID) in RecordAddress(scope: scope, key: RecordKey("day", day)) }
      let acts: [JSON] = try {
        let phone = try Phone.onDisk(path, registry: registry, transport: network)
        for day in days {
          let act = try phone.engine.commitAct({ _ in
            (ActRequest(scopes: [scope], undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.createdRecord(restoreCommand: "probe.restore", record: address(day))])])), ())
          }, segment: { _, _, _ in Gesture(changes: [.put("day", day, present: true, ["score": 1])]) })
          guard case .committed(let receipt)? = act.outcome, try phone.engine.releaseReversibleAct(receipt.gestureId) else {
            throw BenchError("a birth did not commit and release")
          }
        }
        let removed = Array(days.prefix(preimages))
        let removal = try phone.engine.commitAct({ _ in
          (ActRequest(scopes: [scope], undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [
            .fields(restoreCommand: "probe.restore", targets: removed.map { RestoreTarget(target: Target(address($0), .life)) }),
          ])])), ())
        }, segment: { _, _, _ in Gesture(changes: removed.map { .delete("day", $0) }) })
        guard case .committed? = removal.outcome else { throw BenchError("the Delete did not commit") }
        let held = try phone.store.read { tx in try tx.replica(tx.activeReplica()) }
        guard held?.outbox.count == entries + 1, held?.journal.acts.flatMap(\.sourceEntries).flatMap(\.preimages).count == preimages else {
          throw BenchError("the store does not hold \(entries) entries beside an act of \(preimages) preimages")
        }
        return held?.journal.acts.map(\.json) ?? []
      }()

      var configuration = Configuration()
      configuration.busyMode = .timeout(30)
      let queue = try DatabaseQueue(path: path.path, configuration: configuration)
      try queue.write { db in
        for act in acts { try db.execute(sql: "INSERT INTO journal_act (act_id, replica, act) VALUES (?, 1, ?)", arguments: [try act.member("actId").asString(), Data(act.jcs)]) }
        try db.execute(sql: """
          DROP TRIGGER outbox_written; DROP TRIGGER outbox_rewritten; DROP TABLE outbox_reindex; DROP TABLE act_preimage;
          DROP TABLE act_source; DROP TABLE reversible_act; DROP TABLE outbox_guard; DROP INDEX outbox_orphan;
          DELETE FROM grdb_migrations WHERE identifier IN ('v7', 'v8');
          """)
      }
      try queue.close()
      var opened = Samples("open · a store of v6 with \(entries) entries and an act of \(preimages) preimages, migrated and reindexed")
      let store = try opened.time { try Store(path: path.path, registry: registry) }
      let index = try store.read { try $0.actIndex() }
      guard index.untaken == 0, index.stored.count == preimages + 1 else { throw BenchError("the open did not take the act in") }
      opened.report()
    }
  }
}

// How long each of the store's transactions held its writer, as the engine's observer reports it, beside the transaction
// the store committed in that hold, which its commit hook names first; a hold that committed nothing names none.
final class WriterHolds: Sendable {
  let held = Mutex<[(tx: TxName?, held: Duration)]>([])
  let committed = Mutex<TxName?>(nil)

  var crashPoints: CrashPoints {
    CrashPoints { [self] point in
      guard case .afterCommit(let tx) = point else { return }
      committed.withLock { $0 = tx }
    }
  }

  func record(_ timing: WriterTiming) {
    let tx = committed.withLock { committed in
      defer { committed = nil }
      return committed
    }
    held.withLock { $0.append((tx, timing.held)) }
  }

  // Every hold since the last take, in order.
  func take() -> [Duration] {
    takeTagged().map(\.held)
  }

  // Every hold since the last take, by the transaction it committed, each kind's in order.
  func takeByTransaction() -> [TxName?: [Duration]] {
    Dictionary(grouping: takeTagged(), by: \.tx).mapValues { $0.map(\.held) }
  }

  func takeTagged() -> [(tx: TxName?, held: Duration)] {
    held.withLock { held in
      defer { held = [] }
      return held
    }
  }
}
