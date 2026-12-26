import Foundation
import Testing
import Synchronization
import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import SyncModelServer
import SyncSchema
import SyncStore
import SyncTesting
@testable import Windmill

// A start an older build queued: it names no `joinOpenSession`, so the server would join it to a workout already open.
struct OlderBuildStart: Action {
  struct Command: ServerCommand {
    static let name = Gym.Commands.start
    static let specs: [any ValueSpec] = []
    let args: [String: JSON]
  }
  let id: ID<Session>
  let at: Instant
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> Moment { read.moment }
  func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    .write(try Plan(running: Command(args: ["id": id.json, "startedAt": .of(at)]),
                    predicting: [.create(Session.self, id, Session(id: id, startedAt: at).fields)]))
  }
}

// A set an older build stored past the load bound, written as that build wrote it: no rule of this build stands in its way.
struct StorePastBound: Action {
  let set: TrainingSet
  var scope: ScopeRef { Gym.scope }
  func load(_ read: Reader) throws -> Moment { read.moment }
  func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    var plan = Plan()
    plan.create(try Valid(set, at: moment))
    return .write(plan)
  }
}

@Suite(.serialized) @MainActor struct WorkoutStateTests {
  let start = Instant(ms: 1_790_424_000_000)
  var first: ID<Exercise> { ID("workout-squat") }
  var second: ID<Exercise> { SeedExercises.all[1].id }
  var third: ID<Exercise> { SeedExercises.all[2].id }

