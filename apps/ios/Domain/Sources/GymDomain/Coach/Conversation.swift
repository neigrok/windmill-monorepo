import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// A Coach conversation as the engine holds it (Coach §9.1): a thread and its messages, the pictures they carry, the record
// of every ability call a turn ran on the Coach message, and the receipt that derives from those calls (§9.2).

public struct CoachThread: ProductEntity, Writable, Removable, Equatable {
  public static let type = Gym.Types.thread
  public static let scope = Gym.scope
  public static let heldRemoval = false

  public let id: ID<CoachThread>
  public var title: String

  public init(id: ID<CoachThread>, title: String) {
    self.id = id
    self.title = title
  }

  public init(_ r: Fields) throws(DecodeError) {
    self.init(id: ID(r.id), title: try r.string("title", default: ""))
  }

  public var fields: [String: JSON] { ["title": .string(title)] }

  public static let checks: [Check<CoachThread>] = [
    Check("title") { t, _ in t.title = try CoachRules.title.apply(t.title, at: "title") },
  ]
}

// The states of a Coach message, in the registry's rank: a terminal state beats running, and a writer's terminal state
// beats another device's interrupted.
public enum MessageState: String, Sendable, CaseIterable, Equatable {
  case running, interrupted, completed, declined, failed, stopped

  public var rank: Int {
    switch self {
    case .running: 0
    case .interrupted: 1
    case .completed, .declined, .failed, .stopped: 2
    }
  }

  public var isTerminal: Bool { self != .running }
  public var isWritersTerminal: Bool { rank == 2 }

  // A turn that ended so is told to the model with the next question, whether or not Coach finished it. A declined one is
  // not: the provider declines a conversation that still holds it.
  public var isRemembered: Bool {
    switch self {
    case .completed, .failed, .stopped, .interrupted: true
    case .running, .declined: false
    }
  }
}

// A picture on a message: its id in the store, or on the phone that sent it when `localOnly` (Coach §9.3).
public struct Picture: ValueObject, Equatable {
  public let id: String
  public let mediaType: String
  public let localOnly: Bool

  public init(id: String, mediaType: String, localOnly: Bool = false) {
    self.id = id
    self.mediaType = mediaType
    self.localOnly = localOnly
  }

  public init(_ f: Fields) throws(DecodeError) {
    self.init(id: try f.string("id"), mediaType: try f.string("mediaType"), localOnly: try f.bool("localOnly", default: false))
  }

  // The device row a picture kept on this phone sits in.
  public static func rowKey(_ id: String) -> String { "picture:" + id }

  public var json: JSON {
    .object(omittingNil: ["id": .string(id), "mediaType": .string(mediaType), "localOnly": localOnly ? true : nil])
  }

  // The id is one the registry admits in the `picture:<id>` row key, `^[A-Za-z0-9_-]{8,64}$`.
  public func validated(at path: Path) throws(Violation) -> Picture {
    let id = try CoachRules.pictureId.apply(id, at: path + "id")
    guard id.utf8.allSatisfy(Picture.idCharacter) else {
      throw Violation(rule: CoachRules.pictureId.path, path: path + "id", reason: .custom("notAnId"))
    }
    return Picture(id: id, mediaType: try CoachRules.mediaType.apply(mediaType, at: path + "mediaType"), localOnly: localOnly)
  }

  static func idCharacter(_ byte: UInt8) -> Bool {
    (UInt8(ascii: "A")...UInt8(ascii: "Z")).contains(byte) || (UInt8(ascii: "a")...UInt8(ascii: "z")).contains(byte)
      || (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(byte) || byte == UInt8(ascii: "_") || byte == UInt8(ascii: "-")
  }
}

public struct CoachMessage: ProductEntity, Writable, Removable, Equatable {
  public enum Role: String, Sendable, Equatable {
    case lifter, coach
  }

  public static let type = Gym.Types.message
  public static let scope = Gym.scope
  public static let heldRemoval = false

