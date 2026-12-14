@preconcurrency import ActivityKit
import Foundation
import UIKit
import WidgetKit
import DomainKit
import GymDomain
import SyncCore
import SyncAPI
import SyncEngine
import SyncSchema
import SyncStore

nonisolated struct WorkoutActivityRecord: Equatable, Sendable {
  var ownerID: String
  var replica: String
  var sessionID: String
  var anonymous: Bool
  var offer: WorkoutActivityOffer?
  var baseline: JSON?
  var dismissed = false
  var activityID: String?
  static let key = "rack:liveactivity"
  // Engine §7.7 write map step 1's values for gym: a start the server joined to the workout already open takes this phone's
  // record to the joined workout, keeping its dismissal. Its offer and its Activity named the id the start minted, and an
  // Activity's attributes cannot change, so both go: the next reconcile asks for them afresh.
  static let rewriteDeviceValue: DeviceValueRewrite = { product, key, value, type, from, to in
    guard product == "gym", type == Gym.Types.session, key == Self.key, let record = try? WorkoutActivityRecord(value),
          record.sessionID == from.description else { return value }
    var moved = WorkoutActivityRecord(sessionID: to.description, replica: record.replica, anonymous: record.anonymous)
    moved.dismissed = record.dismissed
    return moved.json
  }
  static func snapshot(session: Session, sets: [TrainingSet]) -> JSON {
    .object(["session": .object(omittingNil: session.fields), "sets": .array(sets.sorted { $0.id < $1.id }.map { .object(omittingNil: $0.fields) })])
  }
  // A stored baseline reads as the registry declares its records: a field an earlier build wrote that a session or a set no
  // longer has is left out, so the baseline still names the same workout.
  static func declared(_ baseline: JSON) -> JSON {
    let kept = { (record: JSON, type: String) -> JSON in
      guard case .object(let fields) = record, let definition = SyncSchema.registry.type(type) else { return record }
      return .object(JSON.Object(uniqueKeysWithValues: fields.members.filter { definition.field($0.key) != nil }.map { ($0.key, $0.value) }))
    }
    guard case .object(var snapshot) = baseline else { return baseline }
    if let session = snapshot["session"] { snapshot["session"] = kept(session, Gym.Types.session) }
    if case .array(let sets)? = snapshot["sets"] { snapshot["sets"] = .array(sets.map { kept($0, Gym.Types.set) }) }
    return .object(snapshot)
  }
  init(sessionID: String, replica: String, anonymous: Bool) {
    self.sessionID = sessionID; self.replica = replica; self.anonymous = anonymous
    ownerID = replica + ":" + (anonymous ? "anon:" : "bound:") + sessionID
  }
  init(_ json: JSON) throws {
    ownerID = try json.member("ownerID").asString(); replica = try json.member("replica").asString()
    sessionID = try json.member("sessionID").asString(); anonymous = try json.member("anonymous").asBool()
    if let value = json["offer"], !value.isNull {
      offer = WorkoutActivityOffer(ownerID: try value.member("ownerID").asString(), sessionID: try value.member("sessionID").asString(),
        movementID: try value.member("movementID").asString(), weightKg: try value.member("weightKg").asDouble(),
        reps: Int(try value.member("reps").asInteger()), setID: try value.member("setID").asString())
    }
    baseline = json["baseline"].map(Self.declared)
    dismissed = try json["dismissed"]?.asBool() ?? false
    activityID = try json["activityID"].flatMap { $0.isNull ? nil : try $0.asString() }
  }
  nonisolated var json: JSON {
    .object(["ownerID": .string(ownerID), "replica": .string(replica), "sessionID": .string(sessionID), "anonymous": .bool(anonymous), "offer": offer?.json ?? .null,
      "baseline": baseline ?? .null, "dismissed": .bool(dismissed), "activityID": activityID.map(JSON.string) ?? .null])
  }
}

extension WorkoutActivityOffer {
  nonisolated var json: JSON {
    .object(["ownerID": .string(ownerID), "sessionID": .string(sessionID), "movementID": .string(movementID),
      "weightKg": .of(weightKg), "reps": JSON(reps), "setID": .string(setID)])
  }
}