  func fixture(anonymous: Bool = true, telemetry: any Telemetry = NoopTelemetry(), phone: UserDefaults? = nil) throws -> (Harness, GymModel) {
    let harness = Harness(holdRemovals: false, registry: Gym.registry, start: start, account: anonymous ? nil : "workout-tests",
                          rules: GymServerRules())
    // The model server starts without the app's seed catalogue.
    let exercise = Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)
    #expect(try harness.runner.run(CreateExercise(exercise)).receipt != nil)
    if !anonymous {
      harness.sync()
      #expect(try harness.notices(GymRefusal.self).isEmpty)
    }
    return (harness, GymModel(runner: harness.runner, aiServices: .answered(on: []), telemetry: telemetry, phone: phone))
  }

  func routine(_ gym: GymModel, scheme: [SetTarget]) throws -> Routine {
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: [
      RoutineEntry(exerciseId: first, sets: scheme), RoutineEntry(exerciseId: second),
    ]))
    #expect(saved(gym.save(&draft)))
    return try #require(gym.routines.first { $0.id == draft.current.id })
  }

  // The three test movements planned for the count of 60 kg × 5 sets given, open at 0, made first for the model server.
  func routine(_ gym: GymModel, planning counts: [Int]) throws -> Routine {
    for (id, name) in [(second, "Workout second"), (third, "Workout third")] {
      #expect(gym.run(CreateExercise(Exercise(id: id, name: name, pattern: "hinge", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    }
    let entries = zip([first, second, third], counts).map { id, count in
      RoutineEntry(exerciseId: id, sets: count == 0 ? nil : Array(repeating: SetTarget(reps: 5, weightKg: 60), count: count))
    }
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: entries))
    #expect(saved(gym.save(&draft)))
    return try #require(gym.routines.first { $0.id == draft.current.id })
  }

  func begin(_ gym: GymModel, routine: Routine? = nil) throws -> WorkoutState {
    if let routine { _ = try #require(gym.startWorkout(routineId: routine.id)) }
    else { _ = try #require(gym.startWorkout(following: first)) }
    return gym.workout
  }

  func value(_ gym: GymModel, session: Session, exercise: ID<Exercise>? = nil, weight: Double = 80, reps: Int = 5,
             at: Instant? = nil) -> TrainingSet {
    TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: session.id, exerciseId: exercise ?? first,
                weightKg: weight, reps: reps, completedAt: at ?? start)
  }

  func finished(_ gym: GymModel, routine: Routine? = nil) -> Session {
    Session(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 60_000),
            closedBy: "finish", routineId: routine?.id, plan: routine.map(SessionPlan.init))
  }

  @Test func everyStartFollowsARoutineAndAnAbsentOneStartsNothing() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder)
    #expect(gym.startWorkout(routineId: ID("no-such-routine")) == nil)
    #expect(gym.openSession == nil && gym.error == "That routine can’t be found. No workout was started.")
    gym.error = nil
    let plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let id = try #require(gym.startWorkout(routineId: plan.id))
    let session = try #require(gym.openSession)
    #expect(session.id == id && session.routineId == plan.id && session.plan == SessionPlan(plan) && session.name == plan.name)
    #expect(gym.workout.walk.order == [first, second] && gym.workout.selected == first)
    #expect(recorder.entries.withLock { $0 }.filter { $0.name == "gym_session_started" }.map(\.properties) == [["screen": "workout", "outcome": "ok"]])
  }

  @Test func explicitStartRefusesExistingWorkoutAndAdoptsItsIdentity() throws {
    let (_, gym) = try fixture(), workout = try begin(gym), existing = try #require(workout.sessionId)
    #expect(gym.startWorkout(routineId: try #require(workout.session?.routineId)) == existing)
    #expect(gym.sessions.map(\.id) == [existing] && gym.openSession?.id == existing)
    #expect(gym.refusal != nil && gym.error == "Finish the open workout first.")
    #expect(workout.sessionId == existing)
  }

  @Test(arguments: ["load", "reps"])
  func rackEditReplacesTheDurableOfferAtFlushBeforeColdLaunch(field: String) throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    let old = try #require(workout.activityOffer())
    if field == "load" { workout.weightKg = old.weightKg + 2.5 } else { workout.reps = old.reps + 1 }
    #expect(gym.flush())
    let durable = try #require(try workout.activityRecord()?.offer)
    #expect(durable != old && durable.setID != old.setID)
    #expect(durable.weightKg == workout.weightKg && durable.reps == workout.reps)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: [])), cold = reopened.workout
    #expect(cold.weightKg == workout.weightKg && cold.reps == workout.reps)
    #expect(!cold.logActivityOffer(old) && cold.sets.isEmpty)
    #expect(try harness.drawn(TrainingSet.self).isEmpty)
    #expect(cold.logActivityOffer(durable))
    #expect(cold.sets.map(\.id.description) == [durable.setID])
  }

  @Test(arguments: ["load", "reps"])
  func failedRackOfferWriteRejectsTheEditAndRevokesBeforeColdLaunch(field: String) throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    let old = try #require(workout.activityOffer())
    harness.failNextCommit()
    if field == "load" { workout.weightKg = old.weightKg + 2.5 } else { workout.reps = old.reps + 1 }
    #expect(!workout.flushRack())
    #expect(workout.weightKg == old.weightKg && workout.reps == old.reps)
    #expect(workout.message == "The rack could not be changed. Try again.")
    #expect(try workout.activityRecord()?.offer == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } == [["operation": "gym_activity_update", "failure_kind": "storage"]])
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: [])), cold = reopened.workout
    #expect(!cold.logActivityOffer(old) && cold.sets.isEmpty)
    #expect(try harness.drawn(TrainingSet.self).isEmpty)
  }

  @Test func unavailableRackStorageRejectsBothWritesAndRecoversWithoutAcceptingTheEdit() throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder()
    let runtime = try GymModelTests().runtime(failing: fault, telemetry: recorder)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try begin(gym), old = try #require(workout.activityOffer())
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    defer { fault.point.withLock { $0 = nil } }
    workout.weightKg = old.weightKg + 2.5
    #expect(!workout.flushRack())
    #expect(workout.weightKg == old.weightKg && workout.reps == old.reps)
    #expect(workout.message == "The rack could not be changed. Try again." && gym.readFailed)
    #expect(try workout.activityRecord()?.offer == old)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } == [
      ["operation": "gym_activity_update", "failure_kind": "storage"],
      ["operation": "gym_activity_update", "failure_kind": "storage"],
    ])
    let reopened = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime), cold = reopened.workout
    #expect(cold.weightKg == old.weightKg && !cold.logActivityOffer(old) && cold.sets.isEmpty)
    fault.point.withLock { $0 = nil }
    cold.retryRead(); cold.weightKg = old.weightKg + 2.5
    let replacement = try #require(cold.activityOffer())
    #expect(replacement.weightKg == old.weightKg + 2.5 && replacement.setID != old.setID)
    #expect(!cold.logActivityOffer(old) && cold.sets.isEmpty)
    #expect(cold.logActivityOffer(replacement) && cold.sets.map(\.id.description) == [replacement.setID])
  }

  @Test func delayedRackSaveDoesNotRetainOrAccessReleasedOwner() async throws {
    weak var owner: GymModel?
    let retained = try autoreleasepool {
      let (_, gym) = try fixture(), workout = try begin(gym)
      owner = gym
      workout.weightKg = 47.5
      return workout
    }
    #expect(owner == nil)
    try await Task.sleep(for: .milliseconds(90))
    #expect(owner == nil && retained.weightKg == 47.5)
  }

  @Test func rapidRackEditsSurviveReconcileAndFlushBeforeAccountChange() throws {
    let (_, gym) = try fixture(), workout = try begin(gym), session = try #require(workout.session)
    workout.weightKg = 55; workout.reps = 8; workout.weightKg = 57.5
    #expect(workout.weightKg == 57.5 && workout.reps == 8)
    #expect(gym.run(AppendSet(value(gym, session: session, weight: 75, reps: 6)))?.receipt != nil)
    workout.reconcile()
    #expect(workout.weightKg == 57.5 && workout.reps == 8)
    #expect(gym.flush())
    let offer = try #require(try workout.activityRecord()?.offer)
    #expect(offer.weightKg == 57.5 && offer.reps == 8)
    workout.weightKg = 60
    gym.accountChanging = true
    #expect(!workout.flushRack())
    #expect(workout.weightKg == 57.5 && workout.reps == 8 && workout.message == "The rack could not be changed. Try again.")
    #expect(try workout.activityRecord()?.offer == offer)
    gym.accountChanging = false; workout.weightKg = 60
    #expect(workout.flushRack() && workout.message == nil && gym.error == nil)
  }

  @Test func seatChangeAndBackgroundFlushTheRackFirstAndEachFlushReportsOnce() async throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    workout.weightKg = 52.5; workout.weightKg = 55
    gym.background()
    #expect(try workout.activityRecord()?.offer?.weightKg == 55)
    workout.reps = 9
    let binding = GymBinding(); binding.gym = gym
    try await binding.seatWillChange()
    #expect(gym.accountTransition && workout.reps == 9 && workout.message == nil)
    #expect(try workout.activityRecord()?.offer?.reps == 9)
    workout.weightKg = 70
    #expect(!workout.flushRack() && workout.weightKg == 55 && workout.message == "The rack could not be changed. Try again.")
    await binding.seatChangeFinished()
    #expect(!gym.accountTransition)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_adjusted" }.map(\.properties) } == [
      ["screen": "workout", "field": "weight", "outcome": "ok"], ["screen": "workout", "field": "reps", "outcome": "ok"],
      ["screen": "workout", "field": "weight", "outcome": "refused"]])
  }

  // The rack filled from a set an older build stored past the load bound, or moved past it, is refused at Log set in the
  // log's words and told as a refusal: the workout stays open to the next set, and a load inside the bound logs.
  @Test func aLoadPastTheBoundAtLogSetIsRefusedAndTheWorkoutLogsTheNextSet() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    let session = try #require(workout.session)
    #expect(gym.run(StorePastBound(set: value(gym, session: session, weight: 1e300, reps: 8, at: Instant(ms: start.ms + 1_000))))?.refusal == nil)
    workout.reconcile()
    #expect(workout.weightKg == 1e300)
    recorder.entries.withLock { $0.removeAll() }
    #expect(!workout.logSet() && workout.message == "Check the values and try again.")
    workout.weightKg = 2000.01
    #expect(!workout.logSet() && workout.message == "Check the values and try again.")
    workout.weightKg = 2000
    #expect(workout.logSet() && workout.message == nil)
    #expect(workout.sets.map(\.weightKg) == [1e300, 2000])
    #expect(recorder.failures.withLock { $0.isEmpty })
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_action" }.map(\.properties) }.prefix(2) == [
      ["screen": "gym", "outcome": "refused"], ["screen": "gym", "outcome": "refused"]])
  }

  // An older build's signed-out workout, open under the start that build queued and holding a set it stored past the load
  // bound, reaches the sign-in. Preparing it supersedes that start with one that does not join and saves the copy whole to
  // `rack:adoption`; the sets the old start took with it are recorded again, but for the one past the bound, which the copy
  // alone keeps for the person to fix. The seat changes, and nothing is reported.
  @Test func aSignInSavesAnOlderBuildsOpenCopyWithASetPastTheBoundAndChangesTheSeat() async throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder)
    let open = gym.runner.mint(Session.self), startedAt = Instant(ms: start.ms - 60_000)
    #expect(gym.run(OlderBuildStart(id: open, at: startedAt))?.refusal == nil)
    let kept = TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: open, exerciseId: first, weightKg: 80, reps: 5,
                           completedAt: Instant(ms: start.ms - 30_000))
    let past = TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: open, exerciseId: first, weightKg: 2000.01, reps: 5,
                           completedAt: Instant(ms: start.ms - 20_000))
    #expect(gym.run(AppendSet(kept))?.refusal == nil)
    #expect(gym.run(StorePastBound(set: past))?.refusal == nil)
    let binding = GymBinding(); binding.gym = gym

    try await binding.seatWillChange()
    await binding.seatChangeFinished()

    #expect(try gym.runner.read(Gym.scope) { try $0.device("rack:adoption")?[open.description] } != nil)
    let saved = try gym.runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
    #expect(saved.map(\.session.id) == [open] && saved.allSatisfy(\.session.isOpen))
    #expect(Set(saved.flatMap(\.sets).map(\.id)) == [kept.id, past.id])
    #expect(try harness.drawn(TrainingSet.self).map(\.id) == [kept.id])
    let commands = try gym.runner.read(Gym.scope) { try $0.commands() }
    #expect(commands.map(\.command.name) == [Gym.Commands.start] && commands.first?.command.args["joinOpenSession"] == false)
    #expect(!gym.accountTransition)
    #expect(recorder.failures.withLock { $0.isEmpty })
  }

  @Test func hidingAndRestoringWorkoutIsDurableAndKeepsItsSets() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    workout.logSet()
    let session = try #require(workout.session), retained = workout.sets
    #expect(gym.hideWorkout() && gym.workoutHidden && !workout.isPresented)
    #expect(workout.session == session && workout.sets == retained && gym.openSession?.id == session.id)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.workoutHidden && !reopened.workout.isPresented && reopened.workout.sets == retained)
    harness.failNextCommit()
    #expect(!reopened.restoreWorkout() && reopened.workoutHidden && !reopened.workout.isPresented)
    #expect(reopened.restoreWorkout() && !reopened.workoutHidden && reopened.workout.isPresented)
    #expect(reopened.workout.session == session && reopened.workout.sets == retained)
    harness.failNextCommit()
    #expect(!reopened.hideWorkout() && !reopened.workoutHidden && reopened.workout.isPresented)
  }

  // A door Coach opens over the workout hides it and hands the door to the room; a workout that cannot hide keeps the lifter
  // where they are and hands nothing on.
  @Test(arguments: [WorkoutHandoff.keepRoutines, .you, .windmillOne, .routine(ID("coach-made")), .buildRoutine])
  func aDoorOutOfTheWorkoutHidesItAndHandsTheDoorOn(door: WorkoutHandoff) throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    harness.failNextCommit()
    #expect(!gym.hideWorkout(handingOff: door) && workout.isPresented && workout.handoff == nil)
    #expect(gym.hideWorkout(handingOff: door) && gym.workoutHidden && !workout.isPresented && workout.handoff == door)
    #expect(gym.openSession?.id == workout.sessionId)
  }

  @Test func explicitStartRestoresHiddenWorkoutWhilePreservingItsRefusal() throws {
    let (_, gym) = try fixture(), workout = try begin(gym), id = try #require(workout.sessionId)
    #expect(gym.hideWorkout())
    #expect(gym.startWorkout(routineId: try #require(workout.session?.routineId)) == id && !gym.workoutHidden && workout.isPresented)
    #expect(gym.refusal != nil && gym.error == "Finish the open workout first." && gym.sessions.map(\.id) == [id])
  }

  // A push the server answers with a failure holds back only the sets it carried, and Finish ends the workout on this
  // phone all the same; once pushes land, the server holds every set and the finish.
  @Test func realPushFailureMarksOnlyStrandedSetsAndFinishStillEndsTheWorkoutOnThisPhone() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "stranded-workout@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    let pushFailed = { engine.status.failedPushes[Gym.scope]?.isEmpty == false }
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    await engine.flushOnLeave(); gym.refresh()
    let workout = try begin(gym), id = try #require(workout.sessionId)
    await engine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(Session.self, id) } == nil)
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.commands().contains { $0.command.name == Gym.Commands.start && $0.isAdmitted } })
    workout.logSet()
    let pending = try #require(workout.sets.first)
    #expect(gym.unsentSets(gym.workout.sets).isEmpty)
    fault.failure.withLock { $0 = 503 }
    await engine.flushOnLeave()
    for _ in 0..<100 where !pushFailed() { try await Task.sleep(for: .milliseconds(2)) }
    gym.refresh(); workout.reconcile()
    #expect(pushFailed() && gym.unsentSets(gym.workout.sets) == [pending.id])
    #expect(workout.logSet())
    let retained = workout.sets
    #expect(retained.count == 2 && gym.unconfirmedSets(retained) == Set(retained.map(\.id)))
    #expect(gym.unsentSets(gym.workout.sets) == [pending.id])
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && receipt.sets == retained)
    #expect(workout.session?.isOpen == false && gym.openSession == nil && workout.isPresented && workout.message == nil)
    fault.failure.withLock { $0 = nil }
    await engine.flushOnLeave()
    await engine.start()
    #expect(await Self.until {
      gym.refresh(); workout.reconcile()
      return !pushFailed() && gym.unconfirmedSets(workout.sets).isEmpty && (try? runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty }) == true
    })
    #expect(gym.notices.isEmpty && gym.unsentSets(workout.sets).isEmpty && workout.sets.map(\.fields) == retained.map(\.fields))
    #expect(workout.session?.closedBy == "finish" && workout.message == nil)
    workout.closeReceipt()
    workout.reconcile()
    #expect(!workout.isPresented && workout.handoff == .detail(id))
  }

  // A workout the server holds finishes on this phone while its pushes go unanswered: the receipt shows at once and says
  // nothing more, and once pushes land the server holds the set and the finished workout, refusing nothing.
  @Test func aServerHeldWorkoutFinishesOnThisPhoneWhileItsPushesGoUnanswered() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "finish-unanswered@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let recorder = TelemetryRecorder(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    let id = try #require(gym.startWorkout(following: ID("back-squat"))), workout = gym.workout
    await engine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.commands().contains { $0.command.name == Gym.Commands.start && $0.isAdmitted } })
    fault.failure.withLock { $0 = 0 }
    #expect(workout.logSet())
    let started = try #require(workout.session), logged = try #require(workout.sets.first)
    await engine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(gym.unconfirmedSets(workout.sets) == [logged.id])
    workout.finish()
    let receipt = try #require(workout.receipt), finishedAt = try #require(receipt.session.finishedAt)
    var finished = started; finished.finishedAt = finishedAt; finished.closedBy = "finish"
    #expect(receipt.session == finished && receipt.sets == [logged] && finishedAt.ms >= logged.completedAt.ms)
    #expect(workout.session == finished && gym.openSession == nil && workout.isPresented && !workout.canLog)
    #expect(workout.message == nil && gym.error == nil && gym.refusal == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) } == [["screen": "workout", "outcome": "ok"]])
    fault.failure.withLock { $0 = nil }
    await engine.flushOnLeave()
    await engine.start()
    #expect(await Self.until {
      gym.refresh(); workout.reconcile()
      return (try? runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty && $0.confirmed(Session.self, id) != nil }) == true
    })
    let held = try runtime.gymRunner.read(Gym.scope) { read in
      (try read.confirmed(Session.self, id).map { try Session(Fields($0)) }, try read.confirmed(TrainingSet.self, logged.id).map { try TrainingSet(Fields($0)) })
    }
    #expect(held.0?.fields == finished.fields && held.1?.fields == logged.fields)
    #expect(gym.notices.isEmpty && gym.recoveryNotices.isEmpty && gym.unconfirmedSets(workout.sets).isEmpty)
    #expect(workout.receipt?.session == finished && workout.message == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.count } == 1)
  }

  // The engine sends in commit order, so a set still unsent when Finish is taken is numbered and sent before the finish
  // that follows it.
  @Test func anUnsentSetIsNumberedAndSentBeforeTheFinishThatFollowsIt() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "finish-after-set@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    let id = try #require(gym.startWorkout(following: ID("back-squat"))), workout = gym.workout
    await engine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(workout.logSet())
    let logged = try #require(workout.sets.first)
    workout.finish()
    #expect(workout.receipt?.sets == [logged] && workout.session?.closedBy == "finish")
    fault.failure.withLock { $0 = 0 }
    await engine.flushOnLeave()
    let unanswered = try runtime.gymEngine.store.read { try $0.device().activeReplica.outbox }
      .filter { $0.scope == Gym.scope && $0.state != .acked }.sorted { $0.commitOrder < $1.commitOrder }
    #expect(unanswered.map { $0.intent.command?.name ?? $0.intent.deltas.map(\.key.type).joined(separator: " ") } == [TrainingSet.type, Gym.Commands.finish])
    #expect(unanswered.map(\.state) == [.sent, .sent])
    let numbers = unanswered.compactMap(\.n)
    #expect(numbers.count == 2 && numbers[0] < numbers[1])
    fault.failure.withLock { $0 = nil }
    await engine.flushOnLeave()
    await engine.start()
    #expect(await Self.until {
      gym.refresh(); workout.reconcile()
      return (try? runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty && $0.confirmed(TrainingSet.self, logged.id) != nil }) == true
    })
    let held = try runtime.gymRunner.read(Gym.scope) { read in
      (try read.confirmed(Session.self, id).map { try Session(Fields($0)) }, try read.confirmed(TrainingSet.self, logged.id).map { try TrainingSet(Fields($0)) })
    }
    #expect(held.0?.closedBy == "finish" && held.0?.finishedAt == workout.receipt?.session.finishedAt && held.1?.fields == logged.fields)
    #expect(gym.notices.isEmpty && gym.recoveryNotices.isEmpty)
  }

  // Finish needs no flush: its commit wakes the sender, so the finish reaches the server by itself, and the receipt it
  // showed at once is reported once, its confirmation adding nothing.
  @Test func aFinishReachesTheServerByItsOwnCommitAndIsReportedOnce() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "finish-quiet@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let recorder = TelemetryRecorder(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    let id = try #require(gym.startWorkout(following: ID("back-squat"))), workout = gym.workout
    workout.logSet()
    await engine.start()
    await engine.flushOnLeave(); engine.foreground()
    #expect(await Self.until { gym.refresh(); workout.reconcile(); return gym.unconfirmedSets(workout.sets).isEmpty })
    let logged = workout.sets
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && receipt.sets == logged && workout.message == nil)
    let scope = ScopeKey(.product(account: identity.account, name: "gym")), key = RecordKey(Session.type, id.record)
    #expect(await Self.until { fault.base.state.withLock { $0.gym.state.rows[scope]?[key]?.lattice.fields["closedBy"]?.value } == .string("finish") })
    engine.foreground()
    #expect(await Self.until {
      gym.refresh(); workout.reconcile()
      return (try? runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty }) == true
    })
    #expect(workout.receipt?.session == receipt.session && workout.message == nil && gym.openSession == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) } == [["screen": "workout", "outcome": "ok"]])
  }

  // A set corrected a moment before Finish finishes with the workout as corrected, and the correction reaches the server
  // with the finish.
  @Test func aCorrectionTheLogHasNotConfirmedFinishesWithTheWorkout() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "finish-after-fix@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    let id = try #require(gym.startWorkout(following: ID("back-squat"))), workout = gym.workout
    workout.logSet()
    await engine.start()
    await engine.flushOnLeave(); engine.foreground()
    #expect(await Self.until { gym.refresh(); workout.reconcile(); return gym.unconfirmedSets(workout.sets).isEmpty })
    let original = try #require(workout.sets.first)
    var fixed = original; fixed.weightKg += 2.5
    fault.pullFailure.withLock { $0 = 503 }
    #expect(gym.run(CorrectSet(fixed, original: original))?.refusal == nil)
    await engine.flushOnLeave()
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(TrainingSet.self, original.id).map { try TrainingSet(Fields($0)) } } == original)
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && receipt.sets == [fixed] && workout.message == nil)
    fault.pullFailure.withLock { $0 = nil }
    engine.foreground()
    #expect(await Self.until {
      gym.refresh(); workout.reconcile()
      return (try? runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty && $0.confirmed(Session.self, id)?.values["closedBy"] == .string("finish") }) == true
    })
    let held = try runtime.gymRunner.read(Gym.scope) { read in
      (try read.confirmed(Session.self, id).map { try Session(Fields($0)) }, try read.confirmed(TrainingSet.self, original.id).map { try TrainingSet(Fields($0)) })
    }
    #expect(held.0?.fields == receipt.session.fields && held.1 == fixed && gym.notices.isEmpty)
  }

  enum Network: CaseIterable { case stalledServer, offline }

  // Finish never waits on the network: a set the log has not confirmed finishes at once, whether the server's pulls stall
  // or the phone is offline, and nothing is reported as failed.
  @Test(arguments: Network.allCases)
  func finishOnASetTheLogHasNotConfirmedEndsTheWorkoutAtOnce(_ network: Network) async throws {
    let fault = WorkoutFaultTransport(), connectivity = SwitchedConnectivity()
    let runtime = try Self.faultRuntime(fault, connectivity: connectivity, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "finish-unconfirmed@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let recorder = TelemetryRecorder(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    let id = try #require(gym.startWorkout(following: ID("back-squat"))), workout = gym.workout
    workout.logSet()
    await engine.start()
    await engine.flushOnLeave(); engine.foreground()
    #expect(await Self.until { gym.refresh(); workout.reconcile(); return gym.unconfirmedSets(workout.sets).isEmpty })
    let original = try #require(workout.sets.first)
    var fixed = original; fixed.weightKg += 2.5
    fault.pullFailure.withLock { $0 = 503 }
    #expect(gym.run(CorrectSet(fixed, original: original))?.refusal == nil)
    await engine.flushOnLeave()
    fault.pullFailure.withLock { $0 = nil }
    switch network {
    case .stalledServer: fault.pullDelay.withLock { $0 = .seconds(30) }; engine.foreground()
    case .offline: connectivity.set(online: false)
    }
    let tapped = ContinuousClock.now
    workout.finish()
    #expect(tapped.duration(to: .now) < .seconds(1))
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && receipt.sets == [fixed])
    #expect(workout.session?.isOpen == false && workout.finishQueued && !workout.canLog && workout.message == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) } == [["screen": "workout", "outcome": "ok"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.isEmpty })
  }

  @Test func clockAheadStartAndSetsStayOnDeviceAfterRefusalAndReplayWithTheSameIdentities() async throws {
    let fault = WorkoutFaultTransport(), clock = SimClock(wallMs: Int64(Date().timeIntervalSince1970 * 1_000))
    let runtime = try Self.faultRuntime(fault, clock: EngineClock(wall: clock, sleeper: clock), drivesLoops: true)
    let identity = fault.base.identity(email: "clock-ahead-workout@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    clock.skew(ms: 600_000)
    _ = try #require(gym.startWorkout(following: ID("back-squat")))
    let workout = gym.workout
    workout.logSet()
    let started = try #require(workout.session), retained = workout.sets
    await runtime.gymEngine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(workout.session == started && workout.sets == retained && gym.notices.isEmpty)
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(Session.self, started.id) } == nil)
    let reopened = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(reopened.workout.session == started && reopened.workout.sets == retained && reopened.workout.canLog)
    await runtime.gymEngine.flushOnLeave(); reopened.refresh(); reopened.workout.reconcile()
    await runtime.gymEngine.start()
    #expect(await Self.until {
      reopened.refresh(); reopened.workout.reconcile()
      return reopened.unconfirmedSets(reopened.workout.sets).isEmpty
    })
    #expect(reopened.workout.session?.id == started.id && reopened.workout.session?.isOpen == true)
    #expect(reopened.workout.sets.map(\.id) == retained.map(\.id) && reopened.workout.sets.map(\.weightKg) == retained.map(\.weightKg))
    #expect(reopened.notices.isEmpty && reopened.unconfirmedSets(reopened.workout.sets).isEmpty)
  }

  @Test func neverAdmittedStartCanFinishOnDeviceWhileItsPushIsUnavailable() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault)
    let identity = fault.base.identity(email: "unadmitted-workout@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    _ = try #require(gym.startWorkout(following: ID("back-squat")))
    let workout = gym.workout
    workout.logSet()
    fault.failure.withLock { $0 = 503 }
    workout.finish()
    #expect(workout.receipt != nil && workout.session?.isOpen == false && workout.isPresented)
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.commands().contains { $0.command.name == Gym.Commands.start && !$0.isAdmitted } })
    #expect(gym.unconfirmedSets(workout.sets) == Set(workout.sets.map(\.id)))
  }

  @Test func aPushInFlightDoesNotHoldFinishBack() async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault)
    let identity = fault.base.identity(email: "stalled-workout@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    _ = try #require(gym.startWorkout(following: ID("back-squat")))
    let workout = gym.workout
    #expect(workout.logSet())
    let retained = workout.sets, pushes = fault.pushRequests.withLock { $0 }
    fault.pushDelay.withLock { $0 = .seconds(10) }
    let pushing = Task { await runtime.gymEngine.flushOnLeave() }
    #expect(await Self.until { fault.pushRequests.withLock { $0 } > pushes })
    workout.finish()
    #expect(workout.receipt?.sets == retained && workout.session?.isOpen == false && workout.message == nil)
    pushing.cancel(); await pushing.value
    #expect(workout.sets == retained)
  }

  // A clock stepped back behind the last set still finishes the workout: the finish lands at that set, so the receipt
  // keeps every set and the workout's own duration.
  @Test func backwardClockFinishLandsAtTheLastSet() async throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    #expect(workout.logSet())
    let started = try #require(workout.session), retained = workout.sets
    let last = try #require(retained.map(\.completedAt).max())
    harness.clock.skew(ms: -60_000)
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == started.id && receipt.session.finishedAt == last && receipt.sets == retained)
    #expect(workout.message == nil && gym.refusal == nil)
  }

  @Test func previousAnonymousFinishQueueCannotBlockLoggingANewWorkout() async throws {
    let (_, gym) = try fixture(), workout = try begin(gym)
    let old = try #require(workout.activityOffer()), previousID = try #require(workout.sessionId)
    #expect(workout.logActivityOffer(old))
    let retained = workout.sets
    workout.finish()
    #expect(workout.receipt?.sets == retained && workout.finishQueued)
    #expect(try gym.runner.read(Gym.scope) { try $0.commands().contains {
      $0.command.name == Gym.Commands.finish && $0.command.args["sessionId"] == previousID.json
    } })
    let fresh = try begin(gym), currentID = try #require(fresh.sessionId)
    #expect(currentID != previousID && !fresh.finishQueued && fresh.canLog)
    let current = try #require(fresh.activityOffer())
    #expect(current.sessionID == currentID.description && current.setID != old.setID)
    #expect(fresh.logActivityOffer(current))
    #expect(fresh.sets.map { $0.id.description } == [current.setID] && fresh.sets.allSatisfy { $0.sessionId == currentID })
    #expect(gym.log?.sets(session: previousID) == retained)
    #expect(try gym.runner.read(Gym.scope) { try $0.commands().filter { $0.command.name == Gym.Commands.finish }.count } == 1)
  }

  @Test func failedWorkoutRestoreBlocksLoggingUntilItsQueueCanBeRead() throws {
    let fault = GymStoreFault(), runtime = try GymModelTests().runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try begin(gym)
    #expect(workout.logSet())
    let started = try #require(workout.session), retained = workout.sets, walk = workout.walk
    fault.point.withLock { $0 = .read }; workout.restore()
    #expect(workout.finishQueued && !workout.canLog)
    #expect(workout.session == started && workout.sets == retained && workout.walk == walk)
    fault.point.withLock { $0 = nil }; workout.restore()
    #expect(!workout.finishQueued && workout.canLog)
    #expect(workout.session == started && workout.sets == retained && workout.walk == walk)
    #expect(workout.logSet() && workout.sets.count == retained.count + 1)
  }

  @Test(arguments: [true, false])
  func transientWorkoutRestoreReadNeverOverwritesTheSavedWalk(cold: Bool) async throws {
    let failRead = Mutex(false), recorder = TelemetryRecorder()
    let runtime = try AppRuntime.inMemory(ModelBackend(), seed: 88, crashPoints: CrashPoints { point in
      if point == .read, failRead.withLock({ armed in
        guard armed else { return false }; armed = false; return true
      }) { throw AppFailure(message: "Private one-shot restore failure") }
    })
    let runner = runtime.gymRunner
    let gym = GymModel(runner: runner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    for (index, id) in [first, second, third].enumerated() {
      #expect(gym.run(CreateExercise(Exercise(id: id, name: "Restore movement \(index)", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    }
    let plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)]), workout = try begin(gym, routine: plan)
    workout.add(third); workout.move(from: IndexSet(integer: 2), to: 0); workout.select(first)
    workout.weightKg = 50; #expect(workout.logSet())
    let stale = try #require(workout.activityOffer())
    workout.select(second)
    let current = try #require(workout.activityOffer())
    #expect(current.movementID == second.description && current.setID != stale.setID)
    var activity = try #require(try workout.activityRecord())
    activity.dismissed = true; #expect(workout.keepActivity(activity))
    let sessionID = try #require(workout.sessionId), saved = workout.walk, sets = workout.sets
    #expect(saved.order == [third, first, second] && saved.selected == second)
    let targetGym = cold ? GymModel(runner: runner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder) : gym
    failRead.withLock { $0 = true }
    let target: WorkoutState
    if cold { target = targetGym.workout }
    else { target = workout; target.restore() }
    #expect(target.finishQueued && !target.canLog)
    #expect(try runner.read(Gym.scope) { try WorkoutWalk($0.device(WorkoutWalk.key(sessionID))) } == saved)
    await WorkoutActivityController(gym: targetGym).reconcile()
    #expect(target.walk == saved)
    #expect(target.activityOffer() == current)
    #expect(try runner.read(Gym.scope) { try WorkoutWalk($0.device(WorkoutWalk.key(sessionID))) } == saved)
    #expect(try target.activityRecord() == activity && target.sets == sets)
    #expect(!target.logActivityOffer(stale) && target.sets == sets)
  }

  static func until(_ condition: () -> Bool) async -> Bool {
    let deadline = ContinuousClock.now + .seconds(3)
    while !condition(), ContinuousClock.now < deadline { await Task.yield() }
    return condition()
  }

  static func faultRuntime(_ fault: WorkoutFaultTransport, clock: EngineClock = .system, connectivity: SwitchedConnectivity = SwitchedConnectivity(),
                           drivesLoops: Bool = false) throws -> AppRuntime {
    try AppRuntime.inMemory(fault, seed: 73, drivesLoops: drivesLoops, connectivity: connectivity, clock: clock)
  }

  @Test func startedRoutinePlanRemainsFrozenWhenRoutineIsEdited() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan), session = try #require(workout.session)
    var edited = Draft(opening: plan)
    edited.current.name = "Changed routine"; edited.current.entries[0].sets = [SetTarget(reps: 8, weightKg: 60)]
    #expect(saved(gym.save(&edited)))
    workout.reconcile()
    #expect(workout.session == session && workout.entry?.sets == plan.entries[0].sets)
    #expect(workout.weightKg == 40 && workout.reps == 5)
    #expect(gym.routines.first?.name == "Changed routine")
  }

  @Test func reconciliationAdoptsAuthoritativeWorkoutAfterTerminalStartRefusal() throws {
    let (harness, winner) = try fixture(anonymous: false), other = harness.device()
    let gym = GymModel(runner: other.runner, aiServices: .answered(on: []))
    let authoritative = try begin(winner), predicted = try begin(gym)
    let serverId = try #require(authoritative.sessionId), localId = try #require(predicted.sessionId)
    #expect(serverId != localId)
    harness.sync(); gym.refresh(); predicted.reconcile()
    #expect(gym.openSession?.id == serverId && gym.sessions.map(\.id) == [serverId])
    #expect(predicted.sessionId == serverId && predicted.session?.id == serverId)
    let notices = try other.notices(GymRefusal.self)
    #expect(notices.count == 1)
    guard case .sessionOpen = notices.first?.refusal else { Issue.record("Expected terminal start refusal"); return }
  }

  @Test func ladderBandsHonorDirectionAtBoundariesAndAssistance() {
    #expect(WeightLadder.labels(19.99) == ["−2.5", "−1", "+1", "+2.5"])
    #expect(WeightLadder.labels(20) == ["−2.5", "−1", "+2.5", "+5"])
    #expect(WeightLadder.labels(49.99) == ["−5", "−2.5", "+2.5", "+5"])
    #expect(WeightLadder.labels(50) == ["−5", "−2.5", "+2.5", "+10"])
    #expect(WeightLadder.labels(-20) == ["−5", "−2.5", "+1", "+2.5"])
    #expect(WeightLadder.labels(-50) == ["−10", "−2.5", "+2.5", "+5"])
    #expect(WeightLadder.bump(20, direction: -1) == 19)
    #expect(WeightLadder.bump(20, direction: 1) == 22.5)
    #expect(WeightLadder.bump(-20, direction: 1) == -19)
    #expect(WeightLadder.bump(-50, direction: -1, big: true) == -60)
  }

  @Test func clocksUseLatestRetainedSetAcrossSessionAndFreeze() throws {
    let (_, gym) = try fixture(), session = finished(gym)
    let earlier = value(gym, session: session, at: Instant(ms: start.ms + 10_000))
    let latest = value(gym, session: session, exercise: second, at: Instant(ms: start.ms + 30_000))
    let foreign = value(gym, session: finished(gym), at: Instant(ms: start.ms + 59_000))
    let clocks = WorkoutClocks(session: session, sets: [latest, earlier, foreign], now: Instant(ms: start.ms + 9_000_000))
    #expect(clocks.workoutMs == 60_000 && clocks.sinceSetMs == 30_000)
    let empty = WorkoutClocks(session: session, sets: [foreign], now: Instant(ms: start.ms + 9_000_000))
    #expect(empty.workoutMs == 60_000 && empty.sinceSetMs == nil)
    #expect(WorkoutClocks.reading(-1) == "0:00")
    #expect(WorkoutClocks.reading(59_999) == "0:59")
    #expect(WorkoutClocks.reading(3_661_000) == "1:01:01")
  }

  // The rest a movement asks comes from its plan entry, else the rest preference, else none; each rest reaches its target
  // once, however often the facts row reports it, and the event carries no duration. VoiceOver hears the clock in words.
  @Test func eachRestReachesItsTargetOnceAndTheTargetFollowsThePlanThenThePreference() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder)
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: [
      RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 5, weightKg: 80)], restSeconds: 120), RoutineEntry(exerciseId: second),
    ]))
    #expect(saved(gym.save(&draft)))
    let planned = try #require(gym.routines.first(where: { $0.id == draft.current.id })), workout = try begin(gym, routine: planned)
    #expect([workout.restTarget(first), workout.restTarget(second), workout.restTarget(third)] == [RestTarget(seconds: 120), nil, nil])
    gym.restSettings = RestSettings(seconds: 90)
    #expect([workout.restTarget(first), workout.restTarget(second), workout.restTarget(third)] ==
            [RestTarget(seconds: 120), RestTarget(seconds: 90), RestTarget(seconds: 90)])
    let reached = { recorder.entries.withLock { $0.filter { $0.name == "gym_rest_target_reached" }.map(\.properties) } }
    workout.reachRest()
    #expect(workout.rest(first) == nil && workout.restReaches == 0 && reached().isEmpty, "no set, no rest")
    #expect(workout.logSet())
    workout.reachRest(); workout.reachRest()
    #expect(workout.rest(first)?.target == RestTarget(seconds: 120) && workout.restReaches == 1 && reached() == [["screen": "workout"]])
    #expect(workout.logSet())
    workout.reachRest()
    #expect(workout.restReaches == 2 && reached() == [["screen": "workout"], ["screen": "workout"]])
    #expect([WorkoutRest(sinceMs: 134_000, target: RestTarget(seconds: 120)).spoken, WorkoutRest(sinceMs: 97_000, target: nil).spoken,
             WorkoutClocks.spoken(3_661_000), WorkoutClocks.spoken(0)] ==
            ["2 minutes, 14 seconds, target 2 minutes", "1 minute, 37 seconds", "1 hour, 1 minute, 1 second", "0 seconds"])
  }

  @Test func aRestIsReportedAsItsTargetIsReachedAndNeverLate() async throws {
    let (harness, gym) = try fixture()
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: [
      RoutineEntry(exerciseId: first, sets: Array(repeating: SetTarget(reps: 5, weightKg: 80), count: 3), restSeconds: 120),
    ]))
    #expect(saved(gym.save(&draft)))
    let planned = try #require(gym.routines.first(where: { $0.id == draft.current.id })), workout = try begin(gym, routine: planned)
    #expect(workout.restAhead == nil, "no set, no rest")

    #expect(workout.logSet())
    harness.advance(ms: 119_990)
    let waiting = Task { await workout.awaitRest() }
    try await Task.sleep(for: .milliseconds(20))
    #expect(workout.restReaches == 0)
    harness.advance(ms: 10)
    await waiting.value
    #expect(workout.restReaches == 1)

    #expect(workout.logSet())
    harness.advance(ms: 120_000)
    await workout.awaitRest()
    #expect(workout.restReaches == 1, "the target is already behind")
  }

  @Test func setsLoggedOnAStillClockKeepTheirLoggedOrderOnTheLedgerAndTheReceipt() async throws {
    let (_, gym) = try fixture(), workout = try begin(gym)
    for load in [60.0, 80, 70, 90, 50] { workout.weightKg = load; #expect(workout.logSet()) }
    #expect(workout.sets.map(\.weightKg) == [60, 80, 70, 90, 50])
    #expect(workout.sets.map(\.completedAt.ms) == (0..<5).map { start.ms + Int64($0) })
    #expect(LogWorkoutSet.completedAt(Instant(ms: start.ms + 60_000), after: workout.sets) == Instant(ms: start.ms + 60_000))
    workout.finish()
    #expect(try #require(workout.receipt).sets.map(\.weightKg) == [60, 80, 70, 90, 50])
  }

  @Test func receiptTellsTheWorkoutInOneLineAndItsMovementsInLoggedOrder() throws {
    let (_, gym) = try fixture(), session = finished(gym)
    let sets = [value(gym, session: session, exercise: second, weight: 100, at: Instant(ms: start.ms + 10_000)),
                value(gym, session: session, weight: 80, at: Instant(ms: start.ms + 30_000)),
                value(gym, session: session, weight: 85, at: Instant(ms: start.ms + 40_000))]
    let receipt = WorkoutReceiptData(session: session, sets: sets.reversed())
    #expect(receipt.sets == sets && receipt.title == "Ended early.")
    #expect(receipt.facts(gym.catalogue) == "1 min · 3 sets · 1,325 kg")
    #expect(receipt.lines == [
      WorkoutReceiptData.Line(exerciseId: second, readings: [SpokenText("1 × 5 · 100", spoken: "1 set, 100 kilograms, 5 reps")], changes: [], comparison: nil),
      WorkoutReceiptData.Line(exerciseId: first, readings: [SpokenText("80 × 5", spoken: "80 kilograms, 5 reps"), SpokenText("85 × 5", spoken: "85 kilograms, 5 reps")],
                              changes: [], comparison: nil),
    ])
    #expect(receipt.lines.map { ReceiptLine(name: "Squat", line: $0).spoken } == [
      "Squat, 1 set, 100 kilograms, 5 reps", "Squat, 80 kilograms, 5 reps, then 85 kilograms, 5 reps",
    ])
  }

  // A row keeps its place as sets are logged: the set takes over the current row, the next planned row becomes current with
  // the numbers the plan states, and the plan line and This workout's count read the same sets.
  @Test func aLoggedSetTakesOverTheCurrentRowAndTheNextPlannedRowMovesUp() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: Array(repeating: SetTarget(reps: 5, weightKg: 40), count: 3))
    let workout = try begin(gym, routine: plan)
    let before = workout.ledger(first)
    #expect(before.rows.map(\.id) == [0, 1, 2] && before.rows.map(\.marker) == ["1", "2", "3"])
    #expect(before.rows.map(\.place) == [.current, .planned, .planned] && before.rows.map(\.reading) == ["40 × 5", "40 × 5", "40 × 5"])
    #expect(before.planLine == nil && before.tally == "0 of 3 sets" && !before.complete)
    workout.weightKg = 42.5
    #expect(workout.logSet())
    let set = try #require(workout.sets.first), logged = workout.ledger(first)
    #expect(logged.rows.map(\.id) == [0, 1, 2] && logged.rows.map(\.place) == [.logged(set), .current, .planned])
    #expect(logged.rows.map(\.reading) == ["42.5 × 5", "40 × 5", "40 × 5"] && logged.tally == "1 of 3 sets")
    #expect(workout.logSet() && workout.logSet())
    let done = workout.ledger(first)
    #expect(done.rows.map(\.marker) == ["1", "2", "3", "4"] && done.rows.map(\.id) == [0, 1, 2, 3] && done.rows[done.performed].reading == Readout.openTarget)
    #expect(done.tally == "3 of 3 sets" && done.complete)
    let open = workout.ledger(second)
    #expect(open.planLine == "plan open" && open.tally == "0 sets" && !open.complete && open.rows.map(\.place) == [.current])
    let free = MovementLedger(sets: [set], plan: nil, lastTime: LastTime(exerciseId: first))
    #expect(free.planLine == nil && free.tally == "1 set" && !free.complete)
  }

  @Test func deletionMovesRestClockToRetainedLatestSetAcrossRelaunch() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    let session = try #require(workout.session)
    let early = value(gym, session: session, at: start)
    #expect(gym.run(AppendSet(early))?.receipt != nil)
    harness.advance(ms: 10_000)
    let latest = value(gym, session: session, exercise: second, at: Instant(ms: harness.clock.nowMs()))
    #expect(gym.run(AppendSet(latest))?.receipt != nil)
    harness.advance(ms: 10_000)
    let now = Instant(ms: harness.clock.nowMs())
    #expect(WorkoutClocks(session: session, sets: workout.sets, now: now).sinceSetMs == 10_000)
    let removal = try #require(gym.run(DeleteSet(latest.id))?.receipt)
    #expect(WorkoutClocks(session: session, sets: workout.sets, now: now).sinceSetMs == 20_000)
    #expect(removal.releaseAt == nil)
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: [])), reopened = reopenedGym.workout
    #expect(WorkoutClocks(session: try #require(reopened.session), sets: reopened.sets, now: now) ==
            WorkoutClocks(session: session, sets: workout.sets, now: now))
  }

  @Test func fourHourIdleClosesDeviceWorkoutAtLastSetAndFreezesClocks() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym), id = try #require(workout.sessionId)
    harness.advance(ms: 10_000); workout.logSet()
    let last = try #require(workout.sets.last)
    harness.advance(ms: SessionRules.staleAfterMs - 1); gym.refresh(); workout.reconcile()
    #expect(gym.openSession?.id == id && workout.session?.isOpen == true && workout.canLog)
    harness.advance(ms: 1); gym.refresh(); workout.reconcile()
    let closed = try #require(workout.session)
    #expect(gym.openSession == nil && !workout.canLog && !workout.isPresented)
    #expect(closed.finishedAt == last.completedAt && closed.closedBy == "stale" && workout.sets == [last])
    #expect(try harness.stored(Session.self).first?.isOpen == true)
    let clocks = WorkoutClocks(session: closed, sets: workout.sets, now: Instant(ms: harness.clock.nowMs()))
    #expect(clocks.workoutMs == 10_000 && clocks.sinceSetMs == 0)
    harness.advance(ms: 60_000)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.openSession == nil && reopened.sessions == [closed] && reopened.sets == [last])
    #expect(WorkoutClocks(session: try #require(reopened.sessions.first), sets: reopened.sets,
                          now: Instant(ms: harness.clock.nowMs())) == clocks)
  }

  @Test func walkPersistsAdditionSelectionReorderAndEmptyRemoval() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    workout.add(second); workout.add(third)
    #expect(workout.walk.order == [first, second, third] && workout.selected == third)
    workout.move(from: IndexSet(integer: 2), to: 0); workout.select(second)
    #expect(workout.walk.order == [third, first, second] && workout.selected == second)
    workout.remove(second)
    #expect(workout.walk.order == [third, first] && workout.selected == third)
    workout.remove(third)
    #expect(workout.walk.order == [first] && workout.selected == first)
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: [])), reopened = reopenedGym.workout
    #expect(reopened.walk == workout.walk)
    let json = try harness.runner.read(Gym.scope) { try $0.device(WorkoutWalk.key(try #require(workout.sessionId))) }
    #expect(try WorkoutWalk(json) == workout.walk)
  }

  @Test func movementAdditionPreservesTheDraftAndRejectsUnavailableWrites() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    workout.weightKg = 35; workout.reps = 6
    #expect(workout.flushRack())
    let held = workout.walk
    gym.accountChanging = true
    #expect(!workout.add(second))
    #expect(workout.walk == held && workout.weightKg == 35 && workout.reps == 6 && workout.sets.isEmpty)
    gym.accountChanging = false
    harness.failNextCommit()
    #expect(!workout.add(second))
    #expect(workout.walk == held && workout.weightKg == 35 && workout.reps == 6 && workout.sets.isEmpty)
    #expect(workout.message == "Gym could not save this change. Try again.")
    #expect(workout.add(second))
    #expect(workout.walk.order == [first, second] && workout.selected == second && workout.sets.isEmpty)
    #expect(!workout.add(second))
    workout.select(first)
    #expect(workout.weightKg == 35 && workout.reps == 6)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.workout.walk == workout.walk)
    #expect(reopened.workout.sets.isEmpty)
  }

  @Test func addingMovementSelectsItsHistoricalRackAndLogsTheNextSetThere() throws {
    let (harness, gym) = try fixture()
    let priorId = gym.runner.mint(Session.self)
    let priorSet = ImportedSet(id: gym.runner.mint(TrainingSet.self), exerciseId: second, weightKg: 67.5, reps: 8,
                               completedAt: Instant(ms: start.ms - 90_000))
    #expect(gym.run(ImportSession(id: priorId, startedAt: Instant(ms: start.ms - 120_000),
                                finishedAt: Instant(ms: start.ms - 60_000), sets: [priorSet]))?.receipt != nil)
    let workout = try begin(gym)
    workout.weightKg = 35; workout.reps = 6; workout.logSet()
    let firstSet = try #require(workout.sets.first)
    workout.add(second)
    #expect(workout.selected == second && workout.weightKg == 67.5 && workout.reps == 8)
    harness.advance(ms: 1_000); workout.logSet()
    #expect(workout.sets.first == firstSet)
    #expect(workout.sets.map(\.exerciseId) == [first, second])
    #expect(workout.sets.map(\.weightKg) == [35, 67.5] && workout.sets.map(\.reps) == [6, 8])
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.workout.selected == second && reopened.workout.weightKg == 67.5 && reopened.workout.reps == 8)
  }

  @Test func aMovementWithNothingLoggedLeavesThePlanAndTheWalkAndALoggedOneStays() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder)
    let plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 80)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.logSet())
    #expect(!workout.canRemove(first) && workout.canRemove(second))
    workout.remove(second)
    #expect(workout.session?.plan?.entries.map(\.exerciseId) == [first] && workout.walk.order == [first])
    let held = workout.walk
    workout.remove(first)
    #expect(workout.walk == held && workout.session?.plan?.entries.map(\.exerciseId) == [first])
    #expect(workout.message == "A movement with a logged set stays in this workout.")
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: [])), reopened = reopenedGym.workout
    #expect(reopened.walk.order == [first] && reopened.session?.plan?.entries.map(\.exerciseId) == [first])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_plan_changed" }.map(\.properties) } ==
            [["action": "remove_movement", "outcome": "ok", "door": "workout"]])
  }

  // A routine that names a movement twice gives the workout both entries; Remove from workout takes both, so the walk
  // cannot bring the movement back with the second entry's targets.
  @Test func aMovementTheRoutineNamesTwiceLeavesTheWorkoutWhole() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder)
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Twice", entries: [
      RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 5, weightKg: 40)]), RoutineEntry(exerciseId: second),
      RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 10, weightKg: 30)]),
    ]))
    #expect(saved(gym.save(&draft)))
    let stored: Routine = try #require(gym.routines.first { $0.id == draft.current.id })
    let workout = try begin(gym, routine: stored)
    #expect(workout.walk.order == [first, second] && workout.selected == first)
    workout.remove(first)
    workout.reconcile()
    #expect(workout.session?.plan?.entries == [RoutineEntry(exerciseId: second)])
    #expect(workout.walk.order == [second] && workout.selected == second && workout.message == nil)
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: [])), reopened = reopenedGym.workout
    #expect(reopened.walk.order == [second] && reopened.session?.plan?.entries == [RoutineEntry(exerciseId: second)])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_plan_changed" }.map(\.properties) } ==
            [["action": "remove_movement", "outcome": "ok", "door": "workout"]])
  }

  // Removing another movement leaves the rack as the lifter set it; removing the one it stands at moves it to the next
  // movement, with that movement's draft.
  @Test func aRemovalMovesTheRackOnlyWhenItsMovementLeaves() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.add(third))
    workout.weightKg = 30; workout.reps = 12
    workout.select(first)
    workout.weightKg = 55; workout.reps = 7
    #expect(workout.flushRack())
    workout.remove(second)
    #expect(workout.session?.plan?.entries.map(\.exerciseId) == [first, third] && workout.walk.order == [first, third])
    #expect(workout.selected == first && workout.weightKg == 55 && workout.reps == 7)
    workout.remove(first)
    #expect(workout.session?.plan?.entries.map(\.exerciseId) == [third] && workout.walk.order == [third])
    #expect(workout.selected == third && workout.weightKg == 30 && workout.reps == 12)
  }

  @Test func addedMovementJoinsThePlanWithTheWalkInOneGestureOrNotAtAll() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    let before = try #require(workout.session?.plan)
    harness.failNextCommit()
    #expect(!workout.add(second))
    #expect(workout.session?.plan == before && workout.walk.order == [first])
    #expect(workout.add(second))
    #expect(workout.session?.plan == SessionPlan(routine: before.routine, entries: before.entries + [RoutineEntry(exerciseId: second)]))
    #expect(workout.walk.order == [first, second] && workout.selected == second)
    #expect(workout.ledger(second).rows.map(\.place) == [.current] && workout.ledger(second).tally == "0 sets")
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: [])), reopened = reopenedGym.workout
    #expect(reopened.walk == workout.walk && reopened.session?.plan == workout.session?.plan)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_plan_changed" }.map(\.properties) } ==
            [["action": "add_movement", "outcome": "failed", "door": "workout"], ["action": "add_movement", "outcome": "ok", "door": "workout"]])
  }

  // The ledger, its tally, the Live Activity's set count and the receipt's movements not started all read the plan as edited.
  @Test func everyReaderOfThePlanReadsItAsEdited() async throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40), SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.revise([.retarget(index: 0, set: 1, target: SetTarget(reps: 3, weightKg: 50)), .addSet(index: 0)], against: workout.session?.plan))
    #expect(workout.ledger(first).rows.map(\.reading) == ["40 × 5", "50 × 3", "50 × 3"] && workout.ledger(first).tally == "0 of 3 sets")
    #expect(try WorkoutActivityController(gym: gym, board: nil).content(session: try #require(workout.session), offer: nil).state.plannedWorkingSetCount == 3)
    #expect(workout.add(third))
    workout.select(first)
    #expect(workout.logSet())
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.lines.map(\.exerciseId) == [first, second, third] && receipt.lines.map { $0.readings.map(\.text) } == [["1 × 5 · 40"], ["Not started"], ["Not started"]])
    // Signed out, no log stamps the edit: the receipt reads it against the plan the workout started with.
    #expect(receipt.lines.map { $0.changes.map(\.text) } == [["2 × 5 · 40 → 3 × 3–5 · 40–50"], [], ["Added"]] && !receipt.offersSave)
  }

  // The changes outlive the routine, the rack's own saves and a relaunch: the phone keeps the plan the workout started with.
  @Test func aRoutineDeletedMidWorkoutLeavesItsChangesOnTheReceipt() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.revise([.addSet(index: 0)], against: workout.session?.plan))
    #expect(workout.logSet())
    workout.remove(second)
    #expect(gym.run(DeleteRoutine(plan.id))?.refusal == nil)
    workout.accountChanged()
    workout.finish()

    let receipt = try #require(workout.receipt)
    #expect(gym.routines.isEmpty && !receipt.offersSave)
    #expect(receipt.lines.map(\.exerciseId) == [first, second] && receipt.lines.map { $0.changes.map(\.text) } == [["1 × 5 · 40 → 2 × 5 · 40"], ["Removed"]])
  }

  @Test func aLoggedMovementRefusesEveryPlanEditAndSaysWhy() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder)
    let plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)]), workout = try begin(gym, routine: plan)
    #expect(workout.logSet())
    let held = try #require(workout.session?.plan)
    #expect(!workout.canEditPlan(first) && workout.canEditPlan(second))
    for operation in [WorkoutPlan.Operation.retarget(index: 0, set: 0, target: SetTarget(reps: 3)), .addSet(index: 0), .setRest(index: 0, restSeconds: 60)] {
      #expect(!workout.revise([operation], against: workout.session?.plan))
      #expect(workout.message == "That movement already has a logged set.")
    }
    #expect(!workout.swap(first, to: third, against: workout.session?.plan))
    #expect(workout.session?.plan == held && workout.walk.order == [first, second])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_plan_changed" }.map(\.properties) } ==
            ["retarget", "add_set", "rest", "swap"].map { ["action": $0, "outcome": "refused", "door": "workout"] })
  }

  // A plan edit moves the rack only when it changes the current slot of a rack the lifter has not touched since its
  // prefill; either way the durable offer is minted again against the plan as edited.
  @Test func aPlanEditMovesAnUntouchedRackOnlyForItsCurrentSlotAndMintsTheOfferAgain() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40), SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    let offered = try #require(workout.activityOffer())
    #expect(workout.revise([.retarget(index: 0, set: 1, target: SetTarget(reps: 8, weightKg: 60))], against: workout.session?.plan))
    #expect(workout.weightKg == 40 && workout.reps == 5)
    let kept = try #require(workout.activityOffer())
    #expect(kept.setID != offered.setID && kept.weightKg == 40 && kept.reps == 5)
    #expect(try workout.activityRecord()?.baseline == workout.activityBaseline)
    #expect(workout.revise([.retarget(index: 0, set: 0, target: SetTarget(reps: 3, weightKg: 50))], against: workout.session?.plan))
    #expect(workout.weightKg == 50 && workout.reps == 3)
    workout.weightKg = 52.5
    #expect(workout.flushRack())
    #expect(workout.revise([.retarget(index: 0, set: 0, target: SetTarget(reps: 2, weightKg: 70))], against: workout.session?.plan))
    #expect(workout.weightKg == 52.5 && workout.reps == 3)
    let adjusted = try #require(workout.activityOffer())
    #expect(adjusted.weightKg == 52.5 && adjusted.reps == 3 && workout.logActivityOffer(adjusted))
    #expect(workout.sets.map(\.weightKg) == [52.5])
  }

  // Numbers the lifter left on a movement come back as theirs, so an edit of its current slot leaves them; a movement left
  // untouched still follows the edit.
  @Test func aDraftBroughtBackIsTheLiftersAndAPlanEditLeavesIt() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40), SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    workout.select(second); workout.select(first)
    #expect(workout.revise([.retarget(index: 0, set: 0, target: SetTarget(reps: 4, weightKg: 45))], against: workout.session?.plan))
    #expect(workout.weightKg == 45 && workout.reps == 4)
    workout.weightKg = 55
    #expect(workout.flushRack())
    workout.select(second); workout.select(first)
    #expect(workout.weightKg == 55 && workout.reps == 4)
    #expect(workout.revise([.retarget(index: 0, set: 0, target: SetTarget(reps: 3, weightKg: 70))], against: workout.session?.plan))
    #expect(workout.weightKg == 55 && workout.reps == 4)
    let retargeted = workout.ledger(first)
    #expect(retargeted.rows[retargeted.performed].target == SetTarget(reps: 3, weightKg: 70))
  }

  // The log confirming the start, or a plan edit of another movement, stamps revisions the rack does not read: the rack the
  // lifter adjusted and the durable offer minted over it both stand, and the offer logs.
  @Test(arguments: [true, false]) func theLogsConfirmationKeepsTheAdjustedRackAndItsOffer(edits: Bool) throws {
    let (harness, gym) = try fixture(anonymous: false)
    let press = Exercise(id: ID("confirmed-press"), name: "Confirmed press", pattern: "squat", equipment: "barbell", stepKg: 2.5)
    #expect(try harness.runner.run(CreateExercise(press)).receipt != nil)
    harness.sync(); gym.refresh()
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "R", entries: [
      RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 5, weightKg: 40)]), RoutineEntry(exerciseId: press.id, sets: [SetTarget(reps: 8, weightKg: 20)]),
    ]))
    #expect(saved(gym.save(&draft)))
    harness.sync(); gym.refresh()
    let stored: Routine = try #require(gym.routines.first { $0.id == draft.current.id })
    let workout = try begin(gym, routine: stored)
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.session?.planRevision == nil && workout.selected == first && workout.weightKg == 40 && workout.reps == 5)
    if edits { #expect(workout.revise([.retarget(index: 1, set: 0, target: SetTarget(reps: 6, weightKg: 25))], against: workout.session?.plan)) }
    workout.weightKg = 85
    #expect(workout.flushRack())
    let offer = try #require(workout.activityOffer())
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.notices(GymRefusal.self).isEmpty)
    #expect(workout.session?.planRevision == (edits ? 2 : nil))
    #expect(workout.weightKg == 85 && workout.reps == 5)
    #expect(workout.activityOffer() == offer)
    #expect(workout.logActivityOffer(offer))
    #expect(workout.sets.map(\.weightKg) == [85])
  }

  // The log confirms the start while the room still shows it as the phone wrote it. The revision it stamps is no change of the
  // workout, so a set logged from the rack in that moment lands.
  @Test func aSetLoggedAsTheLogConfirmsTheStartLands() throws {
    let (harness, gym) = try fixture(anonymous: false)
    let workout = try begin(gym, routine: try routine(gym, planning: [2, 1, 0]))
    let started = try #require(workout.session)

    harness.sync()
    let confirmed = try #require(try harness.drawn(Session.self).first)
    #expect(started.routineRevision == nil && confirmed.routineRevision == 1 && confirmed.fields == started.fields)
    #expect(workout.session == started)

    #expect(workout.logSet())
    #expect(workout.message == nil && workout.sets.map(\.weightKg) == [60])
    #expect(try harness.notices(GymRefusal.self).isEmpty)
  }

  // The same of the revision the log stamps as it confirms a plan edit.
  @Test func aSetLoggedAsTheLogConfirmsAPlanEditLands() throws {
    let (harness, gym) = try fixture(anonymous: false)
    let workout = try begin(gym, routine: try routine(gym, planning: [2, 1, 0]))
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.revise([.retarget(index: 1, set: 0, target: SetTarget(reps: 6, weightKg: 25))], against: workout.session?.plan))
    let edited = try #require(workout.session)

    harness.sync()
    let confirmed = try #require(try harness.drawn(Session.self).first)
    #expect(edited.planRevision == nil && confirmed.planRevision == 2 && confirmed.fields == edited.fields)
    #expect(workout.session == edited)

    #expect(workout.logSet())
    #expect(workout.message == nil && workout.sets.map(\.weightKg) == [60])
    #expect(try harness.notices(GymRefusal.self).isEmpty)
  }

  @Test func swapTakesThePlacePlannedSetsAndSelectionOfTheMovement() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.swap(first, to: third, against: workout.session?.plan))
    #expect(workout.session?.plan?.entries.map(\.exerciseId) == [third, second] && workout.walk.order == [third, second])
    #expect(workout.selected == third && workout.ledger(third).rows.map(\.place) == [.current])
  }

  @Test func failedWalkCommitRetainsOrderAndSelection() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    workout.add(second)
    let held = workout.walk
    harness.failNextCommit(); workout.select(first)
    #expect(workout.walk == held && workout.message == "Gym could not save this change. Try again.")
    harness.failNextCommit(); workout.move(from: IndexSet(integer: 1), to: 0)
    #expect(workout.walk == held)
    let reopenedGym = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopenedGym.workout.walk == held)
  }

  @Test func variedPrefillFollowsTheNextSlotAndKeepsMovementUntilExplicitSwitch() throws {
    let (harness, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 8, weightKg: 40), SetTarget(reps: 5, weightKg: 60)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.weightKg == 40 && workout.reps == 8)
    workout.weightKg = 20; workout.reps = 10; workout.logSet()
    #expect(workout.weightKg == 60 && workout.reps == 5 && workout.selected == first)
    harness.advance(ms: 1_000); workout.logSet()
    #expect(workout.weightKg == 60 && workout.reps == 5 && workout.selected == first && workout.sets.count == 2)
  }

  @Test func onlyTheLiftersOwnRackChangesCountTowardTheTick() throws {
    let (harness, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 8, weightKg: 40), SetTarget(reps: 5, weightKg: 60)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.adjustments == 0)
    workout.weightKg = 20; workout.reps = 10; workout.reps = 10
    #expect(workout.adjustments == 2)
    workout.logSet()
    #expect(workout.weightKg == 60 && workout.reps == 5 && workout.adjustments == 2)
    _ = workout.activityOffer()
    workout.weightKg = 65
    harness.failNextCommit()
    #expect(!workout.flushRack())
    #expect(workout.weightKg == 60 && workout.adjustments == 3)
    workout.select(second)
    #expect(workout.adjustments == 3)
  }

  @Test func straightPrefillKeepsLastWorkingLoadAndPerMovementDraft() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: Array(repeating: SetTarget(reps: 5, weightKg: 40), count: 3))
    let workout = try begin(gym, routine: plan)
    workout.weightKg = 35; workout.reps = 7; workout.logSet()
    #expect(workout.weightKg == 35 && workout.reps == 7)
    workout.weightKg = 37.5; workout.reps = 6; workout.select(second)
    workout.weightKg = 70; workout.reps = 3; workout.select(first)
    #expect(workout.weightKg == 37.5 && workout.reps == 6)
    workout.select(second)
    #expect(workout.weightKg == 70 && workout.reps == 3)
  }

  // A load typed on the rack edits it key by key, so Log set logs what the field shows, with no tick or save of its own;
  // a load the keys changed ticks once as the field lets go, when the rack is saved at once, and a change of movement lands
  // it on its movement first. The pad's rise and a landed load are the typing events; the saves report as every rack save does.
  @Test func aTypedLoadEditsTheRackKeyByKeyAndCountsOnceAsTheFieldLetsGo() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    let saves = { recorder.entries.withLock { $0.filter { $0.name == "gym_workout_adjusted" }.count } }
    let typing = { recorder.entries.withLock { $0.filter { $0.name == "gym_workout_load_typed" }.map { $0.properties["action"] ?? "" } } }
    workout.weightKg = 40; workout.add(second); workout.weightKg = 60; workout.select(first)
    #expect(workout.activityOffer()?.weightKg == 40)
    let (ticks, saved) = (workout.adjustments, saves())
    workout.typingLoad = true
    workout.typeLoad(1); workout.typeLoad(12); workout.typeLoad(123)
    #expect(workout.weightKg == 123 && workout.adjustments == ticks && saves() == saved && workout.rackSave == nil, "No save waits while the load is typed")
    #expect(try workout.activityRecord()?.offer == nil, "The pad up revokes the offer until the load lands")
    workout.typingLoad = false
    #expect(workout.adjustments == ticks + 1 && saves() == saved + 1)
    #expect(try workout.activityRecord()?.offer?.weightKg == 123)
    #expect(typing() == ["open", "land"])
    workout.typingLoad = true; workout.typingLoad = false
    #expect(workout.adjustments == ticks + 1 && saves() == saved + 1, "A pad raised and let go unchanged ticks and saves nothing")
    #expect(typing() == ["open", "land", "open"])
    workout.typingLoad = true; workout.typeLoad(125); workout.select(second)
    #expect(workout.selected == second && workout.weightKg == 60 && saves() == saved + 2)
    workout.typingLoad = false
    #expect(workout.adjustments == ticks + 2 && saves() == saved + 2)
    workout.select(first)
    #expect(workout.weightKg == 125)
    workout.typingLoad = true; workout.typeLoad(77); workout.logSet()
    #expect(workout.sets.last?.weightKg == 77 && saves() == saved + 3)
    workout.typingLoad = false
    #expect(workout.adjustments == ticks + 3 && saves() == saved + 3)
    #expect(typing() == ["open", "land", "open", "open", "land", "open", "land"])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_workout_load_typed" }.allSatisfy { $0.properties == ["screen": "workout", "action": $0.properties["action"]!] } })
  }

  // The account changing takes the field's focus: what it typed is dropped, the rack back where it was, no refusal and no
  // save or tick.
  @Test func aLoadTypedWhenTheAccountChangesIsDroppedWithoutAWord() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixture(telemetry: recorder), workout = try begin(gym)
    workout.weightKg = 40
    let saves = { recorder.entries.withLock { $0.filter { $0.name == "gym_workout_adjusted" }.count } }
    // The pad rising flushes the rack first; what is counted is the typing after it.
    workout.typingLoad = true
    let saved = saves(), ticks = workout.adjustments
    workout.typeLoad(70)
    gym.accountChanging = true
    workout.typingLoad = false
    #expect(workout.weightKg == 40 && gym.error == nil && workout.message == nil)
    #expect(saves() == saved && workout.adjustments == ticks && workout.rackSave == nil)
    gym.accountChanging = false
    #expect(workout.flushRack())
  }

  // Log set while the load is typed logs what the field shows and prefills a varied plan's next set; the field letting go
  // afterwards lands nothing over it, on the rack or in the Live Activity's offer.
  @Test func logSetWhileTypingLogsTheTypedLoadAndThePlansNextSetTakesTheRack() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 8, weightKg: 60), SetTarget(reps: 5, weightKg: 90)])
    let workout = try begin(gym, routine: plan)
    #expect(workout.weightKg == 60 && workout.reps == 8)
    workout.typingLoad = true; workout.typeLoad(65)
    #expect(workout.logSet())
    #expect(workout.sets.last?.weightKg == 65 && workout.sets.last?.reps == 8)
    #expect(workout.weightKg == 90 && workout.reps == 5)
    workout.typingLoad = false
    #expect(workout.weightKg == 90 && workout.reps == 5)
    #expect(workout.activityOffer()?.weightKg == 90 && workout.activityOffer()?.reps == 5)
  }

  @Test func lastTimePrefillsFreeWorkoutAndPlanOverridesIt() throws {
    let (_, gym) = try fixture(), workout = try begin(gym)
    workout.weightKg = 65; workout.reps = 7; workout.logSet()
    #expect(gym.run(FinishSession(id: try #require(workout.sessionId)))?.receipt != nil)
    let free = try begin(gym)
    #expect(free.weightKg == 65 && free.reps == 7)
    #expect(gym.run(FinishSession(id: try #require(free.sessionId)))?.receipt != nil)
    let plan = try routine(gym, scheme: [SetTarget(reps: 4, weightKg: 50)])
    let planned = try begin(gym, routine: plan)
    #expect(planned.weightKg == 50 && planned.reps == 4)
  }

  @Test(arguments: [false, true])
  func admittedSetNumberDoesNotInvalidateTheOfferedRack(refreshProjection: Bool) throws {
    let (harness, gym) = try fixture(anonymous: false), workout = try begin(gym)
    harness.sync(); gym.refresh(); workout.reconcile()
    workout.weightKg = 60; workout.reps = 8
    #expect(workout.logSet())
    let offered = try #require(workout.sets.first)
    #expect(offered.setNumber == nil)
    harness.sync()
    let admitted = try #require(try harness.drawn(TrainingSet.self).first { $0.id == offered.id })
    #expect(admitted.setNumber == 1 && admitted.fields == offered.fields)
    if refreshProjection { gym.refresh() }
    #expect(workout.offerSets == [offered])
    harness.advance(ms: 1_000)
    #expect(workout.logSet())
    #expect(workout.sets.count == 2 && workout.sets.contains(admitted))
    #expect(workout.weightKg == 60 && workout.reps == 8 && workout.message == nil)
    #expect(try harness.drawn(TrainingSet.self).count == 2)
  }

  @Test(arguments: ["added", "corrected"])
  func staleRackAndActionRefuseWithoutAppending(change: String) throws {
    let (_, gym) = try fixture(), workout = try begin(gym), session = try #require(workout.session)
    if change == "corrected" { #expect(workout.logSet()) }
    let observed = workout.sets
    var concurrent = change == "corrected" ? try #require(observed.first) : value(gym, session: session, weight: 90)
    if change == "corrected" {
      concurrent.weightKg = 90
      #expect(gym.run(CorrectSet(concurrent))?.receipt != nil)
    } else { #expect(gym.run(AppendSet(concurrent))?.receipt != nil) }
    workout.weightKg = 100; #expect(!workout.logSet())
    #expect(workout.message == "The workout changed. Check the current set." && workout.sets == [concurrent])
    let attempt = value(gym, session: session, weight: 100)
    #expect(gym.run(LogWorkoutSet(value: attempt, session: session, previousSets: observed))?.refusal == .stale(session.id.ref, .predicted))
    #expect(workout.sets == [concurrent])
  }

  // Another phone's change is in the store and the room has not read it yet: the rack still offers its set, and the log takes
  // none over a workout that moved.
  @Test(arguments: ["planned", "finished", "discarded"])
  func aSetOfferedOverAWorkoutChangedElsewhereIsRefused(change: String) throws {
    let (harness, gym) = try fixture(anonymous: false)
    let workout = try begin(gym, routine: try routine(gym, planning: [2, 1, 0]))
    let elsewhere = harness.device()
    harness.sync(); gym.refresh(); workout.reconcile()
    let session = try #require(workout.session)

    switch change {
    case "planned":
      let heavier = WorkoutPlan.Operation.retarget(index: 0, set: 0, target: SetTarget(reps: 3, weightKg: 70))
      #expect(try elsewhere.runner.run(ReviseWorkoutPlan(sessionId: session.id, base: session.plan, operations: [heavier])).receipt != nil)
    case "finished": #expect(try elsewhere.runner.run(FinishSession(id: session.id)).receipt != nil)
    default: #expect(try elsewhere.runner.runAct(DiscardWorkout(id: session.id)).refusal == nil)
    }
    harness.sync()
    #expect(workout.session == session)

    #expect(!workout.logSet())
    #expect(workout.message == "The workout changed. Check the current set.")
    #expect(try harness.stored(TrainingSet.self).isEmpty)
  }

  @Test func failedSetCommitRetainsRackOfferAndClocksUntilRetry() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym), session = try #require(workout.session)
    harness.advance(ms: 20_000)
    workout.weightKg = 25.5; workout.reps = 8
    #expect(workout.flushRack())
    let before = WorkoutClocks(session: session, sets: workout.sets, now: Instant(ms: harness.clock.nowMs()))
    harness.failNextCommit(); workout.logSet()
    #expect(workout.sets.isEmpty && workout.weightKg == 25.5 && workout.reps == 8)
    #expect(workout.offerSession == session && workout.offerSets.isEmpty)
    #expect(WorkoutClocks(session: session, sets: workout.sets, now: Instant(ms: harness.clock.nowMs())) == before)
    #expect(workout.message == "Gym could not save this change. Try again.")
    workout.logSet()
    #expect(workout.sets.count == 1 && workout.sets[0].weightKg == 25.5 && workout.message == nil)
    #expect(WorkoutClocks(session: session, sets: workout.sets, now: Instant(ms: harness.clock.nowMs())).sinceSetMs == 0)
  }

  @Test func pagingInvalidRackAndAccountTransitionBlockLogging() throws {
    let (_, gym) = try fixture(), workout = try begin(gym)
    workout.paging = true; workout.logSet(); #expect(workout.sets.isEmpty && !workout.canLog)
    workout.paging = false; gym.accountChanging = true; workout.logSet(); #expect(workout.sets.isEmpty && !workout.canLog)
    gym.accountChanging = false; gym.readFailed = true; workout.logSet(); #expect(workout.sets.isEmpty && !workout.canLog)
    gym.readFailed = false
    for weight in [Double.nan, .infinity, -.infinity] { workout.weightKg = weight; workout.logSet(); #expect(workout.sets.isEmpty) }
    workout.weightKg = 20
    for reps in [0, 100] { workout.reps = reps; workout.logSet(); #expect(workout.sets.isEmpty) }
    #expect(workout.message == "Check the weight and reps before logging.")
  }

  @Test func retryReadRecoversLoggingWithUnchangedSessionAndSets() async throws {
    let fault = GymStoreFault(), transport = ModelBackend()
    let runtime = try GymModelTests().runtime(failing: fault, transport: transport)
    let owner = transport.identity(email: "read-failure-workout@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try begin(gym)
    workout.logSet()
    let session = try #require(workout.session), retained = workout.sets, walk = workout.walk
    fault.point.withLock { $0 = .read }; workout.reconcile()
    #expect(gym.readFailed && workout.finishQueued && !workout.canLog)
    #expect(gym.error == "Gym could not be read from this phone. Try again.")
    #expect(workout.session == session && workout.sets == retained && workout.walk == walk)
    #expect(gym.unconfirmedSets(retained) == Set(retained.map(\.id)))
    fault.point.withLock { $0 = nil }; workout.retryRead()
    #expect(!gym.readFailed && gym.error == nil && !workout.finishQueued && workout.canLog)
    #expect(workout.session == session && workout.sets == retained && workout.walk == walk)
    workout.logSet()
    #expect(workout.sets.count == retained.count + 1)
  }

  @Test func nothingIsUnsentSignedOutAndEveryUnconfirmedSetIsWhilePaused() async throws {
    let (_, anonymous) = try fixture(), local = try begin(anonymous)
    #expect(local.logSet() && local.sets.count == 1 && anonymous.unconfirmedSets(local.sets) == Set(local.sets.map(\.id)))
    #expect(anonymous.unsentSets(local.sets).isEmpty)
    let transport = ModelBackend(), runtime = try GymModelTests().runtime(transport: transport)
    let owner = transport.identity(email: "unsent-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); gym.refresh()
    #expect(!gym.isAnonymous && !gym.authPaused && runtime.gymEngine.status.online && gym.unsentSets(gym.workout.sets).isEmpty)
    transport.state.withLock { $0.sessions[owner.token.value] = nil }
    let workout = try begin(gym)
    #expect(workout.logSet())
    await runtime.gymEngine.flushOnLeave()
    for _ in 0..<100 where !runtime.gymEngine.status.authPaused { try await Task.sleep(for: .milliseconds(2)) }
    gym.refresh(); workout.reconcile()
    #expect(gym.authPaused && workout.sets.count == 1 && gym.unsentSets(gym.workout.sets) == Set(workout.sets.map(\.id)))
  }

  @Test func offlineWorkoutAndSetsSurviveReopeningAndAdmitAfterReconnect() async throws {
    let connectivity = SwitchedConnectivity(), transport = ModelBackend()
    let telemetry = TelemetryRecorder(), tokens = InMemoryTokenStore()
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    var seed: UInt64 = 17
    weak var openedStore: Store?
    func reopen() throws -> AppRuntime {
      seed += 1
      let stores = try [Roadmap.registry, Gym.registry, Journal.registry].map { registry in
        try Store(path: directory.appending(path: registry.name + ".sqlite").path, registry: registry, deviceHooks: AppRuntime.deviceHooks)
      }
      openedStore = stores[1]
      return try AppRuntime.inMemory(transport, over: stores, tokens: tokens, seed: seed, drivesLoops: true, connectivity: connectivity,
                                     telemetry: telemetry)
    }
    func keepOffline() async throws -> (Session, [TrainingSet], WorkoutWalk) {
      let runtime = try reopen(), engine = runtime.gymEngine
      let owner = transport.identity(email: "offline-workout@example.com")
      #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
      let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
      #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
      await engine.flushOnLeave(); gym.refresh()
      #expect(gym.notices.isEmpty)
      connectivity.set(online: false)
      for _ in 0..<100 where engine.status.online { try await Task.sleep(for: .milliseconds(2)) }
      #expect(!engine.status.online)
      let workout = try begin(gym)
      workout.weightKg = 20; workout.reps = 8; workout.logSet()
      try await Task.sleep(for: .milliseconds(2))
      workout.weightKg = 35; workout.reps = 6; workout.logSet()
      let session = try #require(workout.session), retained = workout.sets
      #expect(retained.count == 2 && gym.unconfirmedSets(retained) == Set(retained.map(\.id)))
      #expect(gym.unsentSets(gym.workout.sets) == Set(retained.map(\.id)))
      await engine.flushOnLeave(); gym.refresh()
      #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(Session.self, session.id) } == nil)
      return (session, retained, workout.walk)
    }
    let (session, retained, walk) = try await keepOffline()
    for _ in 0..<200 where openedStore != nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(openedStore == nil)
    func admitRestored() async throws {
      let runtime = try reopen(), engine = runtime.gymEngine, runner = runtime.gymRunner
      let reopened = GymModel(runner: runner, aiServices: .answered(on: []), runtime: runtime), restored = reopened.workout
      #expect(restored.session == session && restored.sets == retained && restored.walk == walk && restored.canLog)
      #expect(restored.weightKg == 35 && restored.reps == 6 && reopened.unconfirmedSets(retained) == Set(retained.map(\.id)))
      connectivity.set(online: true)
      for _ in 0..<100 where !engine.status.online { try await Task.sleep(for: .milliseconds(2)) }
      await engine.start()
      await engine.flushOnLeave()
      for _ in 0..<200 {
        reopened.refresh(); restored.reconcile()
        if try runner.read(Gym.scope, { try $0.commands().isEmpty }), reopened.unconfirmedSets(restored.sets).isEmpty { break }
        try await Task.sleep(for: .milliseconds(10))
      }
      #expect(reopened.notices.isEmpty && reopened.unconfirmedSets(restored.sets).isEmpty,
              "Replay diagnostics: \(telemetry.entries.withLock { $0.map { ($0.name, $0.properties) } })")
      #expect(restored.session?.id == session.id && restored.session?.isOpen == true && restored.walk == walk)
      #expect(restored.sets.map(\.id) == retained.map(\.id))
      #expect(restored.sets.map(\.weightKg) == [20, 35] && restored.sets.map(\.reps) == [8, 6])
      #expect(restored.sets.map(\.completedAt) == retained.map(\.completedAt))
      #expect(reopened.unsentSets(reopened.workout.sets).isEmpty && restored.canLog)
      #expect(try runner.read(Gym.scope) { try $0.commands().isEmpty })
    }
    try await admitRestored()
    for _ in 0..<200 where openedStore != nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(openedStore == nil)
  }

  @Test func terminalSetRefusalShowsRetainedContentAndDismissesDurably() async throws {
    let transport = ModelBackend(), runtime = try GymModelTests().runtime(transport: transport)
    let owner = transport.identity(email: "set-refusal-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); gym.refresh()
    let workout = try begin(gym)
    await runtime.gymEngine.flushOnLeave(); gym.refresh(); workout.reconcile()
    #expect(gym.notices.isEmpty && gym.workoutNotice == nil)
    workout.weightKg = 82.5; workout.reps = 7; workout.logSet()
    let refused = try #require(workout.sets.first)
    transport.state.withLock { $0.gym.refuse(code: .cap, detail: ["type": .string(TrainingSet.type), "cap": 10]) }
    await runtime.gymEngine.flushOnLeave(); gym.refresh(); workout.reconcile()
    let notice = try #require(gym.notices.last)
    #expect(notice.subject == refused.id.ref && notice.refusal == .full(type: TrainingSet.type, cap: 10, .notice))
    #expect(workout.sets.isEmpty && workout.session?.isOpen == true)
    #expect(gym.workoutNotice == "Workout squat 82.5 × 7 not sent. Room for 10 sets — remove one.")
    gym.dismissNotice(notice.id)
    #expect(gym.notices.isEmpty && gym.workoutNotice == nil && gym.refusal == nil && gym.error == nil)
    let reopened = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(reopened.notices.isEmpty && reopened.workoutNotice == nil && reopened.sets.isEmpty)
  }

  @Test func dismissingLocalWorkoutFailurePreservesTheHiddenDurableRefusal() async throws {
    let transport = ModelBackend(), runtime = try GymModelTests().runtime(transport: transport)
    let owner = transport.identity(email: "notice-source-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave()
    let workout = try begin(gym)
    await runtime.gymEngine.flushOnLeave(); gym.refresh(); workout.reconcile()
    transport.state.withLock { $0.gym.refuse(code: .cap, detail: ["type": .string(TrainingSet.type), "cap": 10]) }
    workout.logSet(); await runtime.gymEngine.flushOnLeave(); gym.refresh(); workout.reconcile()
    let durable = try #require(gym.notices.last), explanation = try #require(gym.workoutNotice)
    workout.message = "Check the weight and reps before logging."
    let local = GymTransient(gym: gym, message: workout.message, dismiss: { workout.message = nil })
    local.dismissal(try #require(local.shown))?()
    #expect(workout.message == nil && gym.notices.map(\.id) == [durable.id] && gym.workoutNotice == explanation)
    let reopened = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(reopened.notices.map(\.id) == [durable.id] && reopened.workoutNotice == explanation)
    let notice = GymTransient(gym: reopened, message: nil, dismiss: { Issue.record("A durable refusal must not clear unrelated local input") })
    notice.dismissal(try #require(notice.shown))?()
    #expect(reopened.notices.isEmpty && reopened.workoutNotice == nil)
    #expect(GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime).notices.isEmpty)
  }

  @Test(arguments: [true, false])
  func dismissingLocalWorkoutFailureClearsOnlyItsMirroredError(matching: Bool) throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    let offer = try #require(workout.activityOffer())
    harness.failNextCommit(); #expect(!workout.logSet())
    let failure = try #require(workout.message)
    #expect(gym.error == failure)
    #expect(workout.sets.isEmpty)
    #expect(try workout.activityRecord()?.offer == offer)
    if !matching { gym.error = "A newer unrelated failure." }
    let notice = GymTransient(gym: gym, message: workout.message, dismiss: { workout.message = nil })
    notice.dismissal(try #require(notice.shown))?()
    #expect(workout.message == nil)
    #expect(gym.error == (matching ? nil : "A newer unrelated failure."))
    #expect(gym.notices.isEmpty && workout.sets.isEmpty)
    #expect(try workout.activityRecord()?.offer == offer)
  }

  @Test func aWorkoutAboveThePlanPagesAndFinishesWithoutTouchingTheRoutine() async throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(anonymous: false, telemetry: recorder)
    #expect(gym.run(CreateExercise(Exercise(id: second, name: "Workout second", pattern: "hinge", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let created = try routine(gym, scheme: Array(repeating: SetTarget(reps: 5, weightKg: 40), count: 2))
    harness.sync(); gym.refresh()
    let plan = try #require(gym.routines.first { $0.id == created.id })
    #expect(plan.revision == 1)
    let workout = try begin(gym, routine: plan)
    workout.weightKg = 50; workout.reps = 6
    #expect(workout.logSet() && workout.logSet())
    workout.select(second)
    #expect(workout.selected == second && workout.message == nil)
    workout.weightKg = 70
    #expect(workout.logSet())
    workout.select(first)
    #expect(workout.selected == first && workout.message == nil)
    harness.advance(ms: 1_000); workout.finish()
    #expect(workout.receipt != nil && workout.message == nil)
    harness.sync(); gym.refresh()
    #expect(gym.routines.first { $0.id == plan.id } == plan)
    #expect(try harness.notices(GymRefusal.self).isEmpty)
    let entries = recorder.entries.withLock { $0 }
    #expect(entries.filter { $0.name == "gym_set_logged" }.count == 3)
    #expect(entries.filter { $0.name == "gym_routine_saved" }.isEmpty)
  }

  @Test func aWalkStoredWithTheRetiredOfferReadsAndDropsItOnItsNextSave() throws {
    let (harness, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let workout = try begin(gym, routine: plan), sessionID = try #require(workout.sessionId)
    let stored = try JSON(parsing: """
      {"order":["\(first.description)","\(second.description)"],"selected":"\(second.description)","asked":["\(first.description)"],
       "pending":"\(first.description)","offerNotices":["notice-1"],"hidden":false,
       "offer":{"exerciseId":"\(first.description)","routineId":"\(plan.id.description)","routine":"Private training name","position":0,
                "plannedKg":40,"liftedKg":50,"scheme":[{"reps":5,"weightKg":40}],"lifted":[{"reps":5,"weightKg":50}],"revision":null,
                "offeredEntry":{"exerciseId":"\(first.description)","sets":[{"reps":5,"weightKg":40}]}}}
      """)
    var row = Plan(); row.device(WorkoutWalk.key(sessionID), stored)
    #expect(try harness.runner.run(StoredWalk(plan: row)).refusal == nil)
    workout.restore()
    #expect(workout.walk.order == [first, second] && workout.walk.selected == second && !workout.walk.hidden && workout.message == nil)
    workout.select(first)
    #expect(try harness.runner.read(Gym.scope) { try $0.device(WorkoutWalk.key(sessionID)) }
            == .object(["order": .array([first.json, second.json]), "selected": first.json, "hidden": .bool(false), "startedPlan": .null]))
  }

  // A `gym.finish` queued without its prediction: the workout stays open on this phone until the log answers it.
  struct UnpredictedFinish: Action {
    let id: ID<Session>
    var scope: ScopeRef { Gym.scope }
    func load(_ read: Reader) throws -> FoundWorkout { try FoundWorkout(read, id: id) }
    func decide(_ loaded: FoundWorkout, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
      guard let session = loaded.standing else { return .refuse(.gone(id.ref, .predicted)) }
      return .write(try Plan(running: FinishSessionCommand(id: id, finishedAt: SessionRules.finishAt(session, sets: loaded.sets, now: loaded.moment.now))))
    }
  }

  struct StoredWalk: Action {
    let plan: Plan
    var scope: ScopeRef { Gym.scope }
    func load(_ read: Reader) throws {}
    func decide(_ loaded: Void, ids: IDSource) -> Decision<Void, GymRefusal> { .write(plan) }
  }

  @Test func failedFinishKeepsWorkoutOpenAndRetryCreatesReceipt() async throws {
    let (harness, gym) = try fixture(), workout = try begin(gym)
    workout.logSet(); harness.advance(ms: 5_000); harness.failNextCommit()
    workout.finish()
    #expect(workout.receipt == nil && workout.session?.isOpen == true)
    #expect(workout.message == "Gym could not save this change. Try again.")
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(!receipt.session.isOpen && receipt.session.closedBy == "finish" && receipt.sets == workout.sets)
    #expect(gym.openSession == nil && workout.message == nil && SessionReadout(session: receipt.session, sets: receipt.sets, catalogue: gym.catalogue).durationMs == 5_000)
    workout.closeReceipt()
    #expect(workout.receipt == nil && workout.handoff == .detail(workout.sessionId))
  }

  @Test func onlyThePhonesFirstSignedOutReceiptSuggestsKeep() async throws {
    let suite = "gym-keep-receipt-tests.\(UUID())", phone = try #require(UserDefaults(suiteName: suite))
    defer { phone.removePersistentDomain(forName: suite) }
    let (harness, gym) = try fixture(phone: phone)
    var workout = try begin(gym)
    workout.logSet(); harness.advance(ms: 5_000); workout.finish()
    let first = try #require(workout.receipt)
    #expect(first.suggestsKeep && GymModel(runner: harness.runner, aiServices: .answered(on: []), phone: phone).suggestsKeep(first.session.id))
    workout.closeReceipt()
    workout = try begin(gym)
    workout.logSet(); harness.advance(ms: 5_000); workout.finish()
    #expect(workout.receipt?.suggestsKeep == false)
    let signedInSuite = "gym-keep-receipt-tests.\(UUID())", signedInPhone = try #require(UserDefaults(suiteName: signedInSuite))
    defer { signedInPhone.removePersistentDomain(forName: signedInSuite) }
    let (_, signedIn) = try fixture(anonymous: false, phone: signedInPhone)
    signedIn.workout.completeFinish(finished(signedIn))
    #expect(!signedIn.isAnonymous && signedIn.workout.receipt?.suggestsKeep == false && signedInPhone.string(forKey: GymModel.keepReceipt) == nil)
  }

  @Test func theFinishOfAWorkoutTheServerHoldsIsPredictedAndQueued() throws {
    let (harness, gym) = try fixture(anonymous: false), workout = try begin(gym)
    #expect(workout.canLog)
    workout.logSet()
    let appended = try #require(workout.sets.first, "Logging failed: \(workout.message ?? "no message")")
    harness.sync(); gym.refresh(); workout.reconcile()
    let notices = try harness.notices(GymRefusal.self)
    #expect(notices.isEmpty, "Admission refusals: \(notices.map(\.refusal)); refused fields: \(notices.map { $0.values(of: appended.id.ref) })")
    let session = try #require(workout.session)
    workout.finish()
    let receipt = try #require(workout.receipt), finishedAt = try #require(receipt.session.finishedAt)
    var finished = session; finished.finishedAt = finishedAt; finished.closedBy = "finish"
    #expect(receipt.session == finished && workout.session == finished && gym.openSession == nil)
    let commands = try harness.runner.read(Gym.scope) { try $0.commands() }
    #expect(commands.map(\.command) == [Command(name: Gym.Commands.finish, args: ["sessionId": session.id.json, "finishedAt": .of(finishedAt)])])
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.notices(GymRefusal.self).isEmpty && workout.session?.fields == finished.fields && gym.openSession == nil)
    #expect(try harness.runner.read(Gym.scope) { try $0.commands().isEmpty })
  }

  @Test func aCorrectionAndADeletionMadeJustBeforeFinishLandWithIt() throws {
    let (harness, gym) = try fixture(anonymous: false), workout = try begin(gym)
    #expect(workout.logSet() && workout.logSet())
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.notices(GymRefusal.self).isEmpty)
    let logged = workout.sets
    #expect(Set(try harness.drawn(TrainingSet.self).map(\.id)) == Set(logged.map(\.id)))
    var corrected = logged[0]; corrected.weightKg = 25
    #expect(gym.run(CorrectSet(corrected))?.receipt != nil)
    let deletion = try #require(gym.run(DeleteSet(logged[1].id))?.receipt)
    #expect(workout.sets == [corrected] && deletion.releaseAt == nil)
    workout.finish()
    #expect(workout.receipt?.sets == [corrected] && workout.session?.closedBy == "finish")
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.notices(GymRefusal.self).isEmpty)
    #expect(workout.session?.closedBy == "finish" && workout.sets == [corrected])
    #expect(try harness.runner.read(Gym.scope) { try $0.commands().isEmpty })
  }

  // A `gym.finish` queued without its prediction holds the workout open with its logging locked, and Finish queues no
  // second one, until the log answers it: a confirmed finish brings the receipt, a refused one gives the workout back.
  @Test(arguments: [true, false])
  func aFinishQueuedWithoutItsPredictionLocksLoggingUntilTheLogAnswersIt(confirmed: Bool) throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(anonymous: false, telemetry: recorder), workout = try begin(gym)
    workout.logSet(); harness.sync(); gym.refresh(); workout.reconcile()
    let session = try #require(workout.session), retained = workout.sets
    #expect(gym.run(UnpredictedFinish(id: session.id))?.receipt != nil)
    workout.reconcile()
    #expect(workout.session == session && workout.receipt == nil && workout.finishQueued && !workout.canLog)
    workout.weightKg = 100; workout.logSet()
    #expect(workout.sets == retained)
    workout.finish()
    #expect(workout.session == session && workout.receipt == nil && workout.message == nil)
    let commands = try harness.runner.read(Gym.scope) { try $0.commands() }
    #expect(commands.count == 1 && commands[0].command.name == Gym.Commands.finish && commands[0].command.args["sessionId"] == session.id.json)
    if !confirmed { harness.server.refuse(code: Gym.Codes.sessionOpen) }
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.runner.read(Gym.scope) { try $0.commands().isEmpty } && !workout.finishQueued)
    let finished = recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) }
    if confirmed {
      let receipt = try #require(workout.receipt)
      #expect(receipt.session.id == session.id && receipt.session.closedBy == "finish" && receipt.sets == retained)
      #expect(gym.openSession == nil && workout.message == nil && finished == [["screen": "workout", "outcome": "ok"]])
      return
    }
    #expect(workout.session?.isOpen == true && workout.receipt == nil && workout.canLog && finished.isEmpty)
    workout.logSet()
    #expect(workout.sets.count == retained.count + 1)
  }

  @Test func accountChangeClearsPreviousWorkoutContentAndTransientState() async throws {
    let transport = ModelBackend(), runtime = try GymModelTests().runtime(transport: transport)
    let owner = transport.identity(email: "workout-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try begin(gym)
    workout.logSet()
    let old = try #require(workout.session)
    var closed = old; closed.finishedAt = Instant(ms: old.startedAt.ms + 1_000); closed.closedBy = "finish"
    workout.receipt = WorkoutReceiptData(session: closed, sets: workout.sets)
    workout.handoff = .coach; workout.message = "Private previous account message"
    workout.drafts[first] = Prefill(weightKg: 111, reps: 9)
    workout.weightKg = 111; workout.reps = 9; workout.paging = true
    _ = try await runtime.replicas.signOut().finish(.keep)
    let other = transport.identity(email: "workout-other@example.com")
    #expect(try await runtime.replicas.signIn(account: other.account, token: other.token).isComplete)
    gym.refresh(); workout.accountChanged()
    #expect(gym.account == other.account && gym.sessions.isEmpty && gym.sets.isEmpty)
    #expect(workout.sessionId == nil && workout.session == nil && workout.walk == WorkoutWalk())
    #expect(workout.receipt == nil && workout.handoff == nil && workout.message == nil && workout.drafts.isEmpty)
    #expect(workout.offerSession == nil && workout.offerSets.isEmpty && !workout.paging)
    #expect(workout.weightKg == Prefill.emptyBarKg && workout.reps == Prefill.emptyBarReps)
    #expect(!workout.canLog && !workout.isPresented)
  }

  // A finish the server refuses gives the workout back, its receipt still up or already closed: the receipt and its way
  // out go, the refusal is reported once, and the next Finish shows its own receipt, saying the same changes.
  @Test(arguments: [false, true]) func aFinishTheServerRefusesGivesTheWorkoutBackToFinishAgain(closedFirst: Bool) throws {
    let recorder = TelemetryRecorder()
    let (harness, gym) = try fixture(anonymous: false, telemetry: recorder)
    let plan = try routine(gym, planning: [2, 0, 0]), workout = try begin(gym, routine: plan)
    #expect(workout.revise([.addSet(index: 0)], against: workout.session?.plan) && workout.logSet())
    harness.sync(); gym.refresh(); workout.reconcile()
    let id = try #require(workout.sessionId)
    harness.server.refuse(code: Gym.Codes.badInstant)
    workout.finish()
    let changes = [["2 × 5 · 60 → 3 × 5 · 60"], [], []]
    #expect(workout.receipt?.lines.map { $0.changes.map(\.text) } == changes)
    #expect(workout.receipt?.session.closedBy == "finish" && gym.openSession == nil && gym.queuedFinishes == [id])
    if closedFirst {
      workout.closeReceipt()
      #expect(workout.receipt == nil && workout.handoff == .detail(id) && !workout.isPresented)
    }
    harness.sync(); gym.refresh(); workout.reconcile(); workout.reconcile()
    #expect(workout.session?.isOpen == true && gym.openSession?.id == id && workout.receipt == nil && workout.handoff == nil)
    #expect(workout.isPresented && workout.canLog && !workout.finishQueued && gym.queuedFinishes.isEmpty && workout.message == nil)
    let notices = try harness.notices(GymRefusal.self)
    guard notices.count == 1, case .badInstant = notices[0].refusal else { Issue.record("Refusals: \(notices.map(\.refusal))"); return }
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && gym.openSession == nil && workout.handoff == nil)
    #expect(receipt.lines.map { $0.changes.map(\.text) } == changes)
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.receipt === receipt && workout.session?.closedBy == "finish" && gym.queuedFinishes.isEmpty)
    #expect(try harness.notices(GymRefusal.self).count == 1)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) } == [
      ["screen": "workout", "outcome": "ok"], ["screen": "workout", "outcome": "refused", "trigger": "sync"], ["screen": "workout", "outcome": "ok"],
    ])
  }

  // Canon's heading: fewer than four sets read Ended early., planned or free; the plan does not decide it.
  @Test func receiptSaysEndedEarlyBelowFourWorkingSetsPlannedOrFree() throws {
    let (_, gym) = try fixture()
    let title = { (session: Session, working: Int) in
      WorkoutReceiptData(session: session, sets: (0..<working).map { _ in value(gym, session: session) }).title
    }
    let single = finished(gym, routine: try routine(gym, scheme: [SetTarget(reps: 12)]))
    let three = finished(gym, routine: try routine(gym, scheme: Array(repeating: SetTarget(reps: 5, weightKg: 80), count: 3)))
    let open = finished(gym, routine: Routine(id: gym.runner.mint(Routine.self), name: "Open", entries: [RoutineEntry(exerciseId: first)]))
    #expect([title(single, 1), title(three, 3), title(three, 4), title(finished(gym), 3), title(finished(gym), 4), title(open, 3), title(open, 4)]
            == ["Ended early.", "Ended early.", "Well done.", "Ended early.", "Well done.", "Ended early.", "Well done."])
  }

  // The receipt's list reads each begun movement in the order its first set was logged, then each planned movement never begun.
  @Test func receiptListsMovementsInLoggedOrderAndSaysAPlannedOneNeverStarted() throws {
    let (_, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 80)])
    let session = finished(gym, routine: plan), foreign = finished(gym)
    let a = value(gym, session: session, weight: 40, reps: 5, at: Instant(ms: start.ms + 10))
    let b = value(gym, session: session, weight: 40, reps: 5, at: Instant(ms: start.ms + 30))
    let receipt = WorkoutReceiptData(session: session, sets: [b, value(gym, session: foreign), a])
    #expect(receipt.sets == [a, b])
    #expect(receipt.lines.map(\.exerciseId) == [first, second] && receipt.lines.map { $0.readings.map(\.text) } == [["2 × 5 · 40"], ["Not started"]])
  }

  // What the workout changed in its routine's plan is said under each movement, and a movement it took out keeps a line, last.
  @Test func receiptSaysUnderEachMovementWhatTheWorkoutChangedInItsPlan() throws {
    let (_, gym) = try fixture(), routineID = gym.runner.mint(Routine.self)
    let pyramid = [SetTarget(reps: 10, weightKg: 10), SetTarget(reps: 8, weightKg: 12.5)]
    let routine = Routine(id: routineID, name: "Pull", entries: [
      RoutineEntry(exerciseId: first, sets: pyramid), RoutineEntry(exerciseId: second, sets: [SetTarget(reps: 5, weightKg: 60)], restSeconds: 90),
    ], revision: 1)
    let plan = SessionPlan(routine: "Pull", entries: [
      RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 10, weightKg: 12.5), SetTarget(reps: 6, weightKg: 15)]),
      RoutineEntry(exerciseId: third, sets: [SetTarget(reps: 12)]),
    ])
    let session = Session(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 60_000), closedBy: "finish",
                          routineId: routineID, plan: plan, planRevision: 2, routineRevision: 1)

    let receipt = WorkoutReceiptData(session: session, sets: [value(gym, session: session, exercise: third, weight: 0, reps: 12)], routine: routine)

    #expect(receipt.lines.map(\.exerciseId) == [third, first, second] && receipt.lines.map { $0.readings.map(\.text) } == [["1 × 12 · 0"], ["Not started"], []])
    #expect(receipt.lines.map { $0.changes.map(\.text) } == [["Added"], ["Set 1 · 10 → 12.5", "Set 2 · 12.5 × 8 → 15 × 6"], ["Removed"]])
    #expect(receipt.lines.map { ReceiptLine(name: "Row", line: $0).spoken } == [
      "Row, 1 set, 0 kilograms, 12 reps, Added",
      "Row, Not started, Set 1, 10 kilograms to 12.5 kilograms, Set 2, 12.5 kilograms, 8 reps to 15 kilograms, 6 reps",
      "Row, Removed",
    ])
  }

  // A reorder changes no targets, so the movement that moved says so, before what else changed in it.
  @Test func receiptSaysWhichMovementMoved() throws {
    let (_, gym) = try fixture(), routineID = gym.runner.mint(Routine.self), sets = [SetTarget(reps: 5, weightKg: 60)]
    let entries = [RoutineEntry(exerciseId: first, sets: sets), RoutineEntry(exerciseId: second, sets: sets), RoutineEntry(exerciseId: third, sets: sets)]
    let reordered = [RoutineEntry(exerciseId: third, sets: sets, restSeconds: 90), entries[0], entries[1]]
    let session = Session(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 60_000), closedBy: "finish",
                          routineId: routineID, plan: SessionPlan(routine: "Pull", entries: reordered), planRevision: 2, routineRevision: 1)

    let receipt = WorkoutReceiptData(session: session, sets: [], routine: Routine(id: routineID, name: "Pull", entries: entries, revision: 1))

    #expect(receipt.lines.map(\.exerciseId) == [third, first, second] && receipt.offersSave)
    #expect(receipt.lines.map { $0.changes.map(\.text) } == [["Moved", "Rest default → 1:30"], [], []])
  }

  @Test func aPlanChangeReadsInOneLineAndIsSpokenInWords() {
    let straight = { (sets: Int, reps: Int, kg: Double, rest: Int?) in
      EntryTargets(sets: Array(repeating: SetTarget(reps: reps, weightKg: kg), count: sets), restSeconds: rest)
    }
    let notes = { (before: EntryTargets, after: EntryTargets) in
      RoutineChange(kind: "retargeted", exerciseId: ID("bench-press"), before: before, after: after).notes(moved: false)
    }
    #expect(notes(straight(3, 8, 60, nil), straight(4, 8, 62.5, nil)) == [
      SpokenText("3 × 8 · 60 → 4 × 8 · 62.5", spoken: "Changed, 3 sets, 60 kilograms, 8 reps to 4 sets, 62.5 kilograms, 8 reps"),
    ])
    let varied = EntryTargets(sets: [SetTarget(reps: 5, weightKg: 40), SetTarget(reps: 3, weightKg: 50), SetTarget(reps: nil, weightKg: 50)], restSeconds: nil)
    #expect(notes(straight(2, 5, 40, nil), varied) == [
      SpokenText("2 × 5 · 40 → 3 × 3–max · 40–50",
                 spoken: "Changed, 2 sets, 40 kilograms, 5 reps to 40 kilograms, 5 reps, then 50 kilograms, 3 reps, then 50 kilograms, max reps"),
    ])
    #expect(notes(straight(3, 8, 60, nil), straight(3, 6, 60, 120)) == [
      SpokenText("3 × 8 · 60 → 3 × 6 · 60", spoken: "Changed, 3 sets, 60 kilograms, 8 reps to 3 sets, 60 kilograms, 6 reps"),
      SpokenText("Rest default → 2:00", spoken: "Rest, default to 2 minutes"),
    ])
    let kept = RoutineChange(kind: "kept", exerciseId: ID("bench-press"))
    #expect(kept.notes(moved: false).isEmpty && kept.notes(moved: true) == [SpokenText("Moved")])
  }

  // Discard finishes and removes the open workout as one act: its page has nothing left to show, no receipt stands, the rack
  // it kept is gone and the next workout starts clean.
  @Test func discardingTheOpenWorkoutLeavesNoReceiptAndNoWorkoutBehind() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(anonymous: false, telemetry: recorder)
    let workout = try begin(gym), id = try #require(workout.sessionId)
    #expect(workout.logSet())
    harness.sync(); gym.refresh(); workout.reconcile()

    workout.discard(id)

    #expect(gym.openSession == nil && gym.sessions.isEmpty)
    #expect(workout.sessionId == nil && workout.receipt == nil && workout.handoff == nil && workout.message == nil && !workout.isPresented)
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(try harness.notices(GymRefusal.self).isEmpty && gym.sessions.isEmpty && gym.sets.isEmpty && workout.receipt == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.isEmpty })
    #expect(try begin(gym).sets.isEmpty)
  }

  // The plan a change keeps goes with its workout: with the discard, and as the receipt closes. The app closed on a receipt
  // shows none when it opens again, and what it kept goes as the next one closes.
  @Test func theKeptPlanGoesWithTheDiscardAndAsTheReceiptCloses() throws {
    let (harness, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let kept = { (ids: ID<Session>...) in
      try harness.runner.read(Gym.scope) { read in try ids.map { try read.device(WorkoutWalk.key($0)) != nil } }
    }
    let change = { (gym: GymModel) throws -> ID<Session> in
      let workout = try begin(gym, routine: plan)
      #expect(workout.revise([.addSet(index: 0)], against: workout.session?.plan) && workout.logSet())
      return try #require(workout.sessionId)
    }

    let discarded = try change(gym)
    #expect(try kept(discarded) == [true])
    gym.workout.discard(discarded)
    #expect(try kept(discarded) == [false])

    let finished = try change(gym)
    gym.workout.finish()
    let receipt = try #require(gym.workout.receipt), changes = [["1 × 5 · 40 → 2 × 5 · 40"], []]
    #expect(try receipt.lines.map { $0.changes.map(\.text) } == changes && kept(finished) == [true])
    gym.workout.closeReceipt()
    #expect(try receipt.lines.map { $0.changes.map(\.text) } == changes && kept(finished) == [false])

    let left = try change(gym)
    gym.workout.finish()
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(try reopened.workout.receipt == nil && !reopened.workout.isPresented && kept(left) == [true])
    let next = try change(reopened)
    reopened.workout.finish()
    #expect(try reopened.workout.receipt?.lines.map { $0.changes.map(\.text) } == changes && kept(left, next) == [true, true])
    reopened.workout.closeReceipt()
    #expect(try kept(left, next) == [false, false])
  }

  // The app closed on a receipt and its workout was discarded from the log since: what it kept goes as the next receipt
  // closes. The open workout keeps its own, and Gym's other device rows stay.
  @Test func theKeptPlanOfAWorkoutDiscardedSinceGoesAsTheNextReceiptCloses() throws {
    let (harness, gym) = try fixture(), plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    let rows = { try harness.runner.read(Gym.scope) { try $0.devices(prefix: "rack:").members.map(\.key).sorted() } }
    let change = { (gym: GymModel) throws -> ID<Session> in
      let workout = try begin(gym, routine: plan)
      #expect(workout.revise([.addSet(index: 0)], against: workout.session?.plan) && workout.logSet())
      return try #require(workout.sessionId)
    }

    let left = try change(gym)
    gym.workout.finish()
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.run(DiscardSession(left))?.receipt != nil)
    let next = try change(reopened)
    #expect(try rows() == [WorkoutActivityRecord.key, WorkoutWalk.key(left), WorkoutWalk.key(next)].sorted())
    reopened.workout.finish()
    reopened.workout.closeReceipt()
    #expect(try rows() == [WorkoutActivityRecord.key])

    let open = try change(reopened)
    #expect(try harness.runner.run(ForgetPastWalks()).refusal == nil)
    #expect(try rows() == [WorkoutActivityRecord.key, WorkoutWalk.key(open)].sorted())
  }

  @Test func aDiscardThatCannotBeWrittenKeepsTheWorkoutOpenAndSaysSo() throws {
    let (harness, gym) = try fixture(), workout = try begin(gym), id = try #require(workout.sessionId)
    #expect(workout.logSet())
    harness.failNextCommit()

    workout.discard(id)

    #expect(gym.openSession?.id == id && workout.sessionId == id && workout.sets.count == 1 && workout.receipt == nil)
    #expect(workout.message != nil && workout.message == gym.error)
  }

  // The receipt's switch saves this workout's plan as its routine, only on Done with the switch on and only while the routine
  // stands at the revision the workout started from; a failed save keeps the receipt and says the routine did not change.
  @Test func doneWithTheSwitchOnSavesThePlanToTheRoutineThatStoodAtTheStart() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(anonymous: false, telemetry: recorder)
    // The model server holds no seed movements, so the routine names only the account's own.
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: [RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 5, weightKg: 40)])]))
    #expect(saved(gym.save(&draft)))
    let routine = draft.current
    harness.sync(); gym.refresh()
    let stored = try #require(gym.routines.first { $0.id == routine.id })
    let revision = try #require(stored.revision)
    let edited = [RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 3, weightKg: 50), SetTarget(reps: 3, weightKg: 50)])]
    let session = Session(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 60_000), closedBy: "finish",
                          routineId: stored.id, plan: SessionPlan(routine: stored.name, entries: edited), planRevision: 2, routineRevision: revision)
    let planSaves = { recorder.entries.withLock { $0.filter { $0.name == "gym_receipt_plan_saved" }.map(\.properties) } }

    let off = WorkoutReceiptData(session: session, sets: [], routine: stored)
    #expect(off.changes.changeCount == 1 && off.offersSave && off.routine == "Private training name")
    #expect(off.savePlan(gym) && gym.routines.first { $0.id == stored.id }?.entries == stored.entries && planSaves().isEmpty)

    let failing = WorkoutReceiptData(session: session, sets: [], routine: stored)
    failing.savesPlan = true
    harness.failNextCommit()
    #expect(!failing.savePlan(gym) && gym.error == "Private training name wasn’t changed. Try again.")
    #expect(gym.routines.first { $0.id == stored.id }?.entries == stored.entries)

    #expect(failing.savePlan(gym))
    #expect(gym.routines.first { $0.id == stored.id }?.entries == edited)
    // A second Done, before the receipt has gone, closes it without saving or reporting again.
    #expect(failing.savePlan(gym) && failing.offersSave && !failing.routineMoved)
    #expect(planSaves() == [["outcome": "failed"], ["outcome": "ok"]])
  }

  @Test func aRoutineChangedSinceTheStartGivesTheSwitchItsSentenceAndSavesNothing() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(anonymous: false, telemetry: recorder)
    // The model server holds no seed movements, so the routine names only the account's own.
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Private training name", entries: [RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 5, weightKg: 40)])]))
    #expect(saved(gym.save(&draft)))
    let routine = draft.current
    harness.sync(); gym.refresh()
    let stored = try #require(gym.routines.first { $0.id == routine.id })
    let session = Session(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 60_000), closedBy: "finish",
                          routineId: stored.id, plan: SessionPlan(routine: stored.name, entries: [RoutineEntry(exerciseId: first, sets: [SetTarget(reps: 8)])]),
                          planRevision: 2, routineRevision: stored.revision)
    let receipt = WorkoutReceiptData(session: session, sets: [], routine: stored)
    receipt.savesPlan = true
    var renamed = Draft(opening: stored); renamed.current.name = "Renamed elsewhere"
    #expect(saved(gym.save(&renamed)))
    harness.sync(); gym.refresh()
    #expect(receipt.offersSave && !receipt.savePlan(gym) && receipt.routineMoved && !receipt.offersSave)
    #expect(gym.routines.first { $0.id == stored.id }?.entries == stored.entries)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_receipt_plan_saved" }.map(\.properties) } == [["outcome": "refused"]])
  }

  // A movement that met its plan compares with nothing, one that fell short names its plan, one with no plan its last time.
  @Test func reviewComparesAMovementWithThePlanItMissedOrItsLastTime() throws {
    let data = Data(#"{"against":{"routine":"Private routine","movements":[{"exerciseId":"one","now":{"sets":2,"reps":4,"weightKg":40},"planned":{"sets":[{"reps":5,"weightKg":40},{"reps":5,"weightKg":40}]}},{"exerciseId":"two","now":{"sets":3,"reps":6,"weightKg":60},"before":{"sets":2,"reps":5,"weightKg":55},"planned":{}},{"exerciseId":"three","now":{"sets":1,"reps":10,"weightKg":0},"before":{"sets":2,"reps":8,"weightKg":0}},{"exerciseId":"four","now":{"sets":2,"reps":5,"weightKg":42.5},"before":{"sets":2,"reps":5,"weightKg":40},"planned":{"sets":[{"reps":5,"weightKg":40},{"reps":5,"weightKg":40}]}}]}}"#.utf8)
    let review = try JSONDecoder().decode(WorkoutReview.self, from: data), against = try #require(review.against)
    #expect(against.movements.map(\.comparison) == [
      SpokenText("Planned 2 × 5 · 40", spoken: "Planned 2 sets, 40 kilograms, 5 reps"),
      SpokenText("Last time 2 × 5 · 55", spoken: "Last time 2 sets, 55 kilograms, 5 reps"),
      SpokenText("Last time 2 × 8 · 0", spoken: "Last time 2 sets, 0 kilograms, 8 reps"), nil,
    ])
  }

  @Test(arguments: ["e1rm", "heaviest", "reps-at-weight", "unknown"])
  func reviewRecordRequiresPreviousAndHidesUnsupportedKinds(kind: String) throws {
    let (_, gym) = try fixture()
    let object: [String: Any] = ["record": ["kind": kind, "exerciseId": first.record.string ?? "", "value": 100,
      "weightKg": 80, "reps": 8, "previous": 90, "previousAt": start.ms]]
    let review = try JSONDecoder().decode(WorkoutReview.self, from: JSONSerialization.data(withJSONObject: object))
    let record = try #require(review.record), name = gym.catalogue.find(first)?.name ?? "Movement"
    let dates = GymDate(Moment(now: Instant(ms: start.ms + 86_400_000), zone: FixedZone(offsetSeconds: 0)))
    let records = [
      "e1rm": SpokenText("\(name) e1RM 100"), "heaviest": SpokenText("\(name) 100 × 8", spoken: "\(name) 100 kilograms, 8 reps"),
      "reps-at-weight": SpokenText("\(name) 8 reps at 80", spoken: "\(name) 8 reps at 80 kilograms"),
    ]
    let lines = record.lines(gym.catalogue, dates: dates)
    #expect(lines?.record == records[kind] && lines?.past == (kind == "unknown" ? nil : "Past 90 from yesterday"))
    let missing = WorkoutReview.Record(kind: kind, exerciseId: first.record.string ?? "", value: 100, weightKg: 80,
                                        reps: 8, previous: nil, previousAt: nil)
    #expect(missing.lines(gym.catalogue, dates: dates) == nil)
  }

  @Test(arguments: ["now", "before"])
  func reviewRejectsInvalidEffortNumbers(field: String) {
    let valid = #"{"sets":1,"reps":5,"weightKg":40}"#
    let invalid = [
      #"{"sets":0,"reps":5,"weightKg":40}"#, #"{"sets":-1,"reps":5,"weightKg":40}"#,
      #"{"sets":1,"reps":0,"weightKg":40}"#, #"{"sets":1,"reps":501,"weightKg":40}"#,
      #"{"sets":1,"reps":5,"weightKg":"Infinity"}"#,
      #"{"sets":1,"reps":5,"weightKg":"NaN"}"#,
    ]
    let decoder = JSONDecoder()
    decoder.nonConformingFloatDecodingStrategy = .convertFromString(positiveInfinity: "Infinity", negativeInfinity: "-Infinity", nan: "NaN")
    for numbers in invalid {
      let now = field == "now" ? numbers : valid, before = field == "before" ? numbers : valid
      let data = Data("{\"against\":{\"movements\":[{\"exerciseId\":\"one\",\"now\":\(now),\"before\":\(before)}]}}".utf8)
      #expect(throws: DecodingError.self, "Invalid \(field): \(numbers)") { try decoder.decode(WorkoutReview.self, from: data) }
    }
  }

  @Test func reviewRejectsInvalidPlannedTargetNumbers() {
    let invalid = [#"{"reps":0}"#, #"{"reps":101}"#, #"{"weightKg":"Infinity"}"#, #"{"weightKg":"NaN"}"#]
    let decoder = JSONDecoder()
    decoder.nonConformingFloatDecodingStrategy = .convertFromString(positiveInfinity: "Infinity", negativeInfinity: "-Infinity", nan: "NaN")
    for target in invalid {
      let data = Data("{\"against\":{\"movements\":[{\"exerciseId\":\"one\",\"now\":{\"sets\":1,\"reps\":5,\"weightKg\":40},\"planned\":{\"sets\":[\(target)]}}]}}".utf8)
      #expect(throws: DecodingError.self, "Invalid planned target: \(target)") { try decoder.decode(WorkoutReview.self, from: data) }
    }
  }

  @Test(arguments: ["e1rm", "heaviest", "reps-at-weight", "unknown"])
  func reviewRejectsUnsafeRecordNumbers(kind: String) throws {
    let invalid: [(String, Any)] = [("value", "Infinity"), ("value", "NaN"), ("previous", "-Infinity"),
      ("weightKg", "Infinity"), ("reps", 0), ("reps", 501), ("previous", "Infinity"), ("weightKg", "NaN")]
    let decoder = JSONDecoder()
    decoder.nonConformingFloatDecodingStrategy = .convertFromString(positiveInfinity: "Infinity", negativeInfinity: "-Infinity", nan: "NaN")
    for (field, value) in invalid {
      var record: [String: Any] = ["kind": kind, "exerciseId": "one", "value": 100, "weightKg": 80,
                                   "reps": 8, "previous": 90, "previousAt": start.ms]
      record[field] = value
      let data = try JSONSerialization.data(withJSONObject: ["record": record])
      #expect(throws: DecodingError.self, "Invalid \(kind) \(field): \(value)") { try decoder.decode(WorkoutReview.self, from: data) }
    }
  }

  @Test func reviewAcceptsDomainBoundariesAndMoreThanTwentyPerformedSets() throws {
    let data = Data(#"{"record":{"kind":"e1rm","exerciseId":"one","value":8833.3,"weightKg":500,"reps":500,"previous":-9000,"previousAt":0},"against":{"movements":[{"exerciseId":"one","now":{"sets":21,"reps":500,"weightKg":500},"before":{"sets":1,"reps":1,"weightKg":-500},"planned":{"sets":[{"reps":1,"weightKg":-500},{"reps":100,"weightKg":500},{"reps":null,"weightKg":null},{"weightKg":0}]}}]}}"#.utf8)
    let review = try JSONDecoder().decode(WorkoutReview.self, from: data)
    let record = try #require(review.record), movement = try #require(review.against?.movements.first)
    #expect(record.value == 8_833.3 && record.previous == -9_000 && record.weightKg == 500 && record.reps == 500)
    #expect(movement.now.sets == 21 && movement.now.reading.text == "21 × 500 · 500")
    #expect(movement.before?.reading.text == "1 × 1 · −500")
    #expect(movement.planned?.scheme == [SetTarget(reps: 1, weightKg: -500), SetTarget(reps: 100, weightKg: 500), SetTarget(), SetTarget(weightKg: 0)])
    #expect(movement.comparison == nil)
  }

  @Test func reviewPreservesFiniteLargeLoadsAndDerivedMetrics() throws {
    let maximum = Double.greatestFiniteMagnitude
    let data = try JSONSerialization.data(withJSONObject: [
      "record": ["kind": "e1rm", "exerciseId": "one", "value": maximum, "previous": -maximum,
                 "weightKg": maximum, "reps": 1],
      "against": ["movements": [["exerciseId": "one", "now": ["sets": 1, "reps": 1, "weightKg": maximum],
        "planned": ["sets": [["weightKg": 0], ["weightKg": -maximum], [:]]]]]],
    ])
    let review = try JSONDecoder().decode(WorkoutReview.self, from: data)
    let record = try #require(review.record), movement = try #require(review.against?.movements.first)
    #expect(record.value == maximum && record.previous == -maximum && record.weightKg == maximum)
    #expect(movement.now.weightKg == maximum)
    #expect(movement.planned?.scheme == [SetTarget(weightKg: 0), SetTarget(weightKg: -maximum), SetTarget()])
  }

  @Test func aMalformedReviewFailsDecoding() {
    #expect(throws: (any Error).self) { try JSONDecoder().decode(WorkoutReview.self, from: Data(#"{"against":{"movements":[{"exerciseId":"one","now":{"sets":2}}]}}"#.utf8)) }
  }

  // The receipt reads its record from the log on this phone, so it stands while the finish still waits for the network. A
  // log not pulled whole says none, as a heavier lift may yet come; nor does a phone signed out.
  @Test(arguments: [true, false]) func aReceiptReviewsAnAccountsWorkoutAgainstTheLogOnThisPhone(anonymous: Bool) throws {
    let (harness, gym) = try fixture(anonymous: anonymous)
    let earlier = Instant(ms: start.ms - 604_800_000)
    #expect(gym.run(ImportSession(id: gym.runner.mint(Session.self), startedAt: earlier, finishedAt: Instant(ms: earlier.ms + 600_000), sets: [
      ImportedSet(id: gym.runner.mint(TrainingSet.self), exerciseId: first, weightKg: 90, reps: 5, completedAt: Instant(ms: earlier.ms + 60_000)),
    ]))?.refusal == nil)
    if !anonymous { harness.sync(); gym.refresh() }

    let workout = try begin(gym)
    workout.weightKg = 100; workout.reps = 5
    for _ in 0..<4 { harness.advance(ms: 60_000); #expect(workout.logSet()) }
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(anonymous || gym.queuedFinishes == [receipt.session.id])

    receipt.readReview(gym)
    #expect(receipt.review?.record?.value == (anonymous ? nil : 116.7))
    #expect(receipt.review?.record?.previous == (anonymous ? nil : 105))
  }

  @Test func workoutTelemetryContainsOnlyBoundedLabels() async throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixture(telemetry: recorder)
    let plan = try routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)]), workout = try begin(gym, routine: plan)
    workout.weightKg = 50; workout.logSet()
    let draft = SetFixDraft(try #require(workout.sets.first), account: gym.account); draft.note = "Private content that must stay local"
    #expect(draft.save(gym))
    workout.select(second)
    harness.advance(ms: 1_000); workout.finish()
    let entries = recorder.entries.withLock { $0 }
    #expect(entries.filter { $0.name == "gym_session_started" }.map(\.properties) == [["screen": "workout", "outcome": "ok"]])
    #expect(entries.filter { $0.name == "gym_set_logged" }.map(\.properties) == [["screen": "workout", "outcome": "ok"]])
    #expect(entries.filter { $0.name == "gym_session_finished" }.map(\.properties) == [["screen": "workout", "outcome": "ok"]])
    #expect(entries.filter { $0.name == "gym_workout_adjusted" }.map(\.properties) == [["screen": "workout", "field": "weight", "outcome": "ok"]])
    #expect(entries.allSatisfy { Set($0.properties.keys).isSubset(of: ["screen", "action", "field", "outcome", "operation", "failure_kind"]) })
    #expect(entries.allSatisfy { $0.properties.values.allSatisfy { ["workout", "gym", "weight", "ok", "refused", "failed"].contains($0) } })
  }

  // A push the server will not take — stopped for good by the update it requires, or refused by a status the sender
  // retries — holds its sets back: the ledger, the log, the workout and the lock screen all read them as unsent, and
  // Finish ends the workout on this phone all the same.
  @Test(arguments: [426, 403])
  func aPushTheServerWillNotTakeMarksItsSetsUnsentAndFinishStillEndsTheWorkout(status: Int) async throws {
    let fault = WorkoutFaultTransport(), runtime = try Self.faultRuntime(fault, drivesLoops: true), engine = runtime.gymEngine
    let identity = fault.base.identity(email: "unsent-\(status)@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let recorder = TelemetryRecorder(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    #expect(gym.run(CreateExercise(Exercise(id: first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    await engine.flushOnLeave(); gym.refresh()
    let workout = try begin(gym)
    await engine.flushOnLeave(); gym.refresh(); workout.reconcile()
    fault.failure.withLock { $0 = status }
    #expect(workout.logSet())
    await engine.flushOnLeave()
    #expect(await Self.until { status == 426 ? engine.status.upgradeRequired : !engine.status.failedPushes.isEmpty })
    gym.refresh(); workout.reconcile()
    let unconfirmed = gym.unconfirmedSets(workout.sets)
    #expect(unconfirmed.count == 1 && gym.unsentSets(workout.sets) == unconfirmed)
    let id = try #require(workout.sessionId), logged = workout.sets
    #expect(gym.sessionIsUnsent(id))
    workout.finish()
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == id && receipt.session.closedBy == "finish" && receipt.sets == logged)
    #expect(workout.session?.isOpen == false && gym.openSession == nil && workout.message == nil && gym.error == nil)
    #expect(gym.unsentSets(receipt.sets) == unconfirmed && engine.status.upgradeRequired == (status == 426))
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_session_finished" }.map(\.properties) } == [["screen": "workout", "outcome": "ok"]])
    gym.stop()
  }
}

