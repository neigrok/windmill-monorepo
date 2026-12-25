import Foundation
import SyncObservation
import SyncSchema
import Observation
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncSchema
import SyncStore
import WindmillPlatform

// A message the room takes down once its cause clears. A slot's cause is read from its words, so no write can part them.
enum MessageCause: CaseIterable {
  case unreadable, rackUnchanged, orderUnread, coachOffline

  init?(_ text: String?) {
    guard let cause = Self.allCases.first(where: { $0.text == text }) else { return nil }
    self = cause
  }
  var text: String {
    switch self {
    case .unreadable: GymModel.unreadable
    case .rackUnchanged: WorkoutState.rackUnchanged
    case .orderUnread: WorkoutState.orderUnread
    case .coachOffline: CoachCopy.offline
    }
  }
}

// The room's engine-backed model. An extension one track reads lives in that track's folder; a rule several read lives here.
@Observable @MainActor
final class GymModel {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  let runner: ActionRunner
  let runtime: AppRuntime?
  let telemetry: any Telemetry
  let rest: GymRESTClient
  // The phone's Coach (gym Coach on the AI service §4), run for the room on the Coach engine over the engine runtime; none
  // without one, or where the app carries no words for its model.
  @ObservationIgnored var coach: GymCoach?
  // The locale its dates are drawn in: the app's, read anew each time, unless a test fixes one.
  var locale: Locale { fixedLocale ?? .app }
  let fixedLocale: Locale?
  // What this phone remembers under any account or none.
  let phone: UserDefaults?
  // Whether Coach may use its AI service: a send asks to turn it on while it is not.
  let aiServices: AiServicesModel
  // What this phone keeps of Coach's conversations, for every seat: the room, sign-in's move and a deletion all go through it.
  let coachArchives: CoachArchives
  var log: TrainingLog? { didSet { logRecordsRead = nil } }
  // The log's records, worked out on the first read after the log changes (Log/LogPresentation.swift).
  @ObservationIgnored var logRecordsRead: ProgressRecords?
  var catalogue = Catalogue(custom: [], names: [])
  var routines: [Routine] = []
  var notes: [Note] = []
  var bodyweight: Bodyweight?
  var preferences = GymPreferences()
  var restSettings = RestSettings()
  var proposals: [Proposal] = []
  var proposalStamps: [ID<Proposal>: ProposalStamps] = [:]
  var personalCounts: [String: Int] = [:]
  var workoutHidden = false
  // The forms standing open over the room's screens, whether they hold words no one has saved or not.
  let forms = OpenForms()
  // The workouts whose `gym.finish` the log holds unanswered.
  var queuedFinishes: Set<ID<Session>> = []
  // The workouts Finish ended here that the log has not settled: their refusals are told, a discard's are not.
  @ObservationIgnored private var phoneFinishes = PhoneFinishes()
  var coachUnavailable = false
  // Whether the app is on screen, as the app says: a receipt counts as seen only while it is.
  var sceneActive = true
  var seat = GymSeat()
  var accountChanging = false { didSet { accountTransitionChanged() } }
  var replicaChanging = false { didSet { accountTransitionChanged() } }
  var refusal: GymRefusal?
  var error: String?
  var errorCause: MessageCause? { MessageCause(error) }
  var readFailed = false
  // The room's refusals: undismissed, and none a saved workout owns, since that one is its row's on The log.
  var notices: [DomainNotice<GymRefusal>] = []
  // Every gym notice the replica keeps, dismissed ones too: the saved workouts' review reads their reasons here.
  var recoveryNotices: [DomainNotice<GymRefusal>] = []
  var adoptionWorkouts: [SignedOutWorkout] = []
  @ObservationIgnored var observationTask: Task<Void, Never>?
  @ObservationIgnored var clockTask: Task<Void, Never>?
  // The log's records and the room's refusals, which the room follows while it is started.
  @ObservationIgnored var scopeViews: [RecordsView] = []
  @ObservationIgnored var noticesView: NoticesView?
  @ObservationIgnored var observationGeneration = 0
  // The phone's last change the room has read through; none after a read that failed.
  var readThrough: UInt64?
  @ObservationIgnored var adoptionReadThrough: UInt64?
  @ObservationIgnored var proposalReadReplica: String?
  var coachRemovalReceipts: [RoutineRemovalReceipt] = []
  var outOfDateProposals: [ID<Proposal>: CoachOutOfDate] = [:]
  // The decisions the log has yet to answer, on the routine proposals and on the workout proposals.
  var queuedCoachDecisions: [ID<Proposal>: CoachQueuedDecision] = [:]
  @ObservationIgnored var queuedWorkoutDecisions: [ID<WorkoutProposal>: CoachQueuedDecision] = [:]
  @ObservationIgnored var shownCoachRemovals: [String: Proposal] = [:]
  @ObservationIgnored var awaitedCoachDecisions: [ID<Proposal>: CoachQueuedDecision] = [:]
  // The Applies this phone sent this launch: on their way to the log, then landed or refused once its answer arrives. One
  // made signed out has landed as it is made.
  @ObservationIgnored var sentCoachApplies: Set<ID<Proposal>> = []
  var landedCoachApplies: Set<ID<Proposal>> = []
  var refusedCoachApplies: Set<ID<Proposal>> = []
  @ObservationIgnored var stalledCoachDecisions: Set<ID<Proposal>> = []
  @ObservationIgnored var waitingCoachDiffs: [ID<Proposal>: ProposalDiff] = [:]
  // Coach's changes to the open workout, which of them can no longer be applied and why, and the decisions on them still
  // waiting on the log's answer, by the replica whose queue holds them.
  var workoutProposals: [WorkoutProposal] = []
  var outOfDateWorkoutProposals: [ID<WorkoutProposal>: CoachOutOfDate] = [:]
  @ObservationIgnored var awaitedWorkoutDecisions: [String: [ID<WorkoutProposal>: CoachQueuedDecision]] = [:]
  @ObservationIgnored var lostProposals: Set<ID<WorkoutProposal>> = []
  @ObservationIgnored var awaitedRecoveries: [ID<Session>: RecoveryAction] = [:]