struct KeepWorkoutActivity: Action {
  let sessionID: ID<Session>
  let record: WorkoutActivityRecord
  let walk: WorkoutWalk
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> (Session?, WorkoutActivityRecord?, String, WorkoutWalk) {
    (try read.repository(Session.self).find(sessionID, in: .drawn),
     try read.device(WorkoutActivityRecord.key).map(WorkoutActivityRecord.init), read.replica, try WorkoutWalk(read.device(WorkoutWalk.key(sessionID))))
  }
  func decide(_ loaded: (Session?, WorkoutActivityRecord?, String, WorkoutWalk), ids: IDSource) -> Decision<Void, GymRefusal> {
    guard loaded.0 != nil, loaded.1?.sessionID == record.sessionID, loaded.2 == record.replica else { return .refuse(.stale(sessionID.ref, .predicted)) }
    if loaded.1 == record && loaded.3 == walk { return .unchanged(()) }
    var plan = Plan(); plan.device(WorkoutActivityRecord.key, record.json)
    plan.device(WorkoutWalk.key(sessionID), walk.json); return .write(plan)
  }
}

struct RestoreWorkoutActivity: Action {
  let sessionID: ID<Session>
  let replica: String
  let anonymous: Bool
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> (Session?, String, Bool, WorkoutActivityRecord?) {
    (try TrainingLog(read).open, read.replica, read.isAnonymous,
     try read.device(WorkoutActivityRecord.key).map(WorkoutActivityRecord.init))
  }
  func decide(_ loaded: (Session?, String, Bool, WorkoutActivityRecord?), ids: IDSource) -> Decision<Void, GymRefusal> {
    guard loaded.0?.id == sessionID, !replica.isEmpty, loaded.1 == replica, loaded.2 == anonymous else {
      return .refuse(.stale(sessionID.ref, .predicted))
    }
    var record = WorkoutActivityRecord(sessionID: sessionID.description, replica: replica, anonymous: anonymous)
    if let previous = loaded.3, previous.ownerID == record.ownerID, previous.replica == replica,
       previous.sessionID == record.sessionID, previous.anonymous == anonymous { record = previous }
    record.dismissed = false; record.activityID = nil
    if record == loaded.3 { return .unchanged(()) }
    var plan = Plan(); plan.device(WorkoutActivityRecord.key, record.json); return .write(plan)
  }
}

