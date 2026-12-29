import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// The replica executor (Coach engine D-6, gym Coach on the AI service §4.2): one ability call of a turn, run on this
// phone's replica as one gesture that re-checks the call's shape and bounds, commits the ability's writes and records the
// call on the Coach message, or, when the call is refused, records the refusal alone.

// One call as the model made it: the round that delivered it, its id, the ability's name and the input, in the model's own
// words. The shared vectors run calls that name no round, as records written before rounds hold them (`CallIdentity`).
public struct AbilityRequest: Sendable, Equatable {
  // gym Coach G-7: the abilities that create a record, and the type each creates. The turn names the record, never the
  // model (`RunAbility.ordinal`).
  public static let creates: [String: String] = [
    "create_routine": Routine.type, "create_exercise": Exercise.type, "save_note": Note.type,
    "propose_routine_change": Proposal.type, "propose_routine_removal": Proposal.type, "propose_workout_change": WorkoutProposal.type,
  ]

  public let round: String?
  public let callId: String
  public let name: String
  public let input: JSON

  public init(round: String? = nil, callId: String, name: String, input: JSON) {
    precondition(round.map(CallIdentity.names(round:)) ?? true, "a call's round is named by the AI service's callId")
    self.round = round
    self.callId = callId
    self.name = name
    self.input = input
  }

  public var identity: CallIdentity { CallIdentity(round: round, callId: callId) }

  public func input(_ input: JSON) -> AbilityRequest { AbilityRequest(round: round, callId: callId, name: name, input: input) }
}

// What the phone posts for a call (Coach §6.4): the result's canonical bytes with their digest, or the code it refused with.
public enum AbilityOutcome: Sendable, Equatable {
  case result(jcs: [UInt8], sha256: String)
  case refused(AbilityRefusal)
}

public struct AbilityExecutor: Sendable {
  // Shares are server records: the host calls the Share door for them, and never sends one here (§4.3).
  public static let serverRun: Set<String> = ["share_session", "share_log", "revoke_share"]

  let runner: ActionRunner
  let appBaseUrl: String

  public init(runner: ActionRunner, appBaseUrl: String) {
    self.runner = runner
    self.appBaseUrl = appBaseUrl
  }

  // The call's outcome, committed with its record on the Coach message; a refusal here means the message is not this
  // replica's Coach message while its writer answers it, or holds calls or a receipt this build cannot read, which no
  // call's record may be written over: nothing was recorded and the turn is over.
  public func run(_ request: AbilityRequest, on message: ID<CoachMessage>, seat: Seat) throws -> Outcome<AbilityOutcome, GymRefusal> {
    try runner.run(RunAbility(request, on: message, seat: seat, appBaseUrl: appBaseUrl))
  }

  // A share the host ran through the Share door, recorded on the Coach message as a call the replica ran.
  public func record(share request: AbilityRequest, answered outcome: AbilityOutcome, on message: ID<CoachMessage>) throws
    -> Outcome<AbilityOutcome, GymRefusal>
  {
    try runner.run(RecordShareCall(request, on: message, answered: outcome))
  }
}

// MARK: - One call as an action

// Any ability as a decider the run composes: its load and its decision, each over the loaded value it declares.
struct AbilityRun: Sendable {
  let load: @Sendable (Reader) throws -> Any
  let decide: @Sendable (Any, IDSource) -> Decision<AbilityAnswer, GymRefusal>

  init<D: Decider>(_ decider: D) where D.Result == AbilityAnswer, D.Refusal == GymRefusal {
    load = { try decider.load($0) }
    decide = { loaded, ids in decider.decision(loaded as! D.Loaded, ids: ids) }
  }
}

public struct RunAbility: Action {
  public struct Loaded {
    let message: CoachMessage?
    let own: Bool
    let gate: Gate?
    let ability: Any?
    let moment: Moment
  }

  // The call as the ability reads it, its new record named from the turn: run, or refused before any rule reads the
  // store, recording the input it holds unless it is nested past what a record can hold.
  enum Gate {
    case run(AbilityRequest, AbilityRun)
    case refuse(AbilityRequest, AbilityRefusal, recorded: JSON?)
  }

  let request: AbilityRequest
  let message: ID<CoachMessage>
  let appBaseUrl: String
  let admission: AbilityRefusal?

  public init(_ request: AbilityRequest, on message: ID<CoachMessage>, seat: Seat, appBaseUrl: String, catalog: Catalog = .gym) {
    self.request = request
    self.message = message
    self.appBaseUrl = appBaseUrl
    admission = RunAbility.admit(request, seat: seat, catalog: catalog)
  }