  init(runner: ActionRunner, aiServices: AiServicesModel, runtime: AppRuntime? = nil, telemetry: any Telemetry = NoopTelemetry(), locale: Locale? = nil,
       rest: GymRESTClient? = nil, phone: UserDefaults? = nil, coachArchives: CoachArchives = CoachArchives(),
       coach: ((GymModel, AppRuntime) throws -> GymCoach)? = nil) {
    self.runner = runner
    self.aiServices = aiServices
    self.coachArchives = coachArchives
    self.runtime = runtime
    self.telemetry = telemetry
    self.fixedLocale = locale
    self.phone = phone
    self.rest = rest ?? GymRESTClient(runtime: runtime, telemetry: telemetry)
    runtime?.gymBinding.gym = self

    if let runtime {
      do {
        self.coach = try (coach ?? { try GymCoach.make(gym: $0, runtime: $1) })(self, runtime)
      } catch {
        telemetry.failure("gym_coach_turn", kind: "unexpected")
      }
    }
    refresh()
  }

  var isAnonymous: Bool { seat.isAnonymous }
  var account: String? { seat.account }
  var authPaused: Bool { seat.authPaused }
  var sessions: [Session] { log?.drawnSessions ?? [] }
  var sets: [TrainingSet] { log?.sets ?? [] }
  var openSession: Session? { log?.open }
  // Every date the room shows, in its locale, read at the log's moment, or at the device's before the log is read.
  var dates: GymDate { log.map { GymDate($0.moment, locale: locale) } ?? GymDate(locale: locale) }
  // When the log took a proposal, none while the phone has not yet sent it.
  func proposalCreatedAt(_ proposal: Proposal) -> Instant? { proposalStamps[proposal.id]?.taken }
  var accountTransition: Bool { accountChanging || replicaChanging }
  func accountTransitionChanged() {
    existingWorkoutActivity?.schedule()
    rest.blocked = accountTransition
    if accountTransition { rest.cancel() }
  }
  var hasData: Bool { personalCounts.values.contains { $0 > 0 } }
  // The room in one count: its workouts, or the first other kind it holds.
  var phoneCount: String? {
    let kinds: [(String, GymCount.Noun)] = [(Session.type, .workout), (Routine.type, .routine), (WeighIn.type, .weighIn), (Note.type, .note),
                                            (Exercise.type, .customMovement)]
    return kinds.lazy.compactMap { [personalCounts] type, noun in
      personalCounts[type].flatMap { $0 > 0 ? GymCount.of($0, noun) : nil }
    }.first
  }