  public let id: ID<CoachMessage>
  public let threadId: ID<CoachThread>
  public let role: Role
  public let replica: String?
  public var text: String
  public var state: MessageState
  public var truncated: Bool
  public var receipt: Receipt?
  public var calls: [AbilityCall]
  public let pictures: [Picture]
  public let at: Instant
  // Its calls or its receipt did not decode, as another device's push can land them: it holds neither, and is drawn with
  // its text alone.
  public private(set) var malformed = false

  // An answer that stopped before Coach was done.
  public var isUnfinished: Bool { role == .coach && (truncated || state != .completed) }

  public init(id: ID<CoachMessage>, threadId: ID<CoachThread>, role: Role, replica: String? = nil, text: String = "",
              state: MessageState = .running, truncated: Bool = false, receipt: Receipt? = nil, calls: [AbilityCall] = [],
              pictures: [Picture] = [], at: Instant) {
    self.id = id
    self.threadId = threadId
    self.role = role
    self.replica = replica
    self.text = text
    self.state = state
    self.truncated = truncated
    self.receipt = receipt
    self.calls = calls
    self.pictures = pictures
    self.at = at
  }

  public init(_ r: Fields) throws(DecodeError) {
    guard let role = Role(rawValue: try r.string("role")) else { throw DecodeError(type: Self.type, field: "role", reason: "not a role") }
    let state = MessageState(rawValue: try r.string("state", default: MessageState.running.rawValue)) ?? .running
    var calls: [AbilityCall] = [], receipt: Receipt?, malformed = false
    do {
      if let recorded = r.json("calls"), !recorded.isNull { calls = try AbilityCall.list(recorded) }
      if let received = r.json("receipt"), !received.isNull { receipt = try Receipt(json: received) }
    } catch {
      calls = []; receipt = nil; malformed = true
    }
    self.init(id: ID(r.id), threadId: try r.ref("threadId", CoachThread.self), role: role, replica: try r.optionalString("replica"),
              text: try r.string("text", default: ""), state: state, truncated: try r.bool("truncated", default: false), receipt: receipt,
              calls: calls, pictures: try r.optionalList("pictures", of: Picture.self) ?? [], at: try r.instant("at"))
    self.malformed = malformed
  }

  // A lifter message carries its thread, role, text, pictures and moment only (Coach §9.1); the Coach message carries
  // its writer's replica, state, text, calls and truncation, and its receipt once the turn ended.
  public var fields: [String: JSON] {
    var fields: [String: JSON?] = ["threadId": threadId.json, "role": .string(role.rawValue), "at": .of(at), "text": .string(text),
                                   "pictures": pictures.isEmpty ? nil : .array(pictures.map(\.json))]
    if role == .coach {
      fields["replica"] = replica.map { .string($0) }
      fields["state"] = .string(state.rawValue)
      fields["truncated"] = .bool(truncated)
      fields["receipt"] = receipt?.json
      fields["calls"] = .array(calls.map(\.json))
    }
    return fields.compactMapValues { $0 }
  }

  public static let checks: [Check<CoachMessage>] = [
    Check("role") { m, _ in _ = try CoachRules.role.apply(m.role.rawValue, at: "role") },
    Check("replica") { m, _ in _ = try CoachRules.replica.apply(m.replica, at: "replica") },
    Check("text") { m, _ in m.text = try CoachRules.text.apply(m.text, at: "text") },
    Check("pictures") { m, _ in _ = try CoachRules.pictures.apply(m.pictures, at: "pictures") },
    Check("receipt") { m, _ in
      try CoachRules.within(m.receipt?.json ?? .null, bytes: CoachRules.maxReceiptBytes, rule: "message.receipt", at: "receipt")
    },
    Check("calls") { m, _ in
      try CoachRules.within(.array(m.calls.map(\.json)), bytes: CoachRules.maxCallsBytes, rule: "message.calls", at: "calls")
    },
  ]

  public var callsBytes: Int { JSON.array(calls.map(\.json)).jcs.count }

  // The log rows the message's calls already hold by identity.
  public var heldReads: ReadServed {
    var held = ReadServed()
    for call in calls where call.outcome == .ok {
      if case .ids(let served) = call.read { held.saw(served) }
    }
    return held
  }

