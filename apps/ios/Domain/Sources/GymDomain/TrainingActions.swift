import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// A client's start never joins another device's open workout: the account refuses it `session-open` (engine A.2 `gym.start`).
public struct StartSessionCommand: ServerCommand {
  public static let name = Gym.Commands.start
  public static let specs: [any ValueSpec] = []
  public let args: [String: JSON]
  public init(id: ID<Session>, routineId: ID<Routine>?, startedAt: Instant) {
    var args: [String: JSON] = ["id": id.json, "startedAt": .of(startedAt), "joinOpenSession": false]
    if let routineId { args["routineId"] = routineId.json }
    self.args = args
  }
}

public struct FinishSessionCommand: ServerCommand {
  public static let name = Gym.Commands.finish
  public static let specs: [any ValueSpec] = []
  public let args: [String: JSON]
  public init(id: ID<Session>, finishedAt: Instant) { args = ["sessionId": id.json, "finishedAt": .of(finishedAt)] }
}

public struct ImportSessionCommand: ServerCommand {
  public static let name = Gym.Commands.importSession
  public static let specs: [any ValueSpec] = [
    TextSpec("gym.importSession.sets.id", unit: .chars, min: 8, max: 64, trim: false, nfc: false),
    TextSpec("gym.importSession.sets.exerciseId", unit: .chars, min: 1, max: 64, trim: false, nfc: false),
    TextSpec("gym.importSession.sets.note", unit: .bytes, min: 0, max: 4000, trim: false, nfc: false),
  ]
  public let args: [String: JSON]
  public init(id: ID<Session>, routineId: ID<Routine>?, startedAt: Instant, finishedAt: Instant, sets: [ImportedSet]) {
    var args: [String: JSON] = ["id": id.json, "startedAt": .of(startedAt), "finishedAt": .of(finishedAt), "sets": .array(sets.map(\.json))]
    if let routineId { args["routineId"] = routineId.json }
    self.args = args
  }
}

public struct CorrectSessionCommand: ServerCommand {
  public static let name = Gym.Commands.correctSession
  public static let specs: [any ValueSpec] = [
    TextSpec("gym.correctSession.requestId", unit: .chars, min: 8, max: 64, trim: false, nfc: false),
    TextSpec("gym.correctSession.routineName", unit: .bytes, min: 0, max: 240, trim: false, nfc: false),
    TextSpec("gym.correctSession.sets.id", unit: .chars, min: 8, max: 64, trim: false, nfc: false),
    TextSpec("gym.correctSession.sets.exerciseId", unit: .chars, min: 1, max: 64, trim: false, nfc: false),
    TextSpec("gym.correctSession.sets.note", unit: .bytes, min: 0, max: 4000, trim: false, nfc: false),
  ]
  public let args: [String: JSON]
  public init(id: ID<Session>, requestId: String, startedAt: Instant, finishedAt: Instant, routineName: String?, sets: [CorrectedSet], preserveOtherSets: Bool = false) {
    var args: [String: JSON] = ["sessionId": id.json, "requestId": .string(requestId), "startedAt": .of(startedAt), "finishedAt": .of(finishedAt),
            "routineName": .of(routineName), "sets": .array(sets.map(\.json))]
    if preserveOtherSets { args["preserveOtherSets"] = .bool(true) }
    self.args = args
  }
}

// One workout as an action on it finds it: the workout as the log stores it and as the room draws it, without what a held
// delete takes; its sets in both views; the sets the action names, stored, in whichever workout they lie; the movements;
// and the moment. An action that needs more of the log reads it whole, as `TrainingState`.
public struct FoundWorkout: Sendable {
  public let id: ID<Session>
  public let stored: Session?
  public let drawn: Session?
  public let sets: [TrainingSet]
  public let drawnSets: [TrainingSet]
  fileprivate let named: [ID<TrainingSet>: TrainingSet?]
  public let catalogue: Catalogue
  public let moment: Moment

  // The workout an action may change, as stored, or as drawn while its start is only predicted: none once the room draws it
  // no more.
  public var standing: Session? { drawn == nil ? nil : stored ?? drawn }

