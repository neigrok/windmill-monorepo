import Foundation
import SwiftUI
import Observation
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncObservation
import SyncSchema

// The workout clock counts from the start; the second clock exists once a set does, and counts from the latest one.
struct WorkoutClocks: Equatable {
  let workoutMs: Int64
  let sinceSetMs: Int64?
  init(session: Session, sets: [TrainingSet], now: Instant) {
    let latest = sets.filter { $0.sessionId == session.id }.map(\.completedAt).max()
    let until = session.finishedAt ?? now
    workoutMs = max(0, until.ms - session.startedAt.ms)
    sinceSetMs = latest.map { max(0, until.ms - $0.ms) }
  }
  // None before the first set.
  func rest(target: RestTarget?) -> WorkoutRest? { sinceSetMs.map { WorkoutRest(sinceMs: $0, target: target) } }
  // A clock as the app's locale writes one: *2:14*, *1:02:05*.
  static func reading(_ ms: Int64) -> String {
    let duration = Duration.seconds(max(0, ms / 1_000))
    return duration.formatted(.time(pattern: duration < .seconds(3_600) ? .minuteSecond : .hourMinuteSecond).locale(.app))
  }
  // A clock in words, its empty parts left out: *2 minutes, 14 seconds*.
  static func spoken(_ ms: Int64) -> String {
    Duration.seconds(max(0, ms / 1_000)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide).locale(.app))
  }
}

// The rest under way before a movement's next set: the time since the last set, and the movement's rest target where it has one.
struct WorkoutRest: Equatable {
  let sinceMs: Int64
  let target: RestTarget?
  var reached: Bool { target?.isReached(sinceMs: sinceMs) ?? false }
  // None with no target.
  var leftMs: Int64? { target.map { max(0, Int64($0.seconds) * 1_000 - sinceMs) } }
  var reading: String { WorkoutClocks.reading(sinceMs) }
  var targetReading: String? { target.map { "/ " + WorkoutClocks.reading(Int64($0.seconds) * 1_000) } }
  var spoken: String {
    let since = WorkoutClocks.spoken(sinceMs)
    guard let target else { return since }
    return String(localized: "\(since), target \(WorkoutClocks.spoken(Int64(target.seconds) * 1_000))", comment: "Time since the last set, then the rest target")
  }
}

struct RestAhead: Equatable {
  let after: ID<TrainingSet>
  let target: RestTarget
}

// One movement in this workout: its sets in the order they were logged, then the current set and the plan still ahead.
// A row keeps its place as sets are logged, so the set a lifter logs takes over the current row and the next one moves up.
nonisolated struct MovementLedger: Equatable {
  enum Place: Equatable { case logged(TrainingSet), current, planned }
  struct Row: Identifiable, Equatable {
    let id: Int
    let marker: String
    // The load and the reps the row reads: a logged row's as lifted, an open row's as the plan expects them, the load nil
    // while it waits on last time. A current row past the plan has neither and reads as an open target.
    let load: String?
    let reps: String?
    // What the plan asks of a current or planned row; nil where it asks nothing, and on a logged row.
    let target: SetTarget?
    let place: Place
    var set: TrainingSet? { if case .logged(let set) = place { set } else { nil } }
    var note: String? { if let note = set?.note, !note.isEmpty { note } else { nil } }
    var reading: String { reps.map { GymReadout.effort(load: load ?? "—", reps: $0) } ?? GymReadout.open }
  }
  let sets: [TrainingSet]
  let plan: RoutineEntry?
  let lastTime: LastTime

  var targets: [SetTarget] { plan?.sets ?? [] }
  var performed: Int { sets.count }
  var currentTarget: SetTarget? { performed < targets.count ? targets[performed] : nil }
  // The logged rows, the current one and the plan still ahead; the loads the plan expects of the open rows are read once,
  // and no set logged today changes them.
  var rows: [Row] {
    let logged = sets.enumerated().map { index, set in
      Row(id: index, marker: SetRow.marker(set, in: sets), load: GymReadout.weight(set.weightKg), reps: String(set.reps), target: nil, place: .logged(set))
    }
    let expected = Prefill.expectedLoads(lifted: performed, planEntry: plan, lastTime: lastTime)
    return logged + [open(at: performed, expected: expected, place: .current)]
      + targets.indices.dropFirst(performed + 1).map { open(at: $0, expected: expected, place: .planned) }
  }
  // The set that waits.
  var current: Row { rows[performed] }
  // The row at a slot still to lift: the plan's target for it and, from the loads the plan expects of the open slots, its
  // load, nil while it waits on last time.
  func open(at slot: Int, expected: [Double?], place: Place) -> Row {
    let target = slot < targets.count ? targets[slot] : nil
    let load = target == nil ? nil : expected[slot - performed]
    return Row(id: sets.count + slot - performed, marker: "\(slot + 1)", load: load.map { GymReadout.weight($0) },
               reps: target.map { GymReadout.repTarget($0.reps) }, target: target, place: place)
  }
  // Planned rows state the plan, so the line under the name speaks only for a planned movement that holds no targets.
  var planLine: String? { plan != nil && targets.isEmpty ? String(localized: "plan \(GymReadout.open)", comment: "What a movement's plan holds: plan 3 × 5, or plan open") : nil }
  // This workout's count: the sets against the plan's, or alone where the movement has no targets.
  var tally: String { targets.isEmpty ? GymCount.of(performed, .set) : String(localized: "\(performed) of \(targets.count) sets", locale: .app) }
  var complete: Bool { !targets.isEmpty && performed >= targets.count }
  // A movement waits on a set while its plan asks more than it has, or, asking none, while nothing is logged on it.
  var waits: Bool { targets.isEmpty ? performed == 0 : performed < targets.count }
}

