import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

// A Coach conversation on the real engine: the entities against the registry, the shared vectors, a turn opened and ended,
// and the executor recording every call on the Coach message in the one gesture that commits the call's writes (Coach §4.3 step 2).
struct CoachConversationTests {
  static let now = Instant(ms: 1_800_000_000_000)
  static let page: JSON = ["before": .null, "beforeId": .null, "limit": 20]

  static func phone() -> Harness {
    Harness(registry: SyncSchema.registry, start: now)
  }

  static func open(_ h: Harness, _ question: String = "How heavy today?") throws -> OpenTurn.Turn {
    try #require(committed(try h.runner.run(OpenTurn(question: question))))
  }

  static func executor(_ h: Harness) -> AbilityExecutor {
    AbilityExecutor(runner: h.runner, appBaseUrl: "https://windmill.works")
  }

  static func request(_ name: String, _ input: JSON, callId: String = "call-1") -> AbilityRequest {
    AbilityRequest(callId: callId, name: name, input: input)
  }

  static func coachMessage(_ h: Harness, _ turn: OpenTurn.Turn) throws -> CoachMessage {
    try #require(try h.stored(CoachMessage.self).first { $0.id == turn.coach })
  }

  @Test func theEntitiesAgreeWithTheRegistry() throws {
    try RegistryCheck.entity(CoachThread.self, sample: CoachThread(id: ID("thrdAAAAAAAAAAA1"), title: "How heavy today?"), book: CoachRules.book,
                             registry: SyncSchema.registry)
    var served = ReadServed()
    served.saw(week: 1_799_452_800_000)
    let call = AbilityCall(callId: "call-1", name: "list_sessions", input: [:], outcome: .ok, created: [RecordRef(type: "proposal", id: "propA")],
                           read: .ids(served))
    let counted = AbilityCall(callId: "call-2", name: "get_session", input: nil, outcome: .ok, read: .counts(ReadTally(sets: 600, sessions: 1, weeks: 1)))
    let sample = CoachMessage(id: ID("turnAAAAAAAAAAA1"), threadId: ID("thrdAAAAAAAAAAA1"), role: .coach, replica: "rp_00000000000000000000000000000001",
                              text: "Add 5 kg.", state: .completed, truncated: true, receipt: CoachMessage.Receipt(of: [call, counted]), calls: [call, counted],
                              pictures: [Picture(id: "picAAAAAAAAAAAA1", mediaType: "image/jpeg", localOnly: true)], at: Self.now)
    try RegistryCheck.entity(CoachMessage.self, sample: sample, book: CoachRules.book, registry: SyncSchema.registry)
    #expect(CoachMessage(id: sample.id, threadId: sample.threadId, role: .lifter, text: "How heavy today?", at: Self.now).fields.keys.sorted()
      == ["at", "role", "text", "threadId"])
    #expect(MessageState.allCases.map(\.rank) == [0, 1, 2, 2, 2, 2])
  }

  // A Coach message whose calls or receipt do not decode, as another build might push it, keeps its text and holds neither,
  // marked so the room can say so once; a whole message holds both, and a record that names no round decodes as one.
  @Test(arguments: [
    ("calls not a list", ["callId": "x"], nil),
    ("a call with no outcome", [["callId": "toolu_1", "name": "list_notes", "created": [], "read": ["sessions": [], "sets": [], "weeks": []]]], nil),
    ("a round that is not the service's callId", [["round": "round-1", "callId": "toolu_1", "name": "list_notes", "outcome": "ok", "created": [],
                                                   "read": ["sessions": [], "sets": [], "weeks": []]]], nil),
    ("a receipt with no tally", [], ["results": []]),
    ("a receipt naming no record", [], ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": [["t": "routine"]]]),
    ("whole, with no round", [["callId": "toolu_1", "name": "list_notes", "outcome": "ok", "created": [], "read": ["sessions": [], "sets": [], "weeks": []]]],
     ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": []]),
  ] as [(String, JSON, JSON?)])
  func aMessageWhoseCallsOrReceiptDoNotDecodeHoldsNeither(_ named: String, calls: JSON, receipt: JSON?) throws {
    var fields: JSON.Object = ["threadId": "thrdAAAAAAAAAAA1", "role": "coach", "replica": "rp_00000000000000000000000000000001", "text": "Add 5 kg.",
                               "state": "completed", "truncated": false, "calls": calls, "at": JSON(Self.now.ms)]
    if let receipt { fields["receipt"] = receipt }
    let message = try CoachMessage(form: ["id": "turnAAAAAAAAAAA1", "fields": .object(fields)])
    let held = [message.text, message.state.rawValue, message.malformed ? "malformed" : "whole",
                message.calls.map { "\($0.round ?? "no round")/\($0.callId)" }.joined(separator: ","), message.receipt == nil ? "no receipt" : "receipt"]
    let expected = named.hasPrefix("whole") ? ["Add 5 kg.", "completed", "whole", "no round/toolu_1", "receipt"]
      : ["Add 5 kg.", "completed", "malformed", "", "no receipt"]
    #expect(held == expected, "\(named)")
  }

  // The shared vectors: what a turn writes around its records and the mark it reads, and the pure rules of a call's record
  // and a read's week.
  @Test(arguments: try Contract.vectors("gym/domain/coach-conversation-actions.json"))
  func sharedCase(_ vector: Vector) throws {
    let corpus = ProductCorpus(CoachRules.book)
    let input = try vector.input.member("input")
    let f = try Fields(input)
    let result: JSON
    switch try vector.input.member("action").asString() {
    case "OpenTurn":
      result = try corpus.decision(of: OpenTurn(thread: try f.optionalRef("thread", CoachThread.self), question: try f.string("question"),
                                                pictures: try f.optionalList("pictures", of: Picture.self) ?? []), vector,
                                   result: { ["thread": $0.thread.json, "lifter": $0.lifter.json, "coach": $0.coach.json] }, refusal: \.form)
    case "EndTurn":
      result = try corpus.decision(of: EndTurn(try f.ref("message", CoachMessage.self), state: try #require(MessageState(rawValue: try f.string("state"))),
                                               text: try f.optionalString("text"), truncated: try f.bool("truncated", default: false)), vector,
                                   result: { _ in .null }, refusal: \.form)
    case "FailTurn":
      result = try corpus.decision(of: FailTurn(try f.ref("message", CoachMessage.self)), vector, result: { _ in .null }, refusal: \.form)
    case "BeginRound":
      result = try corpus.decision(of: BeginRound(message: try f.ref("message", CoachMessage.self), callId: try f.string("callId"),
                                                  bytesBefore: try f.int("bytesBefore")), vector, result: { _ in .null }, refusal: \.form)
    case "StreamTurnText":
      result = try corpus.decision(of: StreamTurnText(message: try f.ref("message", CoachMessage.self), text: try f.string("text")), vector,
                                   result: { _ in .null }, refusal: \.form)
    case "RunAbility":
      let call = try Fields(try input.member("call"))
      let request = AbilityRequest(round: try call.optionalString("round"), callId: try call.string("callId"), name: try call.string("name"),
                                   input: try input.member("call").member("input"))
      result = try corpus.decision(of: RunAbility(request, on: try f.ref("message", CoachMessage.self), seat: try f.string("seat") == "anon" ? .anon : .bound,
                                                  appBaseUrl: "https://windmill.works"), vector, result: CoachAbilitiesTests.form, refusal: \.form)
    case "RecordShareCall":
      let call = try Fields(try input.member("call"))
      let request = AbilityRequest(round: try call.optionalString("round"), callId: try call.string("callId"), name: try call.string("name"),
                                   input: try input.member("call").member("input"))
      let outcome = try input.member("outcome")
      let answered = try outcome["result"].map { AbilityOutcome.result(jcs: $0.jcs, sha256: SHA256Hex.of($0.jcs)) }
        ?? .refused(try #require(AbilityRefusal(rawValue: try outcome.member("refused").asString())))
      result = try corpus.decision(of: RecordShareCall(request, on: try f.ref("message", CoachMessage.self), answered: answered), vector,
                                   result: CoachAbilitiesTests.form, refusal: \.form)
    case "RecoverMark":
      result = try corpus.decision(of: RecoverMark(), vector, result: { mark in
        ["turnId": mark.turnId?.json ?? .null, "callId": .of(mark.callId), "textBytesBeforeRound": JSON(mark.textBytesBeforeRound)]
      }, refusal: \.form)
    case "ForgetRunningTurn":
      result = try corpus.decision(of: ForgetRunningTurn(message: try f.ref("message", CoachMessage.self)), vector, result: { _ in .null }, refusal: \.form)
    case "WithdrawTurn":
      let turn = OpenTurn.Turn(thread: try f.ref("thread", CoachThread.self), lifter: try f.ref("lifter", CoachMessage.self),
                                 coach: try f.ref("coach", CoachMessage.self))
      result = try corpus.decision(of: WithdrawTurn(turn: turn), vector, result: { .array($0.map(JSON.string)) }, refusal: \.form)
    case "DeleteConversation":
      result = try corpus.decision(of: DeleteConversation(thread: try f.ref("thread", CoachThread.self)), vector, result: { .array($0.map(JSON.string)) },
                                   refusal: \.form)
    case "AbilityCall.recorded":
      var message = try CoachMessage(form: try input.member("message"))
      let recorded = message.recorded(try AbilityCall(json: try input.member("call")))
      if let recorded { message.calls.append(recorded) }
      result = ["recorded": recorded?.json ?? .null, "callsBytes": JSON(message.callsBytes)]
    case "CoachRules.held":
      let held = CoachRules.held(try f.string("answer"))
      result = ["held": .string(held.text), "truncated": .bool(held.truncated)]
    case "ReadServed.week":
      result = ["week": JSON(ReadServed.week(of: try f.instant("at")))]
    case let name:
      throw ContractError("no coach conversation action \(name)")
    }
    #expect(result == vector.expect, "\(vector)\n  got    \(result.jcsText)")
  }

  @Test func aTurnOpensInOneGestureAndEndsWithItsReceipt() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    #expect(try a.stored(CoachThread.self).map(\.title) == ["How heavy today?"])
    let messages = try a.stored(CoachMessage.self)
    #expect(messages.map(\.role) == [turn.lifter, turn.coach].sorted().map { $0 == turn.lifter ? CoachMessage.Role.lifter : .coach })
    #expect(try Self.coachMessage(a, turn).state == .running)
    #expect(try a.runner.read(Gym.scope) { try $0.device(Mark.turnKey) } == turn.coach.json)
    let b = a.device()
    a.sync()
    #expect(try b.stored(CoachMessage.self).count == 2)

    _ = try #require(committed(try Self.executor(a).run(Self.request("list_notes", [:]), on: turn.coach, seat: .bound)))
    #expect(committed(try a.runner.run(EndTurn(turn.coach, state: .completed, text: "Add 5 kg."))) != nil)
    let ended = try Self.coachMessage(a, turn)
    #expect(ended.state == .completed && ended.text == "Add 5 kg." && ended.truncated == false)
    #expect(ended.receipt?.json == ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": []])
    #expect(try a.runner.read(Gym.scope) { try $0.device(Mark.turnKey) } == nil)
    #expect(unchanged(try a.runner.run(EndTurn(turn.coach, state: .stopped))) != nil)
    #expect(try Self.executor(a).run(Self.request("list_notes", [:], callId: "call-2"), on: turn.coach, seat: .bound).refusal
      == .other(Refused(Gym.Codes.messageFinal, subject: turn.coach.ref, path: .predicted)))
    a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(try b.stored(CoachMessage.self).first { $0.id == turn.coach }?.state == .completed)
  }

  // gym Coach on the AI service §4.2, §4.4: a turn another phone marked interrupted stays its writer's while the writer's
  // mark names it. Its round, its text and its calls land on the real engine, its end clears both rows of the mark, and
  // the writer's end reaches the other phone.
  @Test func aTurnAnotherPhoneMarkedInterruptedStaysItsWritersWhileTheMarkNamesIt() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let b = a.device()
    a.sync()
    #expect(committed(try b.runner.run(EndTurn(turn.coach, state: .interrupted))) != nil)
    b.sync()
    #expect(try Self.coachMessage(a, turn).state == .interrupted)

    let round = String(repeating: "A", count: 22)
    #expect(committed(try a.runner.run(BeginRound(message: turn.coach, callId: round, bytesBefore: 0))) != nil)
    #expect(committed(try a.runner.run(StreamTurnText(message: turn.coach, text: "On it."))) != nil)
    _ = try #require(committed(try Self.executor(a).run(Self.request("list_notes", [:]), on: turn.coach, seat: .bound)))
    let mark = try a.runner.read(Gym.scope, Mark.init)
    #expect(mark.turnId == turn.coach && mark.callId == round && mark.textBytesBeforeRound == 0 && !mark.roundIsStale)
    #expect(unchanged(try b.runner.run(StreamTurnText(message: turn.coach, text: "Elsewhere"))) != nil)

    #expect(committed(try a.runner.run(EndTurn(turn.coach, state: .completed, text: "On it."))) != nil)
    #expect(try a.runner.read(Gym.scope) { [try $0.device(Mark.turnKey), try $0.device(Mark.roundKey)] } == [nil, nil])
    #expect(try Self.executor(a).run(Self.request("list_notes", [:], callId: "call-2"), on: turn.coach, seat: .bound).refusal
      == .other(Refused(Gym.Codes.messageFinal, subject: turn.coach.ref, path: .predicted)))
    a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty && b.notices(GymRefusal.self).isEmpty)
    let ended = try #require(try b.stored(CoachMessage.self).first { $0.id == turn.coach })
    #expect(ended.state == .completed && ended.text == "On it." && ended.calls.map(\.callId) == ["call-1"])
  }

  // Coach engine §5: the mark lets go of a turn only by its end. A question asked while the mark still names a turn its
  // writer has not ended ends that turn `interrupted`, keeping its text and its round's row gone, in the open's own
  // transaction; a mark naming a turn that ended, or another replica's, is replaced and its turn left as it stands.
  @Test func aQuestionWhileTheMarkNamesARunningTurnEndsThatTurnFirst() throws {
    let a = Self.phone()
    let left = try Self.open(a)
    #expect(committed(try a.runner.run(StreamTurnText(message: left.coach, text: "Half"))) != nil)
    #expect(committed(try a.runner.run(BeginRound(message: left.coach, callId: String(repeating: "A", count: 22), bytesBefore: 4))) != nil)
    let next = try Self.open(a, "And now?")
    let interrupted = try Self.coachMessage(a, left)
    #expect(interrupted.state == .interrupted && interrupted.text == "Half" && interrupted.receipt?.json == ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": []])
    #expect(try a.runner.read(Gym.scope) { [try $0.device(Mark.turnKey), try $0.device(Mark.roundKey)] } == [next.coach.json, nil])
    #expect(try Self.coachMessage(a, next).state == .running)

    #expect(committed(try a.runner.run(EndTurn(next.coach, state: .completed, text: "Done."))) != nil)
    let b = a.device()
    a.sync()
    let theirs = try #require(committed(try b.runner.run(OpenTurn(question: "From the other phone"))))
    _ = try Self.open(a, "Once more")
    #expect(try Self.coachMessage(a, next).state == .completed)
    b.sync(); a.sync()
    #expect(try b.runner.read(Gym.scope) { try $0.device(Mark.turnKey) } == theirs.coach.json)
    #expect(try a.stored(CoachMessage.self).first { $0.id == theirs.coach }?.state == .running)
    #expect(try a.notices(GymRefusal.self).isEmpty && b.notices(GymRefusal.self).isEmpty)
  }

  // Coach engine §5, a turn nobody ends: another device ends a running Coach message no write has reached for thirty
  // minutes by the server's clock, writing `interrupted` and nothing else; a millisecond short changes nothing, and the
  // writer's own mark keeps the message its own to end.
  @Test func aTurnNoWriteHasReachedForThirtyMinutesIsEndedByAnotherDevice() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    #expect(committed(try a.runner.run(StreamTurnText(message: turn.coach, text: "Half"))) != nil)
    let b = a.device()
    a.sync()
    let changedAt = try #require(try b.runner.read(Gym.scope) { try $0.confirmed(CoachMessage.self, turn.coach)?.ru })
    #expect(unchanged(try b.runner.run(InterruptStaleTurn(turn.coach, serverNow: changedAt + InterruptStaleTurn.turnStaleMs - 1))) == false)
    #expect(unchanged(try a.runner.run(InterruptStaleTurn(turn.coach, serverNow: changedAt + InterruptStaleTurn.turnStaleMs))) == false)
    #expect(committed(try b.runner.run(InterruptStaleTurn(turn.coach, serverNow: changedAt + InterruptStaleTurn.turnStaleMs))) == true)
    b.sync()
    for phone in [a, b] {
      let ended = try Self.coachMessage(phone, turn)
      #expect(ended.state == .interrupted && ended.text == "Half" && ended.receipt == nil)
    }
    #expect(unchanged(try b.runner.run(InterruptStaleTurn(turn.coach, serverNow: changedAt + 2 * InterruptStaleTurn.turnStaleMs))) == false)
    #expect(try a.notices(GymRefusal.self).isEmpty && b.notices(GymRefusal.self).isEmpty)
  }

  @Test func aQuestionPastTheBoundOrBlankIsRefused() throws {
    let a = Self.phone()
    let long = String(repeating: "x", count: CoachRules.maxQuestionBytes + 1)
    #expect(try a.runner.run(OpenTurn(question: long)).refusal
      == .invalid(Violation(rule: CoachRules.question, path: "text", reason: .tooLong(max: 8_000, unit: .bytes, measured: 8_001))))
    #expect(try a.runner.run(OpenTurn(question: " ")).refusal == .invalid(Violation(rule: CoachRules.question, path: "text", reason: .blank)))
    let picture = Picture(id: "picAAAAAAAAAAAA1", mediaType: "image/jpeg", localOnly: true)
    let photo = try #require(committed(try a.runner.run(OpenTurn(question: "", pictures: [picture]))))
    #expect(try a.stored(CoachThread.self).first { $0.id == photo.thread }?.title == "Photo")
    #expect(try a.stored(CoachMessage.self).first { $0.id == photo.lifter }?.pictures == [picture])
  }

  // An answer past the text's bound is held cut at it, between two characters, and `truncated` in the write that first
  // holds it cut; the turn ends `truncated` in the state it would have ended in.
  @Test func anAnswerPastItsBoundIsHeldCutBetweenTwoCharacters() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let long = String(repeating: "a", count: CoachRules.text.max - 1) + "éb"
    #expect(committed(try a.runner.run(StreamTurnText(message: turn.coach, text: long))) != nil)
    let streamed = try Self.coachMessage(a, turn)
    #expect([streamed.text.utf8.count, streamed.text.count { $0 != "a" }] == [CoachRules.text.max - 1, 0] && streamed.truncated)
    #expect(unchanged(try a.runner.run(StreamTurnText(message: turn.coach, text: long + "c"))) != nil)
    #expect(committed(try a.runner.run(EndTurn(turn.coach, state: .declined, text: long + "c"))) != nil)
    let ended = try Self.coachMessage(a, turn)
    #expect([ended.state.rawValue, String(ended.truncated), String(ended.text == streamed.text)] == ["declined", "true", "true"])
    #expect(try a.runner.read(Gym.scope) { [try $0.device(Mark.turnKey), try $0.device(Mark.roundKey)] } == [nil, nil])
  }

  // A text cut while it streamed stays `truncated` however its turn ends: from the text its record holds, as a recovery
  // whose round cannot be read ends it, or by the next question while the mark still names it.
  @Test(arguments: ["recovered", "asked again"])
  func aTextCutWhileItStreamedEndsTruncated(_ ending: String) throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    #expect(committed(try a.runner.run(StreamTurnText(message: turn.coach, text: String(repeating: "a", count: CoachRules.text.max) + "b"))) != nil)
    let streamed = try Self.coachMessage(a, turn)
    if ending == "recovered" {
      #expect(committed(try a.runner.run(BeginRound(message: turn.coach, callId: String(repeating: "A", count: 22),
                                                    bytesBefore: streamed.text.utf8.count))) != nil)
      #expect(committed(try a.runner.run(EndTurn(turn.coach, state: .interrupted, text: streamed.text))) != nil)
    } else {
      _ = try Self.open(a, "Again?")
    }
    let ended = try Self.coachMessage(a, turn)
    #expect([ended.state.rawValue, String(ended.text.utf8.count), String(ended.truncated)] == ["interrupted", String(CoachRules.text.max), "true"],
            "\(ending)")
  }

  // A turn whose own end its record refused ends `failed` all the same: its state alone, the text it holds kept, with the
  // mark cleared. A turn its writer ended is final, and a message no turn writes is refused gone.
  @Test func aTurnFailedAloneKeepsItsTextAndLetsGoOfTheMark() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    #expect(committed(try a.runner.run(StreamTurnText(message: turn.coach, text: "Half"))) != nil)
    #expect(committed(try a.runner.run(BeginRound(message: turn.coach, callId: String(repeating: "A", count: 22), bytesBefore: 4))) != nil)
    #expect(committed(try a.runner.run(FailTurn(turn.coach))) != nil)
    let failed = try Self.coachMessage(a, turn)
    #expect([failed.state.rawValue, failed.text, failed.receipt == nil ? "no receipt" : "receipt"] == ["failed", "Half", "no receipt"])
    #expect(try a.runner.read(Gym.scope) { [try $0.device(Mark.turnKey), try $0.device(Mark.roundKey)] } == [nil, nil])
    #expect(unchanged(try a.runner.run(FailTurn(turn.coach))) != nil)
    #expect(try a.runner.run(FailTurn(turn.lifter)).refusal == .gone(turn.lifter.ref, .predicted))
  }

  // The next question fails a turn the mark names whose calls this build cannot read, as `FailTurn` fails it, its state
  // alone: no receipt is derived from calls it cannot read.
  @Test func theNextQuestionFailsAMarkedTurnWhoseCallsDoNotRead() throws {
    let unreadable = try #require(try Contract.vectors("gym/domain/coach-conversation-actions.json")
      .first { $0.name == "a turn whose calls this build cannot read fails, its state alone" })
    var input = try unreadable.input.asObject()
    input["ids"] = ["thread00000002", "lifter00000002", "coach000000002"]
    let vector = Vector(file: unreadable.file, name: "the next question", input: .object(input), expect: .null)
    let decision = try ProductCorpus(CoachRules.book).decision(of: OpenTurn(question: "Again?"), vector,
                                                              result: { $0.coach.json }, refusal: \.form)
    let changes = try decision.member("decision").member("write").member("gesture").member("changes").asArray()
    #expect(changes.filter { $0["id"] == "coach000000001" } == [["op": "update", "t": "message", "id": "coach000000001", "f": ["state": "failed"]]])
  }

  // The write lands under the id its turn seeds, whatever the model named (G-7), in one gesture with its record.
  @Test func aWriteAndItsRecordLandInOneGesture() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let id = "\(turn.coach.record.string!)-1"
    let input: JSON = ["id": "x", "name": "Cable fly", "pattern": "isolation", "equipment": "cable", "stepKg": .null]
    let outcome = try Self.executor(a).run(Self.request("create_exercise", input), on: turn.coach, seat: .bound)
    #expect(try #require(outcome.receipt).ids == [RecordID(id), turn.coach.record])
    let expected: JSON = ["custom": true, "equipment": "cable", "id": .string(id), "name": "Cable fly", "pattern": "isolation", "stepKg": 2.5]
    #expect(committed(outcome) == .result(jcs: expected.jcs, sha256: SHA256Hex.of(expected.jcs)))
    #expect(try a.stored(Exercise.self).map(\.id) == [ID(RecordID(id))])
    let named: JSON = ["id": .string(id), "name": "Cable fly", "pattern": "isolation", "equipment": "cable", "stepKg": .null]
    #expect(try Self.coachMessage(a, turn).calls == [AbilityCall(callId: "call-1", name: "create_exercise", input: named, outcome: .ok,
                                                                 created: [RecordRef(type: Exercise.type, id: RecordID(id))])])
    a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(a.server.rows(Gym.scope, of: "acct-1").contains { $0.key.type == Exercise.type })
  }

  @Test func aRefusedCallWritesItsRecordAlone() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let executor = Self.executor(a)
    let gone = try executor.run(Self.request("last_time", ["exerciseId": "no-such-movement"]), on: turn.coach, seat: .bound)
    #expect(committed(gone) == .refused(.refused))
    #expect(try #require(gone.receipt).ids.count == 1)
    let malformed = try executor.run(Self.request("get_sessions", ["sessionIds": ["a"]], callId: "call-2"), on: turn.coach, seat: .bound)
    #expect(committed(malformed) == .refused(.invalidInput))
    let withheld = try executor.run(Self.request("log_set", [:], callId: "call-3"), on: turn.coach, seat: .bound)
    #expect(committed(withheld) == .refused(.notOffered))
    let share = try executor.run(Self.request("share_session", ["sessionId": "sesAAAAAAAAAAAA1"], callId: "call-4"), on: turn.coach, seat: .bound)
    #expect(committed(share) == .refused(.notOffered))
    let bound = Catalog(version: Catalog.gym.version, abilities: Catalog.gym.abilities.map { ability in
      Ability(name: ability.name, description: ability.description, kind: ability.kind, agent: ability.agent, seats: .bound, declared: ability.declared,
              strict: ability.strict, phrase: ability.phrase, input: ability.input, result: ability.result)
    })
    let note = RunAbility(Self.request("save_note", ["id": "x", "title": "Tone", "body": "Blunt."], callId: "call-5"), on: turn.coach, seat: .anon,
                          appBaseUrl: "https://windmill.works", catalog: bound)
    #expect(try committed(a.runner.run(note)) == .refused(.seatRequired))
    #expect(try a.stored(Note.self).isEmpty)
    let calls = try Self.coachMessage(a, turn).calls
    #expect(calls.map(\.outcome) == [.refused(.refused), .refused(.invalidInput), .refused(.notOffered), .refused(.notOffered), .refused(.seatRequired)])
    #expect(calls.map { $0.input == nil } == [false, true, true, true, true])
    #expect(CoachMessage.Receipt(of: calls).json == ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": []])
  }

  // The receipt counts by identity, and a call's record holds only the identities no earlier call of the turn holds.
  @Test func theReceiptCountsByIdentityAcrossCalls() throws {
    let a = Self.phone()
    let session = Session(id: ID("sesAAAAAAAAAAAA1"), startedAt: Instant(ms: 1_799_000_000_000), finishedAt: Instant(ms: 1_799_003_600_000), closedBy: "finish")
    try SeedLog.run(a, sessions: [session], sets: [])
    let turn = try Self.open(a)
    let executor = Self.executor(a)
    _ = try #require(committed(try executor.run(Self.request("list_exercises", [:]), on: turn.coach, seat: .bound)))
    let note = try executor.run(Self.request("save_note", ["id": "x", "title": "Tone", "body": "Blunt."], callId: "call-2"), on: turn.coach, seat: .bound)
    let id = JSON.string("\(turn.coach.record.string!)-1")
    let saved: JSON = ["saved": true, "note": ["id": id, "position": 0, "title": "Tone", "body": "Blunt."]]
    #expect(committed(note) == .result(jcs: saved.jcs, sha256: SHA256Hex.of(saved.jcs)))
    _ = try #require(committed(try executor.run(Self.request("list_sessions", Self.page, callId: "call-3"), on: turn.coach, seat: .bound)))
    _ = try #require(committed(try executor.run(Self.request("list_sessions", Self.page, callId: "call-4"), on: turn.coach, seat: .bound)))
    let calls = try Self.coachMessage(a, turn).calls
    #expect(calls.map(\.callId) == ["call-1", "call-2", "call-3", "call-4"])
    var once = ReadServed()
    once.saw(session: session)
    #expect(calls.map(\.read) == [.ids(.none), .ids(.none), .ids(once), .ids(.none)])
    #expect(CoachMessage.Receipt(of: calls).json
      == ["read": ["sets": 0, "sessions": 1, "weeks": 1], "results": [["t": "note", "id": id]]])
    var served = ReadServed()
    served.saw(week: 1_799_452_800_000)
    served.saw(week: 1_798_848_000_000)
    served.saw(week: 1_799_452_800_000)
    let twice = AbilityCall(callId: "x", name: "get_stats", input: nil, outcome: .ok, read: .ids(served))
    #expect(CoachMessage.Receipt(of: [twice, twice]).json == ["read": ["sets": 0, "sessions": 0, "weeks": 2], "results": []])
    #expect(ReadServed.week(of: Instant(ms: 1_789_740_800_000)) == 1_789_344_000_000)
  }

  @Test func aCallPastTheCallsBoundLosesItsInput() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let executor = Self.executor(a)
    let cursor: JSON = ["before": 1, "beforeId": .string(String(repeating: "x", count: 20_000)), "limit": 20]
    let first = try executor.run(Self.request("list_sessions", cursor), on: turn.coach, seat: .bound)
    #expect(committed(first) != nil)
    let second = try executor.run(Self.request("list_sessions", cursor, callId: "call-2"), on: turn.coach, seat: .bound)
    #expect(committed(second) != nil)
    let recorded = try Self.coachMessage(a, turn).calls
    #expect(recorded.map(\.outcome) == [.ok, .ok] && recorded[0].input == cursor && recorded[1].input == nil)
    #expect(try Self.coachMessage(a, turn).callsBytes <= CoachRules.maxCallsBytes)
  }

  // Coach §4.3 step 2: a result past TOOL_RESULT_BYTES is refused before anything commits — the routine is not created, its
  // record carries the refusal alone — and three workouts of sixty sets the phone cannot send count nothing on the
  // receipt, where one workout it can send counts every row.
  @Test func aResultPastItsBoundIsRefusedBeforeItsWriteCommits() throws {
    let a = Self.phone()
    let sessions = (0..<3).map { n in
      Session(id: ID(RecordID("ses" + Self.digits(n))), startedAt: Instant(ms: 1_700_000_000_000 + Int64(n) * 7 * 86_400_000),
              finishedAt: Instant(ms: 1_700_003_600_000 + Int64(n) * 7 * 86_400_000), closedBy: "finish")
    }
    var sets: [TrainingSet] = []
    let exerciseId = ID<Exercise>("bench-press")
    for (workout, session) in sessions.enumerated() {
      for n in 0..<60 {
        let id = ID<TrainingSet>(RecordID("set" + Self.digits(workout * 100 + n)))
        let completedAt = Instant(ms: session.startedAt.ms + 60_000 * Int64(n + 1))
        sets.append(TrainingSet(id: id, sessionId: session.id, exerciseId: exerciseId, weightKg: 60, reps: 5,
                                completedAt: completedAt, setNumber: n + 1))
      }
    }
    try SeedLog.run(a, sessions: sessions, sets: sets)
    let turn = try Self.open(a)
    let executor = Self.executor(a)
    let ramp: [JSON] = (0..<20).map { ["reps": JSON(1 + $0), "weightKg": .of(Double($0) * 2.5)] }
    let entries: [JSON] = (0..<50).map { ["exerciseId": "bench-press", "sets": .array(ramp), "restSeconds": JSON(15 + $0)] }
    let input: JSON = ["id": .string("\(turn.coach.record.string!)-1"), "name": "Ramp", "position": 0, "entries": .array(entries)]
    let routine = try executor.run(Self.request("create_routine", input), on: turn.coach, seat: .bound)
    #expect(committed(routine) == .refused(.resultTooLarge))
    #expect(try a.stored(Routine.self).isEmpty)
    #expect(try Self.coachMessage(a, turn).calls == [AbilityCall(callId: "call-1", name: "create_routine", input: input, outcome: .refused(.resultTooLarge))])
    let three = try executor.run(Self.request("get_sessions", ["sessionIds": .array(sessions.map(\.id.json)), "review": false], callId: "call-2"),
                                 on: turn.coach, seat: .bound)
    #expect(committed(three) == .refused(.resultTooLarge))
    #expect(try Self.coachMessage(a, turn).calls.last?.read == .ids(.none))
    #expect(CoachMessage.Receipt(of: try Self.coachMessage(a, turn).calls).json == ["read": ["sets": 0, "sessions": 0, "weeks": 0], "results": []])
    let one = try executor.run(Self.request("get_session", ["sessionId": sessions[0].id.json, "review": false], callId: "call-3"), on: turn.coach, seat: .bound)
    guard case .result(let jcs, _)? = committed(one) else { Issue.record("one workout of sixty sets is within the bound"); return }
    #expect(jcs.count <= CoachRules.maxResultBytes)
    #expect(CoachMessage.Receipt(of: try Self.coachMessage(a, turn).calls).json == ["read": ["sets": 60, "sessions": 1, "weeks": 1], "results": []])
  }

  // Coach §9.2 on the calls bound: a read the calls have no room for is recorded as counts alone, never refused, and the
  // receipt sums the counts with the identities under `truncated`; a read of rows an earlier call holds records nothing new.
  @Test func aReadPastTheCallsBoundIsRecordedAsCountsAndTheReceiptSaysSo() throws {
    let served = { (workout: Int) -> ReadServed in
      var read = ReadServed()
      let startedAt = Instant(ms: 1_700_000_000_000 + Int64(workout) * 7 * 86_400_000)
      let session = Session(id: ID(RecordID("ses" + Self.digits(workout))), startedAt: startedAt, finishedAt: Instant(ms: startedAt.ms + 3_600_000), closedBy: "finish")
      read.saw(session: session)
      for n in 0..<600 {
        read.saw(set: TrainingSet(id: ID(RecordID("set" + Self.digits(workout * 600 + n))), sessionId: session.id, exerciseId: ID("bench-press"), weightKg: 60,
                                  reps: 5, completedAt: startedAt, setNumber: n + 1))
      }
      return read
    }
    var message = CoachMessage(id: ID("turnAAAAAAAAAAA1"), threadId: ID("thrdAAAAAAAAAAA1"), role: .coach, replica: "rp_00000000000000000000000000000001", at: Self.now)
    for workout in 0..<3 {
      let call = AbilityCall(callId: "call-\(workout)", name: "get_session", input: ["sessionId": .string("ses" + Self.digits(workout))], outcome: .ok,
                             read: .ids(served(workout)))
      message.calls.append(try #require(message.recorded(call)))
    }
    #expect(message.calls.map(\.read) == [.ids(served(0)), .ids(served(1)), .counts(ReadTally(sets: 600, sessions: 1, weeks: 1))])
    #expect(message.calls.map { $0.input == nil } == [false, false, true] && message.callsBytes <= CoachRules.maxCallsBytes)
    #expect(try AbilityCall(json: message.calls[2].json) == message.calls[2])
    let again = AbilityCall(callId: "call-3", name: "get_session", input: ["sessionId": "ses0000000000000"], outcome: .ok, read: .ids(served(0)))
    #expect(message.recorded(again) == again.read(.ids(.none)))
    #expect(CoachMessage.Receipt(of: message.calls).json == ["read": ["sets": 1800, "sessions": 3, "weeks": 3], "results": [], "truncated": true])
  }

  static func digits(_ n: Int) -> String { String(repeating: "0", count: 13 - String(n).count) + String(n) }

  // The calls are steered to the byte where a write's record fits only without the id it would create: that call is
  // refused `coach-turn-volume`, recorded so, and writes nothing; the next cannot be recorded at all and is refused as
  // the message's own bound, writing nothing.
  @Test func aTurnPastItsCallsBoundRefusesVolumeThenRecordsNothing() throws {
    let a = Self.phone()
    let turn = try Self.open(a)
    let executor = Self.executor(a)
    _ = try #require(committed(try executor.run(Self.request("list_sessions", Self.page, callId: "fill-1"), on: turn.coach, seat: .bound)))
    let current = try Self.coachMessage(a, turn).callsBytes
    let created = RecordRef(type: Exercise.type, id: RecordID("\(turn.coach.record.string!)-1"))
    let trimmed = AbilityCall(callId: "fill-3", name: "create_exercise", input: nil, outcome: .ok, created: [created]).json.jcs.count
    let bare = AbilityCall(callId: "fill-3", name: "create_exercise", input: nil, outcome: .refused(.volume)).json.jcs.count
    try #require(bare < trimmed)
    let target = CoachRules.maxCallsBytes - 1 - bare - (trimmed - bare) / 2
    let steering = AbilityCall(callId: "fill-2", name: "list_sessions", input: ["before": 1, "beforeId": "", "limit": 20], outcome: .ok).json.jcs.count
    let cursor: JSON = ["before": 1, "beforeId": .string(String(repeating: "x", count: target - current - 1 - steering)), "limit": 20]
    _ = try #require(committed(try executor.run(Self.request("list_sessions", cursor, callId: "fill-2"), on: turn.coach, seat: .bound)))
    #expect(try Self.coachMessage(a, turn).callsBytes == target)

    let exercise: JSON = ["id": "x", "name": "Cable fly", "pattern": "isolation", "equipment": "cable", "stepKg": .null]
    let volume = try executor.run(Self.request("create_exercise", exercise, callId: "fill-3"), on: turn.coach, seat: .bound)
    #expect(committed(volume) == .refused(.volume))
    #expect(try a.stored(Exercise.self).isEmpty)
    #expect(try Self.coachMessage(a, turn).calls.last == AbilityCall(callId: "fill-3", name: "create_exercise", input: nil, outcome: .refused(.volume)))
    #expect(try Self.coachMessage(a, turn).callsBytes <= CoachRules.maxCallsBytes)
    let unrecorded = try executor.run(Self.request("list_sessions", Self.page, callId: "fill-4"), on: turn.coach, seat: .bound)
    #expect(unrecorded.refusal == .other(Refused(.tooLarge, subject: turn.coach.ref, path: .predicted)))
    #expect(try Self.coachMessage(a, turn).calls.map(\.callId) == ["fill-1", "fill-2", "fill-3"])
  }
}

// The log seeded whole: every closed session imported with its sets, at the instants given.
enum SeedLog {
  static func run(_ a: Harness, sessions: [Session], sets: [TrainingSet]) throws {
    for session in sessions {
      let imported = sets.filter { $0.sessionId == session.id }.map {
        ImportedSet(id: $0.id, exerciseId: $0.exerciseId, weightKg: $0.weightKg, reps: $0.reps, completedAt: $0.completedAt)
      }
      let finishedAt = try #require(session.finishedAt)
      _ = try #require(committed(try a.runner.run(ImportSession(id: session.id, startedAt: session.startedAt, finishedAt: finishedAt, sets: imported))))
    }
  }
}