  // The call as this message's calls can hold it within their bound (Coach §4.3 step 2, §9.2): whole, its read less the
  // rows earlier calls hold; without its input; with its read as counts alone, `readTruncated`; refused `coach-turn-volume`
  // with nothing but its id and name; or not at all.
  public func recorded(_ call: AbilityCall) -> AbilityCall? {
    let fresh = switch call.read {
    case .ids(let served): call.read(.ids(served.without(heldReads)))
    case .counts: call
    }
    let bare = AbilityCall(round: call.round, callId: call.callId, name: call.name, input: nil, outcome: .refused(.volume))
    var forms = [fresh, fresh.input(nil)]
    if case .ids(let served) = fresh.read, !served.isEmpty { forms.append(fresh.input(nil).read(.counts(served.tally))) }
    forms.append(bare)
    return forms.first { form in
      var next = self
      next.calls.append(form)
      return next.callsBytes <= CoachRules.maxCallsBytes
    }
  }
}

public enum CoachRules {
  public static let maxQuestionBytes = 8_000
  public static let maxReceiptBytes = 16_384
  public static let maxCallsBytes = 32_768
  public static let maxResultBytes = 16_384
  // The deepest a call's input nests and still records on the Coach message.
  public static let maxInputDepth = 32
  public static let title = TextSpec("thread.title", unit: .bytes, min: 1, max: 8_000, trim: false, nfc: false)
  public static let role = ChoiceSpec("message.role", values: ["lifter", "coach"])
  public static let replica = TextSpec("message.replica", unit: .chars, min: 35, max: 35, trim: false, nfc: false)
  public static let text = TextSpec("message.text", unit: .bytes, min: 0, max: 131_072, trim: false, nfc: false)
  public static let pictures = CountSpec("message.pictures", min: 0, max: 1)
  public static let pictureId = TextSpec("message.pictures.id", unit: .chars, min: 8, max: 64, trim: false, nfc: false)
  public static let mediaType = TextSpec("message.pictures.mediaType", unit: .bytes, min: 1, max: 255, trim: false, nfc: false)
  public static let question = "message.question"

  // The Coach entities and rules, a book of their own beside GymRules.book until every gym implementation carries them:
  // packages/api-contract/gym/domain/rules.json pins the shared book for Android too.
  public static let book = RuleBook(registry: Gym.registry, entities: [CoachThread.self, CoachMessage.self], rules: [
    .local(title), .local(role), .local(replica), .local(text), .local(pictures), .local(pictureId), .local(mediaType),
    .local("message.receipt", subject: CoachMessage.type), .local("message.calls", subject: CoachMessage.type),
    .local(question, subject: CoachMessage.type),
  ])

  // The text a Coach message holds of an answer: every U+0000 removed, the one thing of an answer the text's rule refuses
  // beside its length, then whole within the text's bound or cut at the last boundary between two Unicode scalars within
  // it, and `truncated` when the bound cut it.
  public static func held(_ answer: String) -> (text: String, truncated: Bool) {
    var kept = String.UnicodeScalarView()
    var bytes = 0
    for scalar in answer.unicodeScalars where scalar != "\u{0}" {
      bytes += UTF8.width(scalar)
      guard bytes <= text.max else { return (String(kept), true) }
      kept.append(scalar)
    }
    return (String(kept), false)
  }

  static func within(_ json: JSON, bytes: Int, rule: String, at path: Path) throws(Violation) {
    let measured = json.jcs.count
    if measured > bytes { throw Violation(rule: rule, path: path, reason: .tooLong(max: bytes, unit: .bytes, measured: measured)) }
  }
}

// MARK: - The calls a turn ran

// The codes a call the phone refused carries back (Coach §5, §6.4): the gate's for an ability not offered, not open to
// the seat or out of its schema's shape, the executor's for an input past a bound beyond the schema, a rule's refusal
// or a result past `TOOL_RESULT_BYTES`, and the turn's own volume bound.
public enum AbilityRefusal: String, Sendable, Equatable, CaseIterable {
  case notOffered = "not-offered"
  case seatRequired = "seat-required"
  case invalidInput = "invalid-input"
  case invalidArguments = "invalid-arguments"
  case refused
  case loadFloor = "load-floor"
  case loadBound = "load-bound"
  case removesDiffer = "removes-differ"
  case resultTooLarge = "result-too-large"
  case volume = "coach-turn-volume"