nonisolated struct WorkoutWalk: Equatable, Sendable {
  var order: [ID<Exercise>] = []
  var selected: ID<Exercise>?
  var hidden = false
  // The plan the workout started with, kept from the first change this phone makes to it.
  var startedPlan: SessionPlan?
  // Gym's other device rows share the prefix; a walk is the one that holds an order.
  static let rowPrefix = "rack:"
  static func isWalk(_ row: JSON) -> Bool { if case .array? = row["order"] { true } else { false } }
  static func key(_ session: ID<Session>) -> String { rowPrefix + "\(session.record)" }
  // Engine §7.7 write map step 1's keys for gym: a start the server joined to the workout already open takes the walk this
  // phone kept under the id it minted to the joined workout.
  static let renameDeviceKey: DeviceKeyRename = { product, key, type, from, to in
    product == "gym" && type == Gym.Types.session && key == Self.key(ID(from)) ? Self.key(ID(to)) : key
  }
  init() {}
  init(_ json: JSON?) throws {
    guard let json else { return }
    let object = try json.asObject()
    order = try object["order"]?.asArray().map { ID<Exercise>(RecordID(try $0.asString())) } ?? []
    selected = try object["selected"].flatMap { $0.isNull ? nil : ID<Exercise>(RecordID(try $0.asString())) }
    hidden = try object["hidden"]?.asBool() ?? false
    startedPlan = try SessionPlan.decode(object["startedPlan"])
  }
  var json: JSON {
    .object(["order": .array(order.map(\.json)), "selected": selected?.json ?? .null, "hidden": .bool(hidden),
             "startedPlan": startedPlan?.json ?? .null])
  }
  mutating func merge(session: Session, sets: [TrainingSet]) {
    for id in (session.plan?.entries.map(\.exerciseId) ?? []) + sets.map(\.exerciseId) where !order.contains(id) { order.append(id) }
    if selected == nil || !order.contains(selected!) { selected = sets.last?.exerciseId ?? order.first }
  }
  // The walk a set leaves when it completes the selected movement's plan: on to the next movement in order that still
  // waits on a set, from the top again past the end. In a workout that follows a plan, a movement the plan no longer
  // names, taken out on another phone, waits on nothing. None when the set leaves the movement short of its plan or past
  // it, or no movement waits.
  func movingOn(after set: TrainingSet, in session: Session, sets: [TrainingSet]) -> WorkoutWalk? {
    let ledger = { (id: ID<Exercise>) in
      MovementLedger(sets: sets.filter { $0.exerciseId == id }, plan: session.plan?.entries.first { $0.exerciseId == id },
                     lastTime: LastTime(exerciseId: id, isComplete: false))
    }
    let waiting = { (id: ID<Exercise>) in
      let movement = ledger(id)
      return movement.waits && (session.plan == nil || movement.plan != nil)
    }
    let finished = ledger(set.exerciseId)
    guard selected == set.exerciseId, !finished.targets.isEmpty, finished.performed == finished.targets.count,
          let place = order.firstIndex(of: set.exerciseId),
          let next = (order[(place + 1)...] + order[..<place]).first(where: waiting) else { return nil }
    var walk = self; walk.selected = next
    return walk
  }
}

struct KeepWorkoutWalk: Action {
  let sessionId: ID<Session>
  let walk: WorkoutWalk
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> Session? { try read.repository(Session.self).find(sessionId, in: .drawn) }
  func decide(_ loaded: Session?, ids: IDSource) -> Decision<Void, GymRefusal> {
    guard loaded != nil else { return .refuse(.gone(sessionId.ref, .predicted)) }
    var plan = Plan(); plan.device(WorkoutWalk.key(sessionId), walk.json); return .write(plan)
  }
}

// Every walk but the open workout's, forgotten as a receipt closes: its own, one whose receipt the app closed on before, and
// one whose workout has been discarded since, here or on another phone.
struct ForgetPastWalks: Action {
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> [String] {
    let rows = try read.devices(prefix: WorkoutWalk.rowPrefix)
    let open = Set(try read.repository(Session.self).all(in: .drawn).filter(\.isOpen).map { WorkoutWalk.key($0.id) })
    return rows.members.filter { WorkoutWalk.isWalk($0.value) && !open.contains($0.key) }.map(\.key)
  }
  func decide(_ keys: [String], ids: IDSource) -> Decision<Void, GymRefusal> {
    guard !keys.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    for key in keys { plan.device(key, nil) }
    return .write(plan)
  }
}

// The open workout's discard and, in the same act, the walk this phone kept for it.
struct DiscardWorkout: ActAction {
  let id: ID<Session>
  func load(_ read: ActReader) throws -> FoundWorkout { try DiscardOpenSession(id).load(read) }
  func decide(_ loaded: FoundWorkout, ids: ActIDSource) throws(Violation) -> ActDecision<Void, GymRefusal> {
    let discard: [ScopedPlan]
    switch try DiscardOpenSession(id).decide(loaded, ids: ids) {
    case .write(let act, _): discard = act.segments
    case .unchanged: discard = []
    case .refuse(let refusal): return .refuse(refusal)
    }
    var forgotten = Plan(); forgotten.device(WorkoutWalk.key(id), nil)
    return .write(ActPlan(discard + [ScopedPlan(Gym.scope, forgotten)]), ())
  }
}