  public var scope: ScopeRef { Gym.scope }

  public func load(_ read: Reader) throws -> Loaded {
    let coach = try read.repository(CoachMessage.self).find(message, in: .drawn)
    guard let coach, try coach.writersOwn(replica: read.replica, mark: Mark(read)) else {
      return Loaded(message: coach, own: false, gate: nil, ability: nil, moment: read.moment)
    }
    guard !coach.malformed else { return Loaded(message: coach, own: true, gate: nil, ability: nil, moment: read.moment) }
    let gate = try admission.map { Gate.refuse(request, $0, recorded: nil) } ?? gate(on: coach)
    guard case .run(_, let ability) = gate else { return Loaded(message: coach, own: true, gate: gate, ability: nil, moment: read.moment) }
    return Loaded(message: coach, own: true, gate: gate, ability: try ability.load(read), moment: read.moment)
  }

  public func decide(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<AbilityOutcome, GymRefusal> {
    guard let coach = loaded.message, coach.role == .coach else { return .refuse(.gone(message.ref, .predicted)) }
    guard loaded.own else { return .refuse(.messageFinal(message)) }
    guard !coach.malformed, let gate = loaded.gate else { return .refuse(.messageUnreadable(message)) }
    switch gate {
    case .refuse(let request, let code, let recorded):
      return try Self.refusing(request, code, input: recorded, on: coach, at: loaded.moment)
    case .run(let request, let ability):
      guard let value = loaded.ability else { preconditionFailure("an admitted call loaded nothing") }
      switch ability.decide(value, ids) {
      case .refuse(let refusal): return try Self.refusing(request, AbilityRefusal(refusal), input: request.input, on: coach, at: loaded.moment)
      case .unchanged(let answer): return try Self.answering(request, answer, plan: Plan(), on: coach, at: loaded.moment)
      case .write(let plan, let answer): return try Self.answering(request, answer, plan: plan, on: coach, at: loaded.moment)
      }
    }
  }

  // gym Coach §5 on the device: G-1 offered, G-2 the seat, the server's own abilities, G-3 the shape at every depth. The
  // code it refuses with, or nil for a call the gate admits.
  static func admit(_ request: AbilityRequest, seat: Seat, catalog: Catalog) -> AbilityRefusal? {
    guard let ability = catalog.ability(named: request.name), ability.agent != .withheld, ability.declared,
          !AbilityExecutor.serverRun.contains(request.name) else { return .notOffered }
    guard ability.admits(seat) else { return .seatRequired }
    guard JSONSchema(ability.input).fault(in: request.input) == nil else { return .invalidInput }
    return nil
  }

  // gym Coach G-7, as the server's gate seeds: every admitted call that mints a record takes the next turn-wide ordinal,
  // whatever its outcome, so a call refused by its rule still holds its number. A call run again under its identity keeps
  // the place an admitted first run holds, and with it its ordinal; one whose first run the gate refused takes the next.
  static func ordinal(on turn: CoachMessage, of call: CallIdentity) -> Int {
    let slot = turn.calls.firstIndex { $0.identity == call && $0.admitted }
    let before = slot.map { Array(turn.calls[..<$0]) } ?? turn.calls.filter { $0.identity != call }
    return 1 + before.count { AbilityRequest.creates[$0.name] != nil && $0.admitted }
  }

  // The admitted call's input as the ability reads it: the record it mints named from the turn, then the bounds the
  // schema cannot state, the depth a record can hold, and the ability's decider from that input. The server's own codes
  // for an input past a bound beyond the schema, which its tool refuses as malformed: `invalid-arguments`.
  func gate(on turn: CoachMessage) throws -> Gate {
    var seeded = request
    if let type = AbilityRequest.creates[request.name], case .object(var input) = request.input,
       let registered = Gym.registry.type(type), let seed = turn.id.record.string {
      input["id"] = .string(try SeededID(seed: seed, ordinal: Self.ordinal(on: turn, of: request.identity), for: registered).id)
      seeded = request.input(.object(input))
    }
    guard seeded.input.depth <= CoachRules.maxInputDepth else { return .refuse(seeded, .invalidArguments, recorded: nil) }
    if let bounds = Self.argumentBounds[seeded.name], bounds.fault(in: seeded.input) != nil {
      return .refuse(seeded, .invalidArguments, recorded: seeded.input)
    }
    do {
      return .run(seeded, try Self.decider(for: seeded, appBaseUrl: appBaseUrl))
    } catch {
      return .refuse(seeded, .invalidArguments, recorded: seeded.input)
    }
  }

  static func refusing(_ request: AbilityRequest, _ code: AbilityRefusal, input: JSON?, on coach: CoachMessage, at moment: Moment)
    throws(Violation) -> Decision<AbilityOutcome, GymRefusal>
  {
    try recording(AbilityCall(round: request.round, callId: request.callId, name: request.name, input: input, outcome: .refused(code)),
                  answering: .refused(code), plan: Plan(), on: coach, at: moment)
  }

  // gym Coach §4.2, §6.4: the result as the model reads it, with the tally of what the call served when it served
  // anything, measured before anything commits; past `TOOL_RESULT_BYTES` the call is refused `result-too-large`, its
  // writes dropped, so no result the turn cannot send is ever written.
  static func answering(_ request: AbilityRequest, _ answer: AbilityAnswer, plan: Plan, on coach: CoachMessage, at moment: Moment)
    throws(Violation) -> Decision<AbilityOutcome, GymRefusal>
  {
    var payload = answer.payload
    if !answer.served.isEmpty, case .object(var members) = payload {
      members["read"] = answer.served.tally.json
      payload = .object(members)
    }
    let bytes = payload.jcs
    guard bytes.count <= CoachRules.maxResultBytes else { return try refusing(request, .resultTooLarge, input: request.input, on: coach, at: moment) }
    let call = AbilityCall(round: request.round, callId: request.callId, name: request.name, input: request.input, outcome: .ok,
                           created: answer.created, read: .ids(answer.served))
    return try recording(call, answering: .result(jcs: bytes, sha256: SHA256Hex.of(bytes)), plan: plan, on: coach, at: moment)
  }

  // The call on the Coach message, in the same gesture as the ability's writes (kit §9.3), in the fullest form the
  // message's calls hold (`CoachMessage.recorded`): refused `coach-turn-volume`, writes dropped, when only a bare record
  // fits the bound; and refused unrecorded, as the message's own bound, when not even that fits. Calls hold no U+0000, so
  // an input that does records without itself. A call run again under an identity the message already holds keeps one
  // record: this run's, holding every id either run created, in the first's place when the gate admitted the first, and
  // last otherwise, as its ordinal stands. A first record that answered stands when this run was refused, and one the
  // gate admitted stands when this run's was not, so no admitted call ever gives up its ordinal.
  static func recording(_ call: AbilityCall, answering outcome: AbilityOutcome, plan: Plan, on coach: CoachMessage, at moment: Moment)
    throws(Violation) -> Decision<AbilityOutcome, GymRefusal>
  {
    let found = coach.calls.firstIndex { $0.identity == call.identity }
    let prior = found.map { coach.calls[$0] }
    let answered = prior?.outcome == .ok
    if answered && call.outcome != .ok || prior?.admitted == true && !call.admitted { return .unchanged(outcome) }
    var others = coach
    others.calls = coach.calls.enumerated().filter { $0.offset != found }.map(\.element)
    var created: [RecordRef] = []
    for ref in (prior?.created ?? []) + call.created where !created.contains(ref) { created.append(ref) }
    let whole = AbilityCall(round: call.round, callId: call.callId, name: call.name, input: call.input, outcome: call.outcome, created: created,
                            read: call.read)
    let storable = whole.input?.firstNul(at: Path("input")) == nil ? whole : whole.input(nil)
    guard let recorded = others.recorded(storable) else { return .refuse(GymRefusal(Refused(.tooLarge, subject: coach.id.ref, path: .predicted))) }
    let fits = recorded.outcome == storable.outcome
    if answered && !fits { return .unchanged(.refused(.volume)) }
    var next = others
    next.calls.insert(recorded, at: prior?.admitted == true ? found! : others.calls.endIndex)
    if next.calls == coach.calls && plan.isEmpty { return .unchanged(outcome) }
    var written = fits ? plan : Plan()
    written.update(try Valid(next, fields: ["calls"], at: moment), fields: ["calls"])
    return .write(written, fits ? outcome : .refused(.volume))
  }

  // The bounds a provider's strict mode cannot state (gym Coach on the AI service §3, R-11), held by each ability's rule
  // and refused `invalid-arguments` before any rule reads the store: the shapes `catalog/2` stated, in its own words.
  static let argumentBounds: [String: JSONSchema] = {
    let lines: JSON = ["maxItems": 50, "items": ["properties": ["restSeconds": ["minimum": 15, "maximum": 900],
                                                                "sets": ["maxItems": 20, "items": ["properties": ["reps": ["minimum": 1, "maximum": 100]]]]]]]
    let ids: JSON = ["maxItems": 50, "uniqueItems": true, "items": ["maxLength": 128]]
    let position: JSON = ["minimum": .of(RoutineRules.position.min), "maximum": .of(RoutineRules.position.max)]
    let bounds: [String: JSON] = [
      "list_sessions": ["properties": ["before": ["minimum": 1, "maximum": JSON(SessionRules.maxInstantMs)],
                                       "limit": ["minimum": 1, "maximum": JSON(LogRead.maxPage)]]],
      "get_sessions": ["properties": ["sessionIds": ids]],
      "get_last_times": ["properties": ["exerciseIds": ids]],
      "create_exercise": ["properties": ["name": ["maxLength": 240]]],
      "create_routine": ["properties": ["entries": lines, "name": ["maxLength": 240], "position": position]],
      "propose_routine_change": ["properties": ["entries": lines, "removes": ids, "name": ["maxLength": 240], "summary": ["maxLength": 400]]],
      "propose_routine_removal": ["properties": ["summary": ["maxLength": 400]]],
      "propose_workout_change": ["properties": ["entries": lines, "removes": ids, "summary": ["maxLength": 400]]],
    ]
    return bounds.mapValues(JSONSchema.init)
  }()

  static func decider(for request: AbilityRequest, appBaseUrl: String) throws -> AbilityRun {
    let f = try Fields(request.input)
    switch request.name {
    case "list_routines": return AbilityRun(ProgramRead(routineId: try f.optionalRef("routineId", Routine.self)))
    case "list_exercises": return AbilityRun(CatalogueRead())
    case "list_sessions":
      let beforeId = try f.optionalString("beforeId")
      guard beforeId == nil || !f.isAbsent("before") else { throw DecodeError(type: "list_sessions", field: "beforeId", reason: "without before") }
      return AbilityRun(LogRead(.sessions(before: try f.optionalInstant("before") ?? Instant(ms: SessionRules.maxInstantMs), beforeId: beforeId ?? "",
                                       limit: min(LogRead.maxPage, try f.optionalInt("limit") ?? LogRead.defaultPage))))
    case "get_session": return AbilityRun(LogRead(.session(try f.ref("sessionId", Session.self), review: try f.bool("review", default: false))))
    case "get_sessions":
      return AbilityRun(LogRead(.workouts(try f.json("sessionIds")!.asArray().map { ID(RecordID(try $0.asString())) }, review: try f.bool("review", default: false))))
    case "last_time": return AbilityRun(LogRead(.lastTime(try f.ref("exerciseId", Exercise.self))))
    case "get_last_times": return AbilityRun(LogRead(.lastTimes(try f.json("exerciseIds")!.asArray().map { ID(RecordID(try $0.asString())) })))
    case "get_stats": return AbilityRun(LogRead(.stats(try f.optionalRef("exerciseId", Exercise.self))))
    case "list_notes": return AbilityRun(NotesRead())
    case "list_bodyweight": return AbilityRun(BodyweightRead(from: try f.optionalString("from"), to: try f.optionalString("to")))
    case "create_routine":
      return AbilityRun(CreateRoutineCall(Routine(id: try given("id", f, Routine.self), name: try f.string("name"), position: try f.int("position"),
                                               entries: try f.list("entries", of: RoutineEntry.self))))
    case "create_exercise":
      let equipment = try f.string("equipment")
      return AbilityRun(CreateExerciseCall(Exercise(id: try given("id", f, Exercise.self), name: try f.string("name"), pattern: try f.string("pattern"),
                                                 equipment: equipment, stepKg: try f.optionalDouble("stepKg") ?? ExerciseRules.defaultStepKg(equipment: equipment))))
    case "save_note":
      let note = Note(id: try given("id", f, Note.self), title: try f.string("title"), body: try f.string("body"))
      try checkNote(title: note.title, body: note.body)
      return AbilityRun(SaveNoteAbility(note))
    case "edit_note":
      let title = try f.optionalString("title")
      let body = try f.optionalString("body")
      guard title != nil || body != nil else { throw DecodeError(type: Note.type, field: "title", reason: "an edit that names no text") }
      try checkNote(title: title, body: body)
      return AbilityRun(EditNoteAbility(id: try f.ref("id", Note.self), title: title, body: body))
    case "delete_note": return AbilityRun(DeleteNoteAbility(try f.ref("id", Note.self)))
    case "propose_routine_change":
      let proposing = ProposeRoutine(id: try given("id", f, Proposal.self), routineId: try f.ref("routineId", Routine.self),
                                     name: try f.optionalString("name"), entries: try f.list("entries", of: RoutineEntry.self),
                                     summary: try f.string("summary", default: ""))
      return AbilityRun(ProposeRoutineCall(proposing, removes: try removes(f), appBaseUrl: appBaseUrl))
    case "propose_routine_removal":
      let proposing = ProposeRoutine(id: try given("id", f, Proposal.self), routineId: try f.ref("routineId", Routine.self), name: nil, entries: [],
                                     summary: try f.string("summary", default: ""), removing: true)
      return AbilityRun(ProposeRoutineCall(proposing, removes: nil, appBaseUrl: appBaseUrl))
    case "propose_workout_change":
      let proposing = ProposeWorkout(id: try given("id", f, WorkoutProposal.self), sessionId: try f.ref("sessionId", Session.self),
                                     entries: try f.list("entries", of: RoutineEntry.self), summary: try f.string("summary", default: ""))
      return AbilityRun(ProposeWorkoutCall(proposing, removes: try removes(f)))
    default: throw DecodeError(type: request.name, field: "name", reason: "no replica ability")
    }
  }

  // The server's note bounds, its tool's `invalid-arguments`: a blank title, a title past 60 code points or a body past 500
  // UTF-8 bytes, both measured after the trim, the same measures NoteRules keep. What the store refuses beyond them (ten
  // notes, a taken id, a note that is not there) stays `refused`.
  static func checkNote(title: String?, body: String?) throws {
    do {
      if let title { _ = try NoteRules.title.apply(title, at: "title") as String }
      if let body { _ = try NoteRules.body.apply(body, at: "body") as String }
    } catch let violation as Violation {
      throw DecodeError(type: Note.type, field: violation.path.text, reason: "past the note's bounds")
    }
  }

  static func removes(_ f: Fields) throws -> [ID<Exercise>] {
    try f.json("removes")!.asArray().map { ID(RecordID(try $0.asString())) }
  }

  // Coach G-7, kit §4 "given": the id the turn minted for the call's new record, in the shape the registry admits.
  static func given<E: Entity>(_ field: String, _ f: Fields, _ type: E.Type) throws -> ID<E> {
    let id = try f.string(field)
    guard let pattern = Gym.registry.type(E.type)?.idPattern, pattern.matches(id) else {
      throw DecodeError(type: E.type, field: field, reason: "not an id the registry admits")
    }
    return ID(RecordID(id))
  }
}

// A share the host ran through the Share door (gym Coach on the AI service §4.3), recorded on the Coach message as the
// executor records a call: the door made the server's record, so the call creates none here.
public struct RecordShareCall: Action {
  public struct Loaded {
    let message: CoachMessage?
    let own: Bool
    let moment: Moment
  }