extension WorkoutState {
  var activityIdentityResolved: Bool {
    guard let runtime = gym.runtime else { return true }
    do {
      return try runtime.storageRead { tx in
        guard let device = try tx.deviceMeta() else { throw StoreError.noDevice }
        return device.meta.pendingSignIn == nil
      }
    }
    catch { gym.report("gym_activity_update", error); return false }
  }
  func activityRecord() throws -> WorkoutActivityRecord? {
    guard let sessionId else { return nil }
    return try gym.runner.read(Gym.scope) { read in
      guard !read.replica.isEmpty, let record = try read.device(WorkoutActivityRecord.key).map(WorkoutActivityRecord.init), record.replica == read.replica, record.sessionID == sessionId.description, record.anonymous == read.isAnonymous else { return nil }
      return record
    }
  }
  @discardableResult func restoreActivityAuthority() -> Bool {
    guard !gym.accountTransition, !gym.readFailed, activityIdentityResolved, let sessionId else { return false }
    do {
      let replica = try gym.runner.read(Gym.scope) { $0.replica }
      let result = try gym.runner.run(RestoreWorkoutActivity(sessionID: sessionId, replica: replica, anonymous: gym.isAnonymous))
      if let refusal = result.refusal { gym.refusal = refusal; gym.error = gym.message(refusal); return false }
      return true
    } catch { gym.error = GymModel.restoreFailed; gym.report("gym_activity_update", error); return false }
  }
  var activityBaseline: JSON? {
    guard let session else { return nil }
    return WorkoutActivityRecord.snapshot(session: session, sets: sets)
  }
  func keepActivity(_ record: WorkoutActivityRecord) -> Bool {
    guard !gym.readFailed, let sessionId else { return false }
    do { return try gym.runner.run(KeepWorkoutActivity(sessionID: sessionId, record: record, walk: walk)).refusal == nil }
    catch { gym.report("gym_activity_update", error); return false }
  }
  func activityOffer() -> WorkoutActivityOffer? {
    guard flushRack(), activityIdentityResolved else { return nil }
    do {
      guard var record = try activityRecord() else { return nil }
      guard canLog, !rackEditing, !gym.workoutHidden, weightKg.isFinite, SetRules.loggedReps.contains(reps),
            let session, session.holdsRack(of: offerSession), LogWorkoutSet.matchesOfferedSets(sets, offerSets), let selected else {
        if record.offer != nil { record.offer = nil; _ = keepActivity(record) }
        return nil
      }
      let candidate = WorkoutActivityOffer(ownerID: record.ownerID, sessionID: session.id.description, movementID: selected.description,
        weightKg: weightKg, reps: reps, setID: record.offer?.setID ?? gym.runner.mint(TrainingSet.self).description)
      if record.offer == candidate && record.baseline == activityBaseline { return candidate }
      record.offer = WorkoutActivityOffer(ownerID: candidate.ownerID, sessionID: candidate.sessionID, movementID: candidate.movementID,
        weightKg: candidate.weightKg, reps: candidate.reps, setID: gym.runner.mint(TrainingSet.self).description)
      record.baseline = activityBaseline
      return keepActivity(record) ? record.offer : nil
    } catch { gym.report("gym_activity_update", error); return nil }
  }
  func restoreActivityDraft() {
    guard let record = try? activityRecord(), record.baseline == activityBaseline, let offer = record.offer,
          offer.movementID == selected?.description else { return }
    restoreDraft(Prefill(weightKg: offer.weightKg, reps: offer.reps))
  }
  // Every outside Log set that logs nothing says why: refused when the rack has moved past it or a rule of the log refuses
  // the set, failed when the phone cannot read or save it.
  @discardableResult func logActivityOffer(_ offer: WorkoutActivityOffer, surface: WorkoutSurface = .activity) -> Bool {
    gym.refresh()
    if gym.openSession != nil { reconcile() }
    guard !gym.readFailed else { return refuseActivityOffer(surface, outcome: "failed") }
    guard !gym.accountTransition, activityIdentityResolved, let record = try? activityRecord(), record.ownerID == offer.ownerID,
          let session, session.isOpen, session.id.description == offer.sessionID else { return refuseActivityOffer(surface, outcome: "refused") }
    if let existing = sets.first(where: { $0.id.description == offer.setID }) {
      guard existing.exerciseId.description == offer.movementID, existing.weightKg == offer.weightKg, existing.reps == offer.reps else { return refuseActivityOffer(surface, outcome: "refused") }
      return true
    }
    guard activityOffer() == offer else { return refuseActivityOffer(surface, outcome: "refused") }
    let movement = selected
    guard logSet(offered: offer) else { return refuseActivityOffer(surface, outcome: gym.refusal == nil ? "failed" : "refused") }
    gym.telemetry.event("gym_activity_set_logged", properties: ["surface": surface.rawValue, "moved_on": String(selected != movement)])
    return true
  }
  func refuseActivityOffer(_ surface: WorkoutSurface, outcome: String) -> Bool {
    gym.telemetry.event("gym_activity_offer_refused", properties: ["surface": surface.rawValue, "outcome": outcome])
    return false
  }
  func activityChanged() { gym.existingWorkoutActivity?.schedule() }
}