  // The sets the log has not confirmed as this phone holds them: absent there, hidden or changed since.
  func unconfirmedSets(_ sets: [TrainingSet]) -> Set<ID<TrainingSet>> {
    if isAnonymous { return Set(sets.map(\.id)) }
    do {
      return try runner.read(Gym.scope) { read in
        var pending = Set<ID<TrainingSet>>()
        for set in sets {
          guard let confirmed = try read.confirmed(TrainingSet.self, set.id), confirmed.isVisible,
                try TrainingSet(Fields(confirmed)) == set else { pending.insert(set.id); continue }
        }
        return pending
      }
    } catch { report("gym_read", error); return Set(sets.map(\.id)) }
  }

  // Signed out nothing is unsent: there is no account to send to. Signed in, what the log has not confirmed is unsent
  // only while something holds it back — no connection, a paused session, the update the server requires or its own
  // refused push — never in flight.
  func unsentSets(_ sets: [TrainingSet]) -> Set<ID<TrainingSet>> {
    let held = isAnonymous ? [] : sets.filter { heldBack($0.id.ref) }
    return held.isEmpty ? [] : unconfirmedSets(held)
  }

  // A workout is unsent while its own record or any of its sets is.
  func sessionIsUnsent(_ id: ID<Session>) -> Bool {
    guard !isAnonymous else { return false }
    if heldBack(id.ref), (try? runner.read(Gym.scope) { try $0.confirmed(Session.self, id) == nil }) == true { return true }
    return !unsentSets(log?.sets(session: id) ?? []).isEmpty
  }

  func heldBack(_ record: RecordRef) -> Bool {
    guard let status = runtime?.gymEngine.status else { return authPaused }
    return authPaused || !status.online || status.upgradeRequired || status.failedPushes[Gym.scope]?.contains(record.key) == true
  }

  func start() {
    guard observationTask == nil, let runtime else { return }
    do {
      let types = [Routine.type, Exercise.type, ExerciseName.type, Session.type, TrainingSet.type,
                   Note.type, WeighIn.type, GymPreferences.type, Proposal.type, WorkoutProposal.type]
      scopeViews = try types.flatMap { type in
        [try runtime.gymEngine.records(Gym.scope, type, .drawn), try runtime.gymEngine.records(Gym.scope, type, .stored)]
      }
    } catch { failRead(error); return }
    noticesView = runtime.gymEngine.notices("gym")
    observationGeneration += 1
    followRecords(observationGeneration)
    followStatus(observationGeneration)
    coach?.start()
    let events = runtime.gymEngine.events()
    observationTask = Task { [weak self] in
      for await event in events {
        guard let self, !Task.isCancelled else { return }
        switch event {
        case .activeReplicaChanged: self.readChange()
        case .ended: if self.awaitsLog { self.readChange() }
        case .digestMismatch, .pushMalformed, .orphanOriginGone, .inverseSettled, .adoptionGaveUp, .registryCleared: break
        }
      }
    }
    clockTask = Task { [weak self] in
      while !Task.isCancelled {
        try? await Task.sleep(for: .seconds(60))
        guard let self, !Task.isCancelled else { return }
        self.turnClock()
      }
    }
    readChange()
  }