// One change of this workout's plan, the lifter's edit or an applied proposal, and the walk it leaves, in one gesture: a
// movement the plan gains, loses or swaps does the same in the walk, which keeps the plan the workout started with.
struct ChangeWorkoutPlan<Change: Action>: Action where Change.Result == Void, Change.Refusal == GymRefusal {
  let sessionId: ID<Session>
  let change: Change
  var walk: WorkoutWalk? = nil
  var scope: ScopeRef { change.scope }
  func load(_ read: Reader) throws -> (change: Change.Loaded, session: Session?, walk: WorkoutWalk) {
    (try change.load(read), try read.repository(Session.self).find(sessionId, in: .drawn),
     try WorkoutWalk(read.device(WorkoutWalk.key(sessionId))))
  }
  func decide(_ loaded: (change: Change.Loaded, session: Session?, walk: WorkoutWalk), ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    switch try change.decide(loaded.change, ids: ids) {
    case .write(var plan, _):
      var next = walk ?? loaded.walk
      next.startedPlan = loaded.session?.startedPlan(kept: loaded.walk.startedPlan)
      plan.device(WorkoutWalk.key(sessionId), next.json)
      return .write(plan)
    case let decision: return decision
    }
  }
}

extension WorkoutPlan.Operation {
  // The label `gym_workout_plan_changed` reports the operation under.
  var action: String {
    switch self {
    case .retarget: "retarget"
    case .addSet: "add_set"
    case .removeSet: "remove_set"
    case .swap: "swap"
    case .addMovement: "add_movement"
    case .removeMovement: "remove_movement"
    case .setRest: "rest"
    }
  }
}

// Every workout this phone starts follows a routine; one without arrives only from elsewhere, as a connected agent's.
struct StartWorkout: Action {
  let id: ID<Session>
  let routineId: ID<Routine>
  var scope: ScopeRef { Gym.scope }
  var start: StartSession { StartSession(id: id, routineId: routineId) }
  typealias Loaded = (start: StartSession.Loaded, replica: String, anonymous: Bool)
  func load(_ read: Reader) throws -> Loaded { (try start.load(read), read.replica, read.isAnonymous) }
  func decide(_ loaded: Loaded, ids: IDSource) throws(Violation) -> Decision<ID<Session>, GymRefusal> {
    if loaded.start.prior { return .unchanged(id) }
    guard loaded.start.routine != nil else { return .refuse(.gone(routineId.ref, .predicted)) }
    let decision = try start.decide(loaded.start, ids: ids)
    guard case .write(var plan, let result) = decision else { return decision }
    plan.device(WorkoutActivityRecord.key, WorkoutActivityRecord(sessionID: id.description, replica: loaded.replica, anonymous: loaded.anonymous).json)
    return .write(plan, result)
  }
}

struct LogWorkoutSet: Action {
  let value: TrainingSet
  let session: Session
  let previousSets: [TrainingSet]
  var offer: WorkoutActivityOffer? = nil
  // The walk the set leaves, saved with it, when the set moves the rack on to another movement.
  var walk: WorkoutWalk? = nil
  var scope: ScopeRef { Gym.scope }
  // Logged order is completion order: a clock that has not moved past the latest set still puts the new set after it.
  nonisolated static func completedAt(_ now: Instant, after sets: [TrainingSet]) -> Instant {
    guard let latest = sets.map(\.completedAt.ms).max(), latest >= now.ms else { return now }
    return Instant(ms: latest + 1)
  }
  nonisolated static func matchesOfferedSets(_ current: [TrainingSet], _ offered: [TrainingSet]) -> Bool {
    guard current.count == offered.count else { return false }
    return zip(current.sorted { $0.id < $1.id }, offered.sorted { $0.id < $1.id }).allSatisfy {
      $0.0.id == $0.1.id && $0.0.fields == $0.1.fields
    }
  }
  func load(_ read: Reader) throws -> (FoundWorkout, WorkoutActivityRecord?, String, WorkoutWalk, Bool, Bool) {
    (try AppendSet(value).load(read), try read.device(WorkoutActivityRecord.key).map(WorkoutActivityRecord.init), read.replica,
     try WorkoutWalk(read.device(WorkoutWalk.key(session.id))), try read.queuedFinishes().contains(session.id), read.isAnonymous)
  }
  func decide(_ input: (FoundWorkout, WorkoutActivityRecord?, String, WorkoutWalk, Bool, Bool), ids: IDSource) throws(Violation) -> Decision<ID<TrainingSet>, GymRefusal> {
    let loaded = input.0
    let current = loaded.drawnSets.sorted { $0.id < $1.id }
    if let offer {
      guard let record = input.1, record.ownerID == offer.ownerID, record.replica == input.2, record.anonymous == input.5,
            !input.3.hidden, !input.4, input.3.selected?.description == offer.movementID,
            record.baseline == WorkoutActivityRecord.snapshot(session: session, sets: current),
            record.offer == offer, value.id.description == offer.setID,
            value.sessionId.description == offer.sessionID, value.exerciseId.description == offer.movementID,
            value.weightKg == offer.weightKg, value.reps == offer.reps,
            SessionRules.autoCloseAt(session, sets: loaded.sets, now: loaded.moment.now) == nil else { return .refuse(.stale(session.id.ref, .predicted)) }
    }
    guard let drawn = loaded.drawn, drawn.stands(with: current, as: session, with: previousSets) else {
      return .refuse(.stale(session.id.ref, .predicted))
    }
    switch try AppendSet(value).decide(loaded, ids: ids) {
    case .write(var plan, let result):
      if let walk { plan.device(WorkoutWalk.key(session.id), walk.json) }
      return .write(plan, result)
    case let decision: return decision
    }
  }
}

