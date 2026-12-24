import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// A workout. The server writes every field but `plan`, which the lifter and applied workout proposals revise while it is
// open; `fields` is the record as the phone holds it, without the server's two revision counters.
public struct Session: ProductEntity, Writable, Removable, Equatable {
  public static let type = Gym.Types.session
  public static let scope = Gym.scope
  public static let heldRemoval = true
  public let id: ID<Session>
  public var startedAt: Instant
  public var finishedAt: Instant?
  public var closedBy: String?
  public var routineId: ID<Routine>?
  public var historyRoutineId: ID<Routine>?
  public var plan: SessionPlan?
  public var displayName: String?
  public let unreadablePlan: JSON?
  // Unset until the plan's first change, which makes it 2.
  public let planRevision: Int?
  // The routine's revision the start took the plan from.
  public let routineRevision: Int?

  public init(id: ID<Session>, startedAt: Instant, finishedAt: Instant? = nil, closedBy: String? = nil,
              routineId: ID<Routine>? = nil, historyRoutineId: ID<Routine>? = nil,
              plan: SessionPlan? = nil, displayName: String? = nil, unreadablePlan: JSON? = nil,
              planRevision: Int? = nil, routineRevision: Int? = nil) {
    self.id = id; self.startedAt = startedAt; self.finishedAt = finishedAt; self.closedBy = closedBy
    self.routineId = routineId; self.historyRoutineId = historyRoutineId ?? routineId
    self.plan = plan; self.displayName = displayName; self.unreadablePlan = unreadablePlan
    self.planRevision = planRevision; self.routineRevision = routineRevision
  }

  public init(_ r: Fields) throws(DecodeError) {
    id = ID(r.id); startedAt = try r.instant("startedAt"); finishedAt = try r.optionalInstant("finishedAt")
    closedBy = try r.optionalString("closedBy"); routineId = try r.optionalRef("routineId", Routine.self)
    historyRoutineId = try r.optionalRef("historyRoutineId", Routine.self)
    do { plan = try SessionPlan.decode(r.json("plan")); unreadablePlan = nil }
    catch { plan = nil; unreadablePlan = r.json("plan") }
    displayName = try r.optionalString("displayName")
    planRevision = try r.optionalInt("planRevision"); routineRevision = try r.optionalInt("routineRevision")
  }

  public var isOpen: Bool { finishedAt == nil }
  public var name: String? { displayName ?? plan?.routine }
  public var planUnreadable: Bool { unreadablePlan != nil }
  public var fields: [String: JSON] {
    ["startedAt": .of(startedAt), "finishedAt": .of(finishedAt), "closedBy": .of(closedBy),
     "routineId": routineId?.json ?? .null, "historyRoutineId": historyRoutineId?.json ?? .null,
     "plan": unreadablePlan ?? plan?.json ?? .null, "displayName": .of(displayName)]
  }

  public static let checks: [Check<Session>] = [
    Check("plan") { s, _ in _ = try WorkoutPlanRules.plan(of: s) },
  ]
}

public struct VolumePart: Equatable, Sendable {
  public let id: String
  public let kg: Double?

  public init(id: String, weightKg: Double?, reps: Int?, loadCount: Int?) {
    self.id = id
    guard let weightKg, weightKg.isFinite, let reps, reps > 0, let loadCount, loadCount > 0 else { kg = nil; return }
    let lifted = max(weightKg, 0) * Double(reps)
    guard lifted.isFinite else { kg = nil; return }
    let volume = lifted * Double(loadCount)
    kg = volume.isFinite ? volume : nil
  }
}

public struct TrainingSet: ProductEntity, Writable, Removable, Equatable {
  public static let type = Gym.Types.set
  public static let scope = Gym.scope
  public static let heldRemoval = true
  public let id: ID<TrainingSet>
  public let sessionId: ID<Session>
  public let exerciseId: ID<Exercise>
  public var weightKg: Double
  public var reps: Int
  public var note: String
  public let completedAt: Instant
  public let setNumber: Int?

