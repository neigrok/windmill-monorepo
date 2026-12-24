import Foundation
import Testing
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

@Suite(.serialized) @MainActor struct WorkoutActivityTests {
  let fixtures = WorkoutStateTests()

  @Test func rackEditsUpdateImmediatelyCoalesceAndSurviveRefreshAndFlush() async throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let previous = try #require(workout.activityOffer())
    workout.weightKg = 62.5; workout.reps = 9
    #expect(workout.weightKg == 62.5 && workout.reps == 9)
    #expect(try workout.activityRecord()?.offer == previous)
    gym.refresh(); workout.reconcile()
    #expect(workout.weightKg == 62.5 && workout.reps == 9)
    try await Task.sleep(for: .milliseconds(80))
    let saved = try #require(try workout.activityRecord()?.offer)
    #expect(saved.weightKg == 62.5 && saved.reps == 9 && saved.setID != previous.setID)
    workout.weightKg = 65
    #expect(gym.flush())
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.workout.weightKg == 65 && reopened.workout.reps == 9)
    #expect(!workout.logActivityOffer(previous) && workout.sets.isEmpty)
  }

  // Two phones each hold a start an earlier build queued, one that joins a workout already open, before either hears of the
  // other's. The server opens the first that reaches it and joins the other to it: the phone it joined keeps its Live Activity
  // record for the joined workout, with its dismissal, and no longer claims the Activity it drew for the id it minted.
  @Test func aStartTheServerJoinsMovesTheLiveActivityRecordToTheJoinedWorkout() throws {
    struct JoiningStart: ServerCommand {
      static let name = Gym.Commands.start
      static let specs: [any ValueSpec] = []
      let args: [String: JSON]
    }
    struct EarlierBuildStart: Action {
      let id: ID<Session>
      let at: Instant
      var scope: ScopeRef { Gym.scope }
      func load(_ read: Reader) throws -> String { read.replica }
      func decide(_ replica: String, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
        var record = WorkoutActivityRecord(sessionID: id.description, replica: replica, anonymous: false)
        record.dismissed = true; record.activityID = "activity-\(id)"
        var plan = try Plan(running: JoiningStart(args: ["id": id.json, "startedAt": .of(at), "joinOpenSession": true]),
                            predicting: [.create(Session.self, id, Session(id: id, startedAt: at, routineId: nil, plan: nil).fields)])
        plan.device(WorkoutActivityRecord.key, record.json)
        return .write(plan)
      }
    }
    let phone = Harness(holdRemovals: false, registry: SyncSchema.registry, start: fixtures.start, account: "workout-tests",
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry), deviceHooks: AppRuntime.deviceHooks)
    let tablet = phone.device()
    phone.sync()
    let started: [ID<Session>] = [ID(RecordID("session00")), ID(RecordID("session01"))]
    for (device, id) in zip([phone, tablet] as [Harness], started) {
      #expect(try device.runner.run(EarlierBuildStart(id: id, at: fixtures.start)).refusal == nil)
    }
    phone.sync()
    let kept = try #require(try phone.drawn(Session.self, in: Gym.scope).first?.id)
    let joined = try #require(started.firstIndex { $0 != kept })
    let devices: [Harness] = [phone, tablet]
    let records = try devices[joined].runner.read(Gym.scope) { read in
      (read.replica, try read.device(WorkoutActivityRecord.key).map(WorkoutActivityRecord.init))
    }
    var expected = WorkoutActivityRecord(sessionID: kept.description, replica: records.0, anonymous: false)
    expected.dismissed = true
    #expect(try records.1 == WorkoutActivityRecord(expected.json))
  }

  @Test func failedRackFlushRestoresTheLastDurableValue() throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let original = workout.weightKg
    _ = workout.activityOffer()
    workout.weightKg = 65
    #expect(workout.weightKg == 65)
    harness.failNextCommit()
    #expect(!workout.flushRack())
    #expect(workout.weightKg == original)
    #expect(workout.message == "The rack could not be changed. Try again.")
  }

  @Test func currentOfferLogsPremintedSetThroughTheDurableEngineQueue() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(anonymous: false, telemetry: recorder)
    let workout = try fixtures.begin(gym)
    harness.sync(); gym.refresh(); workout.reconcile()
    workout.weightKg = 25.5; workout.reps = 8
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    #expect(try workout.activityRecord()?.offer == offer)
    #expect(workout.logActivityOffer(offer))
    let expected = TrainingSet(id: ID(RecordID(offer.setID)), sessionId: session.id, exerciseId: fixtures.first,
                               weightKg: 25.5, reps: 8, completedAt: fixtures.start)
    #expect(workout.sets == [expected])
    let pending = try #require(gym.runner.read(Gym.scope) { try $0.repository(TrainingSet.self).record(expected.id, in: .stored) })
    #expect(pending.isPending && pending.isVisible)
    #expect(try gym.runner.read(Gym.scope) { try $0.commands().isEmpty })
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.map(\.properties) } == [["surface": "activity", "moved_on": "false"]])
    harness.sync(); gym.refresh(); workout.reconcile()
    let confirmed = TrainingSet(id: expected.id, sessionId: expected.sessionId, exerciseId: expected.exerciseId,
                                weightKg: expected.weightKg, reps: expected.reps, completedAt: expected.completedAt, setNumber: 1)
    #expect(workout.sets == [confirmed] && gym.unconfirmedSets(workout.sets).isEmpty)
    #expect(try harness.notices(GymRefusal.self).isEmpty)
  }

  @Test func liveActivityBoardHelloLoggingAndFinishUseTheSameClock() async throws {
    let board = "workout-live-activity-planned", suite = "activity-board-clock-" + UUID().uuidString
    let directory = FileManager.default.temporaryDirectory.appending(path: suite), preferences = UserDefaults(suiteName: suite)!
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server", "-board", board], bundle: .tests),
      directory: directory, service: "works.windmill." + suite)
    defer {
      try? runtime.gymEngine.leave()
      preferences.removePersistentDomain(forName: suite)
    }
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
    #expect(await WorkoutFixture.prepare(board, model: model))
    let gym = model.gym, workout = gym.workout, started = try #require(workout.session), seeded = workout.sets
    #expect(gym.isAnonymous && seeded.count == 2)
    let serverNow = try #require(runtime.auth.fake?.now)
    #expect(abs(serverNow - SystemClock().nowMs()) < 60_000, "the model server reads the phone's own clock, not the board's still one")
    await runtime.gymEngine.start()
    #expect(await WorkoutStateTests.until {
      (try? runtime.storageRead { try $0.device().activeReplica.meta.offset.clockReading }) != nil
    })
    let offset = try runtime.storageRead { try $0.device().activeReplica.meta.serverOffsetMs }
    #expect(abs(offset) < 1_000)
    gym.refresh(); workout.reconcile()
    let offer = try #require(workout.activityOffer())
    #expect(workout.logActivityOffer(offer))
    let retained = workout.sets
    #expect(retained.count == 3 && Set(retained.map(\.id)) == Set(seeded.map(\.id) + [ID<TrainingSet>(RecordID(offer.setID))]))
    #expect((retained.first { $0.id.description == offer.setID }?.completedAt.ms ?? 0) >= started.startedAt.ms)
    workout.finish()
    #expect(workout.sets == retained)
    let receipt = try #require(workout.receipt)
    #expect(receipt.session.id == started.id && receipt.session.closedBy == "finish" && receipt.sets == retained)
    #expect(gym.openSession == nil && workout.message == nil && gym.refusal == nil)
  }

  @Test(arguments: [-3_600_000 as Int64, 0, 3_600_000])
  func activityPayloadMapsCorrectedTimestampsToDeviceWallClock(offset: Int64) throws {
    let clock = SimClock(wallMs: fixtures.start.ms), runtime = try WorkoutStateTests.faultRuntime(WorkoutFaultTransport(), clock: clock.engineClock)
    let reading = clock.reading()
    _ = try runtime.gymEngine.store.hear(.ok(try HelloResponse(json: ["serverTime": JSON(integerLiteral: reading.wall + offset), "epoch": "e", "schema": 16, "minSchema": 16])), timing: .init(send: reading, recv: reading))
    #expect(try runtime.storageRead { try $0.device().activeReplica.meta.serverOffsetMs } == offset)
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: fixtures.first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try fixtures.begin(gym), session = try #require(workout.session)
    let controller = WorkoutActivityController(gym: gym), offer = try #require(workout.activityOffer())
    let empty = try controller.content(session: session, offer: offer)
    let startedOnDevice = Date(timeIntervalSince1970: Double(clock.nowMs()) / 1000)
    #expect(session.startedAt.ms == clock.nowMs() + offset)
    #expect(empty.state.startedAt == startedOnDevice && empty.state.lastSetAt == nil)
    #expect(empty.state.staleAt == startedOnDevice.addingTimeInterval(Double(SessionRules.staleAfterMs) / 1000))
    #expect(empty.staleDate == empty.state.staleAt && empty.state.offer == offer)

    clock.advance(ms: 90_000)
    #expect(workout.logActivityOffer(offer))
    let retained = workout.sets, last = try #require(retained.first)
    #expect(last.completedAt.ms == clock.nowMs() + offset)
    let next = try #require(workout.activityOffer()), logged = try controller.content(session: session, offer: next)
    let lastOnDevice = Date(timeIntervalSince1970: Double(clock.nowMs()) / 1000)
    #expect(logged.state.startedAt == startedOnDevice && logged.state.lastSetAt == lastOnDevice)
    #expect(lastOnDevice.timeIntervalSince(logged.state.startedAt) == 90)
    #expect(logged.state.staleAt == lastOnDevice.addingTimeInterval(Double(SessionRules.staleAfterMs) / 1000))
    #expect(logged.staleDate == logged.state.staleAt && logged.state.offer == next)

    clock.advance(ms: SessionRules.staleAfterMs - 1)
    gym.refresh(); workout.reconcile()
    let before = Date(timeIntervalSince1970: Double(clock.nowMs()) / 1000)
    #expect(before < logged.state.staleAt && workout.canLog)
    #expect(SessionRules.autoCloseAt(session, sets: retained, now: try runtime.runner.moment().now) == nil)
    clock.advance(ms: 1)
    let atBoundary = Date(timeIntervalSince1970: Double(clock.nowMs()) / 1000)
    #expect(atBoundary == logged.state.staleAt)
    #expect(SessionRules.autoCloseAt(session, sets: retained, now: try runtime.runner.moment().now) == last.completedAt)
    gym.refresh(); workout.reconcile()
    #expect(!workout.canLog && !workout.logActivityOffer(next) && workout.sets == retained)
  }

  // The card names the routine, the movement, the set it would log and its place, a barbell's load in plain kg, and the
  // Island's Log set the offer's numbers; before a movement it names none of them and offers nothing.
  @Test func cardReadsTheSetItWouldLogAndNothingBeforeAMovement() throws {
    let (_, gym) = try fixtures.fixture()
    #expect(gym.run(StartSession(id: gym.runner.mint(Session.self)))?.refusal == nil && gym.restoreWorkout())
    let workout = gym.workout, session = try #require(workout.session), controller = WorkoutActivityController(gym: gym)
    let blank = try controller.content(session: session, offer: workout.activityOffer()).state
    #expect([blank.title, blank.movement, blank.load, "\(blank.workingSetOrdinal)"] == ["Free workout", "", "", "1"])
    #expect(blank.place == nil && blank.offer == nil && blank.effort == nil)
    workout.add(fixtures.first); workout.weightKg = 102.5; workout.reps = 5
    let offer = try #require(workout.activityOffer()), state = try controller.content(session: session, offer: offer).state
    #expect([state.title, state.movement, state.load, "\(state.reps)", "\(state.workingSetOrdinal)", state.place, state.effort] ==
            ["Free workout", "Workout squat", "102.5 kg", "5", "1", "Set 1", "102.5 × 5"])
    #expect(state.offer == offer)
  }

  @Test func activityPayloadReprojectsDatesWhenTheServerCorrectionChanges() throws {
    let clock = SimClock(wallMs: fixtures.start.ms), runtime = try WorkoutStateTests.faultRuntime(WorkoutFaultTransport(), clock: clock.engineClock)
    let reading = clock.reading(), firstOffset: Int64 = 3_600_000
    _ = try runtime.gymEngine.store.hear(.ok(try HelloResponse(json: ["serverTime": JSON(integerLiteral: reading.wall + firstOffset), "epoch": "e", "schema": 16, "minSchema": 16])), timing: .init(send: reading, recv: reading))
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime)
    #expect(gym.run(CreateExercise(Exercise(id: fixtures.first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try fixtures.begin(gym), session = try #require(workout.session), controller = WorkoutActivityController(gym: gym)
    let offer = try #require(workout.activityOffer())
    clock.advance(ms: 30_000)
    #expect(workout.logActivityOffer(offer))
    let retained = workout.sets, before = try controller.content(session: session, offer: workout.activityOffer())
    let corrected = clock.reading(), currentOffset: Int64 = -3_600_000
    _ = try runtime.gymEngine.store.hear(.ok(try HelloResponse(json: ["serverTime": JSON(integerLiteral: corrected.wall + currentOffset), "epoch": "e", "schema": 16, "minSchema": 16])), timing: .init(send: corrected, recv: corrected))
    #expect(try runtime.storageRead { try $0.device().activeReplica.meta.serverOffsetMs } == currentOffset)
    let after = try controller.content(session: session, offer: before.state.offer)
    let shift = Double(firstOffset - currentOffset) / 1000
    #expect(after.state.startedAt == before.state.startedAt.addingTimeInterval(shift))
    #expect(after.state.lastSetAt == before.state.lastSetAt?.addingTimeInterval(shift))
    #expect(after.state.staleAt == before.state.staleAt.addingTimeInterval(shift))
    #expect(after.staleDate == after.state.staleAt && after.state.offer == before.state.offer)
    #expect(workout.session == session && workout.sets == retained)
  }

  @Test func activityPayloadRefusesAnUnreadableClockCorrection() throws {
    let fault = GymStoreFault(), runtime = try GymModelTests().runtime(failing: fault)
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime), workout = try fixtures.begin(gym)
    let session = try #require(workout.session), controller = WorkoutActivityController(gym: gym)
    let previous = try controller.content(session: session, offer: workout.activityOffer())
    fault.point.withLock { $0 = .read }
    defer { fault.point.withLock { $0 = nil } }
    #expect(throws: (any Error).self) { try controller.content(session: session, offer: previous.state.offer) }
  }

  @Test func activityOfferUsesTheOnScreenDomainCommandAndReturnsItsQueueReceipt() throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    let value = TrainingSet(id: ID(RecordID(offer.setID)), sessionId: session.id, exerciseId: fixtures.first,
                            weightKg: offer.weightKg, reps: offer.reps, completedAt: fixtures.start)
    let result = try harness.runner.run(LogWorkoutSet(value: value, session: session, previousSets: workout.sets, offer: offer))
    let receipt = try #require(result.receipt)
    #expect(committed(result) == value.id)
    #expect(receipt.ids == [value.id.record] && receipt.localIds.count == 1)
    gym.refresh(); workout.reconcile()
    #expect(workout.sets == [value])
    #expect(workout.logActivityOffer(offer) && workout.sets == [value])
  }

  @Test func repeatedOfferWritesOneSetAndEmitsOneContentFreeEvent() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), offer = try #require(workout.activityOffer())
    #expect(workout.logActivityOffer(offer))
    let retained = workout.sets, next = try #require(workout.activityOffer())
    #expect(next.setID != offer.setID)
    #expect(workout.logActivityOffer(offer) && workout.logActivityOffer(offer))
    #expect(workout.sets == retained && retained.map { $0.id.description } == [offer.setID])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.map(\.properties) } == [["surface": "activity", "moved_on": "false"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_set_logged" }.map(\.properties) } == [["screen": "workout", "outcome": "ok"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.isEmpty })
  }

  // An earlier build wrote each set's rpe into the baseline; the registry no longer declares it, so the first Log set after
  // the update still matches its workout.
  @Test func anOfferStoredWhileSetsCarriedAFieldTheyNoLongerHaveStillLogs() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), first = try #require(workout.activityOffer())
    #expect(workout.logActivityOffer(first))
    let offer = try #require(workout.activityOffer())
    var record = try #require(try workout.activityRecord())
    guard case .object(var snapshot)? = record.baseline, case .array(let sets)? = snapshot["sets"] else { Issue.record("The offer has no baseline"); return }
    snapshot["sets"] = .array(sets.map { set in
      guard case .object(var fields) = set else { return set }
      fields["rpe"] = 8
      return .object(fields)
    })
    record.baseline = .object(snapshot)
    #expect(workout.keepActivity(record))
    #expect(try workout.activityRecord()?.baseline == workout.activityBaseline)
    #expect(workout.logActivityOffer(offer))
    #expect(workout.sets.map { $0.id.description } == [first.setID, offer.setID])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.isEmpty })
  }

  @Test func staleIntentOpensTheWorkoutWithoutWriting() async throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), stale = try #require(workout.activityOffer())
    let suite = "activity-intent-" + UUID().uuidString, preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let app = try AppModel(runner: harness.runner, preferences: preferences, telemetry: recorder)
    #expect(app.gym.hideWorkout())
    let previous = WorkoutActivityIntentHandler.model
    WorkoutActivityIntentHandler.model = app
    defer { WorkoutActivityIntentHandler.model = previous }
    let answer = await WorkoutActivityIntentHandler.logSet(offer: stale, surface: .activity), said = answer.dialog(.activity)
    #expect(answer == .opened && [said.shown, said.spoken] == ["", ""], "The Live Activity's button opens the workout without a word")
    #expect(app.selectedRoom == .gym && !app.welcome && !app.gym.workoutHidden)
    #expect(app.gym.workout.isPresented && app.gym.sets.isEmpty)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
  }

  @Test(arguments: [(false, false), (false, true), (true, false), (true, true)])
  func activityOpeningDuringPendingSignInRestoresLocalWorkoutWithoutLogging(viaIntent: Bool, deferred: Bool) async throws {
    let server = JournalModelTransport(), connectivity = SwitchedConnectivity(), recorder = TelemetryRecorder()
    let initial = try LineageFlowTests().fixture(server, connectivity: connectivity, telemetry: recorder)
    let runtime = try #require(initial.runtime), id = try #require(initial.gym.startWorkout(following: ID("bench-press")))
    let initialWorkout = initial.gym.workout
    #expect(initialWorkout.logSet())
    initialWorkout.weightKg = 62.5; initialWorkout.reps = 9
    let stale = try #require(initialWorkout.activityOffer()), sets = initialWorkout.sets
    #expect(initial.gym.hideWorkout())
    let identity = server.identity(email: "activity-open-pending@example.com")
    connectivity.set(online: false)
    await #expect(throws: EngineError.unreachable) { try await runtime.gymEngine.signIn(account: identity.account, token: identity.token) }

    let app = try AppModel(runner: initial.runner, preferences: initial.preferences, runtime: runtime, telemetry: recorder)
    if deferred { app.closeSheet() }
    let workout = app.gym.workout, record = try #require(try workout.activityRecord())
    #expect(app.pendingSignIn != nil && app.signInDeferred == deferred && app.editorReadOnly == !deferred)
    #expect(!app.gym.accountTransition && app.gym.workoutHidden && !workout.isPresented)
    #expect(workout.sessionId == id && workout.sets == sets)
    #expect(workout.weightKg == 62.5 && workout.reps == 9)
    #expect(!workout.activityIdentityResolved && workout.activityOffer() == nil)
    if viaIntent {
      let previous = WorkoutActivityIntentHandler.model
      WorkoutActivityIntentHandler.model = app
      defer { WorkoutActivityIntentHandler.model = previous }
      #expect(await WorkoutActivityIntentHandler.logSet(offer: stale, surface: .activity) == .opened)
    } else {
      app.openActivityWorkout()
      #expect(!workout.logActivityOffer(stale))
    }
    #expect(app.selectedRoom == .gym && !app.welcome && !app.gym.workoutHidden && workout.isPresented)
    #expect(workout.sessionId == id && workout.sets == sets && !workout.sets.contains { $0.id.description == stale.setID })
    #expect(workout.weightKg == 62.5 && workout.reps == 9)
    #expect(try workout.activityRecord() == record)
    #expect(!workout.activityIdentityResolved && workout.activityOffer() == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.isEmpty })
  }

  @Test(arguments: ["movement", "load", "reps", "session", "set"])
  func domainCommandCannotBypassTheExactDurableOffer(field: String) throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    let attempted = TrainingSet(id: field == "set" ? gym.runner.mint(TrainingSet.self) : ID(RecordID(offer.setID)),
      sessionId: field == "session" ? gym.runner.mint(Session.self) : session.id,
      exerciseId: field == "movement" ? fixtures.second : fixtures.first,
      weightKg: field == "load" ? offer.weightKg + 1 : offer.weightKg,
      reps: field == "reps" ? offer.reps + 1 : offer.reps, completedAt: fixtures.start)
    let result = try harness.runner.run(LogWorkoutSet(value: attempted, session: session, previousSets: workout.sets, offer: offer))
    #expect(result.refusal == .stale(session.id.ref, .predicted) && result.receipt == nil)
    #expect(try harness.stored(TrainingSet.self).isEmpty)
    #expect(try harness.drawn(TrainingSet.self).isEmpty)
    #expect(try workout.activityRecord()?.offer == offer)
  }

  @Test(arguments: ["movement", "load", "reps", "session", "owner", "set"])
  func staleOfferFieldsWriteNothingAndEmitContentFreeRefusal(field: String) throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), current = try #require(workout.activityOffer())
    let stale = WorkoutActivityOffer(ownerID: field == "owner" ? "other-owner" : current.ownerID,
      sessionID: field == "session" ? "other-session" : current.sessionID,
      movementID: field == "movement" ? fixtures.second.description : current.movementID,
      weightKg: field == "load" ? current.weightKg + 1 : current.weightKg,
      reps: field == "reps" ? current.reps + 1 : current.reps,
      setID: field == "set" ? gym.runner.mint(TrainingSet.self).description : current.setID)
    #expect(!workout.logActivityOffer(stale))
    #expect(workout.sets.isEmpty && workout.activityOffer() == current)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.isEmpty })
  }

  @Test(arguments: ["movement", "load", "reps"])
  func changedRackInvalidatesThePersistedOffer(field: String) throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), stale = try #require(workout.activityOffer())
    switch field {
    case "movement": workout.add(fixtures.second); workout.select(fixtures.second)
    case "load": workout.weightKg += 1
    default: workout.reps += 1
    }
    #expect(!workout.logActivityOffer(stale) && workout.sets.isEmpty)
    let current = try #require(workout.activityOffer())
    #expect(current != stale && current.setID != stale.setID)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
  }

  @Test func offerFromThePreviousSessionCannotLogIntoTheNewWorkout() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), stale = try #require(workout.activityOffer())
    #expect(gym.run(FinishSession(id: try #require(workout.sessionId)))?.receipt != nil)
    let replacement = try fixtures.begin(gym)
    #expect(replacement.sessionId?.description != stale.sessionID)
    #expect(!replacement.logActivityOffer(stale) && gym.sets.isEmpty)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
  }

  @Test func otherPhoneHasNoLocalOwnerOrOfferedAction() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), other = harness.device()
    harness.sync()
    let otherGym = GymModel(runner: other.runner, aiServices: .answered(on: [])), restored = otherGym.workout
    #expect(restored.sessionId == workout.sessionId && restored.session?.isOpen == true)
    #expect(try restored.activityRecord() == nil)
    #expect(restored.activityOffer() == nil && !restored.logActivityOffer(offer))
    #expect(try other.stored(TrainingSet.self).isEmpty)
  }

  @Test func explicitRestoreOnAnotherPhoneCreatesOnlyItsCurrentWorkoutAuthority() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false), workout = try fixtures.begin(gym)
    let old = try #require(workout.activityOffer()), sessionID = try #require(workout.sessionId)
    let other = harness.device()
    harness.sync()
    let otherGym = GymModel(runner: other.runner, aiServices: .answered(on: [])), restored = otherGym.workout
    otherGym.refresh(); restored.reconcile()
    #expect(restored.sessionId == sessionID && restored.selected == fixtures.first)
    #expect(try restored.activityRecord() == nil)
    #expect(restored.activityOffer() == nil && !restored.logActivityOffer(old))
    #expect(otherGym.restoreWorkout())
    let authority = try #require(try restored.activityRecord())
    #expect(authority.sessionID == sessionID.description && authority.ownerID != old.ownerID && !authority.anonymous)
    #expect(authority.replica == (try other.runner.read(Gym.scope) { $0.replica }))
    #expect(authority.offer == nil)
    let current = try #require(restored.activityOffer())
    #expect(current.ownerID == authority.ownerID && current.sessionID == old.sessionID && current.setID != old.setID)
    #expect(!restored.logActivityOffer(old) && restored.sets.isEmpty && restored.activityOffer() == current)
    #expect(restored.logActivityOffer(current))
    #expect(restored.sets.map(\.id.description) == [current.setID] && restored.sets.map(\.sessionId) == [sessionID])
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.sets.map(\.id.description) == [current.setID] && workout.sets.map(\.sessionId) == [sessionID])
    #expect(try harness.notices(GymRefusal.self).isEmpty)
  }

  @Test(arguments: ["session", "replica", "anonymous", "finished"])
  func explicitRestoreRefusesChangedSessionOrOwnership(field: String) throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let sessionID = try #require(workout.sessionId), replica = try harness.runner.read(Gym.scope) { $0.replica }
    _ = try #require(workout.activityOffer())
    if field == "finished" { #expect(gym.run(FinishSession(id: sessionID))?.receipt != nil) }
    let before = try harness.runner.read(Gym.scope) { try $0.device(WorkoutActivityRecord.key) }
    let requestedID = field == "session" ? gym.runner.mint(Session.self) : sessionID
    let result = try harness.runner.run(RestoreWorkoutActivity(sessionID: requestedID,
      replica: field == "replica" ? "different-replica" : replica, anonymous: field == "anonymous" ? false : true))
    #expect(result.refusal == .stale(requestedID.ref, .predicted) && result.receipt == nil)
    #expect(try harness.runner.read(Gym.scope) { try $0.device(WorkoutActivityRecord.key) } == before)
    #expect(try harness.stored(TrainingSet.self).isEmpty)
  }

  @Test func failedExplicitRestoreDoesNotCreateAuthorityUntilRetried() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(anonymous: false)
    _ = try fixtures.begin(gym)
    let other = harness.device()
    harness.sync()
    let otherGym = GymModel(runner: other.runner, aiServices: .answered(on: []), telemetry: recorder), restored = otherGym.workout
    #expect(try restored.activityRecord() == nil && restored.activityOffer() == nil)
    other.failNextCommit()
    #expect(!otherGym.restoreWorkout())
    #expect(otherGym.error == "Gym could not restore this workout. Try again.")
    #expect(try restored.activityRecord() == nil && restored.activityOffer() == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } == [["operation": "gym_activity_update", "failure_kind": "storage"]])
    otherGym.refresh(); restored.reconcile()
    #expect(try restored.activityRecord() == nil)
    #expect(otherGym.restoreWorkout())
    #expect(try restored.activityRecord()?.sessionID == gym.openSession?.id.description)
    #expect(restored.activityOffer()?.sessionID == gym.openSession?.id.description && restored.sets.isEmpty)
  }

  @Test func explicitRestoreClearsManualDismissalAndPreservesTheCurrentDraft() throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    workout.weightKg = 62.5; workout.reps = 9
    let offer = try #require(workout.activityOffer())
    var record = try #require(try workout.activityRecord())
    record.dismissed = true; record.activityID = "previous-system-activity"
    #expect(workout.keepActivity(record))
    workout.restore()
    #expect(try workout.activityRecord() == record)
    #expect(gym.restoreWorkout())
    record.dismissed = false; record.activityID = nil
    #expect(try workout.activityRecord() == record && workout.activityOffer() == offer)
    #expect(workout.weightKg == 62.5 && workout.reps == 9 && workout.sets.isEmpty)
  }

  @Test(arguments: [(false, false), (true, false), (true, true)])
  func accountChangeEndsBeforeDormancyAndPreservesManualDismissal(systemActivityGone: Bool, alreadyDismissed: Bool) async throws {
    let transport = JournalModelTransport(), owner = transport.identity(email: "activity-owner@example.com")
    let directory = FileManager.default.temporaryDirectory.appending(path: "activity-owner-" + UUID().uuidString)
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-server", "https://gym.invalid"], bundle: .tests),
      directory: directory, service: "works.windmill.activity-test." + UUID().uuidString, transports: GivenTransports(shared: transport))
    defer { try? runtime.gymEngine.tokens.delete(for: owner.account) }
    #expect(try await runtime.gymEngine.signIn(account: owner.account, token: owner.token).isComplete)
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime)
    _ = try #require(gym.startWorkout(following: ID("back-squat")))
    let workout = gym.workout, replica = try runtime.gymEngine.activeReplica()
    gym.startWorkoutActivity()
    var record = try #require(try workout.activityRecord())
    record.activityID = systemActivityGone ? "previous-system-activity" : nil; record.dismissed = alreadyDismissed
    #expect(workout.keepActivity(record))
    gym.accountChanging = true
    let cancelled = try await runtime.gymEngine.signOut()
    #expect(try workout.activityRecord()?.activityID == nil)
    #expect(try workout.activityRecord()?.dismissed == (systemActivityGone || alreadyDismissed))
    await cancelled.cancel()
    #expect(try runtime.gymEngine.activeReplica() == replica)
    let signOut = try await runtime.gymEngine.signOut()
    _ = try await signOut.finish(.keep)
    #expect(try await runtime.gymEngine.signIn(account: owner.account, token: owner.token).isComplete)
    gym.refresh(); workout.reconcile()
    #expect(try runtime.gymEngine.activeReplica() == replica)
    #expect(try workout.activityRecord()?.activityID == nil)
    #expect(try workout.activityRecord()?.dismissed == (systemActivityGone || alreadyDismissed))
    #expect(try workout.activityRecord()?.sessionID == record.sessionID)
  }

  // A workout begun while the app was out of sight, as a start from the icon's long press begins it, has no card: the return
  // asks for one. The system may refuse a test's simulator a card, so what is pinned is the asking.
  @Test func aReturnAsksForTheWorkoutsCard() async throws {
    let app = try LineageFlowTests().fixture(JournalModelTransport()), gym = app.gym
    gym.startWorkoutActivity()
    let card = try #require(gym.existingWorkoutActivity)
    let isIdle = { card.task == nil && !card.reconciling }

    app.scenePhaseChanged(.background)
    _ = try #require(gym.startWorkout(following: ID("bench-press")))
    #expect(await WorkoutStateTests.until(isIdle))

    app.scenePhaseChanged(.active)
    let isAsked = card.task != nil

    #expect(await WorkoutStateTests.until(isIdle))
    await card.end()
    #expect(isAsked)
  }

  @Test func backupRestorationCannotEraseAnUnobservedSystemDismissal() async throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    var record = try #require(try workout.activityRecord())
    record.activityID = "dismissed-while-app-was-stopped"
    #expect(workout.keepActivity(record))
    gym.accountChanging = true
    await WorkoutActivityController(gym: gym).reconcile()
    #expect(try workout.activityRecord()?.dismissed == true)
    #expect(try workout.activityRecord()?.activityID == nil)
  }

  @Test func anonymousAdoptionOnTheSameReplicaRevokesTheOfferUntilExplicitRestore() async throws {
    let fault = WorkoutFaultTransport(), owner = fault.model.identity(email: "activity-adoption@example.com")
    let accountRuntime = try GymModelTests().runtime(transport: fault.model)
    #expect(try await accountRuntime.gymEngine.signIn(account: owner.account, token: owner.token).isComplete)
    let accountGym = GymModel(runner: accountRuntime.runner, aiServices: .answered(on: []), runtime: accountRuntime)
    #expect(accountGym.run(SaveNoteCall(Note(id: accountGym.runner.mint(Note.self), title: "Account note")))?.receipt != nil)
    await accountRuntime.gymEngine.flushOnLeave()

    let runtime = try WorkoutStateTests.faultRuntime(fault), recorder = TelemetryRecorder()
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime, telemetry: recorder)
    _ = try #require(gym.startWorkout(following: ID("back-squat")))
    let workout = gym.workout
    let old = try #require(workout.activityOffer()), replica = try runtime.gymEngine.activeReplica()
    #expect(gym.isAnonymous && workout.sets.isEmpty)
    let signIn = try await runtime.gymEngine.signIn(account: owner.account, token: owner.token)
    #expect(!signIn.isComplete && signIn.decisions.map(\.product) == ["gym"])
    #expect(!gym.accountTransition && !workout.activityIdentityResolved)
    #expect(workout.activityOffer() == nil && !workout.logActivityOffer(old) && workout.sets.isEmpty)
    try await signIn.complete(["gym": .add])
    gym.refresh(); workout.reconcile()
    #expect(signIn.isComplete && gym.account == owner.account && !gym.isAnonymous)
    #expect(try runtime.gymEngine.activeReplica() == replica)
    #expect(workout.sessionId?.description == old.sessionID && workout.session?.isOpen == true)
    #expect(try workout.activityRecord() == nil)
    #expect(workout.activityOffer() == nil && !workout.logActivityOffer(old) && workout.sets.isEmpty)
    #expect(gym.restoreWorkout())
    let restored = try #require(workout.activityOffer())
    #expect(restored.sessionID == old.sessionID && restored.ownerID != old.ownerID && restored.setID != old.setID)
    #expect(!workout.logActivityOffer(old) && workout.sets.isEmpty)
    #expect(workout.activityOffer() == restored)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"], ["surface": "activity", "outcome": "refused"], ["surface": "activity", "outcome": "refused"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.isEmpty })
  }

  @Test(arguments: [false, true])
  func pendingAdoptionKeepsForegroundLoggingAndRestoreLocal(deferred: Bool) async throws {
    let server = JournalModelTransport(), remote = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "activity-pending-adoption@example.com")
    try await remote.signIn(identity)
    let accountWorkout = try #require(remote.gym.startWorkout(following: ID("bench-press")))
    await remote.runtime?.gymEngine.start()
    try await AppModelTests().workoutSettled(remote, accountWorkout)
    let connectivity = SwitchedConnectivity()
    let local = try LineageFlowTests().fixture(server, seed: 122, connectivity: connectivity)
    defer { remote.gym.stop(); local.gym.stop() }
    let id = try #require(local.gym.startWorkout(following: ID("bench-press"))), workout = local.gym.workout
    #expect(workout.logSet())
    let original = workout.sets, stale = try #require(workout.activityOffer())
    try await local.signIn(server.identity(email: identity.email))
    #expect(local.pendingAdoptions.map(\.product) == ["gym"])
    if deferred { local.closeSheet() }
    connectivity.set(online: false)
    workout.reconcile()
    #expect(!local.gym.accountTransition && workout.canLog)
    #expect(!workout.activityIdentityResolved && workout.activityOffer() == nil)
    #expect(!workout.logActivityOffer(stale) && workout.sets == original)
    workout.weightKg = 62.5; workout.reps = 9
    #expect(workout.flushRack())
    let coldGym = GymModel(runner: local.runner, aiServices: .answered(on: []), runtime: local.runtime), cold = coldGym.workout
    #expect(cold.weightKg == 62.5 && cold.reps == 9)
    #expect(cold.activityOffer() == nil && !cold.logActivityOffer(stale))
    #expect(workout.logSet())
    let retained = workout.sets
    #expect(retained.count == 2 && retained.first == original.first)
    #expect(retained.last?.weightKg == 62.5 && retained.last?.reps == 9)
    #expect(local.gym.hideWorkout() && local.gym.workoutHidden)
    #expect(local.gym.restoreWorkout() && !local.gym.workoutHidden && workout.isPresented)
    #expect(workout.sets == retained && !workout.logActivityOffer(stale))

    connectivity.set(online: true)
    await local.retryAuthenticatedSignIn()
    await local.adopt(.add, asked: local.pendingAdoptions)
    #expect(local.account == nil && local.adoptionCounts[.gym]?["set"] == 2)
    for _ in 0..<3 where !local.pendingAdoptions.isEmpty { await local.adopt(.add, asked: local.pendingAdoptions) }
    #expect(local.account == identity.account)
    await local.runtime?.gymEngine.start()
    #expect(await WorkoutStateTests.until {
      local.refresh()
      return local.gym.openSession?.id == accountWorkout && local.gym.adoptionWorkouts.contains { $0.session.id == id }
    })
    let backup = try #require(local.gym.adoptionWorkouts.first { $0.session.id == id })
    #expect(Set(backup.sets.map(\.id)) == Set(retained.map(\.id)))
    local.gym.keepAdoptedWorkout(id)
    try await AppModelTests().workoutSettled(local, id)
    #expect(await WorkoutStateTests.until { local.refresh(); return local.gym.adoptionWorkouts.isEmpty })
    let recovered = local.gym.sets.filter { $0.sessionId == id }
    #expect(Set(recovered.map(\.id)) == Set(retained.map(\.id)))
    for set in retained { #expect(recovered.first { $0.id == set.id }?.fields == set.fields) }
  }

  @Test func setDeletedDuringPendingAdoptionStaysDeletedThroughTheRecoverySnapshot() async throws {
    let server = JournalModelTransport(), remote = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "activity-pending-delete@example.com")
    try await remote.signIn(identity)
    let accountWorkout = try #require(remote.gym.startWorkout(following: ID("bench-press")))
    await remote.runtime?.gymEngine.start()
    try await AppModelTests().workoutSettled(remote, accountWorkout)
    let local = try LineageFlowTests().fixture(server, seed: 124)
    defer { remote.gym.stop(); local.gym.stop() }
    let id = try #require(local.gym.startWorkout(following: ID("bench-press"))), workout = local.gym.workout
    #expect(workout.logSet()); #expect(workout.logSet())
    let deleted = try #require(workout.sets.first)
    try await local.signIn(server.identity(email: identity.email))
    #expect(local.pendingAdoptions.map(\.product) == ["gym"])
    #expect(local.gym.run(DeleteSet(deleted.id))?.receipt != nil)
    workout.reconcile()
    let retained = workout.sets
    #expect(retained.count == 1 && !retained.contains { $0.id == deleted.id })
    for _ in 0..<4 where !local.pendingAdoptions.isEmpty { await local.adopt(.add, asked: local.pendingAdoptions) }
    #expect(local.account == identity.account)
    #expect(!local.gym.sets.contains { $0.id == deleted.id })
    await local.runtime?.gymEngine.start()
    #expect(await WorkoutStateTests.until {
      local.refresh()
      return local.gym.openSession?.id == accountWorkout && local.gym.adoptionWorkouts.contains { $0.session.id == id }
    })
    let backup = try #require(local.gym.adoptionWorkouts.first { $0.session.id == id })
    #expect(backup.sets == retained)
    local.gym.keepAdoptedWorkout(id)
    try await AppModelTests().workoutSettled(local, id)
    #expect(await WorkoutStateTests.until { local.refresh(); return local.gym.adoptionWorkouts.isEmpty })
    #expect(local.gym.sets.filter { $0.sessionId == id }.map(\.id) == retained.map(\.id))
  }

  @Test(arguments: ["append", "correct", "delete"])
  func localChangesDuringHelloSurviveAutomaticBindAndRemoteWorkoutConflict(change: String) async throws {
    let server = JournalModelTransport(), remote = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "activity-auto-bind@example.com")
    try await remote.signIn(identity)
    let delayed = CapturedWorkoutHelloTransport(base: server)
    let local = try LineageFlowTests().fixture(server, syncTransport: delayed, seed: 123)
    defer { remote.gym.stop(); local.gym.stop() }
    let id = try #require(local.gym.startWorkout(following: ID("bench-press"))), workout = local.gym.workout
    #expect(workout.logSet()); #expect(workout.logSet())
    let first = try #require(workout.sets.first)
    let signIn = Task { try await local.signIn(identity) }
    await delayed.gate.untilWaiting()
    switch change {
    case "append":
      workout.weightKg = 62.5; workout.reps = 9
      #expect(workout.logSet())
    case "correct":
      var corrected = first; corrected.weightKg = 82.5; corrected.reps = 8
      #expect(local.gym.run(CorrectSet(corrected))?.receipt != nil)
    default:
      #expect(local.gym.run(DeleteSet(first.id))?.receipt != nil)
    }
    workout.reconcile()
    let retained = workout.sets
    let accountWorkout = try #require(remote.gym.startWorkout(following: ID("bench-press")))
    await remote.runtime?.gymEngine.start()
    try await AppModelTests().workoutSettled(remote, accountWorkout)
    await delayed.gate.release(); try await signIn.value
    #expect(local.account == identity.account && local.pendingAdoptions.isEmpty)
    await local.runtime?.gymEngine.start()
    #expect(await WorkoutStateTests.until {
      local.refresh()
      return local.gym.openSession?.id == accountWorkout && local.gym.adoptionWorkouts.contains { $0.session.id == id }
    })
    let backup = try #require(local.gym.adoptionWorkouts.first { $0.session.id == id })
    #expect(Set(backup.sets.map(\.id)) == Set(retained.map(\.id)))
    for set in retained { #expect(backup.sets.first { $0.id == set.id }?.fields == set.fields) }
    local.gym.keepAdoptedWorkout(id)
    try await AppModelTests().workoutSettled(local, id)
    #expect(await WorkoutStateTests.until { local.refresh(); return local.gym.adoptionWorkouts.isEmpty })
    let recovered = local.gym.sets.filter { $0.sessionId == id }
    #expect(Set(recovered.map(\.id)) == Set(retained.map(\.id)))
    for set in retained { #expect(recovered.first { $0.id == set.id }?.fields == set.fields) }
  }

  @Test func failedRecoverySnapshotAbortsBindAndReleasesTraining() async throws {
    let server = JournalModelTransport(), delayed = CapturedWorkoutHelloTransport(base: server)
    let fault = GymStoreFault(), telemetry = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, syncTransport: delayed, crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw AppFailure(message: "private recovery snapshot detail") }
    }, telemetry: telemetry)
    let runtime = try #require(model.runtime), originalReplica = try runtime.gymEngine.activeReplica()
    _ = try #require(model.gym.startWorkout(following: ID("bench-press")))
    let workout = model.gym.workout
    #expect(workout.logSet())
    let identity = server.identity(email: "activity-capture-failure@example.com")
    let signingIn = Task { try await model.signIn(identity) }
    await delayed.gate.untilWaiting()
    #expect(!model.gym.accountTransition && workout.logSet())
    let retained = workout.sets
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    await delayed.gate.release()
    await #expect(throws: (any Error).self) { try await signingIn.value }
    fault.point.withLock { $0 = nil }
    model.refresh(); workout.reconcile()
    #expect(model.account == nil && model.gym.isAnonymous)
    #expect(try runtime.gymEngine.activeReplica() == originalReplica)
    #expect(try runtime.storageRead { try $0.device().meta.pendingSignIn } == identity.account)
    #expect(!model.gym.accountTransition && !model.gym.replicaChanging && runtime.gymBinding.seatChanges == 0)
    #expect(workout.sets == retained && workout.logSet())
    let failures = telemetry.entries.withLock { $0.filter { $0.name == "client_error" && $0.properties["operation"] == "gym_action" } }
    #expect(failures.map(\.properties) == [["operation": "gym_action", "failure_kind": "storage"]])
    try await model.signIn(identity)
    #expect(model.account == identity.account && !model.gym.accountTransition)
    #expect(workout.sets.count == retained.count + 1)
  }

  @Test(arguments: [false, true])
  func cancelledBindReleasesTrainingWithoutClearingTheAccountGuard(accountGuard: Bool) async throws {
    let server = JournalModelTransport(), gate = WorkoutSeatGate()
    let model = try LineageFlowTests().fixture(server, bindings: [gate])
    let runtime = try #require(model.runtime), originalReplica = try runtime.gymEngine.activeReplica()
    _ = try #require(model.gym.startWorkout(following: ID("bench-press")))
    let workout = model.gym.workout
    #expect(workout.logSet())
    let retained = workout.sets, identity = server.identity(email: "activity-capture-cancel@example.com")
    let signingIn = Task { try await model.signIn(identity) }
    await gate.gate.untilWaiting()
    #expect(model.gym.replicaChanging && model.gym.accountTransition && !workout.canLog)
    model.gym.accountChanging = accountGuard
    signingIn.cancel(); await gate.gate.release()
    await #expect(throws: CancellationError.self) { try await signingIn.value }
    model.refresh(); workout.reconcile()
    #expect(model.account == nil && model.gym.isAnonymous && workout.sets == retained)
    #expect(try runtime.gymEngine.activeReplica() == originalReplica)
    #expect(!model.gym.replicaChanging && runtime.gymBinding.seatChanges == 0)
    #expect(model.gym.accountTransition == accountGuard)
    model.gym.accountChanging = false
    #expect(workout.canLog && workout.logSet())
  }

  @Test func dismissedRecordSurvivesColdRestoreAndRackUpdatesUntilANewWorkout() throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let first = try #require(workout.activityOffer())
    var dismissed = try #require(try workout.activityRecord())
    dismissed.dismissed = true; dismissed.activityID = nil
    #expect(workout.keepActivity(dismissed))
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: [])), restored = reopened.workout
    #expect(try restored.activityRecord() == dismissed)
    restored.weightKg += 5
    let next = try #require(restored.activityOffer())
    #expect(next.setID != first.setID)
    restored.restore()
    let retained = try #require(try restored.activityRecord())
    #expect(retained.dismissed && retained.activityID == nil && retained.offer == next)
    #expect(reopened.run(FinishSession(id: try #require(restored.sessionId)))?.receipt != nil)
    let fresh = try fixtures.begin(reopened), freshRecord = try #require(try fresh.activityRecord())
    #expect(!freshRecord.dismissed && freshRecord.activityID == nil && freshRecord.ownerID != dismissed.ownerID)
  }

  @Test(arguments: [false, true])
  func fourHourStaleDateHasNoOfferAndRefusesTheDisplayedAction(afterSet: Bool) throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym)
    if afterSet { harness.advance(ms: 10_000); #expect(workout.logSet()) }
    let stale = try #require(workout.activityOffer()), retained = workout.sets
    harness.advance(ms: SessionRules.staleAfterMs - 1); gym.refresh(); workout.reconcile()
    #expect(workout.activityOffer() == stale)
    harness.advance(ms: 1); gym.refresh(); workout.reconcile()
    #expect(workout.activityOffer() == nil && !workout.logActivityOffer(stale))
    #expect(workout.sets == retained && workout.session?.closedBy == "stale")
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_offer_refused" }.map(\.properties) } == [["surface": "activity", "outcome": "refused"]])
  }

  @Test func queuedFinishHasNoOfferedAction() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false), workout = try fixtures.begin(gym)
    harness.sync(); gym.refresh(); workout.reconcile()
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    #expect(gym.run(WorkoutStateTests.UnpredictedFinish(id: session.id))?.receipt != nil)
    workout.reconcile()
    #expect(workout.finishQueued && workout.session?.isOpen == true)
    #expect(workout.activityOffer() == nil && !workout.logActivityOffer(offer) && workout.sets.isEmpty)
  }

  @Test func activityReconciliationCannotReopenADismissedFinishReceipt() async throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer())
    #expect(workout.logSet())
    workout.finish()
    #expect(workout.receipt != nil && gym.openSession == nil)
    workout.closeReceipt(); workout.handoff = nil
    workout.finishQueued = true
    await WorkoutActivityController(gym: gym).reconcile()
    #expect(workout.receipt == nil && workout.handoff == nil && !workout.isPresented)
    #expect(!workout.logActivityOffer(offer))
    #expect(workout.receipt == nil && workout.handoff == nil && !workout.isPresented)
  }

  // Log set on the Lock Screen, pressed once its workout was discarded, logs nothing and brings nothing back.
  @Test func aDiscardedWorkoutTakesItsOfferWithIt() async throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), id = try #require(workout.sessionId)

    workout.discard(id)
    await WorkoutActivityController(gym: gym).reconcile()

    #expect(!workout.logActivityOffer(offer))
    #expect(workout.receipt == nil && !workout.isPresented && gym.openSession == nil && gym.sets.isEmpty)
  }

  @Test func hiddenWorkoutHasNoOfferedActionUntilRestore() throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer())
    #expect(gym.hideWorkout())
    #expect(workout.activityOffer() == nil && !workout.logActivityOffer(offer) && workout.sets.isEmpty)
    #expect(gym.restoreWorkout() && workout.activityOffer()?.setID != offer.setID)
  }

  @Test(arguments: ["editing", "paging", "identity", "read", "weight", "reps"])
  func unresolvedOrInvalidDraftHasNoOfferedAction(state: String) throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer())
    switch state {
    case "editing": workout.wheelOpen = true
    case "paging": workout.paging = true
    case "identity": gym.accountChanging = true
    case "read": gym.readFailed = true
    case "weight": workout.weightKg = .nan
    default: workout.reps = 0
    }
    #expect(workout.activityOffer() == nil)
    if state != "read" { #expect(!workout.logActivityOffer(offer)) }
    #expect(workout.sets.isEmpty)
  }

  @Test func changedDomainSnapshotHasNoOfferUntilReconciledAndRefusesOldAction() throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    let concurrent = fixtures.value(gym, session: session, weight: 90)
    #expect(gym.run(AppendSet(concurrent))?.receipt != nil)
    #expect(workout.activityOffer() == nil)
    #expect(!workout.logActivityOffer(offer) && workout.sets == [concurrent])
    #expect(workout.activityOffer()?.setID != offer.setID)
  }

  @Test func coldRestorePreservesTheDurableDraftAndReplayIdentity() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym)
    workout.weightKg = 62.5; workout.reps = 9
    let offer = try #require(workout.activityOffer())
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []), telemetry: recorder), restored = reopened.workout
    #expect(restored.weightKg == 62.5 && restored.reps == 9)
    #expect(restored.activityOffer() == offer)
    #expect(restored.logActivityOffer(offer))
    let retained = restored.sets
    let secondReopen = GymModel(runner: harness.runner, aiServices: .answered(on: []), telemetry: recorder)
    #expect(secondReopen.workout.logActivityOffer(offer) && secondReopen.workout.sets == retained)
    #expect(retained.map { $0.id.description } == [offer.setID])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.map(\.properties) } == [["surface": "activity", "moved_on": "false"]])
  }

  @Test func enteringTheKeypadDurablyRevokesTheOfferBeforeProcessExit() throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer())
    workout.wheelOpen = true
    #expect(try workout.activityRecord()?.offer == nil)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: [])), restored = reopened.workout
    #expect(!restored.logActivityOffer(offer) && restored.sets.isEmpty)
    #expect(restored.activityOffer()?.setID != offer.setID)
  }

  // Typing revokes the offer; the land writes the rack with the offer on it, in one write, and the next read mints nothing.
  @Test func aTypedLoadLandsWithItsOfferInTheRacksOneWrite() throws {
    let (_, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let before = try #require(workout.activityOffer())
    workout.typingLoad = true
    #expect(workout.rackEditing)
    #expect(try workout.activityRecord()?.offer == nil)
    workout.typeLoad(123)
    workout.typingLoad = false
    let landed = try #require(try workout.activityRecord()?.offer)
    #expect(!workout.rackEditing && landed.weightKg == 123 && landed.setID != before.setID)
    #expect(workout.activityOffer() == landed)
    #expect(try workout.activityRecord()?.offer == landed)
  }

  @Test func onScreenLogReplaysTheSameOfferedSetWithoutASecondWriter() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), offer = try #require(workout.activityOffer())
    #expect(workout.logSet())
    let retained = workout.sets
    #expect(retained.map { $0.id.description } == [offer.setID])
    #expect(workout.logActivityOffer(offer) && workout.sets == retained)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.isEmpty })
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_set_logged" }.count } == 1)
  }

  @Test func failedOfferPersistenceShowsNoActionAndCannotReplayThePreviousDraft() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), previous = try #require(workout.activityOffer())
    workout.wheelOpen = true
    workout.weightKg = 65
    #expect(workout.flushRack())
    workout.wheelOpen = false
    harness.failNextCommit()
    #expect(workout.activityOffer() == nil && workout.sets.isEmpty)
    #expect(try workout.activityRecord()?.offer == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } == [["operation": "gym_activity_update", "failure_kind": "storage"]])
    #expect(!workout.logActivityOffer(previous) && workout.sets.isEmpty)
    let current = try #require(workout.activityOffer())
    #expect(current.weightKg == 65 && current.setID != previous.setID)
  }

  @Test func failedSetCommitRetainsThePremintedIdentityForRetry() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym), offer = try #require(workout.activityOffer())
    harness.failNextCommit()
    #expect(!workout.logActivityOffer(offer) && workout.sets.isEmpty)
    #expect(workout.activityOffer() == offer)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.isEmpty })
    #expect(workout.logActivityOffer(offer) && workout.sets.map { $0.id.description } == [offer.setID])
  }

  @Test func domainCommandRefusesAStoredOfferAgainstAChangedTrainingBaseline() throws {
    let (harness, gym) = try fixtures.fixture(), workout = try fixtures.begin(gym)
    let offer = try #require(workout.activityOffer()), session = try #require(workout.session)
    let concurrent = fixtures.value(gym, session: session, weight: 90)
    #expect(gym.run(AppendSet(concurrent))?.receipt != nil)
    let attempted = TrainingSet(id: ID(RecordID(offer.setID)), sessionId: session.id, exerciseId: fixtures.first,
      weightKg: offer.weightKg, reps: offer.reps, completedAt: fixtures.start)
    let result = try harness.runner.run(LogWorkoutSet(value: attempted, session: session, previousSets: workout.sets, offer: offer))
    #expect(result.refusal == .stale(session.id.ref, .predicted) && result.receipt == nil)
    #expect(try harness.drawn(TrainingSet.self) == [concurrent])
    #expect(try workout.activityRecord()?.offer == offer)
  }

  @Test func routineRevisionChangesPreserveTheFrozenPlanActivityOffer() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false)
    #expect(gym.run(CreateExercise(Exercise(id: fixtures.second, name: "Workout second", pattern: "hinge", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let created = try fixtures.routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    harness.sync(); gym.refresh()
    let plan = try #require(gym.routines.first { $0.id == created.id })
    let workout = try fixtures.begin(gym, routine: plan)
    harness.sync(); gym.refresh(); workout.reconcile()
    let offer = try #require(workout.activityOffer()), frozen = try #require(workout.session?.plan)
    let other = harness.device()
    harness.sync()
    let remote = GymModel(runner: other.runner, aiServices: .answered(on: []))
    var edit = Draft(opening: try #require(remote.routines.first { $0.id == plan.id }))
    edit.current.entries[0].sets = [SetTarget(reps: 9, weightKg: 45)]
    #expect(saved(remote.save(&edit)))
    harness.sync(); gym.refresh(); workout.reconcile()
    let current = try #require(gym.routines.first { $0.id == plan.id })
    #expect(current.revision == 2 && current.entries == edit.current.entries)
    #expect(workout.activityOffer() == offer && offer.weightKg == 40 && offer.reps == 5)
    #expect(workout.logActivityOffer(offer))
    #expect(workout.sets.map(\.weightKg) == [40] && workout.sets.map(\.reps) == [5])
    #expect(workout.session?.plan == frozen && gym.routines.first { $0.id == plan.id } == current)
  }

  @Test func aSetAboveThePlanLeavesTheNextMovementsOfferOpen() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false)
    #expect(gym.run(CreateExercise(Exercise(id: fixtures.second, name: "Workout second", pattern: "hinge", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let created = try fixtures.routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)])
    harness.sync(); gym.refresh()
    let plan = try #require(gym.routines.first { $0.id == created.id })
    let workout = try fixtures.begin(gym, routine: plan)
    harness.sync(); gym.refresh(); workout.reconcile()
    workout.weightKg = 50
    let heavier = try #require(workout.activityOffer())
    #expect(workout.logActivityOffer(heavier) && workout.selected == fixtures.second)
    let next = try #require(workout.activityOffer())
    #expect(next.movementID == fixtures.second.description && next.setID != heavier.setID)
    #expect(workout.logActivityOffer(next))
    #expect(workout.sets.map(\.exerciseId) == [fixtures.first, fixtures.second])
    #expect(gym.routines.first { $0.id == plan.id } == plan)
  }

  func setLoggedEvents(_ recorder: TelemetryRecorder) -> [[String: String]] {
    recorder.entries.withLock { $0.filter { $0.name == "gym_activity_set_logged" }.map(\.properties) }
  }

  // The set that completes a movement's plan from outside the app moves the rack on to the next movement, in the same
  // save, and the card offers that movement's first set; a set short of the plan leaves the rack where it stands.
  @Test func aSetFromOutsideThatCompletesItsPlanMovesTheRackOn() throws {
    let recorder = TelemetryRecorder(), (harness, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym, routine: try fixtures.routine(gym, planning: [1, 2, 0]))
    let session = try #require(workout.session), controller = WorkoutActivityController(gym: gym)
    #expect(workout.selected == fixtures.first)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())))
    #expect(workout.selected == fixtures.second && GymModel(runner: harness.runner, aiServices: .answered(on: [])).workout.selected == fixtures.second)
    let next = try #require(workout.activityOffer()), card = try controller.content(session: session, offer: next).state
    let name = try #require(gym.catalogue.find(fixtures.second)?.name)
    #expect([card.movement, card.load, card.place, card.effort] == [name, "60 kg", "Set 1 of 2", "60 × 5"])
    #expect(next.movementID == fixtures.second.description && card.offer == next)
    #expect(workout.logActivityOffer(next) && workout.selected == fixtures.second)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())) && workout.selected == fixtures.third)
    #expect(workout.sets.map(\.exerciseId) == [fixtures.first, fixtures.second, fixtures.second])
    #expect(setLoggedEvents(recorder) == [["surface": "activity", "moved_on": "true"], ["surface": "activity", "moved_on": "false"],
                                          ["surface": "activity", "moved_on": "true"]])
  }

  // The rack moves on past movements already done to the next one waiting, from the top again past the end, and stays
  // when none waits; a set logged in the app, or one past the plan, moves nothing.
  @Test func theRackMovesOnToTheNextMovementStillWaiting() throws {
    let recorder = TelemetryRecorder(), (_, gym) = try fixtures.fixture(telemetry: recorder)
    let workout = try fixtures.begin(gym, routine: try fixtures.routine(gym, planning: [1, 1, 1]))
    workout.select(fixtures.second)
    #expect(workout.logSet() && workout.selected == fixtures.second)
    workout.select(fixtures.third)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())) && workout.selected == fixtures.first)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())) && workout.selected == fixtures.first)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())) && workout.selected == fixtures.first)
    #expect(workout.sets.map(\.exerciseId) == [fixtures.second, fixtures.third, fixtures.first, fixtures.first])
    #expect(setLoggedEvents(recorder) == [["surface": "activity", "moved_on": "true"], ["surface": "activity", "moved_on": "false"],
                                          ["surface": "activity", "moved_on": "false"]])
  }

  // Numbers the lifter left on the next movement's rack come back with it, as they do when the lifter pages there.
  @Test func theRackMovesOnToTheDraftLeftOnTheNextMovement() throws {
    let (_, gym) = try fixtures.fixture()
    let workout = try fixtures.begin(gym, routine: try fixtures.routine(gym, planning: [1, 1, 0]))
    workout.select(fixtures.second); workout.weightKg = 72.5; workout.reps = 3
    workout.select(fixtures.first)
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())))
    #expect(workout.selected == fixtures.second && workout.weightKg == 72.5 && workout.reps == 3)
    let offer = try #require(workout.activityOffer())
    #expect([offer.movementID, "\(offer.weightKg)", "\(offer.reps)"] == [fixtures.second.description, "72.5", "3"])
  }

  // A movement another phone took out of the plan stays in this phone's walk; the rack moves on past it.
  @Test func theRackMovesOnPastAMovementThePlanNoLongerNames() throws {
    let (harness, gym) = try fixtures.fixture(anonymous: false)
    let created = try fixtures.routine(gym, planning: [1, 1, 1])
    harness.sync(); gym.refresh()
    let plan = try #require(gym.routines.first { $0.id == created.id })
    let workout = try fixtures.begin(gym, routine: plan)
    harness.sync(); gym.refresh(); workout.reconcile()
    _ = try #require(workout.activityOffer())
    let other = harness.device()
    harness.sync()
    let remote = GymModel(runner: other.runner, aiServices: .answered(on: [])), session = try #require(remote.openSession)
    #expect(remote.run(ReviseWorkoutPlan(sessionId: session.id, base: session.plan, operations: [.removeMovement(index: 1)]))?.refusal == nil)
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.session?.plan?.entries.map(\.exerciseId) == [fixtures.first, fixtures.third])
    #expect(workout.walk.order == [fixtures.first, fixtures.second, fixtures.third])
    #expect(workout.logActivityOffer(try #require(workout.activityOffer())) && workout.selected == fixtures.third)
  }

  // An Activity an earlier build started still draws after the update: its state counted unsent sets, as
  // `unsyncedSetCount` and then `unsentSetCount`, carried a `setKind` and the offer's `kind`, and neither the rest target
  // nor the offer's numbers.
  @Test func aContentStateFromAnEarlierBuildStillDecodes() throws {
    let earlier = ["""
      {"title":"Push A","movement":"Back squat","load":"100 kg","reps":5,"setKind":"working","workingSetOrdinal":2,
       "plannedWorkingSetCount":5,"startedAt":0,"lastSetAt":60,"staleAt":14400,"unsyncedSetCount":1,
       "offer":{"ownerID":"rp:bound:s1","sessionID":"s1","movementID":"back-squat","weightKg":100,"reps":5,"kind":"working","setID":"t1"}}
      """, """
      {"title":"Push A","movement":"Back squat","load":"100 kg","reps":5,"workingSetOrdinal":2,"plannedWorkingSetCount":5,
       "startedAt":0,"lastSetAt":60,"staleAt":14400,"unsentSetCount":1,
       "offer":{"ownerID":"rp:bound:s1","sessionID":"s1","movementID":"back-squat","weightKg":100,"reps":5,"setID":"t1"}}
      """]
    let current = { (restSeconds: Int?, effort: String?) in
      WorkoutActivityAttributes.ContentState(title: "Push A", movement: "Back squat", load: "100 kg", reps: 5, workingSetOrdinal: 2,
        plannedWorkingSetCount: 5, startedAt: Date(timeIntervalSinceReferenceDate: 0), lastSetAt: Date(timeIntervalSinceReferenceDate: 60),
        restSeconds: restSeconds, staleAt: Date(timeIntervalSinceReferenceDate: 14_400),
        offer: WorkoutActivityOffer(ownerID: "rp:bound:s1", sessionID: "s1", movementID: "back-squat", weightKg: 100, reps: 5, setID: "t1"),
        effort: effort)
    }
    for state in earlier {
      #expect(try JSONDecoder().decode(WorkoutActivityAttributes.ContentState.self, from: Data(state.utf8)) == current(nil, nil))
    }
    for (rest, effort) in [(nil, nil), (180, "100 × 5")] {
      #expect(try JSONDecoder().decode(WorkoutActivityAttributes.ContentState.self, from: JSONEncoder().encode(current(rest, effort))) == current(rest, effort))
    }
    #expect([nil, 120, 45, 900].map { current($0, nil).restReading } == [nil, "2:00", "0:45", "15:00"])
  }
}

nonisolated final class CapturedWorkoutHelloTransport: SyncTransport {
  let base: JournalModelTransport
  let gate = TransportGate()
  init(base: JournalModelTransport) { self.base = base }
  func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    let reply = await base.hello(token: token)
    await gate.wait()
    return reply
  }
  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> { await base.push(request, token: token) }
  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> { await base.pull(request, token: token) }
  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
}

nonisolated final class WorkoutSeatGate: ProductBinding {
  let product = "gym-test"
  let gate = TransportGate()
  func seatWillChange() async { await gate.wait() }
}