@Observable @MainActor final class WorkoutState {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  nonisolated deinit {}
  unowned let gym: GymModel
  var sessionId: ID<Session>?
  var walk = WorkoutWalk()
  // The rack drafts load and reps only: a new set is Working, and the Fix sheet is where a kind changes.
  private var rackWeightKg = Prefill.emptyBarKg
  private var rackReps = Prefill.emptyBarReps
  @ObservationIgnored private(set) var rackSave: Task<Void, Never>?
  @ObservationIgnored private var rackBase: Prefill?
  var weightKg: Double {
    get { rackWeightKg }
    set { adjustRack(weightKg: newValue, reps: reps) }
  }
  var reps: Int {
    get { rackReps }
    set { adjustRack(weightKg: weightKg, reps: newValue) }
  }
  // While the rack's load is typed in, each key edits the rack as the ladder does, without a tick or a save of its own: a
  // load the keys changed counts once, as the field lets go, when whatever the rack holds is saved at once. A change of
  // movement or of account saves it first, and the field's text follows the rack.
  var typingLoad = false {
    didSet {
      guard oldValue != typingLoad else { return }
      rackEditingChanged(from: oldValue || wheelOpen)
      if typingLoad { loadTyped = false; gym.telemetry.event("gym_workout_load_typed", properties: ["screen": "workout", "action": "open"]); return }
      // A field let go by an account change drops what it typed without a word: the rack returns to what it held.
      if gym.accountTransition { if let previous = rackBase { restoreRack(weightKg: previous.weightKg, reps: previous.reps) }; return }
      if loadTyped { adjustments += 1; gym.telemetry.event("gym_workout_load_typed", properties: ["screen": "workout", "action": "land"]) }
      flushRack()
    }
  }
  @ObservationIgnored private var loadTyped = false
  func typeLoad(_ weightKg: Double) {
    guard weightKg != self.weightKg else { return }
    loadTyped = true; editRack(weightKg: weightKg, reps: reps)
  }
  // How often the lifter changed load or reps; a prefill or a restored value is not theirs and leaves it.
  private(set) var adjustments = 0
  // The rack holds what the last prefill put there: a plan edit moves the rack only while the lifter has not touched it, nor
  // brought back numbers of their own, since.
  @ObservationIgnored private var rackPrefilled = true
  var paging = false { didSet { if oldValue != paging { activityChanged() } } }
  var message: String?
  private var messageCause: MessageCause? { MessageCause(message) }
  var finishQueued = false { didSet { if oldValue != finishQueued { activityChanged() } } }
  var receipt: WorkoutReceiptData?
  // Finish was taken: its receipt is owed until the log shows the finish, at once for the finish this phone predicts and
  // at the server's confirmation for one queued without its prediction.
  @ObservationIgnored var receiptOwed = false
  // The finish this phone predicted that the log has not answered yet.
  @ObservationIgnored var predictedFinish: ID<Session>?
  var handoff: WorkoutHandoff?
  // The rack is being edited while the reps wheel is up or the load is typed in: the Live Activity's offer is revoked for
  // as long as it is, and comes back with the rack's next write. It is read from the two, so a typed load lands with the
  // editing already over and the offer rides on the land's own write.
  var wheelOpen = false { didSet { if oldValue != wheelOpen { rackEditingChanged(from: oldValue || typingLoad) } } }
  var rackEditing: Bool { wheelOpen || typingLoad }
  private func rackEditingChanged(from previous: Bool) {
    guard previous != rackEditing else { return }
    if rackEditing { _ = activityOffer() }
    activityChanged()
  }
  @ObservationIgnored var offerSession: Session?
  @ObservationIgnored var offerSets: [TrainingSet] = []
  // The room still shows the workout the rack was filled from; logging the set asks the same of the store.
  var rackStands: Bool { session?.stands(with: sets, as: offerSession, with: offerSets) ?? false }
  @ObservationIgnored var drafts: [ID<Exercise>: Prefill] = [:]
  // The set whose rest last reached its target, so each rest is reached once; each reach the lifter may feel counts here.
  @ObservationIgnored var restReachedAfter: ID<TrainingSet>?
  private(set) var restReaches = 0

