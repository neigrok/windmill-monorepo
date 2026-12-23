import Testing
import DomainKit
import DomainKitTesting
import GymDomain
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
import struct RoadmapDomain.OpenTurn
@testable import Windmill

// What Gym reads the training log for, and what one read of it costs. The log is read when its own records change and when
// the log answers what this phone waits on; another room's write and a status that ticks leave it unread.
@Suite(.serialized) @MainActor struct GymReadTests {
  @MainActor struct Phone {
    let runtime: AppRuntime
    // The store as Gym alone reads it; the runtime's own runner writes beside the room and is not counted.
    let replica: ReadCountingReplica
    let gym: GymModel
    let transport: WorkoutFaultTransport
    let connectivity: SwitchedConnectivity
  }

  // A phone launched signed out, its Gym following the store.
  func phone(clock: EngineClock = .system) async throws -> Phone {
    let transport = WorkoutFaultTransport(), connectivity = SwitchedConnectivity()
    let runtime = try WorkoutStateTests.faultRuntime(transport, clock: clock, connectivity: connectivity, drivesLoops: true)
    await runtime.gymEngine.start()

    let replica = ReadCountingReplica(runtime.gymEngine)
    let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let gym = GymModel(runner: runner, aiServices: .answered(on: []), runtime: runtime)
    gym.start()
    try await turn()
    return Phone(runtime: runtime, replica: replica, gym: gym, transport: transport, connectivity: connectivity)
  }

  func signedInPhone() async throws -> Phone {
    let phone = try await phone(), identity = phone.transport.model.identity(email: "john.doe@example.com")
    #expect(try await phone.runtime.gymEngine.signIn(account: identity.account, token: identity.token).isComplete)
    #expect(await WorkoutStateTests.until { phone.gym.account == identity.account && phone.gym.log?.firstPullComplete == true })
    try await settle(phone)
    return phone
  }

