import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

// The replica executor against the ability conformance corpus (gym Coach on the AI service §3, §4.2, INV-1, INV-2):
// every case of packages/api-contract/gym/abilities-3/ run over its given records as the case's seat at its moment, beside
// a running Coach message of this replica's turn, the result's canonical bytes and digest and the records it wrote compared
// with the server's golden; then what the gym catalog offers each seat, and what its schemas admit.
struct CoachAbilitiesTests {
  static let files = ["create_exercise", "create_routine", "delete_note", "edit_note", "finish_session", "get_last_times", "get_session", "get_sessions", "get_stats",
                      "import_session", "last_time", "list_bodyweight", "list_exercises", "list_notes", "list_routines", "list_sessions", "log_set",
                      "log_sets", "propose_routine_change", "propose_routine_removal", "propose_workout_change", "revoke_share", "save_note",
                      "share_session", "start_session", "update_exercise"]
  static let turn = ID<CoachMessage>("turnAAAAAAAAAAA1")
  static let thread = ID<CoachThread>("thrdAAAAAAAAAAA1")

  @Test func everyAbilityFileHasARunner() throws {
    #expect(try Contract.files(under: "gym/abilities-3") == Self.files.map { "gym/abilities-3/\($0).json" })
  }

  // A minting call whose id no turn seeds is a case the server's gate never hands its tool host, so no seeding executor
  // replays it; it waits for its corpus to give it a seeded id.
  @Test func theOnlyCaseNoTurnSeedsIsTheOneTheCorpusHasNotSeeded() throws {
    #expect(try Self.unseeded().map(\.name) == ["Other is explicit and retains one external load without a dumbbell count"])
  }

  @Test func derivedResultSchemasAdmitNullWithoutInventingZero() throws {
    func metrics(_ value: JSON) -> [JSON] {
      switch value {
      case .array(let items): return items.flatMap(metrics)
      case .object(let object): return object.members.flatMap { member in
        (["tonnageKg", "volumeKg", "topE1rm", "e1rm"].contains(member.key) ? [member.value] : []) + metrics(member.value)
      }
      default: return []
      }
    }
    let schemas = try ["list_sessions", "get_session", "get_sessions", "get_stats", "get_record"].flatMap { name in
      let ability = try #require(Catalog.gym.ability(named: name))
      return metrics(ability.result)
    }
    #expect(schemas.count == 12)
    for schema in schemas {
      #expect(schema == ["type": ["number", "null"]])
      #expect(JSONSchema(schema).fault(in: .null) == nil)
      #expect(JSONSchema(schema).fault(in: 123.45) == nil)
      #expect(JSONSchema(schema).fault(in: "unavailable") != nil)
    }
  }

  // Every case of the corpus as a vector: the given records beside a running Coach message of the turn, at the case's
  // moment. A minting call's id is the server gate's seeded id (G-7): the turn is its seed, and the calls before it the
  // ordinal's admitted predecessors, refused by their rule.
  static func all() throws -> [(Vector, JSON)] {
    try files.flatMap { file throws -> [(Vector, JSON)] in
      try Contract.json("gym/abilities-3/\(file).json").asArray().map { spec in
        let given = try spec.member("given")
        guard try spec.member("zone").asString() == "UTC" else { throw ContractError("\(file): a zone the runner does not place") }
        let now = try spec.member("now").asInteger()
        let stamp = JSON.string("\(now):0:r_aaaaaaaaaaaa")
        let call = try spec.member("call")
        let minting = AbilityRequest.creates[try call.member("name").asString()] != nil
        let seeded = minting ? (try call.member("input")["id"]?.asString()).flatMap(SeededID.init(parsing:)) : nil
        let turn = seeded.map { ID<CoachMessage>(RecordID($0.seed)) } ?? Self.turn
        let before: [JSON] = (1..<(seeded?.ordinal ?? 1)).map {
          AbilityCall(callId: "prior-\($0)", name: try! call.member("name").asString(), input: nil, outcome: .refused(.refused)).json
        }
        let conversation: [JSON] = [
          ["t": "thread", "id": thread.json, "seq": 1_000_000, "life": ["alive", stamp], "f": ["title": ["How heavy today?", stamp]]],
          ["t": "message", "id": turn.json, "seq": 1_000_001, "life": ["alive", stamp],
           "f": ["threadId": [thread.json, stamp], "role": ["coach", stamp], "replica": ["rp_00000000000000000000000000000001", stamp],
                 "state": ["running", stamp], "at": [JSON(now), stamp], "calls": [.array(before), stamp]]],
        ]
        let input: JSON = ["records": ["drawn": .array(try given.member("records").asArray() + conversation)], "now": JSON(now),
                           "offsetSeconds": 0, "ids": [], "seat": try spec.member("seat"), "call": call, "turn": turn.json, "minting": .bool(minting),
                           "seeded": .bool(seeded != nil), "appBaseUrl": given["appBaseUrl"] ?? "https://windmill.works"]
        return (Vector(file: "gym/abilities-3/\(file).json", name: try spec.member("case").asString(), input: input, expect: try spec.member("expect")),
                try given.member("records"))
      }
    }
  }