  public init(id: ID<TrainingSet>, sessionId: ID<Session>, exerciseId: ID<Exercise>, weightKg: Double,
              reps: Int, note: String = "", completedAt: Instant, setNumber: Int? = nil) {
    self.id = id; self.sessionId = sessionId; self.exerciseId = exerciseId; self.weightKg = weightKg
    self.reps = reps; self.note = note; self.completedAt = completedAt; self.setNumber = setNumber
  }

  public init(_ r: Fields) throws(DecodeError) {
    self.init(id: ID(r.id), sessionId: try r.ref("sessionId", Session.self), exerciseId: try r.ref("exerciseId", Exercise.self),
              weightKg: try r.double("weightKg"), reps: try r.int("reps"),
              note: try r.string("note", default: ""), completedAt: try r.instant("completedAt"),
              setNumber: r.serial("setNumber"))
  }

  public var fields: [String: JSON] {
    ["sessionId": sessionId.json, "exerciseId": exerciseId.json, "weightKg": .of(weightKg), "reps": JSON(reps),
     "note": .string(note), "completedAt": .of(completedAt)]
  }
  public func volumeKg(on exercise: Exercise?) -> Double? {
    VolumePart(id: id.json.jcsText, weightKg: weightKg, reps: reps, loadCount: exercise?.loadCount).kg
  }
  public var e1rm: Double? { GymEstimate.value(weightKg: weightKg, reps: reps) }

  public static let checks: [Check<TrainingSet>] = [
    Check("weightKg") { s, _ in s.weightKg = try SetRules.weightKg.apply(s.weightKg, at: "weightKg") },
    Check("reps") { s, _ in s.reps = try SetRules.reps.apply(s.reps, at: "reps") },
    Check("note") { s, _ in s.note = try SetRules.note.apply(s.note, at: "note") },
    Check("completedAt") { s, _ in try SessionRules.instant(s.completedAt, rule: "set.completedAt", at: "completedAt") },
  ]
}

// A.2's load bound: every load a write enters, a set's, a routine target's and a proposal line's alike, lies within
// ±2,000 kg once rounded to the cent. A load a row already holds stands, as the floor leaves it.
public enum LoadBound {
  public static let maxKg = 2000.0
  public static func held(_ weightKg: Double, rule: String, at path: Path) throws(Violation) {
    if weightKg > maxKg { throw Violation(rule: rule, path: path, reason: .above(max: maxKg)) }
    if weightKg < -maxKg { throw Violation(rule: rule, path: path, reason: .below(min: -maxKg)) }
  }
}

public enum SetRules {
  public static let weightKg = NumberSpec("set.weightKg", quantum: 0.01)
  public static let reps = NumberSpec("set.reps", min: 1, max: 500, integer: true)
  public static let note = TextSpec("set.note", unit: .bytes, min: 0, max: 4000, trim: false, nfc: false)
  public static let maxNumber = 2_147_483_647
  // The reps a lifter enters for a set they performed; `reps` admits up to 500 for history brought in from elsewhere.
  public static let loggedReps = 1...99
  public static let loadBound = "set.loadBound"
  public static let loadFloor = "set.loadFloor"
  static let rules: [Rule] = [.local(weightKg), .local(reps), .local(note),
                              .local("set.completedAt", subject: TrainingSet.type), .local(loadBound, subject: TrainingSet.type),
                              .local(loadFloor, subject: TrainingSet.type),
                              .local("set.identity", subject: TrainingSet.type), .local("set.setNumber", subject: TrainingSet.type)]

  // The load a write enters for a set, rounded to the cent, or nil where it leaves the set at the movement and load it was
  // recorded with, `recorded` being the set the log holds under its id: a recorded fact the load rules never refuse.
  public static func enteredLoad(_ entered: TrainingSet, recorded: TrainingSet?, at path: Path) throws(Violation) -> Double? {
    let load: Double = try weightKg.apply(entered.weightKg, at: path)
    return recorded?.exerciseId == entered.exerciseId && recorded?.weightKg == load ? nil : load
  }