  init(gym: GymModel) { self.gym = gym; restore() }
  func restoreRack(weightKg: Double, reps: Int) {
    rackSave?.cancel(); rackSave = nil; rackBase = nil
    rackWeightKg = weightKg; rackReps = reps
    activityChanged()
  }
  func adjustRack(weightKg: Double, reps: Int) {
    guard weightKg != self.weightKg || reps != self.reps else { return }
    editRack(weightKg: weightKg, reps: reps)
    adjustments += 1
  }
  func editRack(weightKg: Double, reps: Int) {
    guard weightKg != self.weightKg || reps != self.reps else { return }
    rackPrefilled = false
    if rackBase == nil { rackBase = Prefill(weightKg: self.weightKg, reps: self.reps) }
    rackWeightKg = weightKg; rackReps = reps
    guard !typingLoad else { return }
    rackSave?.cancel()
    rackSave = Task { @MainActor [weak gym] in
      do { try await Task.sleep(for: .milliseconds(45)) } catch { return }
      gym?.workout.flushRack()
    }
  }
  static let rackUnchanged = String(localized: "The rack could not be changed. Try again.")
  // One save per burst of taps, reported once; an account change flushes first, so a burst that meets one is refused aloud.
  @discardableResult func flushRack() -> Bool {
    guard let previous = rackBase else { return true }
    rackSave?.cancel(); rackSave = nil; rackBase = nil
    let weightKg = self.weightKg, reps = self.reps
    let adjusted = { (outcome: String) in
      self.gym.telemetry.event("gym_workout_adjusted", properties: ["screen": "workout", "field": weightKg != previous.weightKg ? "weight" : "reps", "outcome": outcome])
    }
    guard !gym.accountTransition else {
      message = Self.rackUnchanged; gym.error = message
      restoreRack(weightKg: previous.weightKg, reps: previous.reps); adjusted("refused"); return false
    }
    var revoke: WorkoutActivityRecord?
    do {
      if let sessionId, var record = try activityRecord() {
        record.offer = nil; revoke = record
        if canLog, !rackEditing, !gym.workoutHidden,
           weightKg.isFinite, SetRules.loggedReps.contains(reps),
           rackStands, let session, let selected {
          record.offer = WorkoutActivityOffer(ownerID: record.ownerID, sessionID: session.id.description,
            movementID: selected.description, weightKg: weightKg, reps: reps, setID: gym.runner.mint(TrainingSet.self).description)
          record.baseline = activityBaseline
        }
        let result = try gym.runner.run(KeepWorkoutActivity(sessionID: sessionId, record: record, walk: walk))
        if let refusal = result.refusal {
          gym.refusal = refusal; message = gym.message(refusal); gym.error = message
          restoreRack(weightKg: previous.weightKg, reps: previous.reps); adjusted("refused")
          return false
        }
      }
    } catch {
      gym.report("gym_activity_update", error)
      if let revoke, let sessionId {
        do {
          if try gym.runner.run(KeepWorkoutActivity(sessionID: sessionId, record: revoke, walk: walk)).refusal != nil {
            gym.readFailed = true
          }
        } catch { gym.readFailed = true; gym.report("gym_activity_update", error) }
      } else { gym.readFailed = true }
      message = Self.rackUnchanged; gym.error = message
      restoreRack(weightKg: previous.weightKg, reps: previous.reps); adjusted("failed")
      return false
    }
    restoreRack(weightKg: weightKg, reps: reps); adjusted("ok")
    if messageCause == .rackUnchanged {
      message = nil
      if gym.errorCause == .rackUnchanged { gym.error = nil }
    }
    return true
  }
  var session: Session? { gym.sessions.first { $0.id == sessionId } ?? receipt?.session }
  var sets: [TrainingSet] { gym.log?.sets(session: sessionId ?? ID("missing")) ?? [] }
  var selected: ID<Exercise>? { walk.selected }
  var currentSets: [TrainingSet] { sets.filter { $0.exerciseId == selected } }
  var entry: RoutineEntry? { session?.plan?.entries.first { $0.exerciseId == selected } }
  func planIndex(_ id: ID<Exercise>) -> Int? { session?.plan?.entries.firstIndex { $0.exerciseId == id } }
  // A movement with a logged set keeps its plan; one with nothing logged takes edits while the workout is open.
  func canEditPlan(_ id: ID<Exercise>) -> Bool {
    session?.isOpen == true && planIndex(id) != nil && !sets.contains { $0.exerciseId == id }
  }
  func restTarget(_ id: ID<Exercise>) -> RestTarget? {
    RestTarget.of(session?.plan?.entries.first { $0.exerciseId == id }, rest: gym.restSettings)
  }
  func rest(_ id: ID<Exercise>) -> WorkoutRest? { clocks?.rest(target: restTarget(id)) }
  var latestSet: TrainingSet? { sets.max { $0.completedAt.ms < $1.completedAt.ms } }
  // The rest before the selected movement's next set, by the set it began after and its target.
  var restAhead: RestAhead? {
    guard session?.isOpen == true, let selected, let latestSet, let target = restTarget(selected) else { return nil }
    return RestAhead(after: latestSet.id, target: target)
  }
  // Waits for the rest ahead and reports its target as it is reached. A target already behind is never reported late.
  func awaitRest() async {
    guard let selected else { return }
    while let left = rest(selected)?.leftMs, left > 0 {
      guard (try? await Task.sleep(for: .milliseconds(left))) != nil else { return }
      if rest(selected)?.reached == true { reachRest() }
    }
  }
  func reachRest() {
    guard let latest = latestSet?.id, latest != restReachedAfter else { return }
    restReachedAfter = latest
    restReaches += 1
    gym.telemetry.event("gym_rest_target_reached", properties: ["screen": "workout"])
  }
  // With no log read yet, the movement's last time is not known.
  func ledger(_ id: ID<Exercise>) -> MovementLedger {
    MovementLedger(sets: sets.filter { $0.exerciseId == id }, plan: session?.plan?.entries.first { $0.exerciseId == id },
                   lastTime: gym.log?.lastTime(for: id) ?? LastTime(exerciseId: id, isComplete: false))
  }
  // The clocks read the log's time, which stamped the start and the sets; this phone's time stands in when it cannot be read.
  var clocks: WorkoutClocks? {
    guard let session else { return nil }
    let now = (try? gym.runner.moment().now) ?? Instant(Date.now)
    return WorkoutClocks(session: session, sets: sets, now: now)
  }
  var isPresented: Bool { (!gym.workoutHidden && gym.openSession != nil) || receipt != nil }
  var canLog: Bool { session?.isOpen == true && selected != nil && !paging && !finishQueued && !gym.accountTransition && !gym.readFailed }