// Gym's service at fault, the others well. The server's refusals as it shapes them: a 426 names `upgrade-required`, which the engine reads before it stops.
nonisolated final class WorkoutFaultTransport: StagedServices {
  let base: ModelBackend
  let failure = Mutex<Int?>(nil)
  let pushDelay = Mutex<Duration?>(nil)
  let pushRequests = Mutex(0)
  let pullFailure = Mutex<Int?>(nil)
  let pullDelay = Mutex<Duration?>(nil)
  let pullRequests = Mutex(0)
  // The services' clock, the phone's own unless a test moves both.
  init(clock: any WallClock = SystemClock()) { base = ModelBackend(wall: clock) }
  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    guard product == "gym" else { return await base.service(product).push(request, token: token) }
    pushRequests.withLock { $0 += 1 }
    if let delay = pushDelay.withLock({ $0 }) {
      do { try await Task.sleep(for: delay) } catch { return .unreachable }
    }
    if let status = failure.withLock({ $0 }) {
      return status == 0 ? .unreachable : .answered(.failed(HTTPFailure(status: status, error: status == 426 ? "upgrade-required" : "refused")))
    }
    return await base.service(product).push(request, token: token)
  }
  func pull(_ product: String, _ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    guard product == "gym" else { return await base.service(product).pull(request, token: token) }
    pullRequests.withLock { $0 += 1 }
    if let delay = pullDelay.withLock({ $0 }) {
      do { try await Task.sleep(for: delay) } catch { return .unreachable }
    }
    if let status = pullFailure.withLock({ $0 }) { return .answered(.failed(HTTPFailure(status: status))) }
    return await base.service(product).pull(request, token: token)
  }
}