  // The set the log holds under an id the action named, none where the id is free. An id the action did not name was never
  // read, so it has no answer.
  public func recorded(_ id: ID<TrainingSet>) -> TrainingSet? {
    guard let recorded = named[id] else { preconditionFailure("the action read its workout without naming the set \(id)") }
    return recorded
  }
}

extension FoundWorkout {
  public init(_ read: Reader, id: ID<Session>, naming names: [ID<TrainingSet>] = []) throws {
    let sessions = read.repository(Session.self), sets = read.repository(TrainingSet.self)
    self.init(id: id, stored: try sessions.find(id, in: .stored), drawn: try sessions.find(id, in: .drawn),
              sets: try sets.children(of: id, via: "sessionId", in: .stored), drawnSets: try sets.children(of: id, via: "sessionId", in: .drawn),
              named: Dictionary(try names.map { ($0, try sets.find($0, in: .stored)) }, uniquingKeysWith: { first, _ in first }),
              catalogue: try Catalogue(read, in: .stored), moment: read.moment)
  }
}

// The whole log as an action finds it that weighs one workout against the others.
public struct TrainingState: Sendable {
  public let drawn: [Session]
  public let stored: [Session]
  public let sets: [TrainingSet]
  public let drawnSets: [TrainingSet]
  public let catalogue: Catalogue
  public let moment: Moment
  public init(_ read: Reader) throws {
    drawn = try read.repository(Session.self).all(in: .drawn)
    stored = try read.repository(Session.self).all(in: .stored)
    sets = try read.repository(TrainingSet.self).all(in: .stored)
    drawnSets = try read.repository(TrainingSet.self).all(in: .drawn)
    catalogue = try Catalogue(read, in: .stored); moment = read.moment
  }
  // One workout of it, for the checks of the actions on one workout.
  public func workout(_ id: ID<Session>, naming names: [ID<TrainingSet>] = []) -> FoundWorkout {
    FoundWorkout(id: id, stored: stored.first { $0.id == id }, drawn: drawn.first { $0.id == id },
                 sets: sets.filter { $0.sessionId == id }, drawnSets: drawnSets.filter { $0.sessionId == id },
                 named: Dictionary(names.map { name in (name, sets.first { $0.id == name }) }, uniquingKeysWith: { first, _ in first }),
                 catalogue: catalogue, moment: moment)
  }
}