  // The gate's codes: a call refused before it was admitted mints no ordinal and holds no slot.
  public static let notAdmitted: Set<AbilityRefusal> = [.notOffered, .seatRequired, .invalidInput]

  // What a rule refused, in the server tool's word: `load-floor` for a target below its movement's floor, `load-bound`
  // for one past the load bound, `removes-differ` for a proposal that takes out other movements than its call named,
  // `refused` for any other.
  public init(_ refusal: GymRefusal) {
    guard case .invalid(let violation) = refusal else { self = .refused; return }
    switch violation.rule {
    case RoutineRules.loadFloor: self = .loadFloor
    case RoutineRules.loadBound: self = .loadBound
    case ProposalRules.removes: self = .removesDiffer
    default: self = .refused
    }
  }
}

// `{sets, sessions, weeks}`: how many log rows a read served, as a result states it and a receipt sums it.
public struct ReadTally: Equatable, Sendable {
  public var sets: Int
  public var sessions: Int
  public var weeks: Int

  public init(sets: Int = 0, sessions: Int = 0, weeks: Int = 0) {
    self.sets = sets
    self.sessions = sessions
    self.weeks = weeks
  }

  init(json: JSON) throws(DecodeError) {
    let f = try Fields(json)
    self.init(sets: try f.int("sets"), sessions: try f.int("sessions"), weeks: try f.int("weeks"))
  }

  public var isEmpty: Bool { sets == 0 && sessions == 0 && weeks == 0 }
  public var json: JSON { ["sets": JSON(sets), "sessions": JSON(sessions), "weeks": JSON(weeks)] }

  public static func + (a: ReadTally, b: ReadTally) -> ReadTally {
    ReadTally(sets: a.sets + b.sets, sessions: a.sessions + b.sessions, weeks: a.weeks + b.weeks)
  }
}

// The log rows a read handed to the model, by identity, and the weeks they fall in (Monday 00:00 UTC): what the read
// receipt counts, and what the result's `read` tally states for one call.
public struct ReadServed: Equatable, Sendable {
  public static let none = ReadServed()
  static let weekMs: Int64 = 604_800_000
  static let epochToMonday: Int64 = 259_200_000

  public private(set) var sessions: [ID<Session>] = []
  public private(set) var sets: [ID<TrainingSet>] = []
  public private(set) var weeks: [Int64] = []

  public init() {}

  public mutating func saw(session: Session) {
    insert(session.id, into: &sessions)
    saw(week: Self.week(of: session.startedAt))
  }

  public mutating func saw(set: TrainingSet) {
    insert(set.id, into: &sets)
    saw(week: Self.week(of: set.completedAt))
  }

  public mutating func saw(week: Int64) {
    if let at = weeks.firstIndex(where: { $0 >= week }) {
      if weeks[at] != week { weeks.insert(week, at: at) }
    } else {
      weeks.append(week)
    }
  }

  // Everything another read served, by identity.
  public mutating func saw(_ other: ReadServed) {
    for id in other.sessions { insert(id, into: &sessions) }
    for id in other.sets { insert(id, into: &sets) }
    for week in other.weeks { saw(week: week) }
  }

  // The rows this read served that another did not.
  public func without(_ held: ReadServed) -> ReadServed {
    var rest = ReadServed()
    rest.sessions = sessions.filter { !held.sessions.contains($0) }
    rest.sets = sets.filter { !held.sets.contains($0) }
    rest.weeks = weeks.filter { !held.weeks.contains($0) }
    return rest
  }

  public var isEmpty: Bool { sessions.isEmpty && sets.isEmpty && weeks.isEmpty }

  // The tally a result carries when the call served anything.
  public var tally: ReadTally { ReadTally(sets: sets.count, sessions: sessions.count, weeks: weeks.count) }

  public var json: JSON {
    ["sessions": .array(sessions.map(\.json)), "sets": .array(sets.map(\.json)), "weeks": .array(weeks.map { JSON($0) })]
  }