extension GymModel {
  // A workout from a routine of one movement with no targets: the plainest start this phone offers.
  func startWorkout(following movement: ID<Exercise>) -> ID<Session>? {
    var draft = Draft(new: Routine(id: runner.mint(Routine.self), name: "Private training name", entries: [RoutineEntry(exerciseId: movement)]))
    guard saved(save(&draft)) else { return nil }
    return startWorkout(routineId: draft.current.id)
  }
}

// The rack's and the movement order's lines come down once their cause clears, unless other words replaced them.
extension WorkoutStateTests {
  func rackRefused() throws -> (GymModel, WorkoutState) {
    let (_, gym) = try fixture(), workout = try begin(gym)
    workout.weightKg = 60; gym.accountChanging = true
    #expect(!workout.flushRack() && workout.message == "The rack could not be changed. Try again." && gym.error == workout.message)
    gym.accountChanging = false; workout.weightKg = 62.5
    return (gym, workout)
  }

  @Test func aRackChangeThatLandsTakesDownTheWorkoutsAndTheRoomsRackLine() throws {
    let (gym, workout) = try rackRefused()
    #expect(workout.flushRack() && workout.message == nil && gym.error == nil)
  }

  @Test func aRackChangeThatLandsLeavesARoomErrorThatReplacedTheRackLine() throws {
    let (gym, workout) = try rackRefused()
    gym.error = "Another line"
    #expect(workout.flushRack() && workout.message == nil && gym.error == "Another line")
  }