  func bigRoutine(_ gym: GymModel) throws -> Draft<Routine> {
    var routine = Draft(new: Routine(id: ID("big-routine"), name: "Big routine", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    return routine
  }

  // The engine's views and the room follow a write in turns of the main actor after it.
  func turn() async throws { try await Task.sleep(for: .milliseconds(100)) }

  // Every write is sent and taken back, and the room has had its turn with what that changed.
  func settle(_ phone: Phone) async throws {
    let engine = phone.runtime.gymEngine
    await engine.flushOnLeave(); engine.foreground()
    #expect(await WorkoutStateTests.until { (try? engine.store.read { try $0.device().activeReplica.outbox.isEmpty }) == true })
    try await turn()
  }

  // MARK: - What leaves the log unread

  @Test func aStatusTickLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone(), status = phone.runtime.gymEngine.status
    phone.replica.forget()

    phone.connectivity.set(online: false)
    #expect(await WorkoutStateTests.until { !status.online })
    let page = SavePage(day: try phone.runtime.runner.moment().today, document: PageDocument(body: "Big day"))
    #expect(try phone.runtime.runner.run(page).receipt != nil)
    #expect(await WorkoutStateTests.until { status.ready == 1 })

    phone.connectivity.set(online: true)
    #expect(await WorkoutStateTests.until { status.online })
    try await settle(phone)
    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  @Test func aCoachWriteOfAnotherRoomLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone()
    phone.replica.forget()

    let turn = RoadmapDomain.OpenTurn(about: RoadmapDomain.OpenTurn.About(treeId: nil), question: "Big question")
    #expect(try phone.runtime.runner.runAct(turn).refusal == nil)
    try await settle(phone)

    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  // Gym's own Coach keeps its conversation beside the log: a turn's messages are no news of a workout.
  @Test func aCoachTurnOfThisRoomLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone()
    phone.replica.forget()

    #expect(try phone.runtime.runner.run(GymDomain.OpenTurn(question: "Big question")).receipt != nil)
    try await settle(phone)

    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  // MARK: - What brings the log its news

  // A finish an earlier build queued without its prediction changes no record as it settles.
  @Test(arguments: [true, false])
  func aQueuedFinishWithNoPredictionLeavesTheQueue(taken: Bool) async throws {
    let phone = try await signedInPhone(), gym = phone.gym
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)

    phone.connectivity.set(online: false)
    #expect(await WorkoutStateTests.until { !phone.runtime.gymEngine.status.online })
    #expect(gym.run(WorkoutStateTests.UnpredictedFinish(id: workout))?.receipt != nil)
    #expect(gym.queuedFinishes == [workout] && gym.openSession?.id == workout)

    if !taken { phone.transport.model.state.withLock { $0.server.refuse(code: Gym.Codes.sessionOpen) } }
    phone.connectivity.set(online: true)
    try await settle(phone)
    #expect(gym.queuedFinishes.isEmpty)
    #expect(gym.openSession?.id == (taken ? nil : workout) && gym.notices.count == (taken ? 0 : 1))
  }

  @Test(arguments: [true, false])
  func aRemovalReceiptSettles(taken: Bool) async throws {
    let phone = try await signedInPhone(), gym = phone.gym, routine = try bigRoutine(gym)
    try await settle(phone)
    #expect(gym.run(ProposeRoutine(id: ID("big-removal"), routineId: routine.id, name: "", entries: [], summary: "Remove it.", removing: true))?.receipt != nil)
    try await settle(phone)

    if !taken { phone.transport.model.state.withLock { $0.server.refuse(code: .invalid) } }
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    #expect(gym.coachRemovalReceipts.map(\.outcome) == [.pending] && gym.routines.isEmpty)

    try await settle(phone)
    #expect(gym.coachRemovalReceipts.map(\.outcome) == [taken ? .applied : .refused])
    #expect(gym.routines.map(\.name) == (taken ? [] : ["Big routine"]))
  }

  @Test func signInAndSignOutAreRead() async throws {
    let phone = try await phone(), gym = phone.gym, engine = phone.runtime.gymEngine
    _ = try bigRoutine(gym)
    #expect(gym.isAnonymous && gym.account == nil)

    let identity = phone.transport.model.identity(email: "john.doe@example.com")
    let signIn = try await engine.signIn(account: identity.account, token: identity.token)
    if !signIn.isComplete { try await signIn.complete(["gym": .add]) }
    #expect(await WorkoutStateTests.until { gym.account == identity.account && !gym.isAnonymous && gym.routines.map(\.name) == ["Big routine"] })

    _ = try await engine.signOut().finish(.keep)
    #expect(await WorkoutStateTests.until { gym.account == nil && gym.isAnonymous && gym.routines.isEmpty })
  }

  // Signed out Coach's change and the edit that overtakes it are written beside the room, with no server to answer them.
  @Test func aChangeProposedSignedOutAndOvertakenIsRead() async throws {
    let phone = try await phone(), gym = phone.gym, runner = phone.runtime.runner, routine = try bigRoutine(gym)

    let change = ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it.")
    #expect(try runner.run(change).receipt != nil)
    #expect(await WorkoutStateTests.until { gym.routineProposals.map(\.proposedName) == ["Bigger routine"] })
    #expect(gym.proposals.map(gym.coachProposalStance) == [.open])

    var edit = Draft(opening: try #require(gym.routines.first))
    edit.current.name = "Small routine"
    #expect(saved(runner.save(&edit, SaveDraft<Routine, GymRefusal>.self)))
    #expect(await WorkoutStateTests.until { gym.proposals.map(gym.coachProposalStance) == [.outOfDate(.routineChanged)] })
    #expect(!gym.coachDecideProposal(try #require(gym.proposals.first), apply: true) && gym.routines.map(\.name) == ["Small routine"])
  }

  // MARK: - What a read costs

  @Test func aRefreshListsEachTypeOnce() async throws {
    let phone = try await signedInPhone(), gym = phone.gym, routine = try bigRoutine(gym)
    try await settle(phone)
    #expect(gym.run(ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it."))?.receipt != nil)
    try await settle(phone)
    phone.replica.forget()

    gym.refresh()

    #expect(phone.replica.listed == [
      "exercise drawn": 1, "exercise stored": 1, "exerciseName drawn": 1, "exerciseName stored": 1, "note drawn": 1, "note stored": 1,
      "prefs stored": 1, "proposal drawn": 1, "proposal stored": 1, "queue": 1, "routine drawn": 1, "routine stored": 1,
      "session drawn": 1, "session stored": 1, "set drawn": 1, "set stored": 1, "weighin drawn": 1, "weighin stored": 1, "workoutProposal drawn": 1,
    ])
  }