  func restore() {
    if gym.readFailed { gym.refresh(); guard !gym.readFailed else { finishQueued = true; return } }
    guard let open = gym.openSession else { return }
    let restored: (WorkoutWalk, Bool)
    do {
      restored = try gym.runner.read(Gym.scope) { read in
        (try WorkoutWalk(read.device(WorkoutWalk.key(open.id))),
         try read.queuedFinishes().contains(open.id))
      }
    }
    catch {
      finishQueued = true; message = Self.orderUnread
      gym.failRead(error); return
    }
    if sessionId != open.id { drafts = [:]; receipt = nil; receiptOwed = false; predictedFinish = nil; handoff = nil }
    sessionId = open.id; (walk, finishQueued) = restored
    if messageCause == .orderUnread { message = nil }
    walk.merge(session: open, sets: sets)
    prefill(); restoreActivityDraft()
  }
  func reconcile() {
    if gym.readFailed { gym.refresh(); guard !gym.readFailed else { finishQueued = true; return } }
    if let open = gym.openSession, open.id != sessionId { restore() }
    guard !gym.readFailed, let session else { return }
    let awaitingReceipt = finishQueued || receiptOwed, previousSelected = selected
    do {
      (walk, finishQueued) = try gym.runner.read(Gym.scope) { read in
        (try WorkoutWalk(read.device(WorkoutWalk.key(session.id))),
         try read.queuedFinishes().contains(session.id))
      }
    } catch {
      finishQueued = true; gym.failRead(error); return
    }
    if messageCause == .orderUnread { message = nil }
    walk.merge(session: session, sets: sets)
    if previousSelected != selected { prefill(); restoreActivityDraft() }
    else if let previous = offerSession, previous.plan != session.plan, LogWorkoutSet.matchesOfferedSets(sets, offerSets),
            !rackFollows(from: previous, to: session) {
      // The plan changed and the rack's numbers stand: they are offered against the plan as it is now.
      offerSession = session; activityChanged()
    } else if !rackStands {
      let pending = rackBase.map { _ in Prefill(weightKg: weightKg, reps: reps) }
      prefill()
      if let pending { editRack(weightKg: pending.weightKg, reps: pending.reps) }
    }
    // The log answered the finish this phone predicted. A refusal gives the workout back as the log holds it, without the
    // receipt or the way out that finish offered.
    if predictedFinish == session.id, !finishQueued {
      predictedFinish = nil
      if session.closedBy != "finish" {
        receiptOwed = false
        if receipt?.session.id == session.id { receipt = nil }
        if handoff == .detail(session.id) || handoff == .keep(session.id) { handoff = nil }
        gym.telemetry.event("gym_session_finished", properties: ["screen": "workout", "outcome": "refused", "trigger": "sync"])
      }
    }
    if awaitingReceipt && session.closedBy == "finish" { completeFinish(session) }
  }
  func retryRead() { gym.refresh(); reconcile() }
  func prefill() {
    guard let session, let selected else { offerSession = nil; return }
    let value = Prefill.of(todaySets: currentSets, planEntry: entry, lastTime: gym.log?.lastTime(for: selected))
    restoreRack(weightKg: value.weightKg, reps: min(SetRules.loggedReps.upperBound, value.reps))
    offerSession = session; offerSets = sets; rackPrefilled = true
  }
  // Numbers the lifter left on the rack come back as theirs: a draft kept for the movement, or the offer outside the app.
  func restoreDraft(_ draft: Prefill) {
    guard draft.weightKg != weightKg || draft.reps != reps else { return }
    restoreRack(weightKg: draft.weightKg, reps: draft.reps)
    rackPrefilled = false
  }
  // A plan edit prefills the rack again only when it changed the selected movement's current slot and the lifter has not
  // touched the rack since its last prefill.
  func rackFollows(from previous: Session, to next: Session) -> Bool {
    guard let selected, rackBase == nil, rackPrefilled else { return false }
    let slot = { (session: Session) in
      MovementLedger(sets: self.currentSets, plan: session.plan?.entries.first { $0.exerciseId == selected },
                     lastTime: LastTime(exerciseId: selected, isComplete: false)).currentTarget
    }
    return slot(previous) != slot(next)
  }
  @discardableResult func keep(_ next: WorkoutWalk) -> Bool {
    guard !gym.readFailed, let sessionId, gym.run(KeepWorkoutWalk(sessionId: sessionId, walk: next))?.refusal == nil,
          gym.error == nil else { message = gym.error; return false }
    walk = next; activityChanged(); return true
  }
  func select(_ id: ID<Exercise>) {
    guard walk.order.contains(id), id != selected else { return }
    guard flushRack() else { return }
    if let selected { drafts[selected] = Prefill(weightKg: weightKg, reps: reps) }
    var next = walk; next.selected = id
    guard keep(next) else { return }
    prefill()
    if let draft = drafts[id] { restoreDraft(draft) }
  }
  @discardableResult func add(_ id: ID<Exercise>) -> Bool {
    guard session?.isOpen == true, !walk.order.contains(id), gym.catalogue.find(id) != nil,
          !finishQueued, !paging, !gym.accountTransition, !gym.readFailed else { return false }
    guard flushRack() else { return false }
    var next = walk; next.order.append(id); next.selected = id
    let prior = selected, draft = Prefill(weightKg: weightKg, reps: reps)
    // A workout that follows a plan takes the movement into it, with no targets; one with no plan holds it in the walk.
    guard session?.plan == nil ? keep(next) : revise([.addMovement(id)], walk: next, against: session?.plan) else { return false }
    if let prior { drafts[prior] = draft }
    prefill()
    return true
  }
  func move(from: IndexSet, to: Int) {
    var next = walk; next.order.move(fromOffsets: from, toOffset: to); _ = keep(next)
  }
  func canRemove(_ id: ID<Exercise>) -> Bool { !sets.contains { $0.exerciseId == id } }
  func remove(_ id: ID<Exercise>) {
    guard flushRack() else { return }
    guard canRemove(id) else { message = String(localized: "A movement with a logged set stays in this workout."); return }
    var next = walk; next.order.removeAll { $0 == id }
    let leaving = selected == id
    if leaving { next.selected = next.order.first }
    // A routine may name a movement twice: it leaves whole, each of its entries last to first so every earlier place stands.
    let entries = (session?.plan?.entries ?? []).enumerated().filter { $0.element.exerciseId == id }.map(\.offset)
    let removals = entries.reversed().map { WorkoutPlan.Operation.removeMovement(index: $0) }
    guard removals.isEmpty ? keep(next) : revise(removals, walk: next, against: session?.plan) else { return }
    drafts[id] = nil
    // The rack moves only when the movement it stood at left.
    guard leaving else { return }
    prefill()
    if let selected, let draft = drafts[selected] { restoreDraft(draft) }
  }
  // The movement takes `id`'s place, its planned sets and rest, after the edits `operations` stage, in one save.
  @discardableResult func swap(_ id: ID<Exercise>, to replacement: ID<Exercise>, after operations: [WorkoutPlan.Operation] = [],
                               against base: SessionPlan?) -> Bool {
    guard let index = planIndex(id) else { return false }
    var next = walk
    if let place = next.order.firstIndex(of: id) { next.order[place] = replacement }
    if next.selected == id { next.selected = replacement }
    return revise(operations + [.swap(index: index, exerciseId: replacement)], walk: next, against: base)
  }
  // One edit of this workout's plan, saved with the walk it leaves, against the plan its editor opened on; each kind of
  // change it makes is reported once. The durable offer is minted again over the new plan, and the rack follows it only
  // as `rackFollows` says.
  @discardableResult func revise(_ operations: [WorkoutPlan.Operation], walk next: WorkoutWalk? = nil, against base: SessionPlan?) -> Bool {
    let report = { (outcome: String) in
      for action in operations.map(\.action).reduce(into: [String](), { if !$0.contains($1) { $0.append($1) } }) {
        self.gym.telemetry.event("gym_workout_plan_changed", properties: ["action": action, "outcome": outcome, "door": "workout"])
      }
    }
    guard !operations.isEmpty else { return true }
    guard flushRack(), let session, session.isOpen, !finishQueued, !paging, !gym.accountTransition, !gym.readFailed else {
      report("refused"); return false
    }
    let revision = ReviseWorkoutPlan(sessionId: session.id, base: base, operations: operations)
    guard let result = gym.run(ChangeWorkoutPlan(sessionId: session.id, change: revision, walk: next)) else { message = gym.error; report("failed"); return false }
    guard result.refusal == nil else { message = gym.error; report("refused"); return false }
    if let next { walk = next }
    report("ok")
    reconcile(); activityChanged()
    return true
  }
  // A set offered outside the app that completes its movement's plan moves the rack on to the next movement waiting on a
  // set, in the same save, so the Live Activity and the control offer that movement next; in the app the lifter pages on.
  @discardableResult func logSet(offered: WorkoutActivityOffer? = nil) -> Bool {
    guard flushRack() else { return false }
    guard canLog, let selected, let session else { message = String(localized: "Check the weight and reps before logging."); return false }
    guard rackStands else { message = String(localized: "The workout changed. Check the current set."); prefill(); return false }
    guard weightKg.isFinite, SetRules.loggedReps.contains(reps) else { message = String(localized: "Check the weight and reps before logging."); return false }
    let offer = offered ?? activityOffer()
    let now: Instant
    do { now = try gym.runner.moment().now }
    catch { message = String(localized: "The workout could not be read. Check the current set."); gym.report("gym_read", error); return false }
    let value = TrainingSet(id: offer.map { ID<TrainingSet>(RecordID($0.setID)) } ?? gym.runner.mint(TrainingSet.self), sessionId: session.id, exerciseId: selected,
                            weightKg: weightKg, reps: reps, completedAt: LogWorkoutSet.completedAt(now, after: sets),
                            setNumber: SetRules.nextNumber(gym.sets, sessionId: session.id, exerciseId: selected))
    let next = offered == nil ? nil : walk.movingOn(after: value, in: session, sets: sets + [value])
    guard let result = gym.run(LogWorkoutSet(value: value, session: session, previousSets: sets, offer: offer, walk: next)), result.refusal == nil else {
      if case .stale = gym.refusal { message = String(localized: "The workout changed. Check the current set.") }
      else { message = gym.error }; return false
    }
    gym.telemetry.event("gym_set_logged", properties: ["screen": "workout", "outcome": "ok"])
    drafts[selected] = nil; message = nil
    if let next { walk = next }
    prefill()
    if let moved = next?.selected, let draft = drafts[moved] { restoreDraft(draft) }
    activityChanged()
    return true
  }