  func followRecords(_ generation: Int) {
    guard observationGeneration == generation else { return }
    withObservationTracking {
      for view in scopeViews { _ = view.state }
      _ = noticesView?.notices
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.observationGeneration == generation else { return }
        self.followRecords(generation)
        self.readChange()
      }
    }
  }

  // The account and its pause are read with the log. The rest of the status, the connection and what waits to be sent among
  // it, moves only what is unsent, which the views read as they draw. The Live Activity serves the account and follows it all.
  func followStatus(_ generation: Int) {
    guard observationGeneration == generation, let runtime else { return }
    withObservationTracking {
      let status = runtime.gymEngine.status
      _ = status.account; _ = status.authPaused; _ = status.pendingSignIn
      _ = status.failedPushes; _ = status.online; _ = status.upgradeRequired
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.observationGeneration == generation, let status = self.runtime?.gymEngine.status else { return }
        self.followStatus(generation)
        self.existingWorkoutActivity?.schedule()
        if status.account != self.account || status.authPaused != self.authPaused { self.refresh() }
      }
    }
  }

  // What the last read left waiting on the log's answer. A finish queued without its prediction, a decision, a removal's
  // receipt and a saved workout can each settle with no record of the log changed, so while one waits every answer is read.
  var awaitsLog: Bool {
    !queuedFinishes.isEmpty || !queuedCoachDecisions.isEmpty || !queuedWorkoutDecisions.isEmpty || !adoptionWorkouts.isEmpty
      || coachRemovalReceipts.contains { $0.outcome == .pending }
  }

  // One change reaches the room by each record it touched and by its events, all after the store holds it: the first to
  // arrive reads it whole.
  func readChange() {
    guard runtime?.gymEngine.lastChange != readThrough else { return }
    refresh()
  }

  // Day labels, record windows and a stale workout's close move with the clock, never faster than a minute, over the records
  // the last read brought. It turns each minute, and as the app or the room comes to the front, where it also asks for the
  // open workout's card, which the system takes only from an app on screen. A new day moves the bodyweight's window too, and
  // a workout that goes stale closes what waits on it, so the log is read again for them, as it is after a read that failed.
  func turnClock() {
    guard !readFailed, let log, let moment = try? runner.moment() else { refresh(); return }
    let next = log.at(moment)
    guard moment.today == log.moment.today, next.open?.id == log.open?.id else { refresh(); return }

    if !log.drawsTheSame(as: next) { self.log = next }
    existingWorkoutActivity?.schedule()
  }

  func stop() {
    observationGeneration += 1; scopeViews = []; noticesView = nil
    observationTask?.cancel(); observationTask = nil; clockTask?.cancel(); clockTask = nil; rest.cancel()
  }

  func refresh() {
    publish(\.readThrough, runtime?.gymEngine.lastChange)
    defer { existingWorkoutActivity?.schedule() }
    let wasReadFailed = readFailed
    let previousSeat = seat
    do {
      // The saved workouts are parsed, and the ones the account took dropped, once per change, not per refresh.
      if runtime == nil || adoptionReadThrough != readThrough {
        adoptionReadThrough = readThrough
        var saved = try runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
        try reissueHeldProposals(of: saved)
        if !saved.isEmpty, try runner.run(ReconcileAdoptedWorkouts()).receipt != nil {
          saved = try runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
        }
        publish(\.adoptionWorkouts, saved)
      }
      let read = try runner.read(Gym.scope) { try GymRead($0) }
      if log.map({ !$0.drawsTheSame(as: read.log) }) ?? true { log = read.log }
      publish(\.catalogue, read.log.catalogue); publish(\.routines, read.routines); publish(\.notes, read.notes)
      publish(\.bodyweight, read.bodyweight); publish(\.preferences, read.preferences)
      publish(\.restSettings, read.restSettings)
      publish(\.personalCounts, read.counts); publish(\.workoutHidden, read.workoutHidden)
      publish(\.queuedFinishes, read.queuedFinishes)
      if read.planUnreadable { report("gym_read", UnreadablePlan()) }
      updateCoachProposals(read.proposals)
      if let runtime {
        // The active replica's meta and notices, with no entry and no device row read.
        let replica = try runtime.storageRead(of: runtime.gymEngine) { tx in
          try tx.replica(tx.activeReplica(), entries: .init(), notices: true, journal: .unread)
        }
        guard let replica else { throw StoreError.noDevice }
        publish(\.seat, GymSeat(replica: replica.meta.replica, isAnonymous: replica.meta.state == .anon,
                               account: replica.meta.state == .bound ? replica.meta.account : nil, authPaused: replica.meta.authPaused))
        publish(\.recoveryNotices, replica.notices.filter { $0.scope == Gym.scope }.map { DomainNotice<GymRefusal>($0, registry: Gym.registry) })
        phoneFinishes.follow(read.log, queued: read.queuedFinishes, removed: read.removedFinishes, notices: recoveryNotices)
        let incoming = recoveryNotices.filter { notice in
          !notice.notice.isDismissed && !phoneFinishes.answers(notice, in: read.log) && !adoptionWorkouts.contains { $0.owns(notice) }
        }
        if let latest = incoming.last, !notices.contains(where: { $0.id == latest.id }) {
          refusal = latest.refusal; error = message(latest.refusal)
        }
        publish(\.notices, incoming)
      } else {
        publish(\.seat, GymSeat(replica: read.replica, isAnonymous: read.isAnonymous, account: account, authPaused: authPaused))
      }
      recordAnsweredRecoveries()
      if previousSeat.owner != seat.owner { publish(\.coachUnavailable, false) }
      publish(\.readFailed, false)
      if wasReadFailed, errorCause == .unreadable { error = nil }
    } catch {
      readThrough = nil; failRead(error)
    }
  }

  // `failure` names the static operation an unexpected failure reports under; a feature with its own names passes one.
  @discardableResult
  func run<A: Action>(_ action: A, failure operation: String = "gym_action") -> Outcome<A.Result, GymRefusal>? where A.Refusal == GymRefusal {
    precondition(action.scope == Gym.scope, "Gym runs actions in its own scope")
    return write(failure: operation, refusal: \.refusal) { try runner.run(action) }
  }

  // An act writes its plans together or none of them.
  @discardableResult
  func run<A: ActAction>(_ act: A) -> ActOutcome<A.Result, GymRefusal>? where A.Refusal == GymRefusal {
    write(failure: "gym_action", refusal: \.refusal) { try runner.runAct(act) }
  }

  private func write<Written>(failure operation: String, refusal path: KeyPath<Written, GymRefusal?>, _ commit: () throws -> Written) -> Written? {
    guard !accountTransition else { error = String(localized: "Wait for the account change to finish."); return nil }
    refusal = nil; error = nil
    do {
      let outcome = try commit()
      if let refused = outcome[keyPath: path] { refusal = refused; error = message(refused) }
      telemetry.event("gym_action", properties: ["screen": "gym", "outcome": refusal == nil ? "ok" : "refused"])
      refresh()
      return outcome
    } catch {
      self.error = String(localized: "Gym could not save this change. Try again.")
      telemetry.event("gym_action", properties: ["screen": "gym", "outcome": "failed"])
      report(operation, error)
      return nil
    }
  }

  @discardableResult
  func save<E: Draftable & ProductEntity>(_ draft: inout Draft<E>) -> SaveResult<GymRefusal> {
    guard !accountTransition else {
      error = String(localized: "Wait for the account change to finish.")
      return .failed(AppFailure(message: error!))
    }
    precondition(E.scope == Gym.scope, "Gym saves drafts in its own scope")
    refusal = nil; error = nil
    let result = runner.save(&draft, SaveDraft<E, GymRefusal>.self)
    switch result {
    case .saved:
      telemetry.event("gym_action", properties: ["screen": "gym", "outcome": "ok"]); refresh()
    case .refused(let refused):
      refusal = refused; error = message(refused)
      telemetry.event("gym_action", properties: ["screen": "gym", "outcome": "refused"])
    case .failed(let failure):
      error = String(localized: "Gym could not save this change. Try again.")
      telemetry.event("gym_action", properties: ["screen": "gym", "outcome": "failed"]); report("gym_action", failure)
    }
    return result
  }

  @discardableResult
  func flush() -> Bool {
    guard workout.flushRack() else { return false }
    rest.cancel()
    refresh()
    guard !readFailed else { return false }
    guard let runtime else { return !readFailed }
    defer { runtime.gymEngine.foreground() }
    do { try runtime.gymEngine.leave(); error = nil; readChange(); return !readFailed }
    catch { self.error = String(localized: "Gym could not keep pending changes. Try again."); report("gym_flush", error); return false }
  }

  func dismissNotice(_ id: String) {
    do {
      try runtime?.gymEngine.dismissNotice(id)
      notices.removeAll { $0.id == id }; refusal = nil; error = nil; refresh()
    } catch { self.error = String(localized: "Gym could not dismiss this message. Try again."); report("gym_action", error) }
  }

  // A band dismisses the error it showed; a newer one stays.
  func dismissError(_ shown: String) {
    guard error == shown else { return }
    error = nil; refusal = nil
  }

  func background() {
    workout.flushRack()
    rest.cancel()
    do { try runtime?.gymEngine.leave(); readChange() }
    catch { self.error = String(localized: "Gym could not keep pending changes. Try again."); report("gym_flush", error) }
  }

  // Asks for the log again, since what this phone pulled before may lack what was written since, and returns once it has come
  // whole and is read; false where the wait was called off first.
  func pullLog() async -> Bool {
    guard let engine = runtime?.gymEngine else { return false }

    engine.foreground()
    while !engine.pulledSinceStart(Gym.scope) {
      do { try await Task.sleep(for: .milliseconds(200)) } catch { return false }
    }

    readChange()
    return true
  }

  // A refresh sets what it read only where it changed, so an engine event or the clock that changes nothing redraws
  // nothing: a screen redrawn under an open menu rebuilds the menu and drops the tap on it.
  func publish<Value: Equatable>(_ keyPath: ReferenceWritableKeyPath<GymModel, Value>, _ value: Value) {
    if self[keyPath: keyPath] != value { self[keyPath: keyPath] = value }
  }

  static let unreadable = String(localized: "Gym could not be read from this phone. Try again.")

  // The room stops on a read it could not make: the band says so and offers only a retry.
  func failRead(_ failure: any Error) {
    readFailed = true; error = Self.unreadable
    report("gym_read", failure)
  }

  // A read failure reports once per launch, since views read on every render; every failed write reports.
  @ObservationIgnored var reportedReadFailures: Set<String> = []
  func report(_ operation: String, _ error: any Error) {
    guard !SyncEngine.reported(error) else { return }
    let kind = (error as? CommitFailure)?.kind == .storeFailure ? "storage" : "unexpected"
    if operation == "gym_read" { guard reportedReadFailures.insert("\(kind) \(String(reflecting: error))").inserted else { return } }
    telemetry.failure(operation, kind: kind)
  }

  func message(_ refusal: GymRefusal) -> String {
    switch refusal {
    case .invalid(let violation) where violation.rule == RoutineRules.loadFloor: RoutinePlanning.belowFloor
    case .invalid: String(localized: "Check the values and try again.")
    case .stale: String(localized: "This changed elsewhere. Review the latest version.")
    case .gone: String(localized: "This is no longer available.")
    case .taken: String(localized: "This change already exists.")
    case .full(_, let cap, _): String(localized: "There is room for \(cap). Remove one before adding another.", locale: .app)
    case .future: String(localized: "Choose today or an earlier day.")
    case .sessionFinished: String(localized: "This workout has already finished.")
    case .sessionOpen: String(localized: "Finish the open workout first.")
    case .sessionOverlap: String(localized: "This workout overlaps another workout.")
    case .payloadConflict: String(localized: "This workout changed elsewhere. Review the latest version.")
    case .unknownExercise: String(localized: "This movement is no longer available.")
    case .planLogged: String(localized: "That movement already has a logged set.")
    case .badInstant: String(localized: "Check the workout's start and finish times.")
    case .proposalSettled: String(localized: "This proposal has already been answered.")
    case .proposalSuperseded(let refused): supersededReason(refused)
    case .other: String(localized: "Gym could not accept this change. Try again.")
    }
  }
}