  // A load a write enters lies within the bound, whoever enters it: a replay of recorded facts included.
  public static func bounded(_ entered: TrainingSet, recorded: TrainingSet?, at path: Path) throws(Violation) {
    guard let load = try enteredLoad(entered, recorded: recorded, at: path) else { return }
    try LoadBound.held(load, rule: loadBound, at: path)
  }

  // A load a person enters now meets its movement's floor; a movement the catalogue lacks is the log's to refuse.
  public static func floored(_ entered: TrainingSet, recorded: TrainingSet?, catalogue: Catalogue, at path: Path) throws(Violation) {
    guard let load = try enteredLoad(entered, recorded: recorded, at: path) else { return }
    try catalogue.find(entered.exerciseId)?.floored(load, rule: loadFloor, at: path)
  }

  public static func nextNumber(_ sets: [TrainingSet], sessionId: ID<Session>, exerciseId: ID<Exercise>) -> Int? {
    let last = sets.filter { $0.sessionId == sessionId && $0.exerciseId == exerciseId }.compactMap(\.setNumber).max() ?? 0
    return last >= maxNumber ? nil : last + 1
  }
}

public enum SessionRules {
  public static let staleAfterMs: Int64 = 4 * 60 * 60 * 1000
  public static let maxClockAheadMs: Int64 = 5 * 60 * 1000
  public static let maxInstantMs: Int64 = 253_402_300_799_000
  static let rules: [Rule] = ["session.startedAt", "session.finishedAt", "session.sets", "session.requestId"].map {
    .local($0, subject: Session.type)
  }

  public static func instant(_ value: Instant, rule: String, at path: Path) throws(Violation) {
    guard value.ms > 0 else { throw Violation(rule: rule, path: path, reason: .below(min: 1)) }
    guard value.ms <= maxInstantMs else { throw Violation(rule: rule, path: path, reason: .above(max: Double(maxInstantMs))) }
  }

  public static func lastActivity(_ session: Session, sets: [TrainingSet]) -> Instant {
    sets.filter { $0.sessionId == session.id }.map(\.completedAt).max() ?? session.startedAt
  }

  public static func autoCloseAt(_ session: Session, sets: [TrainingSet], now: Instant) -> Instant? {
    guard session.isOpen else { return nil }
    let last = lastActivity(session, sets: sets)
    guard now.ms >= last.ms, now.ms.subtractingReportingOverflow(last.ms).partialValue >= staleAfterMs else { return nil }
    return last
  }

  public static func drawn(_ session: Session, sets: [TrainingSet], now: Instant) -> Session {
    guard let finish = autoCloseAt(session, sets: sets, now: now) else { return session }
    var drawn = session; drawn.finishedAt = finish; drawn.closedBy = "stale"; return drawn
  }

  // A finish lands after its workout began and after its last set, never before either.
  public static func canFinishAt(_ session: Session, sets: [TrainingSet], at: Instant) -> Bool {
    at.ms > 0 && at.ms <= maxInstantMs && at.ms >= session.startedAt.ms && at.ms >= lastActivity(session, sets: sets).ms
  }
  // The moment a finish names when the lifter names none: now, or the last set when the clock reads behind it.
  public static func finishAt(_ session: Session, sets: [TrainingSet], now: Instant) -> Instant {
    max(now, lastActivity(session, sets: sets))
  }
  public static func canStartAt(_ at: Instant, now: Instant) -> Bool {
    at.ms > 0 && at.ms <= maxInstantMs && (at.ms <= now.ms || at.ms.subtractingReportingOverflow(now.ms).partialValue <= maxClockAheadMs)
  }
  public static func lateSetLands(_ session: Session, completedAt: Instant) -> Bool {
    guard let finish = session.finishedAt else { return true }
    return session.closedBy == "stale" && completedAt.ms <= finish.ms + staleAfterMs
  }
  public static func finish(_ session: Session, sets: [TrainingSet], at: Instant) throws(Violation) -> Session {
    guard canFinishAt(session, sets: sets, at: at) else { throw Violation(rule: "session.finishedAt", path: "finishedAt", reason: .custom("badInstant")) }
    if session.finishedAt != nil && session.closedBy != "stale" { return session }
    var result = session
    if let finish = session.finishedAt {
      result.finishedAt = at.ms > finish.ms + staleAfterMs ? finish : max(finish, at)
    } else { result.finishedAt = at }
    result.closedBy = "finish"
    return result
  }
  public static func crosses(_ start: Instant, _ finish: Instant, other: Session) -> Bool {
    guard let otherFinish = other.finishedAt else { return false }
    return start.ms < max(otherFinish.ms, other.startedAt.ms + 1) && other.startedAt.ms < max(finish.ms, start.ms + 1)
  }
}