  init(json: JSON) throws(DecodeError) {
    let f = try Fields(json)
    sessions = try Self.ids(f, "sessions").map { ID<Session>($0) }
    sets = try Self.ids(f, "sets").map { ID<TrainingSet>($0) }
    guard case .array(let weeks)? = f.json("weeks") else { throw DecodeError(type: CoachMessage.type, field: "calls.read.weeks", reason: "absent") }
    for week in weeks {
      guard case .number(let number) = week, let ms = Int64(exactly: number.value) else {
        throw DecodeError(type: CoachMessage.type, field: "calls.read.weeks", reason: "not an integer")
      }
      self.weeks.append(ms)
    }
  }

  static func ids(_ f: Fields, _ field: String) throws(DecodeError) -> [RecordID] {
    guard case .array(let items)? = f.json(field) else { throw DecodeError(type: CoachMessage.type, field: "calls.read.\(field)", reason: "absent") }
    var ids: [RecordID] = []
    for item in items {
      guard let id = try? RecordID(json: item) else { throw DecodeError(type: CoachMessage.type, field: "calls.read.\(field)", reason: "not an id") }
      ids.append(id)
    }
    return ids
  }

  // The epoch was a Thursday: the instant moves three days forward, floors to a week, and moves back.
  public static func week(of instant: Instant) -> Int64 {
    let shifted = instant.ms + epochToMonday
    let floored = shifted >= 0 ? shifted / weekMs : (shifted - weekMs + 1) / weekMs
    return max(1, floored * weekMs - epochToMonday)
  }

  func insert<E: Entity>(_ id: ID<E>, into ids: inout [ID<E>]) {
    if let at = ids.firstIndex(where: { $0 >= id }) {
      if ids[at] != id { ids.insert(id, at: at) }
    } else {
      ids.append(id)
    }
  }
}

// What a call's record holds of the log rows it served: their identities, or their counts alone when the message's
// calls had no room for the identities (`readTruncated`).
public enum RecordedRead: Equatable, Sendable {
  case ids(ReadServed)
  case counts(ReadTally)
}

// What names one call on its Coach message: the round whose terminal message delivered it, by the AI service's `callId`
// of that round, and the model's tool-use id, so the same model id in two rounds is two calls. A record with no `round` is
// of a read an app made by itself as a turn opened, named `context-<ability>`, or of a call recorded before calls named
// their round.
public struct CallIdentity: Hashable, Sendable {
  public let round: String?
  public let callId: String

  public init(round: String?, callId: String) {
    self.round = round
    self.callId = callId
  }

  // The AI service's `callId`, as a round's name.
  public static func names(round: String) -> Bool {
    round.utf8.count == 22 && round.utf8.allSatisfy(Picture.idCharacter)
  }
}

// One ability call as the Coach message records it (Coach §4.3 step 2): the call's identity and name, its input while the
// message's calls have room for it, what it created, what it served, and how it ended.
public struct AbilityCall: Equatable, Sendable {
  public enum Outcome: Equatable, Sendable {
    case ok
    case refused(AbilityRefusal)
  }

  public let round: String?
  public let callId: String
  public let name: String
  public let input: JSON?
  public let outcome: Outcome
  public let created: [RecordRef]
  public let read: RecordedRead

  public init(round: String? = nil, callId: String, name: String, input: JSON?, outcome: Outcome, created: [RecordRef] = [],
              read: RecordedRead = .ids(.none)) {
    self.round = round
    self.callId = callId
    self.name = name
    self.input = input
    self.outcome = outcome
    self.created = created
    self.read = read
  }

  public var identity: CallIdentity { CallIdentity(round: round, callId: callId) }

  // Whether the gate admitted the call (G-1 to G-3).
  public var admitted: Bool {
    guard case .refused(let code) = outcome else { return true }
    return !AbilityRefusal.notAdmitted.contains(code)
  }

  public func input(_ input: JSON?) -> AbilityCall {
    AbilityCall(round: round, callId: callId, name: name, input: input, outcome: outcome, created: created, read: read)
  }

  public func read(_ read: RecordedRead) -> AbilityCall {
    AbilityCall(round: round, callId: callId, name: name, input: input, outcome: outcome, created: created, read: read)
  }