  static let orderUnread = String(localized: "The workout is saved. Its movement order could not be read. Try again.")
  // What a plan editor says as it closes under a set the movement just took.
  static func loggedNow(_ movement: String) -> String { String(localized: "\(movement) has a logged set now. Nothing changed.") }

  // Finish ends the workout on this phone at once, whatever the network: the finish is predicted and saved here, the
  // receipt shows, and the engine sends `gym.finish` after every set logged before it.
  func finish() {
    guard flushRack() else { return }
    guard !paging, let session, session.isOpen, !gym.readFailed, !gym.accountTransition else { return }
    message = nil
    let pending: Bool
    do {
      pending = try gym.runner.read(Gym.scope) { read in
        try read.queuedFinishes().contains(session.id)
      }
    } catch { message = String(localized: "The workout could not be read. Try Finish again."); gym.report("gym_read", error); return }
    // A finish already queued stands, and its receipt shows once the log shows it.
    if !pending {
      guard let result = gym.run(FinishSession(id: session.id)), result.refusal == nil else {
        message = gym.error
        gym.telemetry.event("gym_session_finished", properties: ["screen": "workout", "outcome": "refused"])
        return
      }
      predictedFinish = session.id
    }
    receiptOwed = true
    reconcile()
  }
  func completeFinish(_ session: Session) {
    receiptOwed = false
    guard receipt == nil, handoff == nil else { return }
    receipt = WorkoutReceiptData(session: session, sets: sets, suggestsKeep: gym.suggestsKeep(session.id),
                                 routine: gym.routines.first { $0.id == session.routineId }, started: walk.startedPlan)
    message = nil
    gym.telemetry.event("gym_session_finished", properties: ["screen": "workout", "outcome": "ok"])
  }
  // Only a receipt on screen closes into its detail: one a refused finish took down leaves no way out behind it.
  func closeReceipt() {
    guard receipt != nil else { return }
    receipt = nil; if handoff == nil { handoff = .detail(sessionId) }; message = nil
    walk.startedPlan = nil
    // A walk that could not be forgotten waits for the next receipt.
    do { _ = try gym.runner.run(ForgetPastWalks()) } catch { gym.report("gym_action", error) }
  }
  // Discard removes the workout its question named, open here or finished elsewhere since, as one act: none of it waits
  // here after, not a rack save, a receipt or a way out.
  func discard(_ id: ID<Session>) {
    guard let result = gym.run(DiscardWorkout(id: id)), result.refusal == nil else { message = gym.error; return }
    if sessionId == id { clear() }
  }
  func accountChanged() { gym.coachUnavailable = false; clear(); restore() }
  private func clear() {
    sessionId = nil; walk = WorkoutWalk(); drafts = [:]; offerSession = nil; offerSets = []
    restoreRack(weightKg: Prefill.emptyBarKg, reps: Prefill.emptyBarReps); paging = false
    receipt = nil; receiptOwed = false; predictedFinish = nil; handoff = nil; message = nil; finishQueued = false
  }
}