  @Test func aRackChangeThatLandsLeavesAWorkoutMessageThatReplacedTheRackLineAndTheRoomsLineWithIt() throws {
    let (gym, workout) = try rackRefused()
    workout.message = "Another line"
    #expect(workout.flushRack() && workout.message == "Another line" && gym.error == "The rack could not be changed. Try again.")
  }

  @Test func aRackChangeThatLandsTakesDownTheWorkoutsLineWhenTheRoomsWasDismissed() throws {
    let (gym, workout) = try rackRefused()
    gym.error = nil
    #expect(workout.flushRack() && workout.message == nil && gym.error == nil)
  }

  @Test func aRackChangeThatLandsLeavesTheRoomsLineWhenTheWorkoutsMovedIntoASheet() throws {
    let (gym, workout) = try rackRefused()
    let failure = workout.message; workout.message = nil
    #expect(failure == "The rack could not be changed. Try again." && workout.flushRack() && workout.message == nil
            && gym.error == "The rack could not be changed. Try again.")
  }

  @Test func aRackRefusedTwiceComesDownWhenAChangeLands() throws {
    let (gym, workout) = try rackRefused()
    gym.accountChanging = true
    #expect(!workout.flushRack())
    gym.accountChanging = false; workout.weightKg = 65
    #expect(workout.flushRack() && workout.message == nil && gym.error == nil)
  }

  func orderUnread() throws -> (GymStoreFault, GymModel) {
    let (fault, gym, routine) = try GymModelTests().faulted()
    #expect(gym.startWorkout(routineId: routine.id) != nil)
    fault.point.withLock { $0 = .read }
    gym.workout.restore()
    #expect(gym.workout.message == "The workout is saved. Its movement order could not be read. Try again." && gym.readFailed
            && gym.error == "Gym could not be read from this phone. Try again.")
    return (fault, gym)
  }

  @Test func theUnreadOrderLineComesDownWhenTheOrderReadsAgain() throws {
    let (fault, gym) = try orderUnread()
    fault.point.withLock { $0 = nil }; gym.workout.restore()
    #expect(gym.workout.message == nil && !gym.readFailed && gym.error == nil)
  }

  @Test func aMessageThatReplacedTheUnreadOrderLineStaysWhenTheOrderReadsAgain() throws {
    let (fault, gym) = try orderUnread()
    gym.workout.message = "Another line"
    fault.point.withLock { $0 = nil }; gym.workout.restore()
    #expect(gym.workout.message == "Another line" && gym.error == nil)
  }

  @Test func theUnreadOrderLineComesDownWhenAReconcileReadsTheOrder() throws {
    let (fault, gym) = try orderUnread()
    fault.point.withLock { $0 = nil }; gym.workout.reconcile()
    #expect(gym.workout.message == nil && !gym.readFailed && gym.error == nil)
  }
}
