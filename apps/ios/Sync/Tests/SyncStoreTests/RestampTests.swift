import Foundation
import GRDB
import SyncAPI
import SyncCore
import SyncReplica
@testable import SyncStore
import SyncTesting
import Testing

// §7.7 an ACK restamps a later queued entry where it stands: a push answer's load reads an entry only its receipt names
// at those records alone (`EntryExcerpt`), and the result writes back only the deltas and guards it moved, in place in
// the stored blobs. Over the store it decides as the planners over the whole replica, and every blob it patches reads,
// byte for byte, as the whole entry a put writes, which is what an older build reads (§7.8 Downgrades). On a SQLite
// below the version these tests have passed on, the store restamps whole (`RestampWrite`); each test runs both ways.
struct RestampTests {
  static let probe = try! Corpus.probeRegistry()
  static let scope = ScopeRef.product("probe")

  static let ways: [RestampWrite] = [.inPlace, .whole]

  // Numbering reads with SQLite's JSON functions as of 3.38 (`json_type`), so every SQLite the phone runs on is at least
  // that; a restamp patches in place only from the version the byte-fidelity tests here have passed on, and the store
  // settles which at its open. The version and the way are printed for the runtime's record.
  @Test func theStoreRestampsInPlaceOnlyOnASQLiteItsBytesAreProvenOn() throws {
    let store = try Store.inMemory(registry: Self.probe)
    let version = try store.writer.read { try String.fetchOne($0, sql: "SELECT sqlite_version()") } ?? ""
    print("sqlite \(version) · restamps \(store.restampWrite)")
    let parts = version.split(separator: ".").compactMap { Int($0) }
    #expect(parts.count == 3 && (parts[0], parts[1]) >= (3, 38), "SQLite \(version)")
    #expect(store.restampWrite == RestampWrite.allowed(bySQLite: version))
    let allowed = ["3.38.0", "3.45.1", "3.50.4", "3.51.0", "3.51.2", "3.54.0", "4.0.0", "3.51", "", "3.x.0"].map(RestampWrite.allowed(bySQLite:))
    #expect(allowed == [.whole, .whole, .whole, .inPlace, .inPlace, .inPlace, .inPlace, .whole, .whole, .whole])
  }