@MainActor final class WorkoutActivityController {
  weak var gym: GymModel?
  var task: Task<Void, Never>?
  var monitor: Task<Void, Never>?
  var activity: Activity<WorkoutActivityAttributes>?
  var rendered: WorkoutActivityAttributes.ContentState?
  // The state the last reconcile computed, whether or not an Activity was there to draw it.
  var reconciled: WorkoutActivityAttributes.ContentState?
  var requestedSession: ID<Session>?
  var owner: String?
  var ownerKnown = false
  var reconciling = false
  var seatChanging = false
  var pending = false
  // The control's state as last published to the App Group (Figma Gym · iOS 04.1).
  let board: WorkoutControlBoard?
  var published: WorkoutControlState?
  init(gym: GymModel, board: WorkoutControlBoard? = WorkoutControlBoard()) { self.gym = gym; self.board = board }
  func schedule() {
    guard task == nil else { return }
    task = Task { [weak self] in
      await Task.yield()
      guard let self else { return }; self.task = nil; await self.reconcile()
    }
  }
  func restore() {
    guard let gym else { return }
    guard var record = try? gym.workout.activityRecord() else { return }
    record.dismissed = false; record.activityID = nil
    if gym.workout.keepActivity(record) {
      requestedSession = nil; rendered = nil
      if activity?.activityState == .dismissed || activity?.activityState == .ended { activity = nil }
      schedule()
    }
  }
  func reconcile() async {
    guard !seatChanging else { return }
    if reconciling { pending = true; return }
    reconciling = true
    repeat { pending = false; await apply() } while pending
    reconciling = false
  }
  func apply() async {
    guard let gym else { return }
    let workout = gym.workout
    if gym.openSession != nil { workout.reconcile() }
    let currentOwner = (try? gym.runtime?.gymEngine.activeReplica()).map { $0 + ":" + (gym.account ?? (gym.isAnonymous ? "anon" : "unresolved")) }
    if ownerKnown && owner != currentOwner { await end(); requestedSession = nil }
    owner = currentOwner; ownerKnown = true
    if !gym.readFailed { publish(session: gym.openSession, offer: gym.openSession == nil || gym.workoutHidden ? nil : workout.activityOffer()) }
    guard !gym.readFailed, !gym.workoutHidden, let session = gym.openSession,
          session.id == workout.sessionId, var record = try? workout.activityRecord() else { await end(); return }
    let candidates = Activity<WorkoutActivityAttributes>.activities
    for other in candidates where other.attributes.sessionID != session.id.description { await other.end(nil, dismissalPolicy: .immediate) }
    if activity == nil {
      activity = candidates.first { $0.attributes.sessionID == session.id.description && $0.activityState != .dismissed && $0.activityState != .ended }
      if let activity { observe(activity) }
    }
    if record.activityID != nil && (activity == nil || activity?.activityState == .dismissed) {
      record.dismissed = true; record.activityID = nil; _ = workout.keepActivity(record); activity = nil
    }
    guard !record.dismissed else { return }
    let offer = workout.activityOffer()
    let content: ActivityContent<WorkoutActivityAttributes.ContentState>
    do { content = try self.content(session: session, offer: offer) }
    catch { gym.report("gym_activity_update", error); return }
    let state = content.state
    reconciled = state
    guard rendered != state else { return }
    if let activity {
      await activity.update(content)
      rendered = state
    } else if !gym.accountTransition, UIApplication.shared.applicationState == .active, ActivityAuthorizationInfo().areActivitiesEnabled, requestedSession != session.id {
      requestedSession = session.id
      do {
        let created = try Activity.request(attributes: WorkoutActivityAttributes(sessionID: session.id.description), content: content, pushType: nil)
        activity = created; rendered = state
        record = (try? workout.activityRecord()) ?? record
        record.activityID = created.id
        guard workout.keepActivity(record) else {
          await created.end(nil, dismissalPolicy: .immediate)
          activity = nil; rendered = nil
          return
        }
        observe(created)
      } catch { gym.telemetry.failure("gym_activity_request", kind: "unexpected") }
    }
  }
  func content(session: Session, offer: WorkoutActivityOffer?) throws -> ActivityContent<WorkoutActivityAttributes.ContentState> {
    guard let gym else { throw AppFailure(message: String(localized: "Workout is unavailable.")) }
    let workout = gym.workout, clocks = try self.clocks(session), movement = workout.selected.flatMap { gym.catalogue.find($0) }
    // Before a movement is chosen the card names neither a movement nor a load. A barbell's load is its total, which kg
    // alone already says; a dumbbell's and a bodyweight movement's keep the basis the rack draws.
    let basis = MovementEquipment(movement), unit = basis.kind == .barbell ? String(localized: "kg", comment: "The kilogram unit") : basis.unit
    let state = WorkoutActivityAttributes.ContentState(title: session.name ?? GymReadout.noRoutine,
      movement: movement?.name ?? "", load: movement == nil ? "" : GymReadout.weight(workout.weightKg) + " " + unit, reps: workout.reps,
      workingSetOrdinal: workout.currentSets.count + 1,
      plannedWorkingSetCount: workout.entry?.sets?.count, startedAt: clocks.startedAt, lastSetAt: clocks.lastSetAt,
      restSeconds: workout.selected.flatMap { workout.restTarget($0)?.seconds }, staleAt: clocks.staleAt, offer: offer,
      effort: offer.map { GymReadout.effort(weightKg: $0.weightKg, reps: $0.reps) })
    return ActivityContent(state: state, staleDate: state.staleAt)
  }
  // The workout's start, last set and four-hour stale point on this phone's wall clock, the server offset subtracted.
  func clocks(_ session: Session) throws -> (startedAt: Date, lastSetAt: Date?, staleAt: Date) {
    guard let gym else { throw AppFailure(message: String(localized: "Workout is unavailable.")) }
    let correction = Double(try gym.runtime?.storageRead { tx in try tx.meta(of: tx.activeReplica())?.serverOffsetMs ?? 0 } ?? 0)
    let date = { (ms: Int64) in Date(timeIntervalSince1970: (Double(ms) - correction) / 1000) }
    let latest = gym.workout.sets.map(\.completedAt).max()
    return (date(session.startedAt.ms), latest.map { date($0.ms) }, date((latest ?? session.startedAt).ms + SessionRules.staleAfterMs))
  }
  // Writes what the control draws to the App Group and reloads it. A failed write reports once; the next change writes again.
  func publish(session: Session?, offer: WorkoutActivityOffer?) {
    guard let gym else { return }
    let state: WorkoutControlState
    do { state = try controlState(session: session, offer: offer) }
    catch { gym.report("gym_control_update", error); return }
    guard state != published else { return }
    published = state
    guard let board else { gym.telemetry.failure("gym_control_update", kind: "unexpected"); return }
    do { try board.write(state) }
    catch { gym.telemetry.failure("gym_control_update", kind: "storage"); return }
    ControlCenter.shared.reloadControls(ofKind: WorkoutControlState.kind)
  }
  func controlState(session: Session?, offer: WorkoutActivityOffer?) throws -> WorkoutControlState {
    guard let session else { return .startWorkout }
    let staleAt = try clocks(session).staleAt
    guard let offer else { return .openWorkout(staleAt: staleAt) }
    return .logSet(WorkoutControlOffer(offer: offer, value: GymReadout.effort(weightKg: offer.weightKg, reps: offer.reps)), staleAt: staleAt)
  }
  func observe(_ value: Activity<WorkoutActivityAttributes>) {
    monitor?.cancel()
    monitor = Task { [weak self] in
      for await status in value.activityStateUpdates {
        guard !Task.isCancelled, let self else { return }
        if status == .dismissed { self.schedule() }
      }
    }
  }
  func end() async {
    let all = Activity<WorkoutActivityAttributes>.activities
    if let gym, var record = try? gym.workout.activityRecord(), record.activityID != nil {
      if !all.contains(where: { $0.id == record.activityID && $0.activityState != .dismissed && $0.activityState != .ended }) { record.dismissed = true }
      record.activityID = nil; _ = gym.workout.keepActivity(record)
    }
    monitor?.cancel(); monitor = nil
    for value in all { await value.end(nil, dismissalPolicy: .immediate) }
    activity = nil; rendered = nil
  }
}