extension Session {
  // The workout and its sets as the rack, its durable offer and the act that logs from it read them: what the phone writes,
  // so neither the revisions the log stamps as it confirms a start or a plan edit nor the numbers it gives the sets move them.
  nonisolated func stands(with sets: [TrainingSet], as offered: Session?, with offeredSets: [TrainingSet]) -> Bool {
    offered?.id == id && offered?.fields == fields && LogWorkoutSet.matchesOfferedSets(sets, offeredSets)
  }
}

enum HiddenWorkoutDoor: String { case accessory, row }

enum WorkoutHandoff: Equatable {
  case detail(ID<Session>?)
  case keep(ID<Session>)
  case coach
  case writtenProgram
  case keepRoutines
  case you
  case windmillOne
  case routine(ID<Routine>)
  case buildRoutine
  static let coachQuestion = String(localized: "Check my last workout.")
}

extension GymModel {
  // Signed out, the first receipt that suggests Keep is the only one: the phone keeps its workout's id, so the same receipt
  // drawn again still suggests it and no later one does, signed out or in (03.15).
  static let keepReceipt = "gymKeepReceipt"
  func suggestsKeep(_ session: ID<Session>) -> Bool {
    guard isAnonymous, let phone, (phone.string(forKey: Self.keepReceipt) ?? session.description) == session.description else { return false }
    phone.set(session.description, forKey: Self.keepReceipt)
    return true
  }
  private static let workoutStates = NSMapTable<AnyObject, WorkoutState>.weakToStrongObjects()
  var workout: WorkoutState {
    if let state = Self.workoutStates.object(forKey: self) { return state }
    let state = WorkoutState(gym: self); Self.workoutStates.setObject(state, forKey: self); return state
  }
  @discardableResult func startWorkout(routineId: ID<Routine>) -> ID<Session>? {
    guard !readFailed else { error = String(localized: "Your routines could not be read. Try again."); return nil }
    guard routines.contains(where: { $0.id == routineId }) else {
      error = String(localized: "That routine can’t be found. No workout was started."); return nil
    }
    let id = runner.mint(Session.self)
    guard let result = run(StartWorkout(id: id, routineId: routineId)), result.refusal == nil else {
      if openSession != nil {
        let refused = refusal, explanation = error
        _ = restoreWorkout(); refusal = refused; error = explanation
      }
      return openSession?.id
    }
    _ = restoreWorkout()
    telemetry.event("gym_session_started", properties: ["screen": "workout", "outcome": "ok"])
    return id
  }
  @discardableResult func hideWorkout() -> Bool {
    guard openSession != nil, workout.receipt == nil, workout.flushRack() else { return false }
    var next = workout.walk; next.hidden = true
    guard workout.keep(next) else { return false }
    telemetry.event("gym_hidden_workout", properties: ["action": "hide"])
    return true
  }
  // A door that leads out of the workout hides it first; the room opens the door once the cover has gone.
  @discardableResult func hideWorkout(handingOff handoff: WorkoutHandoff) -> Bool {
    guard hideWorkout() else { return false }
    workout.handoff = handoff
    return true
  }
  static let restoreFailed = String(localized: "Gym could not restore this workout. Try again.")
  // The lifter's way back to a hidden workout: the tab bar's accessory on iOS 26, The log's Hidden row on iOS 18.
  @discardableResult func openHiddenWorkout(from door: HiddenWorkoutDoor) -> Bool {
    guard restoreWorkout() else { error = Self.restoreFailed; return false }
    telemetry.event("gym_hidden_workout", properties: ["action": "open", "door": door.rawValue])
    return true
  }
  @discardableResult func restoreWorkout() -> Bool {
    guard !accountTransition, openSession != nil else { return false }
    workout.restore()
    if workout.activityIdentityResolved {
      guard workout.restoreActivityAuthority() else { return false }
      existingWorkoutActivity?.restore()
    }
    guard workoutHidden else { return true }
    var next = workout.walk; next.hidden = false
    return workout.keep(next)
  }
  var workoutNotice: String? {
    guard let notice = notices.last else { return nil }
    let reason = message(notice.refusal)
    guard let subject = notice.subject, subject.type == TrainingSet.type else { return reason }
    let fields = notice.values(of: subject)
    guard let exercise = try? fields["exerciseId"]?.asString(), let weight = try? fields["weightKg"]?.asDouble(),
          let reps = try? fields["reps"]?.asInteger() else { return reason }
    let set = "\(catalogue.find(ID(RecordID(exercise)))?.name ?? String(localized: "Movement")) \(GymReadout.effort(weightKg: weight, reps: Int(reps)))"
    if case .full(_, let cap, _) = notice.refusal { return String(localized: "\(set) not sent. Room for \(cap) sets — remove one.", locale: .app) }
    return String(localized: "\(set) not sent. \(reason)")
  }
}