  public var json: JSON {
    let outcome: JSON = switch self.outcome {
    case .ok: "ok"
    case .refused(let code): .string(code.rawValue)
    }
    let (read, truncated): (JSON, JSON?) = switch self.read {
    case .ids(let served): (served.json, nil)
    case .counts(let tally): (tally.json, true)
    }
    return .object(omittingNil: ["round": round.map(JSON.string), "callId": .string(callId), "name": .string(name), "input": input, "outcome": outcome,
                                 "created": RecordRef.json(created), "read": read,
                                 "readTruncated": truncated])
  }

  // A call as its record reads back; an outcome this build does not know is a refusal the gate admitted, `refused`.
  public init(json: JSON) throws(DecodeError) {
    let f = try Fields(json)
    let outcome = try f.string("outcome")
    let ended = outcome == "ok" ? Outcome.ok : .refused(AbilityRefusal(rawValue: outcome) ?? .refused)
    let round = try f.optionalString("round")
    if let round, !CallIdentity.names(round: round) { throw DecodeError(type: CoachMessage.type, field: "calls.round", reason: "not a round") }
    let refs = try RecordRef.list(f.json("created"), at: "calls.created")
    guard let read = f.json("read") else { throw DecodeError(type: CoachMessage.type, field: "calls.read", reason: "absent") }
    let recorded: RecordedRead = try f.bool("readTruncated", default: false) ? .counts(try ReadTally(json: read)) : .ids(try ReadServed(json: read))
    self.init(round: round, callId: try f.string("callId"), name: try f.string("name"), input: f.json("input"), outcome: ended, created: refs,
              read: recorded)
  }

  static func list(_ json: JSON) throws(DecodeError) -> [AbilityCall] {
    guard case .array(let items) = json else { throw DecodeError(type: CoachMessage.type, field: "calls", reason: "not an array") }
    var calls: [AbilityCall] = []
    for item in items { calls.append(try AbilityCall(json: item)) }
    return calls
  }
}

extension CoachMessage {
  // Coach §9.2, a turn's receipt: what it read, counted by identity across its calls, plus the counts of the calls recorded
  // as counts alone (`truncated` then), and the ids of what it created, each once in the order the calls made them; a
  // refused call counts nothing. Ids only: the room reads names and serials from the records when it draws.
  public struct Receipt: Equatable, Sendable {
    public let read: ReadTally
    public let results: [RecordRef]
    public let truncated: Bool

    public init(of calls: [AbilityCall]) {
      var served = ReadServed()
      var counted = ReadTally()
      var truncated = false
      var created: [RecordRef] = []
      for call in calls where call.outcome == .ok {
        switch call.read {
        case .ids(let read): served.saw(read)
        case .counts(let tally): counted = counted + tally; truncated = true
        }
        created += call.created.filter { !created.contains($0) }
      }
      read = served.tally + counted
      results = created
      self.truncated = truncated
    }

    init(json: JSON) throws(DecodeError) {
      let f = try Fields(json)
      guard let read = f.json("read") else { throw DecodeError(type: CoachMessage.type, field: "receipt.read", reason: "absent") }
      self.read = try ReadTally(json: read)
      results = try RecordRef.list(f.json("results"), at: "receipt.results")
      truncated = try f.bool("truncated", default: false)
    }

    public var json: JSON {
      .object(omittingNil: ["read": read.json, "results": RecordRef.json(results), "truncated": truncated ? true : nil])
    }
  }
}

// The records a call created and a receipt names, as both hold them: `[{t, id}]`.
extension RecordRef {
  static func list(_ json: JSON?, at field: String) throws(DecodeError) -> [RecordRef] {
    guard case .array(let items)? = json else { throw DecodeError(type: CoachMessage.type, field: field, reason: "absent") }
    var refs: [RecordRef] = []
    for item in items {
      let ref = try Fields(item)
      guard let id = try? RecordID(json: ref.json("id") ?? .null) else { throw DecodeError(type: CoachMessage.type, field: field, reason: "not an id") }
      refs.append(RecordRef(type: try ref.string("t"), id: id))
    }
    return refs
  }

  static func json(_ refs: [RecordRef]) -> JSON { .array(refs.map { ["t": .string($0.type), "id": $0.id.json] }) }
}