extension GymModel {
  private static let workoutActivities = NSMapTable<AnyObject, WorkoutActivityController>.weakToStrongObjects()
  var existingWorkoutActivity: WorkoutActivityController? { Self.workoutActivities.object(forKey: self) }
  func startWorkoutActivity() {
    guard runtime != nil else { return }
    if existingWorkoutActivity == nil { Self.workoutActivities.setObject(WorkoutActivityController(gym: self), forKey: self) }
    existingWorkoutActivity?.schedule()
  }
}

// What a Log set from outside the app did (Figma Gym · iOS 04).
nonisolated enum WorkoutLogAnswer: Equatable {
  case logged(shown: String, spoken: String)
  case opened
  case absent

  // The set an outside Log set wrote, in Siri's words; a movement this phone cannot name is left out, never given a stand-in.
  static func loggedSet(_ offer: WorkoutActivityOffer, movement: String?) -> WorkoutLogAnswer {
    let load = GymReadout.weight(offer.weightKg), reps = offer.reps
    guard let movement else {
      return .logged(shown: String(localized: "Logged \(load) kg × \(reps).", locale: .app),
                     spoken: String(localized: "Logged \(load) kilograms, \(reps) reps.", locale: .app))
    }
    return .logged(shown: String(localized: "Logged \(load) kg × \(reps) · \(movement).", locale: .app),
                   spoken: String(localized: "Logged \(load) kilograms, \(reps) reps, \(movement).", locale: .app))
  }

  // What Siri shows and says for the answer: the shortcut names what happened; the Live Activity's button and the control log or open in silence.
  func dialog(_ surface: WorkoutSurface) -> (shown: String, spoken: String) {
    switch self {
    case .absent: (String(localized: "No workout is open."), String(localized: "No workout is open."))
    case .logged(let shown, let spoken): surface == .shortcut ? (shown, spoken) : ("", "")
    case .opened: surface == .shortcut ? (String(localized: "Nothing logged. Opening Windmill."), String(localized: "Nothing logged. Opening Windmill.")) : ("", "")
    }
  }
}