// An action through which a person enters loads now. It decides as the log decides a replay of the same facts, which
// holds every load it enters to the bound, then holds the loads the person entered to their movements' floors.
// `recorded` is that replay, for facts already recorded.
public protocol EntersLoads: Action where Refusal == GymRefusal {
  func decideChecks(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<Result, GymRefusal>
  // The sets the write enters, each at its load's path, beside their workout, whose load named each.
  func entered(_ loaded: Loaded) -> (workout: FoundWorkout, sets: [(set: TrainingSet, at: Path)])
}

extension EntersLoads {
  public func decide(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<Result, GymRefusal> {
    let decision = try decideReplay(loaded, ids: ids)
    guard case .write = decision else { return decision }
    let (workout, sets) = entered(loaded)
    for (set, at) in sets { try SetRules.floored(set, recorded: workout.recorded(set.id), catalogue: workout.catalogue, at: at) }
    return decision
  }
  func decideReplay(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<Result, GymRefusal> {
    let decision = try decideChecks(loaded, ids: ids)
    guard case .write = decision else { return decision }
    let (workout, sets) = entered(loaded)
    for (set, at) in sets { try SetRules.bounded(set, recorded: workout.recorded(set.id), at: at) }
    return decision
  }
  public var recorded: Recorded<Self> { Recorded(self) }
}

// Facts already recorded, on this phone signed out or by an older build, replayed onto the log: the action's checks, the
// load bound and its write, never the floor, which guards only a load a person enters now.
public struct Recorded<Entry: EntersLoads>: Action {
  public let action: Entry
  public init(_ action: Entry) { self.action = action }
  public var scope: ScopeRef { action.scope }
  public func load(_ read: Reader) throws -> Entry.Loaded { try action.load(read) }
  public func decide(_ loaded: Entry.Loaded, ids: IDSource) throws(Violation) -> Decision<Entry.Result, GymRefusal> {
    try action.decideReplay(loaded, ids: ids)
  }
}

// One open workout per account: a start beside a workout the account will hold open is refused here, open by the stale
// rule over the stored sets since a held delete is not yet sent; a start that loses a race with another device's is
// refused `session-open` by the account, its sets folded into that notice.
public struct StartSession: Action {
  // The workouts no finish has closed, each with its sets as stored; the routine; whether the id is taken already.
  public typealias Loaded = (unfinished: [(session: Session, sets: [TrainingSet])], routine: Routine?, prior: Bool, moment: Moment)
  public let id: ID<Session>
  public let routineId: ID<Routine>?
  public let startedAt: Instant?
  public init(id: ID<Session>, routineId: ID<Routine>? = nil, startedAt: Instant? = nil) {
    self.id = id; self.routineId = routineId; self.startedAt = startedAt
  }
  public var scope: ScopeRef { Session.scope }
  public func load(_ read: Reader) throws -> Loaded {
    let unfinished = try read.repository(Session.self).all(in: .drawn).filter(\.isOpen).map { session in
      (session, try read.repository(TrainingSet.self).children(of: session.id, via: "sessionId", in: .stored))
    }
    return (unfinished, try routineId.flatMap { try read.repository(Routine.self).find($0, in: .drawn) },
            try read.repository(Session.self).record(id, in: .stored) != nil, read.moment)
  }
  public func decide(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<ID<Session>, GymRefusal> {
    if loaded.prior { return .unchanged(id) }
    if loaded.unfinished.contains(where: { SessionRules.drawn($0.session, sets: $0.sets, now: loaded.moment.now).isOpen }) {
      return .refuse(.sessionOpen(Refused(Gym.Codes.sessionOpen, subject: id.ref, path: .predicted)))
    }
    let at = startedAt ?? loaded.moment.now
    try SessionRules.instant(at, rule: "session.startedAt", at: "startedAt")
    let routine = loaded.routine
    let predicted = Session(id: id, startedAt: at, routineId: routine?.id, plan: routine.map(SessionPlan.init))
    return .write(try Plan(running: StartSessionCommand(id: id, routineId: routineId, startedAt: at),
                           predicting: [.create(Session.self, id, predicted.fields)]), id)
  }
}

public struct FinishSession: Action {
  public let id: ID<Session>
  public let finishedAt: Instant?
  public init(id: ID<Session>, finishedAt: Instant? = nil) { self.id = id; self.finishedAt = finishedAt }
  public var scope: ScopeRef { Session.scope }
  public func load(_ read: Reader) throws -> FoundWorkout { try FoundWorkout(read, id: id) }
  public func decide(_ loaded: FoundWorkout, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> { try decide(loaded) }
  // A finish mints nothing, so the act that discards an open workout decides it here too.
  func decide(_ loaded: FoundWorkout) throws(Violation) -> Decision<Void, GymRefusal> {
    guard let session = loaded.standing else { return .refuse(.gone(id.ref, .predicted)) }
    let at = finishedAt ?? SessionRules.finishAt(session, sets: loaded.sets, now: loaded.moment.now)
    guard SessionRules.canFinishAt(session, sets: loaded.sets, at: at) else { return .refuse(.badInstant(Refused(Gym.Codes.badInstant, subject: id.ref, path: .predicted))) }
    let finished = try SessionRules.finish(session, sets: loaded.sets, at: at)
    if finished.fields == session.fields { return .unchanged(()) }
    return .write(try Plan(running: FinishSessionCommand(id: id, finishedAt: at), predicting: [
      .update(Session.self, id, ["finishedAt": .of(finished.finishedAt), "closedBy": "finish"])]))
  }
}

public struct AppendSet: EntersLoads {
  public typealias Result = ID<TrainingSet>
  public let value: TrainingSet
  public init(_ value: TrainingSet) { self.value = value }
  public var scope: ScopeRef { TrainingSet.scope }
  public func load(_ read: Reader) throws -> FoundWorkout { try FoundWorkout(read, id: value.sessionId, naming: [value.id]) }
  public func entered(_ loaded: FoundWorkout) -> (workout: FoundWorkout, sets: [(set: TrainingSet, at: Path)]) {
    (loaded, [(value, "weightKg")])
  }
  public func decideChecks(_ loaded: FoundWorkout, ids: IDSource) throws(Violation) -> Decision<ID<TrainingSet>, GymRefusal> {
    let valid = try Valid(value, at: loaded.moment)
    guard let session = loaded.standing else { return .refuse(.gone(value.sessionId.ref, .predicted)) }
    if let refusal = try Self.refusal(appending: valid, to: session, in: loaded) { return .refuse(refusal) }
    var plan = Plan(); plan.create(valid); return .write(plan, value.id)
  }

  // The phone's checks before a set joins a session: the session still takes a set at that time, the catalogue knows its
  // movement, its identity is fresh and a number is left for it. The session may be one the log does not hold yet; `loaded`
  // is what the log holds under its id. `planned` are the sets the same plan appends before it. A recorded set's load stands
  // as recorded.
  public static func refusal(appending valid: Valid<TrainingSet>, to session: Session, in loaded: FoundWorkout,
                             planned: [TrainingSet] = []) throws(Violation) -> GymRefusal? {
    let value = valid.value
    guard SessionRules.lateSetLands(session, completedAt: value.completedAt) else { return .sessionFinished(Refused(Gym.Codes.sessionFinished, subject: value.id.ref, path: .predicted)) }
    guard loaded.catalogue.find(value.exerciseId) != nil else { return .unknownExercise(Refused(Gym.Codes.unknownExercise, subject: value.id.ref, path: .predicted)) }
    guard loaded.recorded(value.id) == nil, !planned.contains(where: { $0.id == value.id }) else { return .taken(value.id.ref, .predicted) }
    let numbered = planned.filter { $0.sessionId == value.sessionId && $0.exerciseId == value.exerciseId }.count
    guard let next = SetRules.nextNumber(loaded.sets, sessionId: value.sessionId, exerciseId: value.exerciseId), next + numbered <= SetRules.maxNumber else {
      throw Violation(rule: "set.setNumber", path: "setNumber", reason: .above(max: Double(SetRules.maxNumber)))
    }
    return nil
  }
}

public struct CorrectSet: EntersLoads {
  public typealias Result = Void
  public let value: TrainingSet
  public let original: TrainingSet?
  public init(_ value: TrainingSet, original: TrainingSet? = nil) { self.value = value; self.original = original }
  public var scope: ScopeRef { TrainingSet.scope }
  // The workout is the one the set lies in, whichever the value says.
  public func load(_ read: Reader) throws -> FoundWorkout {
    let recorded = try read.repository(TrainingSet.self).find(value.id, in: .stored)
    return try FoundWorkout(read, id: recorded?.sessionId ?? value.sessionId, naming: [value.id])
  }
  public func entered(_ loaded: FoundWorkout) -> (workout: FoundWorkout, sets: [(set: TrainingSet, at: Path)]) {
    (loaded, [(value, "weightKg")])
  }
  public func decideChecks(_ loaded: FoundWorkout, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    guard let old = loaded.recorded(value.id), loaded.drawnSets.contains(where: { $0.id == value.id }) else { return .refuse(.gone(value.id.ref, .predicted)) }
    let fields = ["weightKg", "reps", "note"]
    var correction = value
    if let original {
      guard original.id == value.id && original.sessionId == value.sessionId && original.exerciseId == value.exerciseId
              && original.completedAt == value.completedAt && original.setNumber == value.setNumber else {
        throw Violation(rule: "set.identity", path: "id", reason: .custom("immutable"))
      }
      guard old.sessionId == original.sessionId && old.exerciseId == original.exerciseId,
            fields.allSatisfy({ old.fields[$0] == original.fields[$0] }) else { return .refuse(.stale(value.id.ref, .predicted)) }
      // Admission can assign a serial or normalize the clock while this editor is open.
      correction = TrainingSet(id: old.id, sessionId: old.sessionId, exerciseId: old.exerciseId,
                               weightKg: value.weightKg, reps: value.reps, note: value.note,
                               completedAt: old.completedAt, setNumber: old.setNumber)
    }
    guard old.sessionId == correction.sessionId && old.exerciseId == correction.exerciseId && old.completedAt == correction.completedAt && old.setNumber == correction.setNumber else {
      throw Violation(rule: "set.identity", path: "id", reason: .custom("immutable"))
    }
    let valid = try Valid(correction, fields: fields, at: loaded.moment)
    let changed = fields.filter { valid.value.fields[$0] != old.fields[$0] }
    guard !changed.isEmpty else { return .unchanged(()) }
    var plan = Plan(); plan.update(valid, fields: changed); return .write(plan)
  }
}

public struct DiscardSession: Action {
  public let id: ID<Session>
  public init(_ id: ID<Session>) { self.id = id }
  public var scope: ScopeRef { Session.scope }
  public func load(_ read: Reader) throws -> FoundWorkout { try FoundWorkout(read, id: id) }
  public func decide(_ loaded: FoundWorkout, ids: IDSource) -> Decision<Void, GymRefusal> {
    guard let session = loaded.standing else { return .unchanged(()) }
    if session.isOpen && SessionRules.autoCloseAt(session, sets: loaded.sets, now: loaded.moment.now) == nil {
      return .refuse(.sessionOpen(Refused(Gym.Codes.sessionOpen, subject: id.ref, path: .predicted)))
    }
    var plan = Plan(); plan.remove(id); return .write(plan)
  }
}

// The open workout, discarded from its own screen: its finish, then its removal, as one act, since the account removes no
// workout it still holds open. One already finished elsewhere is only removed, and one already gone is as asked.
public struct DiscardOpenSession: ActAction {
  public let id: ID<Session>
  public init(_ id: ID<Session>) { self.id = id }
  public func load(_ read: ActReader) throws -> FoundWorkout { try read.inScope(Session.scope) { try FoundWorkout($0, id: id) } }
  public func decide(_ loaded: FoundWorkout, ids: ActIDSource) throws(Violation) -> ActDecision<Void, GymRefusal> {
    guard loaded.standing != nil else { return .unchanged(()) }
    var segments: [ScopedPlan] = []
    switch try FinishSession(id: id).decide(loaded) {
    case .write(let finish, _): segments.append(ScopedPlan(Session.scope, finish))
    case .unchanged: break
    case .refuse(let refusal): return .refuse(refusal)
    }
    var removal = Plan()
    removal.remove(id)
    segments.append(ScopedPlan(Session.scope, removal))
    return .write(ActPlan(segments), ())
  }
}

public struct ImportedSet: Sendable {
  public let id: ID<TrainingSet>
  public let exerciseId: ID<Exercise>
  public let weightKg: Double
  public let reps: Int
  public let completedAt: Instant
  public let note: String?
  public init(id: ID<TrainingSet>, exerciseId: ID<Exercise>, weightKg: Double, reps: Int, completedAt: Instant, note: String? = nil) {
    self.id = id; self.exerciseId = exerciseId; self.weightKg = weightKg; self.reps = reps; self.completedAt = completedAt
    self.note = note
  }
  public func value(session: ID<Session>) -> TrainingSet {
    TrainingSet(id: id, sessionId: session, exerciseId: exerciseId, weightKg: weightKg, reps: reps, note: note ?? "", completedAt: completedAt)
  }
  public var json: JSON {
    var members: JSON.Object = ["id": id.json, "exerciseId": exerciseId.json, "weightKg": .of(weightKg), "reps": JSON(reps), "completedAt": .of(completedAt)]
    if let note { members["note"] = .string(note) }; return .object(members)
  }
}

public struct ImportSession: EntersLoads {
  public typealias Loaded = (state: TrainingState, routine: Routine?)
  public typealias Result = ID<Session>
  public let id: ID<Session>
  public let startedAt: Instant
  public let finishedAt: Instant
  public let sets: [ImportedSet]
  public let routineId: ID<Routine>?
  public init(id: ID<Session>, startedAt: Instant, finishedAt: Instant, sets: [ImportedSet], routineId: ID<Routine>? = nil) {
    self.id = id; self.startedAt = startedAt; self.finishedAt = finishedAt; self.sets = sets; self.routineId = routineId
  }
  public var scope: ScopeRef { Session.scope }
  public func load(_ read: Reader) throws -> Loaded {
    (try TrainingState(read), try routineId.flatMap { try read.repository(Routine.self).find($0, in: .drawn) })
  }
  // The import's own checks, before the account's: instants in bounds, at most 200 distinct sets, every set inside the window and valid.
  public func checked(at moment: Moment) -> Swift.Result<[TrainingSet], GymRefusal> {
    do throws(Violation) {
      try SessionRules.instant(startedAt, rule: "session.startedAt", at: "startedAt")
      try SessionRules.instant(finishedAt, rule: "session.finishedAt", at: "finishedAt")
      guard sets.count <= 200 && Set(sets.map(\.id)).count == sets.count else { throw Violation(rule: "session.sets", path: "sets", reason: .custom("invalid")) }
      guard finishedAt >= startedAt && sets.allSatisfy({ $0.completedAt >= startedAt && $0.completedAt <= finishedAt }) else {
        return .failure(.badInstant(Refused(Gym.Codes.badInstant, subject: id.ref, path: .predicted)))
      }
      var checked: [TrainingSet] = []
      for set in sets {
        checked.append(try Valid(set.value(session: id), at: moment).value)
      }
      return .success(checked)
    } catch { return .failure(.invalid(error)) }
  }
  public func entered(_ loaded: Loaded) -> (workout: FoundWorkout, sets: [(set: TrainingSet, at: Path)]) {
    (loaded.state.workout(id, naming: sets.map(\.id)), sets.enumerated().map { (at, set) in (set.value(session: id), Path("sets") + at + "weightKg") })
  }
  public func decideChecks(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<ID<Session>, GymRefusal> {
    let checked: [TrainingSet]
    switch self.checked(at: loaded.state.moment) {
    case .failure(let refusal): return .refuse(refusal)
    case .success(let sets): checked = sets
    }
    let routine = loaded.routine
    let predicted = Session(id: id, startedAt: startedAt, finishedAt: finishedAt, closedBy: "finish", routineId: routine?.id, plan: routine.map(SessionPlan.init))
    let command = ImportSessionCommand(id: id, routineId: routineId, startedAt: startedAt, finishedAt: finishedAt, sets: sets)
    let predictions = [Prediction.create(Session.self, id, predicted.fields)] + checked.map { .create(TrainingSet.self, $0.id, $0.fields) }
    return .write(try Plan(running: command, predicting: predictions), id)
  }
}

public struct CorrectedSet: Sendable {
  public let id: ID<TrainingSet>
  public let exerciseId: ID<Exercise>
  public let setNumber: Int
  public let weightKg: Double
  public let reps: Int
  public let completedAt: Instant
  public let note: String?
  public init(id: ID<TrainingSet>, exerciseId: ID<Exercise>, setNumber: Int, weightKg: Double, reps: Int, completedAt: Instant,
              note: String? = nil) {
    self.id = id; self.exerciseId = exerciseId; self.setNumber = setNumber; self.weightKg = weightKg; self.reps = reps
    self.completedAt = completedAt; self.note = note
  }
  public func value(session: ID<Session>) -> TrainingSet {
    TrainingSet(id: id, sessionId: session, exerciseId: exerciseId, weightKg: weightKg, reps: reps,
                note: note ?? "", completedAt: completedAt, setNumber: setNumber)
  }
  public var json: JSON {
    var members: JSON.Object = ["id": id.json, "exerciseId": exerciseId.json, "setNumber": JSON(setNumber), "weightKg": .of(weightKg), "reps": JSON(reps), "completedAt": .of(completedAt)]
    if let note { members["note"] = .string(note) }; return .object(members)
  }
}

public struct CorrectSession: EntersLoads {
  public typealias Result = Void
  public let id: ID<Session>
  public let requestId: String
  public let startedAt: Instant
  public let finishedAt: Instant
  public let routineName: String?
  public let sets: [CorrectedSet]
  public let preserveOtherSets: Bool
  public init(id: ID<Session>, requestId: String, startedAt: Instant, finishedAt: Instant, routineName: String?, sets: [CorrectedSet], preserveOtherSets: Bool = false) {
    self.id = id; self.requestId = requestId; self.startedAt = startedAt; self.finishedAt = finishedAt; self.routineName = routineName; self.sets = sets
    self.preserveOtherSets = preserveOtherSets
  }
  public var scope: ScopeRef { Session.scope }
  public func load(_ read: Reader) throws -> FoundWorkout { try FoundWorkout(read, id: id, naming: sets.map(\.id)) }
  public func entered(_ loaded: FoundWorkout) -> (workout: FoundWorkout, sets: [(set: TrainingSet, at: Path)]) {
    (loaded, sets.enumerated().map { (at, set) in (set.value(session: id), Path("sets") + at + "weightKg") })
  }
  public func decideChecks(_ loaded: FoundWorkout, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    guard (8...64).contains(requestId.utf8.count) && requestId.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 || $0 == 95 }) else {
      throw Violation(rule: "session.requestId", path: "requestId", reason: .custom("invalid"))
    }
    try SessionRules.instant(startedAt, rule: "session.startedAt", at: "startedAt")
    try SessionRules.instant(finishedAt, rule: "session.finishedAt", at: "finishedAt")
    guard (1...200).contains(sets.count) && Set(sets.map(\.id)).count == sets.count && sets.allSatisfy({ (1...SetRules.maxNumber).contains($0.setNumber) }) else {
      throw Violation(rule: "session.sets", path: "sets", reason: .custom("invalid"))
    }
    for (index, set) in sets.enumerated() where sets[..<index].contains(where: { $0.exerciseId == set.exerciseId && $0.setNumber == set.setNumber }) {
      throw Violation(rule: "session.sets", path: "sets", reason: .custom("invalid"))
    }
    guard finishedAt >= startedAt && sets.allSatisfy({ $0.completedAt >= startedAt && $0.completedAt <= finishedAt }) else {
      return .refuse(.badInstant(Refused(Gym.Codes.badInstant, subject: id.ref, path: .predicted)))
    }
    let old = loaded.sets
    let retained = preserveOtherSets ? old.filter { prior in !sets.contains(where: { $0.id == prior.id }) } : []
    guard retained.allSatisfy({ $0.completedAt >= startedAt && $0.completedAt <= finishedAt }) else {
      return .refuse(.badInstant(Refused(Gym.Codes.badInstant, subject: id.ref, path: .predicted)))
    }
    if sets.contains(where: { named in retained.contains(where: { $0.exerciseId == named.exerciseId && $0.setNumber == named.setNumber }) }) {
      throw Violation(rule: "session.sets", path: "sets", reason: .custom("invalid"))
    }
    var checked: [TrainingSet] = []
    for set in sets {
      let previous = loaded.recorded(set.id)
      let value = TrainingSet(id: set.id, sessionId: id, exerciseId: set.exerciseId, weightKg: set.weightKg, reps: set.reps,
        note: set.note ?? previous?.note ?? "", completedAt: set.completedAt, setNumber: set.setNumber)
      checked.append(try Valid(value, at: loaded.moment).value)
    }
    let predicted = loaded.stored.map { session in
      var predicted = session; predicted.startedAt = startedAt; predicted.finishedAt = finishedAt
      predicted.closedBy = "finish"; predicted.displayName = routineName
      return Prediction.update(Session.self, id, predicted.fields)
    }
    let command = CorrectSessionCommand(id: id, requestId: requestId, startedAt: startedAt, finishedAt: finishedAt, routineName: routineName, sets: sets, preserveOtherSets: preserveOtherSets)
    let predictions = (predicted.map { [$0] } ?? []) + checked.map { set in
      old.contains(where: { $0.id == set.id }) ? .update(TrainingSet.self, set.id, set.fields) : .create(TrainingSet.self, set.id, set.fields)
    } + (preserveOtherSets ? [] : old.filter { prior in !checked.contains(where: { $0.id == prior.id }) }.map { .remove(TrainingSet.self, $0.id) })
    return .write(try Plan(running: command, predicting: predictions))
  }
}