  static func unseeded() throws -> [Vector] {
    try all().map(\.0).filter { $0.input["minting"] == true && $0.input["seeded"] == false }
  }

  static func cases() throws -> [(Vector, JSON)] {
    try all().filter { $0.0.input["minting"] == false || $0.0.input["seeded"] == true }
  }

  @Test(arguments: try CoachAbilitiesTests.cases())
  func ability(_ vector: Vector, given: JSON) throws {
    let call = try vector.input.member("call")
    let request = AbilityRequest(callId: "call-1", name: try call.member("name").asString(), input: try call.member("input"))
    let seat: Seat = try vector.input.member("seat").asString() == "anon" ? .anon : .bound
    let action = RunAbility(request, on: ID(RecordID(try vector.input.member("turn").asString())), seat: seat,
                            appBaseUrl: try vector.input.member("appBaseUrl").asString())
    let decision = try ProductCorpus(GymRules.book).decision(of: action, vector, result: Self.form, refusal: \.form)
    let answered = try Self.answer(decision, given: given)
    #expect(answered == (try Self.expected(vector, name: request.name)), "\(vector.file) · \(vector.name)\n  got    \(answered.jcsText)")
  }

  // What the corpus says of a case on this phone. A withheld ability and a share never reach the executor: G-1 refuses the
  // one and the host calls the Share door for the other, so the executor refuses either that reaches it. Every other case
  // is the corpus's own, since no `abilities-3/` input breaks its schema, and a refusal writes nothing.
  static func expected(_ vector: Vector, name: String) throws -> JSON {
    let offered = Catalog.gym.ability(named: name)
    if offered == nil || offered?.agent == .withheld || AbilityExecutor.serverRun.contains(name) { return ["refused": "not-offered", "writes": []] }
    if let refused = vector.expect["refused"] { return ["refused": refused, "writes": []] }
    return ["result": try vector.expect.member("result"), "sha256": try vector.expect.member("sha256"), "writes": try vector.expect.member("writes")]
  }

  static func form(_ outcome: AbilityOutcome) -> JSON {
    switch outcome {
    case .result(let jcs, let sha256): ["result": try! JSON(parsing: jcs), "sha256": .string(sha256)]
    case .refused(let code): ["refused": .string(code.rawValue)]
    }
  }