// Where outside the app opens Windmill, named as `gym_intent_opened` reports it.
enum WorkoutDoor: String { case workout = "open_workout", routines = "start_workout" }

@MainActor enum WorkoutActivityIntentHandler {
  static var model: AppModel?
  static var telemetry: AppTelemetry?
  // A door asked for before the app draws its first screen waits for it, and the launch, told of the door, presents no
  // introduction over it.
  static var presented = false
  static var waiting: (door: WorkoutDoor, surface: WorkoutSurface)?

  // The model the app draws, or one made in the background for an act the app was woken for.
  static func appModel() throws -> AppModel {
    if let model { return model }
    let settings = AppSettings()
    #if DEBUG
    let debug = true
    #else
    let debug = false
    #endif
    let telemetry = Self.telemetry ?? AppTelemetry(info: settings.telemetryInfo, baseURL: settings.baseURL,
      directory: URL.applicationSupportDirectory.appending(path: "WindmillTelemetry"), debug: debug)
    Self.telemetry = telemetry
    let runtime = try AppRuntime(settings: settings, telemetry: telemetry)
    let app = try AppModel(runner: runtime.runner, preferences: .standard, runtime: runtime, telemetry: runtime.telemetry)
    model = app; app.gym.startWorkoutActivity()
    return app
  }

  static func logSet(offer: WorkoutActivityOffer?, surface: WorkoutSurface) async -> WorkoutLogAnswer {
    do {
      let app = try appModel(), gym = app.gym, workout = gym.workout
      app.refresh(); app.runtime?.updateTelemetryIdentity()
      if gym.openSession != nil { workout.reconcile() }
      guard offer != nil || gym.openSession != nil else {
        app.telemetry.event("gym_activity_offer_refused", properties: ["surface": surface.rawValue, "outcome": "absent"])
        return .absent
      }
      guard let offer = offer ?? workout.activityOffer() else { open(.workout, surface: surface); return .opened }
      let logged = workout.logActivityOffer(offer, surface: surface)
      if !logged { OnboardingLaunch.current.doorOpened(); app.openActivityWorkout() }
      await gym.existingWorkoutActivity?.reconcile()
      guard logged else { return .opened }
      app.runtime?.gymEngine.foreground(); Task { await app.start() }
      return .loggedSet(offer, movement: gym.catalogue.find(ID(RecordID(offer.movementID)))?.name)
    } catch {
      telemetry?.failure("gym_activity_update", kind: "unexpected")
      telemetry?.event("gym_activity_offer_refused", properties: ["surface": surface.rawValue, "outcome": "failed"])
      OnboardingLaunch.current.doorOpened()
      return .opened
    }
  }

  static func open(_ door: WorkoutDoor, surface: WorkoutSurface) {
    OnboardingLaunch.current.doorOpened()
    guard presented, let model else { waiting = (door, surface); return }
    let opened = door == .routines && model.gym.openSession == nil ? WorkoutDoor.routines : .workout
    if opened == .routines { model.openRoutines() } else { model.openActivityWorkout() }
    model.telemetry.event("gym_intent_opened", properties: ["intent": opened.rawValue, "surface": surface.rawValue])
  }

  // The app has drawn its first screen, its introduction decided: a door that waited for it opens now.
  static func present(_ app: AppModel) {
    model = app; presented = true
    guard let waiting else { return }
    self.waiting = nil
    open(waiting.door, surface: waiting.surface)
  }
}

extension AppModel {
  func openActivityWorkout() {
    selectedRoom = .gym; welcome = false
    guard !gym.accountTransition, gym.openSession != nil else { return }
    gym.workout.restore()
    if gym.workoutHidden {
      var walk = gym.workout.walk; walk.hidden = false; _ = gym.workout.keep(walk)
    }
  }
  // Routines at its root, past Where to start?; a sheet already open in the room stays open.
  func openRoutines() {
    selectedRoom = .gym; welcome = false; routinesRequested = true
  }
}