  // A sent opted edit of card0001's title, then two queued entries naming card0001 beside records the receipt leaves out:
  // a guarded edit of its title among 30 laps, and an opted entry whose projection predicts its title. The `ok` moves the
  // guard to the accepted version and gives both later writes of the title a fresh tick, in place reading neither entry
  // whole, and leaves the store as the planners leave the whole replica.
  @Test(arguments: ways)
  func aPushResultRestampsLaterEntriesAtTheRecordsItsReceiptNames(_ way: RestampWrite) throws {
    let (local, accepted) = (try Stamp("1000:0:r_aaaaaaaaaaaa"), try Stamp("1500:0:r_ssssssssssss"))
    let card = RecordKey("card", "card0001")
    let title = { (stamp: Stamp) in Delta(key: card, lattice: Lattice(fields: ["title": Register("Edited", stamp)])) }
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    meta.hlc = HLC(ms: 2000)
    var sent = OutboxEntry(localId: "s/0", gestureId: "s", lineage: "A", scope: Self.scope, state: .sent, commitOrder: 1, releaseAt: 0,
                           stamp: local, intent: Intent(n: 1, scope: Self.scope, deltas: [title(local)]), predictions: [Projection(scope: Self.scope)])
    sent.digest = sent.intent.digest
    let laps = (0..<30).map { Delta(key: RecordKey("lap", RecordID("lap\(1000 + $0)")), lattice: Lattice(fields: ["weight": Register(1, try! Stamp("1100:0:r_aaaaaaaaaaaa"))])) }
    let guarded = OutboxEntry(localId: "g/0", gestureId: "g", lineage: "A", scope: Self.scope, state: .ready, commitOrder: 2, releaseAt: 0,
                              stamp: try Stamp("1100:0:r_aaaaaaaaaaaa"),
                              intent: Intent(scope: Self.scope, deltas: laps + [title(try Stamp("1100:0:r_aaaaaaaaaaaa"))],
                                             guards: [Guard(key: card, field: "title", stamp: local)]))
    let predicting = OutboxEntry(localId: "p/0", gestureId: "p", lineage: "A", scope: Self.scope, state: .ready, commitOrder: 3, releaseAt: 0,
                                 stamp: try Stamp("1200:0:r_aaaaaaaaaaaa"), intent: Intent(scope: Self.scope, deltas: [laps[0]]),
                                 predictions: [Projection(scope: Self.scope, deltas: [title(try Stamp("1200:0:r_aaaaaaaaaaaa"))])])
    let row = Row(key: card, lattice: Lattice(life: Life(.alive, local), born: local, fields: ["title": Register("One", local)]), seq: 1)
    let seeded = LoadedReplica(meta: meta, outbox: [sent, guarded, predicting].map(IndexedEntry.init), confirmed: [Self.scope: Rows([row])],
                               wholeScopes: true)
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [seeded]), registry: Self.probe, restampWrite: way)
    var whole = try Self.wholeReplica(of: store)
    let taken = try TransactionsTests.readsRecorded(by: store)

    let receipt: JSON = ["windmillKit": ["v": 1, "effects": [["scope": Self.scope.json, "beforeSeq": 1, "seq": 2, "rows": [
      ["t": "card", "id": "card0001", "beforeRowSeq": 1, "rowSeq": 2, "slots": [["slot": ["kind": "field", "name": "title"], "version": ["kind": "stamp", "stamp": accepted.json]]]],
    ]]]]]
    let step = PushStep.results(ResultBatch(replica: "rp_1", results: [try PushResult(json: ["n": 1, "s": "ok", "seq": 2, "detail": receipt])],
                                            lastN: 1, epoch: "ep-1", isLast: false))
    let read = try Self.expectAgreed(step, store: store, whole: &whole, "the receipt", reads: taken)

    let wholeReads = read.filter { $0.hasPrefix("SELECT * FROM outbox WHERE local_id IN") }
    #expect(wholeReads == [way == .inPlace ? "SELECT * FROM outbox WHERE local_id IN ('s/0')" : "SELECT * FROM outbox WHERE local_id IN ('g/0', 'p/0', 's/0')"])
    #expect(whole.entry("g/0")?.intent.guards.map(\.stamp) == [accepted])
    #expect(whole.entry("g/0").map { $0.intent.deltas.last!.lattice.fields["title"]!.stamp > accepted } == true)
    #expect(whole.entry("p/0").map { $0.predictions![0].deltas[0].lattice.fields["title"]!.stamp > accepted } == true)
    #expect(whole.entry("g/0")?.intent.deltas.dropLast() == laps[...])
  }

  // A patch keeps what JCS writes of every value beside the delta it replaces: escapes, a line separator, text past the
  // basic plane, large and negative numbers.
  @Test(arguments: ways)
  func aPatchedBlobReadsAsTheWholeEntryWhateverItHolds(_ way: RestampWrite) throws {
    let stamp = try Stamp("1100:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let odd: [JSON] = ["quote \" and \\ and /", "line\u{2028}separator\u{2029}", "tab\tcontrol\u{01}", "e\u{301} é 🙂 𝄞", JSON(9_007_199_254_740_991),
                       JSON(-42), JSON(0.5), JSON(1e21), .null, .bool(false)]
    let cards = odd.indices.map { index in
      Delta(key: RecordKey("card", RecordID("card00\(10 + index)")), lattice: Lattice(fields: ["title": Register(odd[index], stamp)]))
    }
    let entry = OutboxEntry(localId: "o/0", gestureId: "o", lineage: "A", scope: Self.scope, state: .ready, commitOrder: 1, releaseAt: 0,
                            stamp: stamp, intent: Intent(scope: Self.scope, deltas: cards, guards: [Guard(key: cards[3].key, field: "title", stamp: stamp)]))
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [IndexedEntry(entry)], wholeScopes: true),
    ]), registry: Self.probe, restampWrite: way)
    let records: Set<RecordAddress> = [RecordAddress(scope: Self.scope, key: cards[3].key), RecordAddress(scope: Self.scope, key: cards[7].key)]
    let read = try store.read { try $0.excerpt("o/0", at: records, guarded: true) }
    #expect(read == EntryExcerpt(of: entry, at: records))
    var deltas = read.deltas
    deltas[.intent(3)]!.lattice.fields["title"] = Register(odd[3], try Stamp("1600:0:r_ssssssssssss"))
    var guards = read.guards
    guards[0]!.stamp = try Stamp("1500:0:r_ssssssssssss")
    let excerpt = EntryExcerpt(localId: read.localId, commitOrder: read.commitOrder, scope: read.scope, stamp: read.stamp,
                               projectionScopes: read.projectionScopes, deltas: deltas, guards: guards)
    _ = try store.write(.results) { _ in Planned((), ReplicaBatch(writes: [.replica("rp_1", .patchEntry(excerpt))])) }
    try Self.expectWhole(store, holding: [excerpt.patched(entry)])
  }

  // The store over random pushes decides as the planners over the whole replica: opted births and removals of days, many
  // to a removal, guarded and plain edits of cards, numbering, oks with receipts that move what later entries carry, plain
  // oks and refusals, and acks. After each step the store reads as the whole replica and each of its entries' blobs as the
  // whole entry's JCS. `SYNC_SEED` picks the run; each run checks that receipts restamped later entries, read partly.
  @Test(arguments: ways)
  func theStoreRestampsAsThePlannersOverTheWholeReplica(_ way: RestampWrite) throws {
    var random = SeededRandom.fromEnvironment()
    let steps = ProcessInfo.processInfo.environment["SYNC_RESTAMP_STEPS"].flatMap(Int.init) ?? 300
    let pushes = PushPlanner(registry: Self.probe)
    let days = (1...24).map { RecordID(String(format: "2026-09-%02d", $0)) }
    let stamp = try Stamp("1000:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    meta.hlc = HLC(ms: 1000)
    let cards = (1...3).map { Row(key: RecordKey("card", RecordID("card000\($0)")), lattice: Lattice(life: Life(.alive, stamp), born: stamp,
                                                                                                   fields: ["title": Register("T", stamp), "tier": Register("draft", stamp)]), seq: Int64($0)) }
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, confirmed: [Self.scope: Rows(cards)], wholeScopes: true),
    ]), registry: Self.probe, restampWrite: way)
    let taken = try TransactionsTests.readsRecorded(by: store)
    var (seq, served, partly, transactions) = (Int64(10), Int64(100_000), 0, 0)
    let address = { (day: RecordID) in RecordAddress(scope: Self.scope, key: RecordKey("day", day)) }
    for step in 0..<steps {
      let deviceNow = 5000 + Int64(step) * 10
      let instance = TransactionsTests.instance(deviceNow)
      let timing = Timing.steady(send: deviceNow, recv: deviceNow)
      let context = "seed \(random.seed), step \(step)"
      switch random.below(100) {
      case ..<45:
        let gestureId = "a\(step)"
        let chosen = Array(Set((0..<(random.chance(0.25) ? 4 + random.below(14) : 1 + random.below(2))).map { _ in random.pick(days) })).sorted { $0.text < $1.text }
        switch random.below(4) {
        case 0, 1:
          let births = random.chance(0.6)
          let recipes: [ActUndoRecipe] = births ? chosen.map { .createdRecord(restoreCommand: "probe.restore", record: address($0)) }
            : [.fields(restoreCommand: "probe.restore", targets: chosen.map { RestoreTarget(target: Target(address($0), .life)) })]
          let changes: [Change] = chosen.map { births ? .put("day", $0, present: true, ["score": JSON(random.below(9))]) : .delete("day", $0) }
          _ = try? store.commitAct(instance: instance, identities: try QueuedIdentities([:]), prepare: { _, _ in
            (ActRequest(scopes: [Self.scope], gestureId: gestureId, undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: recipes)])), ())
          }, segment: { _, _, _, _ in Gesture(changes: changes) })
        case 2:
          let card = random.pick(cards).key
          let target = Target(RecordAddress(scope: Self.scope, key: card), .field("title"))
          _ = try? store.commitAct(instance: instance, identities: try QueuedIdentities([:]), prepare: { _, _ in
            (ActRequest(scopes: [Self.scope], gestureId: gestureId, undo: ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [
              .fields(restoreCommand: "probe.restore", targets: [RestoreTarget(target: target)])])])), ())
          }, segment: { _, _, _, _ in Gesture(changes: [.update("card", card.id, ["title": .string("T\(step)")])]) })
        default:
          let card = random.pick(cards).key
          let changes: [Change] = [.update("card", card.id, ["title": .string("G\(step)")])] + chosen.map { .put("day", $0, present: nil, ["score": JSON(random.below(9))]) }
          _ = try? store.commit(Gesture(changes: changes, guards: [RegisterRef(type: "card", id: card.id, field: "title")], gestureId: gestureId),
                                in: Self.scope, instance: instance, identities: try QueuedIdentities([:]))
        }
        _ = taken()
        continue
      case ..<65:
        var whole = try Self.wholeReplica(of: store)
        let stored = Result { try store.number(at: deviceNow).value }
        let planned = Result { try pushes.number(&whole, at: deviceNow) }
        #expect(TransactionsTests.agree(stored, planned), "\(context), number")
        try Self.expectWhole(store, holding: whole.outbox, context)
        #expect(try store.read { try $0.device(rows: true).activeReplica.json } == whole.json, "\(context), number")
      case ..<92:
        var whole = try Self.wholeReplica(of: store)
        let sent = whole.outbox.filter { $0.state == .sent }.sorted { $0.n! < $1.n! }
        guard !sent.isEmpty else { continue }
        let answered = Array(sent.prefix(1 + random.below(min(3, sent.count))))
        var results: [PushResult] = []
        for entry in answered {
          seq += 1
          guard random.chance(0.88) else {
            results.append(try PushResult(json: ["n": JSON(entry.n!), "s": "refused", "code": "stale"]))
            continue
          }
          var result: JSON.Object = ["n": JSON(entry.n!), "s": "ok", "seq": JSON(seq)]
          if entry.predictions != nil {
            let rows: [JSON] = entry.intent.deltas.map { delta in
              var slots: [JSON] = []
              let version = { () -> JSON in
                served += 1
                return ["kind": "stamp", "stamp": .string("\(served):0:r_ssssssssssss")]
              }
              if delta.lattice.born != nil { slots.append(["slot": ["kind": "born"], "version": version()]) }
              if delta.lattice.life != nil { slots.append(["slot": ["kind": "life"], "version": version()]) }
              for name in delta.lattice.fields.keys.sorted() { slots.append(["slot": ["kind": "field", "name": .string(name)], "version": version()]) }
              return ["t": .string(delta.key.type), "id": delta.key.id.json, "beforeRowSeq": .null, "rowSeq": JSON(seq), "slots": .array(slots)]
            }
            result["detail"] = ["windmillKit": ["v": 1, "effects": [["scope": Self.scope.json, "beforeSeq": JSON(seq - 1), "seq": JSON(seq), "rows": .array(rows)]]]]
            let named = Set(entry.intent.deltas.map { RecordAddress(scope: Self.scope, key: $0.key) })
            if whole.outbox.contains(where: { $0.commitOrder > entry.commitOrder && $0.isQueued && !EntryExcerpt(of: $0, at: named).deltas.isEmpty }) { partly += 1 }
          }
          results.append(try PushResult(json: .object(result)))
        }
        try Self.expectAgreed(.results(ResultBatch(replica: "rp_1", results: results, lastN: sent.last!.n!, epoch: "ep-1", isLast: false)),
                              store: store, whole: &whole, context)
      default:
        var whole = try Self.wholeReplica(of: store)
        try Self.expectAgreed(.results(ResultBatch(replica: "rp_1", results: [], lastN: whole.meta.nextN - 1, epoch: "ep-1", isLast: true)),
                              store: store, whole: &whole, context)
      }
      transactions += 1
      _ = taken()
    }
    #expect(partly > 0, "seed \(random.seed): no receipt restamped a later entry")
    print("restamp differential · \(way) · seed \(random.seed) · \(transactions) planned transactions · \(partly) oks restamping later entries")
  }

  // A stored intent that is not JSON, or JSON that is no intent, and a stored stamp that does not parse, are corrupt
  // wherever the store meets them: a load of the replica's entries, reading a later entry at a receipt's records, and
  // numbering. Each reports under the storage kind, never as SQLite's and never unread.
  @Test func aCorruptEntryReportsAsStorageWhereALoadARestampOrNumberingMeetsIt() throws {
    let key = RecordKey("card", "c1")
    let stamp = try Stamp("1100:0:r_aaaaaaaaaaaa")
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let entry = OutboxEntry(localId: "m/0", gestureId: "m", lineage: "A", scope: Self.scope, state: .ready, commitOrder: 1, releaseAt: 0, stamp: stamp,
                            intent: Intent(scope: Self.scope, deltas: [Delta(key: key, lattice: Lattice(fields: ["title": Register("x", stamp)]))]))
    let corruptions = [("a truncated intent", "UPDATE outbox SET intent = CAST(? AS BLOB)", #"{"scope":"self/probe","d":[{"t":"card","id":"c1","#),
                       ("an undecodable intent", "UPDATE outbox SET intent = CAST(? AS BLOB)", #"{"d":[{"t":"card","id":"c1","f":7}],"scope":"self/probe"}"#),
                       ("an undecodable stamp", "UPDATE outbox SET stamp = ?", "1100:0")]
    for (shape, sql, stored) in corruptions {
      let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
        LoadedReplica(meta: meta, outbox: [IndexedEntry(entry)], wholeScopes: true),
      ]), registry: Self.probe, restampWrite: .inPlace)
      try store.writer.write { try $0.execute(sql: sql, arguments: [stored]) }
      let kind = { (result: Result<Void, any Error>) -> String? in
        guard case .failure(let error) = result else { return "no error" }
        return Store.failureKind(error)
      }
      let load = Result { _ = try store.read { try $0.replica("rp_1") } }
      let excerpt = Result { _ = try store.read { try $0.excerpt("m/0", at: [RecordAddress(scope: Self.scope, key: key)], guarded: false) } }
      let numbering = Result { _ = try store.number(at: 5000) }
      #expect([kind(load), kind(excerpt), kind(numbering)] == ["storage", "storage", "storage"], "\(shape): the load, the excerpt, numbering")
    }
  }

  static let oddIDs: [RecordID] = [
    "plain", "q\"uote", "back\\slash", "dot.ted", "br[0]ack", "$.id", "$", "it's", "a\u{1F}b", "nul\u{0}mid", "\u{0}",
    "e\u{301}", "\u{E9}", "🙂", "𝄞", "line\u{2028}sep", "del\u{7F}", "bom\u{FEFF}", "tab\tnl\n", "[\"a\",\"b\"]", "",
    RecordID(tuple: ["a", "b"]), RecordID(tuple: ["a\u{1F}b"]), RecordID(tuple: ["a", "b", "c"]), RecordID(tuple: ["\"", "."]),
    RecordID(String(repeating: "x", count: 3000)),
  ]
  static let oddTypes = ["card", "ca.rd", "t\"y", "c\u{1F}ard", "день"]
  static let oddValues: [JSON] = [
    JSON(1e-7), JSON(5e-324), JSON(1.7976931348623157e308), JSON(123456789012345680000.0), JSON(0.1), JSON(-1.5e-10),
    JSON(1e21), JSON(1e300), JSON(-0.0), JSON(9_007_199_254_740_993.0), JSON(100), JSON(1.5),
    .string((0..<0x20).map { String(UnicodeScalar(UInt8($0))) }.joined() + "\u{7F}\u{FEFF}\u{2028}\u{2029}</script>\\/"),
    .string("😀\u{E000}\u{FFFF}\u{10FFFF}"),
    ["\u{E000}": 1, "😀": 2, "a": ["b": [JSON(1e-7), .null, .bool(true), ["": "x"]]]],
    .array([[[[[[[[[[JSON(2.5e-8)]]]]]]]]]]),
  ]

  static func oddStamp(_ ms: Int) -> Stamp { try! Stamp("\(ms):0:r_aaaaaaaaaaaa") }

  // A record of every odd type and id beside every odd value, in the intent, a prediction, two projections and guards.
  static func oddEntry() -> OutboxEntry {
    let delta = { (type: String, id: RecordID, v: Int, ms: Int) -> Delta in
      Delta(key: RecordKey(type, id), lattice: Lattice(life: Life(.alive, oddStamp(ms)), born: oddStamp(ms), fields: [
        "title": Register(oddValues[v % oddValues.count], oddStamp(ms)), "w.eird\"k[0]$ey": Register(oddValues[(v + 3) % oddValues.count], oddStamp(ms)),
      ]))
    }
    var deltas: [Delta] = []
    for type in oddTypes { for id in oddIDs { deltas.append(delta(type, id, deltas.count, 1100 + deltas.count)) } }
    let guards = oddIDs.prefix(12).flatMap { id in [Guard(key: RecordKey("card", id), field: "title", stamp: oddStamp(1050)),
                                                     Guard(key: RecordKey("card", id), field: "w.eird\"k[0]$ey", stamp: oddStamp(1050))] }
    return OutboxEntry(localId: "adv/'\"0", gestureId: "adv", lineage: "A", scope: scope, state: .ready, commitOrder: 1, releaseAt: 0,
                       stamp: oddStamp(1100), intent: Intent(scope: scope, deltas: deltas, guards: guards),
                       predict: oddIDs.prefix(8).map { delta("card", $0, 7, 1200) },
                       predictions: [Projection(scope: scope, deltas: oddIDs.map { delta("card", $0, 5, 1300) }),
                                     Projection(scope: .tree("t1"), deltas: oddIDs.map { delta("card", $0, 9, 1400) }), Projection(scope: .device("d1"), deltas: [])])
  }

  // Ids, types, field names and values that quote, escape, nest, mean something in a JSON path or pass the basic plane:
  // read at each record alone, and at a few together, the store's excerpt is the one cut from the whole entry, and each
  // patch of every place it holds leaves the blobs a whole write leaves and no mark for the next open.
  @Test(arguments: ways)
  func oddRecordsReadAndPatchByteForByte(_ way: RestampWrite) throws {
    var current = Self.oddEntry()
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [IndexedEntry(current)], wholeScopes: true),
    ]), registry: Self.probe, restampWrite: way)
    try Self.expectWhole(store, holding: [current], "as stored")
    var sets: [Set<RecordAddress>] = Self.oddTypes.flatMap { type in Self.oddIDs.map { [RecordAddress(scope: Self.scope, key: RecordKey(type, $0))] } }
    sets += Self.oddIDs.map { [RecordAddress(scope: .tree("t1"), key: RecordKey("card", $0))] }
    sets.append(Set(Self.oddIDs.prefix(5).map { RecordAddress(scope: Self.scope, key: RecordKey("card", $0)) }))
    for (round, records) in sets.enumerated() {
      let read = try store.read { try $0.excerpt(current.localId, at: records, guarded: true) }
      #expect(read == EntryExcerpt(of: current, at: records), "round \(round)")
      var deltas = read.deltas
      for place in deltas.keys {
        deltas[place]!.lattice.fields["title"] = Register(Self.oddValues[(round * 7 + deltas.count) % Self.oddValues.count], Self.oddStamp(5000 + round))
        deltas[place]!.lattice.born = Self.oddStamp(5000 + round)
      }
      var guards = read.guards
      for index in guards.keys { guards[index]!.stamp = Self.oddStamp(6000 + round) }
      let excerpt = EntryExcerpt(localId: read.localId, commitOrder: read.commitOrder, scope: read.scope, stamp: read.stamp,
                                 projectionScopes: read.projectionScopes, deltas: deltas, guards: guards)
      _ = try store.write(.results) { _ in Planned((), ReplicaBatch(writes: [.replica("rp_1", .patchEntry(excerpt))])) }
      current = excerpt.patched(current)
      try Self.expectWhole(store, holding: [current], "round \(round)")
    }
    #expect(try store.writer.read { try Int.fetchOne($0, sql: "SELECT COUNT(*) FROM outbox_reindex") } == 0)
  }

  // A patch of up to `patchedPlaces` places is one json_replace a column; past it the entry is written whole. Both leave
  // the blobs a whole write leaves.
  @Test(arguments: [59, 60, 61, 130])
  func aPatchAtTheBoundOfItsPlaces(_ count: Int) throws {
    let key = RecordKey("card", "dup\"'.$")
    var entry = OutboxEntry(localId: "b/0", gestureId: "b", lineage: "A", scope: Self.scope, state: .ready, commitOrder: 1, releaseAt: 0,
                            stamp: Self.oddStamp(1100), intent: Intent(scope: Self.scope, deltas: (0..<count).map { _ in
                              Delta(key: key, lattice: Lattice(fields: ["title": Register(JSON(1e21), Self.oddStamp(1100))]))
                            }))
    var meta = ReplicaMeta(replica: "rp_1", state: .bound, account: "A")
    meta.serverEpoch = "ep-1"
    let store = try Store.inMemory(holding: LoadedDevice(meta: DeviceMeta(), active: "rp_1", replicas: [
      LoadedReplica(meta: meta, outbox: [IndexedEntry(entry)], wholeScopes: true),
    ]), registry: Self.probe, restampWrite: .inPlace)
    let read = try store.read { try $0.excerpt("b/0", at: [RecordAddress(scope: Self.scope, key: key)], guarded: false) }
    #expect(read.deltas.count == count)
    var moved = read.deltas
    for place in moved.keys { moved[place]!.lattice.fields["title"] = Register(JSON(5e-324), Self.oddStamp(9000)) }
    let excerpt = EntryExcerpt(localId: read.localId, commitOrder: read.commitOrder, scope: read.scope, stamp: read.stamp,
                               projectionScopes: read.projectionScopes, deltas: moved, guards: [:])
    _ = try store.write(.results) { _ in Planned((), ReplicaBatch(writes: [.replica("rp_1", .patchEntry(excerpt))])) }
    entry = excerpt.patched(entry)
    try Self.expectWhole(store, holding: [entry], "\(count) places")
  }

  // The replica the store holds, every entry, row and record of the journal loaded.
  static func wholeReplica(of store: Store) throws -> LoadedReplica {
    try LoadedDevice(json: store.read { try $0.device(rows: true).json }, registry: Self.probe).activeReplica
  }

  // `step` over the store and over `whole` agree, and the store reads as `whole` after it, blob for blob. What `reads`
  // recorded while the store applied the step.
  @discardableResult
  static func expectAgreed(_ step: PushStep, store: Store, whole: inout LoadedReplica, _ context: String,
                           reads: () -> [String] = { [] }) throws -> [String] {
    var (stored, planned) = (TransactionsTests.instance(9000), TransactionsTests.instance(9000))
    let timing = Timing.steady(send: 9000, recv: 9000)
    let decided = Result { () -> String? in
      try PushPlanner(registry: Self.probe).apply(step, to: &whole, instance: &planned, timing: timing, identities: try QueuedIdentities([:]))
      return whole.id
    }
    let written = Result { try store.apply(step, replica: "rp_1", instance: &stored, timing: timing, identities: try QueuedIdentities([:])).value }
    let read = reads()
    #expect(TransactionsTests.agree(written, decided), "\(context)")
    #expect(try store.read { try $0.device(rows: true).activeReplica.json } == whole.json, "\(context)")
    try Self.expectWhole(store, holding: whole.outbox, context)
    return read
  }

  // Each stored entry's intent, prediction and projections are the bytes a put of `entries` writes.
  static func expectWhole(_ store: Store, holding entries: [OutboxEntry], _ context: String = "") throws {
    let blobs = try store.writer.read { db in
      try GRDB.Row.fetchAll(db, sql: "SELECT local_id, intent, predict, predictions FROM outbox ORDER BY commit_order").map { row in
        [row["local_id"] as String: [row["intent"] as Data?, row["predict"] as Data?, row["predictions"] as Data?]]
      }
    }
    let expected = entries.map { entry in
      [entry.localId: [Data(entry.intent.json.jcs), entry.predict.isEmpty ? nil : Data(JSON.array(entry.predict.map(\.json)).jcs),
                       entry.predictions.map { Data(JSON.array($0.map(\.json)).jcs) }]]
    }
    #expect(blobs == expected, "\(context)")
  }
}