  // A change to a workout that still waits is judged by that workout's sets, not by every set of the log.
  @Test func aWaitingWorkoutChangeListsNoSetAgain() async throws {
    let phone = try await signedInPhone(), gym = phone.gym
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)
    let change = ProposeWorkout(id: ID("big-change"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today.")
    #expect(gym.run(change)?.receipt != nil)
    try await settle(phone)
    phone.replica.forget()

    gym.refresh()

    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.open])
    #expect(phone.replica.listed.filter { $0.value > 1 } == ["exercise drawn": 2, "exerciseName drawn": 2])
  }

  @Test func routinesDrawWithoutTheStore() async throws {
    let phone = try await phone(), gym = phone.gym, routine = try bigRoutine(gym)
    #expect(gym.run(ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it."))?.receipt != nil)
    #expect(gym.run(ProposeRoutine(id: ID("bigger-change"), routineId: routine.id, name: "Biggest routine", entries: routine.current.entries, summary: "Rename it."))?.receipt != nil)
    phone.replica.forget()

    #expect(gym.routineProposals.map { "\(gym.proposalTitle($0)): \(gym.proposalLine($0))" } == ["Big routine · 1 change: From Coach"])
    #expect(gym.proposals.map(gym.coachProposalStance) == [.outOfDate(.replaced), .open])
    #expect(gym.routinesByLastTraining.map(gym.routineLine) == ["1 movement · never trained"])

    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  @Test func aMinuteTurningReadsNothing() async throws {
    let clock = SimClock(wallMs: 1_790_424_000_000)
    let phone = try await phone(clock: EngineClock(wall: clock, sleeper: clock)), gym = phone.gym
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await turn()
    phone.replica.forget()

    clock.advance(ms: 60_000)
    gym.turnMinute()

    #expect(phone.replica.asked == ReadCountingReplica.Counts(clockReads: 1))
    #expect(gym.dates.moment.now == Instant(ms: 1_790_424_060_000) && gym.openSession?.id == workout)
  }

  @Test func aStaleWorkoutClosesOnTheMinute() async throws {
    let clock = SimClock(wallMs: 1_790_424_000_000)
    let phone = try await phone(clock: EngineClock(wall: clock, sleeper: clock)), gym = phone.gym
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    let change = ProposeWorkout(id: ID("big-change"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today.")
    #expect(gym.run(change)?.receipt != nil)
    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.open])

    clock.advance(ms: SessionRules.staleAfterMs)
    gym.turnMinute()

    #expect(gym.openSession == nil && gym.sessions.map(\.closedBy) == ["stale"])
    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.outOfDate(.workoutFinished)])
  }

  // The bodyweight's days and its last day move with the date.
  @Test func aNewDayIsRead() async throws {
    let clock = SimClock(wallMs: 1_790_424_000_000)
    let phone = try await phone(clock: EngineClock(wall: clock, sleeper: clock)), gym = phone.gym
    let today = try #require(gym.bodyweight?.today)

    clock.advance(ms: 86_400_000)
    gym.turnMinute()

    #expect(gym.bodyweight?.today == today.adding(days: 1))
  }
}