public struct TrainingLog: Sendable {
  public let sessions: [Session]
  public let sets: [TrainingSet]
  public let moment: Moment
  public let firstPullComplete: Bool
  public let catalogue: Catalogue
  // Every workout as it stands at the moment, newest first.
  public let drawnSessions: [Session]
  // Each workout's sets in the order they were lifted, sorted out once for every reader.
  private let lifted: [ID<Session>: [TrainingSet]]

  public init(sessions: [Session], sets: [TrainingSet], moment: Moment, firstPullComplete: Bool = true, catalogue: Catalogue) {
    let ids = Set(sessions.map(\.id))
    let lifted = Dictionary(grouping: sets.filter { ids.contains($0.sessionId) }, by: \.sessionId).mapValues { sets in
      sets.sorted { $0.completedAt == $1.completedAt ? $0.id < $1.id : $0.completedAt < $1.completedAt }
    }
    self.init(sessions: sessions, sets: sets, lifted: lifted, moment: moment, firstPullComplete: firstPullComplete, catalogue: catalogue)
  }
  private init(sessions: [Session], sets: [TrainingSet], lifted: [ID<Session>: [TrainingSet]], moment: Moment, firstPullComplete: Bool, catalogue: Catalogue) {
    self.catalogue = catalogue
    self.sessions = sessions; self.sets = sets; self.moment = moment; self.firstPullComplete = firstPullComplete
    self.lifted = lifted
    drawnSessions = sessions.map { SessionRules.drawn($0, sets: lifted[$0.id] ?? [], now: moment.now) }.sorted {
      $0.startedAt == $1.startedAt ? $0.id < $1.id : $0.startedAt > $1.startedAt
    }
  }
  public init(_ read: Reader) throws {
    self.init(sessions: try read.repository(Session.self).all(in: .drawn), sets: try read.repository(TrainingSet.self).all(in: .drawn),
              moment: read.moment, firstPullComplete: try read.firstPullComplete(), catalogue: try Catalogue(read))
  }
  // The same records at another moment, where a workout may have gone stale.
  public func at(_ moment: Moment) -> TrainingLog {
    TrainingLog(sessions: sessions, sets: sets, lifted: lifted, moment: moment, firstPullComplete: firstPullComplete, catalogue: catalogue)
  }
  public var open: Session? { drawnSessions.first { $0.isOpen } }
  public var liveHint: Bool { open != nil }

  // Two reads draw the same log while their records and completeness agree, the sessions are drawn alike at their own
  // moments (a stale workout closes on the millisecond), and both moments fall in one local minute (days and ages).
  public func drawsTheSame(as other: TrainingLog) -> Bool {
    let minute = { (moment: Moment) in (moment.now.ms / 1000 + Int64(moment.zone.offsetSeconds(at: moment.now))) / 60 }
    return sessions == other.sessions && sets == other.sets && catalogue == other.catalogue && firstPullComplete == other.firstPullComplete
      && minute(moment) == minute(other.moment) && drawnSessions == other.drawnSessions
  }
  public func sets(session: ID<Session>) -> [TrainingSet] { lifted[session] ?? [] }
  public func volumeKg(session: ID<Session>) -> Double? {
    GymVolume.of(sets(session: session), catalogue: catalogue)
  }
  public func topE1rm(session: ID<Session>) -> Double? { GymEstimate.top(sets(session: session)) }
}

public typealias DeleteSet = Remove<TrainingSet, GymRefusal>
