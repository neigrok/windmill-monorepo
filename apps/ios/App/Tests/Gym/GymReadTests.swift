import Foundation
import Observation
import Synchronization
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

    func leave() {
      gym.stop()
      runtime.replicas.leave()
      if let account = gym.account { try? runtime.gymEngine.tokens.delete(for: account) }
    }
  }

  // What a test waits for the room to hold.
  struct Room: Equatable {
    var account: String?
    var isPulled = true
    var routines: [String] = []
    var notes: [String] = []
    var proposals: [ProposalStance] = []
    var workoutProposals: [ProposalStance] = []
    var error: String?
  }

  // A phone launched signed out, its Gym following the store. The app builds the runtime: the test bundle links its own copy
  // of the engine, whose changes no room of the app observes. The server reads the phone's clock.
  func phone(clock: any WallClock = SystemClock()) async throws -> Phone {
    let transport = WorkoutFaultTransport(clock: clock), connectivity = SwitchedConnectivity()
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.gym-read-tests.\(UUID())", transports: GivenTransports(shared: transport),
                                 connectivity: connectivity, wall: clock)
    await runtime.replicas.start()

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
    await comes(to: Room(account: identity.account)) { room(phone.gym) }
    try await settle(phone)
    return phone
  }

  func bigRoutine(_ gym: GymModel) throws -> Draft<Routine> {
    var routine = Draft(new: Routine(id: ID("big-routine"), name: "Big routine", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    return routine
  }

  func room(_ gym: GymModel) -> Room {
    Room(account: gym.account, isPulled: gym.log?.firstPullComplete == true, routines: gym.routines.map(\.name), notes: gym.notes.map(\.title),
         proposals: gym.proposals.map(gym.coachProposalStance), workoutProposals: gym.workoutProposals.map(gym.coachWorkoutProposalStance), error: gym.error)
  }

  // Waits for `held` to come to `expected`; one that never does fails with what it held instead.
  func comes<Held: Equatable>(to expected: Held, sourceLocation: SourceLocation = #_sourceLocation, _ held: () -> Held) async {
    _ = await WorkoutStateTests.until { held() == expected }
    #expect(held() == expected, sourceLocation: sourceLocation)
  }

  // The engine's views and the room follow a write in turns of the main actor after it.
  func turn() async throws { try await Task.sleep(for: .milliseconds(100)) }

  // Every write is sent and taken back, and the room has had its turn with what that changed.
  func settle(_ phone: Phone, sourceLocation: SourceLocation = #_sourceLocation) async throws {
    let engine = phone.runtime.gymEngine
    await engine.flushOnLeave(); engine.foreground()
    await comes(to: 0, sourceLocation: sourceLocation) { try? engine.store.read { try $0.device().activeReplica.outbox.count } }
    try await turn()
  }

  // MARK: - What leaves the log unread

  @Test func aStatusTickLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone(), status = phone.runtime.gymEngine.status
    defer { phone.leave() }
    phone.replica.forget()

    phone.connectivity.set(online: false)
    await comes(to: false) { status.online }
    let page = SavePage(day: try phone.runtime.runner.moment().today, document: PageDocument(body: "Big day"))
    #expect(try phone.runtime.runner.run(page).receipt != nil)
    await comes(to: 1) { status.ready }

    phone.connectivity.set(online: true)
    await comes(to: true) { status.online }
    try await settle(phone)
    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  @Test func aCoachWriteOfAnotherRoomLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone()
    defer { phone.leave() }
    phone.replica.forget()

    let turn = RoadmapDomain.OpenTurn(about: RoadmapDomain.OpenTurn.About(treeId: nil), question: "Big question")
    #expect(try phone.runtime.runner.runAct(turn).refusal == nil)
    try await settle(phone)

    #expect(phone.replica.asked == ReadCountingReplica.Counts())
  }

  // Gym's own Coach keeps its conversation beside the log: a turn's messages are no news of a workout.
  @Test func aCoachTurnOfThisRoomLeavesTheLogUnread() async throws {
    let phone = try await signedInPhone()
    defer { phone.leave() }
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
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)

    phone.connectivity.set(online: false)
    await comes(to: false) { phone.runtime.gymEngine.status.online }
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
    defer { phone.leave() }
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

  // A finish written beside the room and refused changes no record, and the room does not know it waits: its notice alone
  // brings the refusal.
  @Test func aRefusalThatChangesNoRecordIsTold() async throws {
    let phone = try await signedInPhone(), gym = phone.gym
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)

    phone.connectivity.set(online: false)
    await comes(to: false) { phone.runtime.gymEngine.status.online }
    #expect(try phone.runtime.runner.run(WorkoutStateTests.UnpredictedFinish(id: workout)).receipt != nil)
    phone.transport.model.state.withLock { $0.server.refuse(code: Gym.Codes.sessionOpen) }
    phone.connectivity.set(online: true)

    await comes(to: [workout.ref]) { gym.notices.map(\.subject) }
    #expect(gym.openSession?.id == workout)
  }

  @Test func signInAndSignOutAreRead() async throws {
    let phone = try await phone(), gym = phone.gym, engine = phone.runtime.gymEngine
    defer { phone.leave() }
    _ = try bigRoutine(gym)
    #expect(gym.isAnonymous && gym.account == nil)

    let identity = phone.transport.model.identity(email: "john.doe@example.com")
    let signIn = try await engine.signIn(account: identity.account, token: identity.token)
    if !signIn.isComplete { try await signIn.complete(["gym": .add]) }
    await comes(to: Room(account: identity.account, routines: ["Big routine"])) { room(gym) }
    #expect(!gym.isAnonymous)

    _ = try await engine.signOut().finish(.keep)
    await comes(to: Room()) { room(gym) }
    #expect(gym.isAnonymous)
  }

  // The seat is one value, read whole as the gym's part of a sign-in ends: a room that follows nothing else stands on the
  // account by then, and Coach with it. Asking for Coach's seat reads nothing.
  @Test func theGymHoldsTheNewSeatAsASignInEnds() async throws {
    let phone = try await phone(), gym = phone.gym, engine = phone.runtime.gymEngine
    defer { phone.leave() }
    let coach = CoachConversation(gym: gym), replica = try engine.activeReplica()
    gym.stop()
    phone.replica.forget()
    #expect(coach.seat == "anonymous:" + replica && coach.replica == replica && !coach.allowed)
    #expect(phone.replica.asked == ReadCountingReplica.Counts())

    let identity = phone.transport.model.identity(email: "john.doe@example.com")
    #expect(try await engine.signIn(account: identity.account, token: identity.token).isComplete)
    #expect(gym.seat == GymSeat(replica: try engine.activeReplica(), isAnonymous: false, account: identity.account))
    #expect(coach.seat == identity.account)
  }

  // Signed out Coach's change and the edit that overtakes it are written beside the room, with no server to answer them.
  @Test func aChangeProposedSignedOutAndOvertakenIsRead() async throws {
    let phone = try await phone(), gym = phone.gym, runner = phone.runtime.runner, routine = try bigRoutine(gym)
    defer { phone.leave() }

    let change = ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it.")
    #expect(try runner.run(change).receipt != nil)
    await comes(to: Room(routines: ["Big routine"], proposals: [.open])) { room(gym) }

    var edit = Draft(opening: try #require(gym.routines.first))
    edit.current.name = "Small routine"
    #expect(saved(runner.save(&edit, SaveDraft<Routine, GymRefusal>.self)))
    await comes(to: Room(routines: ["Small routine"], proposals: [.outOfDate(.routineChanged)])) { room(gym) }
    #expect(!gym.coachDecideProposal(try #require(gym.proposals.first), apply: true) && gym.routines.map(\.name) == ["Small routine"])
  }

  // A turn of Coach's writes beside the room: each kind of card it makes stands with nobody asking the room to read.
  @Test func whatCoachWritesIsRead() async throws {
    let phone = try await phone(), gym = phone.gym, runner = phone.runtime.runner, routine = try bigRoutine(gym)
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(routineId: routine.id))

    #expect(try runner.run(SaveNoteCall(Note(id: ID("big-note"), title: "Big note"))).receipt != nil)
    await comes(to: Room(routines: ["Big routine"], notes: ["Big note"])) { room(gym) }

    let change = ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it.")
    #expect(try runner.run(change).receipt != nil)
    await comes(to: Room(routines: ["Big routine"], notes: ["Big note"], proposals: [.open])) { room(gym) }

    let today = ProposeWorkout(id: ID("big-workout"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today.")
    #expect(try runner.run(today).receipt != nil)
    await comes(to: Room(routines: ["Big routine"], notes: ["Big note"], proposals: [.open], workoutProposals: [.open])) { room(gym) }
  }

  // MARK: - What an answer names

  // One write holds the answer and the change it proposes. An answer drawn before the room has read that write finds its
  // proposal on the phone, and the room's own turn brings it.
  @Test func anAnswerDrawnBeforeItsProposalIsReadNeverSaysItIsGone() async throws {
    let phone = try await signedInPhone(), gym = phone.gym, runner = phone.runtime.runner
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)

    let turn = try #require(try runner.run(GymDomain.OpenTurn(question: "Big question")).value)
    let call = AbilityRequest(callId: "big-call", name: "propose_workout_change", input: [
      "id": "model-named", "sessionId": workout.json, "summary": "Squat today.", "entries": [["exerciseId": "back-squat"]],
    ])
    let outcome = try AbilityExecutor(runner: runner, appBaseUrl: "https://gym.invalid").run(call, on: turn.coach, seat: .bound)
    guard case .result? = outcome.value else { Issue.record("The proposal was refused: \(outcome)"); return }
    let answer = try #require(try runner.read(Gym.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) })
    let id = try #require(CoachWrites(calls: answer.calls, gym: gym).workoutProposals.first)
    #expect(gym.workoutProposals.isEmpty && standing(gym.proposal(named: id, in: \.workoutProposals)) == "unread")

    await comes(to: "read") { standing(gym.proposal(named: id, in: \.workoutProposals)) }
  }

  // Held as the answer was drawn and gone before the room read it: the room's list never changes, and its read still has the
  // answer ask again.
  @Test func aProposalGoneBeforeTheRoomReadsItIsSaidGone() async throws {
    let phone = try await signedInPhone(), gym = phone.gym, runner = phone.runtime.runner, routine = try bigRoutine(gym)
    defer { phone.leave() }
    try await settle(phone)
    gym.stop()

    let change = ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it.")
    #expect(try runner.run(change).receipt != nil)
    let asksAgain = Mutex(false)
    withObservationTracking { _ = gym.proposal(named: "big-change", in: \.proposals) } onChange: { asksAgain.withLock { $0 = true } }
    #expect(standing(gym.proposal(named: "big-change", in: \.proposals)) == "unread")

    #expect(try runner.run(DeleteRoutine(routine.id)).refusal == nil)
    try await settle(phone)
    await comes(to: 0) { try? runner.read(Gym.scope) { try $0.heldProposals(Proposal.self).count } }
    #expect(!asksAgain.withLock { $0 })

    gym.refresh()
    #expect(asksAgain.withLock { $0 } && standing(gym.proposal(named: "big-change", in: \.proposals)) == "gone")
  }

  // What the room's read leaves out is gone, whatever the phone still keeps of it: no card waits for a read that will never
  // bring its proposal.
  @Test func whatTheRoomsReadLeavesOutIsGone() async throws {
    let phone = try await signedInPhone(), gym = phone.gym, routine = try bigRoutine(gym)
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)
    #expect(gym.run(ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it."))?.receipt != nil)
    #expect(gym.run(ProposeWorkout(id: ID("big-workout"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today."))?.receipt != nil)
    try await settle(phone)

    let standings = {
      ["big-change", "never-held"].map { "\($0) \(standing(gym.proposal(named: $0, in: \.proposals)))" }
        + ["big-workout", "never-held"].map { "\($0) \(standing(gym.proposal(named: $0, in: \.workoutProposals)))" }
    }
    #expect(standings() == ["big-change read", "never-held gone", "big-workout read", "never-held gone"])

    #expect(gym.run(DeleteRoutine(routine.id))?.refusal == nil && gym.run(DiscardOpenSession(workout))?.refusal == nil)
    try await settle(phone)
    await comes(to: Room(account: gym.account, routines: ["Private training name"])) { room(gym) }
    #expect(standings() == ["big-change gone", "never-held gone", "big-workout gone", "never-held gone"])
  }

  func standing<Value>(_ proposal: NamedProposal<Value>) -> String {
    switch proposal {
    case .read: "read"
    case .unread: "unread"
    case .gone: "gone"
    }
  }

  // MARK: - What a read costs

  @Test func aRefreshListsEachTypeOnce() async throws {
    let phone = try await signedInPhone(), gym = phone.gym, routine = try bigRoutine(gym)
    defer { phone.leave() }
    try await settle(phone)
    #expect(gym.run(ProposeRoutine(id: ID("big-change"), routineId: routine.id, name: "Bigger routine", entries: routine.current.entries, summary: "Rename it."))?.receipt != nil)
    try await settle(phone)
    phone.replica.forget()

    gym.refresh()

    #expect(phone.replica.listed == [
      "exercise drawn": 1, "exercise stored": 1, "exerciseName drawn": 1, "exerciseName stored": 1, "note drawn": 1, "note stored": 1,
      "prefs stored": 1, "proposal drawn": 1, "proposal stored": 1, "queue": 1, "routine drawn": 1, "routine stored": 1,
      "session drawn": 1, "session stored": 1, "set drawn": 1, "weighin drawn": 1, "weighin stored": 1, "workoutProposal drawn": 1,
    ])
  }

  // A change to a workout that still waits is judged by that workout's sets, not by every set of the log.
  @Test func aWaitingWorkoutChangeListsNoSetAgain() async throws {
    let phone = try await signedInPhone(), gym = phone.gym
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await settle(phone)
    let change = ProposeWorkout(id: ID("big-change"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today.")
    #expect(gym.run(change)?.receipt != nil)
    try await settle(phone)
    phone.replica.forget()

    gym.refresh()

    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.open])
    #expect(phone.replica.listed.filter { $0.value > 1 } == ["exercise stored": 2, "exerciseName stored": 2])
  }

  // An act on one workout is judged by that workout and the sets it names, so what it costs does not follow the log.
  @Test func anActOnOneWorkoutListsNoSetOfTheLog() async throws {
    let phone = try await phone(), gym = phone.gym
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press"))), session = try #require(gym.openSession)
    let logged = TrainingSet(id: ID("big-set-1"), sessionId: workout, exerciseId: ID("bench-press"), weightKg: 60, reps: 5, completedAt: session.startedAt)
    let next = TrainingSet(id: ID("big-set-2"), sessionId: workout, exerciseId: ID("bench-press"), weightKg: 60, reps: 5, completedAt: session.startedAt)
    #expect(gym.run(AppendSet(logged))?.receipt != nil)

    func listed<Loaded>(_ load: (Reader) throws -> Loaded) throws -> [String: Int] {
      phone.replica.forget()
      _ = try gym.runner.read(Gym.scope, load)
      return phone.replica.listed
    }
    let corrected = CorrectedSet(id: logged.id, exerciseId: logged.exerciseId, setNumber: 1, weightKg: 62.5, reps: 5, completedAt: logged.completedAt)
    let correction = CorrectSession(id: workout, requestId: "big-correction", startedAt: session.startedAt, finishedAt: session.startedAt, routineName: nil, sets: [corrected])

    let movements = ["exercise stored": 1, "exerciseName stored": 1]
    #expect(try listed(LogWorkoutSet(value: next, session: session, previousSets: [logged]).load) == movements.merging(["queue": 1]) { $1 })
    #expect(try listed(AppendSet(next).load) == movements)
    #expect(try listed(CorrectSet(logged).load) == movements)
    #expect(try listed(FinishSession(id: workout).load) == movements)
    #expect(try listed(DiscardSession(workout).load) == movements)
    #expect(try listed(correction.load) == movements)
    #expect(try listed(StartSession(id: ID("next-workout")).load) == ["session drawn": 1])
  }

  // A set is its workout's: one the phone still holds once its workout is gone is no training of its own.
  @Test func setsWhoseWorkoutIsGoneAreNoTraining() async throws {
    let phone = try await signedInPhone(), gym = phone.gym
    defer { phone.leave() }
    let workout = ID<Session>("big-workout"), now = try gym.runner.moment().now
    #expect(!gym.hasData)
    #expect(gym.run(ImportSession(id: workout, startedAt: now, finishedAt: now, sets: [
      ImportedSet(id: ID("big-set-1"), exerciseId: ID("bench-press"), weightKg: 60, reps: 5, completedAt: now),
    ]))?.receipt != nil)
    try await settle(phone)
    #expect(gym.hasData)

    phone.connectivity.set(online: false)
    #expect(gym.run(DiscardSession(workout))?.receipt != nil)
    await phone.runtime.gymEngine.flushOnLeave()
    await comes(to: false) { gym.hasData }

    let held = try gym.runner.read(Gym.scope) { read in
      (try read.repository(Session.self).all(in: .stored).count, try read.repository(TrainingSet.self).all(in: .stored).map(\.id.description))
    }
    #expect(held == (0, ["big-set-1"]))
  }

  @Test func routinesDrawWithoutTheStore() async throws {
    let phone = try await phone(), gym = phone.gym, routine = try bigRoutine(gym)
    defer { phone.leave() }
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
    let phone = try await phone(clock: clock), gym = phone.gym
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    try await turn()
    phone.replica.forget()

    clock.advance(ms: 60_000)
    gym.turnClock()

    #expect(phone.replica.asked == ReadCountingReplica.Counts(clockReads: 1))
    #expect(gym.dates.moment.now == Instant(ms: 1_790_424_060_000) && gym.openSession?.id == workout)
  }

  @Test func aStaleWorkoutClosesOnTheMinute() async throws {
    let clock = SimClock(wallMs: 1_790_424_000_000)
    let phone = try await phone(clock: clock), gym = phone.gym
    defer { phone.leave() }
    let workout = try #require(gym.startWorkout(following: ID("bench-press")))
    let change = ProposeWorkout(id: ID("big-change"), sessionId: workout, entries: [RoutineEntry(exerciseId: ID("back-squat"))], summary: "Squat today.")
    #expect(gym.run(change)?.receipt != nil)
    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.open])

    clock.advance(ms: SessionRules.staleAfterMs)
    gym.turnClock()

    #expect(gym.openSession == nil && gym.sessions.map(\.closedBy) == ["stale"])
    #expect(gym.workoutProposals.map(gym.coachWorkoutProposalStance) == [.outOfDate(.workoutFinished)])
  }

  // The bodyweight's days and its last day move with the date.
  @Test func aNewDayIsRead() async throws {
    let clock = SimClock(wallMs: 1_790_424_000_000)
    let phone = try await phone(clock: clock), gym = phone.gym
    defer { phone.leave() }
    let today = try #require(gym.bodyweight?.today)

    clock.advance(ms: 86_400_000)
    gym.turnClock()

    #expect(gym.bodyweight?.today == today.adding(days: 1))
  }
}