  // The call's answer and the records its gesture wrote, less the call's own record on the Coach message, in the corpus's
  // form: `{t, id, life, f}` by type and id, an inserted note's key resolved from its anchor as the engine resolves it.
  static func answer(_ decision: JSON, given: JSON) throws -> JSON {
    let decided = try decision.member("decision").asObject()
    guard let write = decided["write"] else { throw ContractError("the executor always records the call: \(decision.jcsText)") }
    var answer = try write.member("result").asObject()
    let changes = try write.member("gesture").member("changes").asArray().filter { try $0.member("t").asString() != CoachMessage.type }
    let writes = try changes.map { change throws -> JSON in
      var fields = try change["f"]?.asObject() ?? JSON.Object()
      if let anchor = change["anchor"], !anchor.isNull {
        let below = try anchor.member("below")
        let last = try below.isNull ? nil : FractionalKey(try keyOf(below, field: try anchor.member("field").asString(), in: given))
        fields[try anchor.member("field").asString()] = .string(try FractionalKey(between: last, and: nil).text)
      }
      let dead = try change.member("op").asString() == "delete"
      return ["t": try change.member("t"), "id": try change.member("id"), "life": dead ? "dead" : "alive", "f": .object(fields)]
    }.sorted { $0.jcsPrecedes($1) }
    answer["writes"] = .array(writes)
    return .object(answer)
  }

  static func keyOf(_ id: JSON, field: String, in given: JSON) throws -> String {
    for record in try given.asArray() where try record.member("id") == id {
      return try record.member("f").member(field).asArray()[0].asString()
    }
    throw ContractError("no given record \(id.jcsText) to anchor below")
  }

  // MARK: - INV-1 beyond the corpus

  static func phone() throws -> (Harness, OpenTurn.Turn, AbilityExecutor) {
    let a = Harness(registry: Gym.registry, start: Instant(ms: 1_800_000_000_000))
    let turn = try #require(committed(try a.runner.run(OpenTurn(question: "How heavy today?"))))
    return (a, turn, AbilityExecutor(runner: a.runner, appBaseUrl: "https://windmill.works"))
  }

  static func result(_ name: String, _ input: JSON, on turn: OpenTurn.Turn, _ executor: AbilityExecutor, callId: String = "call") throws -> JSON {
    guard case .result(let jcs, _)? = committed(try executor.run(AbilityRequest(callId: callId, name: name, input: input), on: turn.coach, seat: .bound)) else {
      throw ContractError("\(name) answered no result")
    }
    return try JSON(parsing: jcs)
  }

  static func calls(_ a: Harness, _ turn: OpenTurn.Turn) throws -> [AbilityCall] {
    try #require(try a.stored(CoachMessage.self).first { $0.id == turn.coach }).calls
  }

  static func seeded(_ turn: OpenTurn.Turn, _ ordinal: Int) -> String { "\(turn.coach.record.string!)-\(ordinal)" }