@MainActor final class GymRESTClient {
  let runtime: AppRuntime?
  let telemetry: any Telemetry
  let session: URLSession
  var tasks: [UUID: Task<(Data, URLResponse), any Error>] = [:]
  var generation = 0
  var blocked = false

  init(runtime: AppRuntime?, telemetry: any Telemetry, session: URLSession? = nil) {
    self.runtime = runtime; self.telemetry = telemetry; self.session = session ?? NativeAuth.nativeSession()
  }

  func request(_ path: String, method: String = "GET", body: Data? = nil) async throws -> Data {
    guard !blocked else { throw AppFailure(message: String(localized: "Wait for the account change to finish.")) }
    guard let runtime, let baseURL = runtime.settings.baseURL,
          let account = try runtime.account(), !runtime.gymEngine.status.authPaused,
          let token = runtime.gymEngine.tokens.token(for: account) else { throw AppFailure(message: String(localized: "Sign in to use this part of Gym.")) }
    guard path.hasPrefix("/gym/v1/"), !path.contains(".."),
          let url = URL(string: path, relativeTo: baseURL)?.absoluteURL,
          url.host == baseURL.host, url.scheme == baseURL.scheme, url.port == baseURL.port else { throw AppFailure(message: String(localized: "Gym could not open this request.")) }
    var request = URLRequest(url: url)
    request.httpMethod = method; request.httpBody = body
    request.setValue(String(Gym.registry.version), forHTTPHeaderField: "Sync-Schema")
    request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization")
    if body != nil { request.setValue("application/json", forHTTPHeaderField: "Content-Type") }
    let id = UUID(), task = Task { try await NativeAuth.data(for: request, session: session) }
    let requestGeneration = generation
    tasks[id] = task
    defer { tasks[id] = nil }
    let started = ContinuousClock.now
    var kind = "transport"
    var status: Int?
    var expectedRefusal = false
    do {
      let (data, response) = try await withTaskCancellationHandler { try await task.value } onCancel: { task.cancel() }
      try Task.checkCancellation()
      guard generation == requestGeneration else { throw CancellationError() }
      guard try runtime.account() == account, runtime.gymEngine.tokens.token(for: account) == token else { throw CancellationError() }
      guard let response = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
      status = response.statusCode
      guard (200..<300).contains(response.statusCode) else {
        kind = "http"
        let refusal = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        let code = refusal["code"] as? String ?? ""
        expectedRefusal = ExpectedStatuses.contains(response.statusCode) ||
          (response.statusCode == 503 && (code == "busy" || AiAllowance.refusalCodes.contains(code)))
        let message = refusal["error"] as? String ?? String(localized: "Gym could not complete this request. Try again.")
        let detail = refusal["detail"] as? String ?? ""
        throw GymRESTFailure(status: response.statusCode, body: data, message: message + (detail.isEmpty ? "" : ". " + detail))
      }
      return data
    } catch {
      if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
      if let failure = error as? URLError {
        if [.notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .networkConnectionLost].contains(failure.code) { kind = "offline" }
        if failure.code == .timedOut { kind = "timeout" }
        if [.secureConnectionFailed, .serverCertificateHasBadDate, .serverCertificateUntrusted, .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid, .clientCertificateRejected, .clientCertificateRequired].contains(failure.code) { kind = "tls" }
      }
      let elapsed = started.duration(to: .now).components
      let ms = elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
      var properties = ["method": method, "route": "/gym/v1", "operation": "gym_rest", "failure_kind": kind]
      if let status { properties["status"] = String(status) }
      telemetry.event("api_request_failed", properties: properties, durationMs: ms)
      if kind != "offline", !expectedRefusal { telemetry.failure("gym_rest", kind: kind, properties: properties, durationMs: ms) }
      throw error
    }
  }

  func cancel() { generation += 1; for task in tasks.values { task.cancel() }; tasks = [:] }

  nonisolated static func needsConnection(_ error: any Error) -> Bool {
    guard let error = error as? URLError else { return false }
    return [.notConnectedToInternet, .networkConnectionLost, .cannotConnectToHost,
            .cannotFindHost, .dnsLookupFailed, .timedOut].contains(error.code)
  }
}

nonisolated struct GymRESTFailure: Error, LocalizedError {
  let status: Int
  let body: Data
  let message: String
  var errorDescription: String? { message }
}