  let request: AbilityRequest
  let message: ID<CoachMessage>
  let outcome: AbilityOutcome

  public init(_ request: AbilityRequest, on message: ID<CoachMessage>, answered outcome: AbilityOutcome) {
    precondition(AbilityExecutor.serverRun.contains(request.name), "only a share runs through the door")
    self.request = request
    self.message = message
    self.outcome = outcome
  }

  public var scope: ScopeRef { Gym.scope }

  public func load(_ read: Reader) throws -> Loaded {
    let coach = try read.repository(CoachMessage.self).find(message, in: .drawn)
    return Loaded(message: coach, own: try coach?.writersOwn(replica: read.replica, mark: Mark(read)) == true, moment: read.moment)
  }

  public func decide(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<AbilityOutcome, GymRefusal> {
    guard let coach = loaded.message, coach.role == .coach else { return .refuse(.gone(message.ref, .predicted)) }
    guard loaded.own else { return .refuse(.messageFinal(message)) }
    guard !coach.malformed else { return .refuse(.messageUnreadable(message)) }
    let ended: AbilityCall.Outcome = switch outcome {
    case .result: .ok
    case .refused(let code): .refused(code)
    }
    return try RunAbility.recording(AbilityCall(round: request.round, callId: request.callId, name: request.name, input: request.input,
                                                outcome: ended), answering: outcome, plan: Plan(), on: coach, at: loaded.moment)
  }
}