  // G-7: a call its rule refused holds its ordinal, so the call after it takes the next; run again under its id, it lands
  // under its own.
  @Test func aCallItsRuleRefusedHoldsItsOrdinal() throws {
    let (a, turn, executor) = try Self.phone()
    let note = { (callId: String, title: String) throws -> AbilityOutcome? in
      committed(try executor.run(AbilityRequest(callId: callId, name: "save_note", input: ["id": "x", "title": .string(title), "body": ""]), on: turn.coach, seat: .bound))
    }
    #expect(try note("call-1", " ") == .refused(.invalidArguments))
    let shoulder: JSON = ["saved": true, "note": ["id": .string(Self.seeded(turn, 2)), "position": 0, "title": "Shoulder", "body": ""]]
    #expect(try note("call-2", "Shoulder") == .result(jcs: shoulder.jcs, sha256: SHA256Hex.of(shoulder.jcs)))
    guard case .result? = try note("call-1", "Knee") else { Issue.record("the call run again answered nothing"); return }
    #expect(try a.stored(Note.self).map { [$0.id.record.string!, $0.title] }.sorted { $0[0] < $1[0] }
      == [[Self.seeded(turn, 1), "Knee"], [Self.seeded(turn, 2), "Shoulder"]])
    #expect(try Self.calls(a, turn).map { [$0.callId: $0.outcome] } == [["call-1": .ok], ["call-2": .ok]])
  }

  // A call the gate refused holds no ordinal, and running it again takes the next one, last; a refused run again leaves the
  // call that answered.
  @Test func aCallTheGateRefusedHoldsNoOrdinal() throws {
    let (a, turn, executor) = try Self.phone()
    let note = { (callId: String, input: JSON) throws -> Outcome<AbilityOutcome, GymRefusal> in
      try executor.run(AbilityRequest(callId: callId, name: "save_note", input: input), on: turn.coach, seat: .bound)
    }
    #expect(committed(try note("call-1", ["id": "x", "title": "Knee"])) == .refused(.invalidInput))
    #expect(committed(try note("call-2", ["id": "x", "title": "Shoulder", "body": ""])) != nil)
    #expect(committed(try note("call-1", ["id": "x", "title": "Knee", "body": ""])) != nil)
    #expect(try a.stored(Note.self).map { [$0.id.record.string!, $0.title] }.sorted { $0[0] < $1[0] }
      == [[Self.seeded(turn, 1), "Shoulder"], [Self.seeded(turn, 2), "Knee"]])
    #expect(try Self.calls(a, turn).map(\.callId) == ["call-2", "call-1"])
    #expect(unchanged(try note("call-2", ["id": "x"])) == .refused(.invalidInput))
  }

  // A call run again under its id keeps one record in its place: the same answer changes nothing, and a later run's record
  // replaces the one before it where it stood.
  @Test func aCallRunAgainUnderItsIdKeepsOneRecord() throws {
    let (a, turn, executor) = try Self.phone()
    let run = { (callId: String, name: String, input: JSON) throws -> Outcome<AbilityOutcome, GymRefusal> in
      try executor.run(AbilityRequest(callId: callId, name: name, input: input), on: turn.coach, seat: .bound)
    }
    let exercise: JSON = ["id": "x", "name": "Cable fly", "pattern": "isolation", "equipment": "cable", "stepKg": .null]
    let first = committed(try run("call-1", "create_exercise", exercise))
    let once = try Self.calls(a, turn)
    #expect(once.count == 1 && first != nil)
    #expect(unchanged(try run("call-1", "create_exercise", exercise)) == first)
    #expect(try Self.calls(a, turn) == once)
    #expect(committed(try run("call-2", "list_notes", [:])) != nil)
    #expect(committed(try run("call-1", "list_exercises", [:])) != nil)
    let calls = try Self.calls(a, turn)
    #expect(calls.map(\.callId) == ["call-1", "call-2"])
    #expect(calls[0].name == "list_exercises" && calls[0].created == [RecordRef(type: Exercise.type, id: RecordID(Self.seeded(turn, 1)))])
  }

  // An input nested past what a call's record can hold is malformed: refused `invalid-arguments`, recorded without it.
  @Test func anInputNestedPastItsBoundIsMalformedAndNoRecordHoldsIt() throws {
    let (a, turn, _) = try Self.phone()
    let open = Catalog(version: Catalog.gym.version, abilities: Catalog.gym.abilities.map { ability in
      ability.name != "list_notes" ? ability : Ability(name: ability.name, description: ability.description, kind: ability.kind, agent: ability.agent,
                                                        seats: ability.seats, declared: ability.declared, strict: ability.strict, phrase: ability.phrase,
                                                        input: [:], result: ability.result)
    })
    func nested(_ depth: Int) -> JSON { depth == 0 ? 1 : ["a": nested(depth - 1)] }
    let run = { (callId: String, input: JSON) throws -> AbilityOutcome? in
      committed(try a.runner.run(RunAbility(AbilityRequest(callId: callId, name: "list_notes", input: input), on: turn.coach, seat: .bound,
                                            appBaseUrl: "https://windmill.works", catalog: open)))
    }
    #expect(nested(CoachRules.maxInputDepth).depth == CoachRules.maxInputDepth)
    #expect(try run("at-the-bound", nested(CoachRules.maxInputDepth)) != nil)
    #expect(try Self.calls(a, turn).last?.input == nested(CoachRules.maxInputDepth))
    #expect(try run("past", nested(CoachRules.maxInputDepth + 1)) == .refused(.invalidArguments))
    #expect(try Self.calls(a, turn).last == AbilityCall(callId: "past", name: "list_notes", input: nil, outcome: .refused(.invalidArguments)))
  }

  // Calls hold no U+0000: a call whose input holds one records without it, and the turn goes on.
  @Test func aCallHoldingANulRecordsWithoutItsInputAndTheTurnGoesOn() throws {
    let (a, turn, executor) = try Self.phone()
    let run = { (callId: String, name: String, input: JSON) throws -> AbilityOutcome? in
      committed(try executor.run(AbilityRequest(callId: callId, name: name, input: input), on: turn.coach, seat: .bound))
    }
    #expect(try run("call-1", "list_sessions", ["before": 1, "beforeId": "a\u{0}b", "limit": 20]) != nil)
    #expect(try run("call-2", "last_time", ["exerciseId": "a\u{0}b"]) == .refused(.refused))
    #expect(try run("call-3", "save_note", ["id": "x", "title": "a\u{0}b", "body": ""]) == .refused(.invalidArguments))
    #expect(try Self.calls(a, turn).map(\.input) == [nil, nil, nil])
  }

  // A share the Share door made is recorded as any call, and creates nothing here; once the turn ended, nothing records.
  @Test func aShareTheDoorMadeIsRecordedAsAnyCall() throws {
    let (a, turn, executor) = try Self.phone()
    let made = AbilityOutcome.result(jcs: Array(#"{"expiresAt":1,"token":"tok","url":"u"}"#.utf8), sha256: SHA256Hex.of(Array(#"{"expiresAt":1,"token":"tok","url":"u"}"#.utf8)))
    let shared = AbilityRequest(callId: "call-1", name: "share_session", input: ["sessionId": "sesAAAAAAAAAAAA1"])
    #expect(committed(try executor.record(share: shared, answered: made, on: turn.coach)) == made)
    let revoked = AbilityRequest(callId: "call-2", name: "revoke_share", input: ["sessionId": "sesAAAAAAAAAAAA2"])
    #expect(committed(try executor.record(share: revoked, answered: .refused(.refused), on: turn.coach)) == .refused(.refused))
    #expect(try Self.calls(a, turn) == [AbilityCall(callId: "call-1", name: "share_session", input: shared.input, outcome: .ok),
                                         AbilityCall(callId: "call-2", name: "revoke_share", input: revoked.input, outcome: .refused(.refused))])
    #expect(committed(try a.runner.run(EndTurn(turn.coach, state: .completed, text: "Shared."))) != nil)
    let late = AbilityRequest(callId: "call-3", name: "share_session", input: shared.input)
    guard case .refused(let refusal) = try executor.record(share: late, answered: made, on: turn.coach) else {
      Issue.record("a share recorded on an ended turn"); return
    }
    #expect(refusal == .other(Refused(Gym.Codes.messageFinal, subject: turn.coach.ref, path: .predicted)))
  }

  // The server's `ORDER BY started_at DESC, id DESC` decides a same-millisecond tie by the higher id in the Coach reads alone;
  // the UI's last time keeps the lower, as the training-reads vectors pin it.
  @Test func aSameMillisecondTieGoesToTheHigherIdAsTheServerOrders() throws {
    let (a, turn, executor) = try Self.phone()
    let at = Instant(ms: 1_799_000_000_000)
    let sessions = ["sesTIE0000000001", "sesTIE0000000002"].map { Session(id: ID(RecordID($0)), startedAt: at, finishedAt: Instant(ms: at.ms + 3_600_000), closedBy: "finish") }
    let sets = ["setTIE0000000001", "setTIE0000000002"].enumerated().map { n, id in
      TrainingSet(id: ID(RecordID(id)), sessionId: sessions[n].id, exerciseId: ID("bench-press"), weightKg: 60, reps: 5, completedAt: Instant(ms: at.ms + 60_000), setNumber: 1)
    }
    try SeedLog.run(a, sessions: sessions, sets: sets)
    let last = try Self.result("last_time", ["exerciseId": "bench-press"], on: turn, executor, callId: "call-1")
    #expect(last["session"]?["id"] == "sesTIE0000000002")
    #expect(try last.member("sets").asArray().map { $0["id"] } == ["setTIE0000000002"])
    let lasts = try Self.result("get_last_times", ["exerciseIds": ["bench-press"]], on: turn, executor, callId: "call-2")
    #expect(try lasts.member("exercises").asArray().map { $0["session"]?["id"] } == ["sesTIE0000000002"])
    #expect(try a.runner.read(Gym.scope) { try TrainingLog($0).lastTime(for: ID("bench-press")).session?.id } == ID("sesTIE0000000001"))
  }

  // `list_exercises` lists names as the server's en_US.UTF-8 collation does — letters without case or accents first, then
  // accents, then lowercase before uppercase — and a name the call gives decomposed is stored composed (§3.3).
  @Test func theCatalogueListsNamesAsTheServersCollationOrders() throws {
    let (_, turn, executor) = try Self.phone()
    let names = ["Zed row", "apple curl", "e\u{0301}clair fly", "Étude press", "Bench", "bench press", "bench", "BENCH", "bénch"]
    for (n, name) in names.enumerated() {
      let created = try Self.result("create_exercise", ["id": "model-named", "name": .string(name), "pattern": "carry", "equipment": "cable", "stepKg": .null],
                                    on: turn, executor, callId: "create-\(n)")
      #expect(created["name"] == .string(name == "e\u{0301}clair fly" ? "éclair fly" : name))
    }
    let listed = try Self.result("list_exercises", [:], on: turn, executor)
    let custom = try listed.member("exercises").asArray().filter { $0["custom"] == true }.map { try $0.member("name").asString() }
    #expect(custom == ["apple curl", "bench", "Bench", "BENCH", "bénch", "bench press", "éclair fly", "Étude press", "Zed row"])
  }

  // A note past the server's bounds is malformed input, `invalid-arguments`, as its tool answers; a note out of the schema's
  // shape is the gate's `invalid-input`; one within both saves. Its id is the turn's, whatever the model named: each call
  // the gate admitted took an ordinal, refused or not, and the call it refused took none (G-7).
  @Test func aNotePastTheServersBoundsIsMalformedInputAndTheTurnNamesEachNote() throws {
    let (_, turn, executor) = try Self.phone()
    let note = { (n: Int, input: JSON) throws -> AbilityOutcome? in
      committed(try executor.run(AbilityRequest(callId: "note-\(n)", name: "save_note", input: input), on: turn.coach, seat: .bound))
    }
    #expect(try note(1, ["id": "a", "title": "Bound", "body": .string(String(repeating: "é", count: 250) + "x")]) == .refused(.invalidArguments))
    #expect(try note(2, ["id": "a", "title": .string(String(repeating: "q\u{0307}", count: 60)), "body": ""]) == .refused(.invalidArguments))
    #expect(try note(3, ["id": "a", "title": " ", "body": "Blunt."]) == .refused(.invalidArguments))
    #expect(try note(4, ["id": "a", "title": "No body"]) == .refused(.invalidInput))
    let id = JSON.string("\(turn.coach.record.string!)-4")
    let saved: JSON = ["saved": true, "note": ["id": id, "position": 0, "title": "Bound", "body": .string(String(repeating: "é", count: 250))]]
    #expect(try note(5, ["id": "a", "title": "Bound", "body": .string(String(repeating: "é", count: 250))]) == .result(jcs: saved.jcs, sha256: SHA256Hex.of(saved.jcs)))
  }

  // MARK: - The catalog

  // The model reads each ability's description from the catalog the app ships (gym Coach on the AI service §3).
  @Test func theCatalogCarriesTheDescriptionsTheModelReads() throws {
    let contract = try Contract.json("gym/catalog-3.json").member("abilities").asArray()
    #expect(Catalog.gym.abilities.map(\.name) == (try contract.map { try $0.member("name").asString() }))
    #expect(Catalog.gym.abilities.map(\.description) == (try contract.map { try $0.member("description").asString() }))
    #expect(!Catalog.gym.abilities.contains { $0.description.isEmpty })
  }

  // Every seat is offered what the contract gives it, but for the writes of a note: the iPhone's Notes opens signed out, and
  // so does Coach's hand on it there (gym Coach Appendix C).
  @Test func theCatalogOffersBySeat() {
    let bound = Catalog.gym.offered(seat: .bound).map(\.name)
    #expect(bound == ["list_routines", "list_exercises", "list_sessions", "get_session", "get_sessions", "last_time", "get_last_times", "get_stats",
                      "list_notes", "list_bodyweight", "create_routine", "create_exercise", "save_note", "edit_note",
                      "share_session", "propose_routine_change", "propose_routine_removal", "propose_workout_change", "revoke_share", "delete_note"])
    #expect(Catalog.gym.offered(seat: .anon).map(\.name) == bound.filter { !["share_session", "revoke_share"].contains($0) })
    #expect(Catalog.gym.ability(named: "log_set")?.agent == .withheld)
    #expect(Catalog.gym.ability(named: "get_record")?.declared == false)
    #expect(Catalog.gym.ability(named: "propose_routine_change")?.phrase == "wrote a proposal for one of your routines")
    #expect(Catalog.gym.version == "catalog/3")
    #expect(Catalog.gym.abilities.filter(\.strict).map(\.name)
      == ["create_routine", "create_exercise", "propose_routine_change", "propose_routine_removal", "propose_workout_change"])
    #expect(Catalog.gym.ability(named: "no_such_ability") == nil)
  }

  // Gym's service §7: a model that sends a routine back as `list_routines` answered it is refused, for the keys no write takes.
  @Test func aKeyOfARoutineReadBackThatNoWriteTakesIsNoInput() throws {
    let schema = JSONSchema(try #require(Catalog.gym.ability(named: "propose_routine_change")).input)
    let line: JSON.Object = ["exerciseId": "bench-press", "sets": [["reps": 5, "weightKg": 60]], "restSeconds": 120]
    let proposal: JSON.Object = ["id": "proposal-1", "routineId": "routine-1", "name": .null, "summary": .null, "entries": [.object(line)],
                                 "removes": []]
    #expect(schema.fault(in: .object(proposal)) == nil)

    let readBack: [(String, JSON)] = [("revision", 1), ("lastTrainedAt", 1_790_000_000_000), ("pendingProposal", ["id": "proposal-2"])]
    let ofTheRoutine = readBack.map { (key: String, value: JSON) -> String? in
      var sent = proposal
      sent[key] = value
      return schema.fault(in: .object(sent))?.description
    }
    #expect(ofTheRoutine == ["revision: not a property", "lastTrainedAt: not a property", "pendingProposal: not a property"])

    var numbered = line
    numbered["position"] = 1
    var sent = proposal
    sent["entries"] = [.object(numbered)]
    #expect(schema.fault(in: .object(sent))?.description == "entries.0.position: not a property")
  }

  // A bound strict mode cannot state moved out of the schema into the executor (R-11): the schema admits a session named
  // twice, and the executor refuses it as malformed before any rule reads the store.
  @Test func aSessionNamedTwiceIsMalformedInput() throws {
    let (a, turn, executor) = try Self.phone()
    let twice: JSON = ["sessionIds": ["a", "a"], "review": false]
    #expect(JSONSchema(Catalog.gym.ability(named: "get_sessions")!.input).fault(in: twice) == nil)
    #expect(committed(try executor.run(AbilityRequest(callId: "call", name: "get_sessions", input: twice), on: turn.coach, seat: .bound))
      == .refused(.invalidArguments))
    #expect(try Self.calls(a, turn) == [AbilityCall(callId: "call", name: "get_sessions", input: twice, outcome: .refused(.invalidArguments))])
  }
}
