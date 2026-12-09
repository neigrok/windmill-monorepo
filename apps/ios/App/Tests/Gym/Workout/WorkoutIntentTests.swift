import Foundation
import Testing
import Synchronization
import DomainKit
import GymDomain
import SyncCore
import SyncStore
@testable import Windmill

@Suite(.serialized) @MainActor struct WorkoutIntentTests {
  let fixtures = WorkoutStateTests()
  static let outside: Set<String> = ["gym_activity_set_logged", "gym_activity_offer_refused", "gym_intent_opened"]

  func outsideEvents(_ recorder: TelemetryRecorder) -> [String] {
    recorder.entries.withLock { entries in
      entries.filter { Self.outside.contains($0.name) }.map { entry in
        ([entry.name] + entry.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }).joined(separator: " ")
      }
    }
  }

  func handling<Result>(_ app: AppModel?, presented: Bool = true, _ body: () async throws -> Result) async rethrows -> Result {
    let previous = (WorkoutActivityIntentHandler.model, WorkoutActivityIntentHandler.presented, WorkoutActivityIntentHandler.waiting)
    WorkoutActivityIntentHandler.model = app; WorkoutActivityIntentHandler.presented = presented; WorkoutActivityIntentHandler.waiting = nil
    defer { (WorkoutActivityIntentHandler.model, WorkoutActivityIntentHandler.presented, WorkoutActivityIntentHandler.waiting) = previous }
    return try await body()
  }

  func app(_ recorder: TelemetryRecorder) throws -> AppModel {
    let (harness, _) = try fixtures.fixture(telemetry: recorder), suite = "workout-intents-" + UUID().uuidString
    return try AppModel(runner: harness.runner, preferences: UserDefaults(suiteName: suite)!, telemetry: recorder)
  }

  @Test(arguments: [(100.0, 5, "Logged 100 kg × 5 · Workout squat.", "Logged 100 kilograms, 5 reps, Workout squat."),
                    (82.5, 1, "Logged 82.5 kg × 1 · Workout squat.", "Logged 82.5 kilograms, 1 rep, Workout squat.")])
  func logSetShortcutLogsTheRackOnceAndAnswersWithIt(_ rack: (weightKg: Double, reps: Int, shown: String, spoken: String)) async throws {
    let (weightKg, reps, shown, spoken) = rack
    let recorder = TelemetryRecorder(), app = try app(recorder), room = app.selectedRoom, workout = try fixtures.begin(app.gym)
    workout.weightKg = weightKg; workout.reps = reps
    let offer = try #require(workout.activityOffer())
    let answer = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: nil, surface: .shortcut) }
    #expect(answer == .logged(shown: shown, spoken: spoken))
    #expect(await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: offer, surface: .activity) } == .logged(
      shown: shown, spoken: spoken))
    #expect(workout.sets.map { "\($0.id.description) \($0.exerciseId.description) \($0.weightKg) × \($0.reps)" }
      == ["\(offer.setID) workout-squat \(weightKg) × \(reps)"])
    #expect(outsideEvents(recorder) == ["gym_activity_set_logged moved_on=false surface=shortcut"])
    #expect(app.selectedRoom == room)
  }

  // 04.5: the set id is minted once, when the app builds the card's state, and the drawn button carries it, so a second
  // tap of that button finds its set already logged and writes nothing.
  @Test func aDoubleTapOfTheDrawnLogSetLogsOneSet() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), workout = try fixtures.begin(app.gym)
    let session = try #require(workout.session), controller = WorkoutActivityController(gym: app.gym)
    let drawn = try controller.content(session: session, offer: workout.activityOffer()).state
    let offer = try #require(drawn.offer)
    #expect(try controller.content(session: session, offer: workout.activityOffer()).state.offer == offer)
    let button = WorkoutLogSetIntent(offer: offer)
    let tapped = WorkoutActivityOffer(ownerID: button.ownerID, sessionID: button.sessionID, movementID: button.movementID,
                                      weightKg: button.weightKg, reps: button.reps, setID: button.setID)
    #expect(tapped == offer)
    for _ in 0..<2 { _ = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: tapped, surface: .activity) } }
    #expect(workout.sets.map { $0.id.description } == [offer.setID])
    #expect(outsideEvents(recorder) == ["gym_activity_set_logged moved_on=false surface=activity"])
  }

  // A movement this phone cannot name is left out of the answer, never given a stand-in.
  @Test func aLoggedSetWhoseMovementHasNoNameIsSaidWithItsNumbersAlone() {
    let offer = WorkoutActivityOffer(ownerID: "owner", sessionID: "session", movementID: "not-on-this-phone", weightKg: 60, reps: 1, setID: "set")
    #expect([WorkoutLogAnswer.loggedSet(offer, movement: nil), .loggedSet(offer, movement: "Workout squat")] == [
      .logged(shown: "Logged 60 kg × 1.", spoken: "Logged 60 kilograms, 1 rep."),
      .logged(shown: "Logged 60 kg × 1 · Workout squat.", spoken: "Logged 60 kilograms, 1 rep, Workout squat."),
    ])
  }

  @Test func logSetShortcutWithNoWorkoutOpenAnswersAndOpensNothing() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), room = app.selectedRoom, welcome = app.welcome
    let answer = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: nil, surface: .shortcut) }, said = answer.dialog(.shortcut)
    #expect(answer == .absent && [said.shown, said.spoken] == ["No workout is open.", "No workout is open."])
    #expect(app.selectedRoom == room && app.welcome == welcome && !app.routinesRequested && app.gym.sets.isEmpty)
    #expect(outsideEvents(recorder) == ["gym_activity_offer_refused outcome=absent surface=shortcut"])
  }

  @Test func logSetShortcutWithNothingOnOfferBringsTheHiddenWorkoutBack() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), workout = try fixtures.begin(app.gym)
    #expect(app.gym.hideWorkout() && !workout.isPresented)
    let answer = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: nil, surface: .shortcut) }, said = answer.dialog(.shortcut)
    #expect(answer == .opened && [said.shown, said.spoken] == ["Nothing logged. Opening Windmill.", "Nothing logged. Opening Windmill."])
    #expect(app.selectedRoom == .gym && !app.welcome && !app.gym.workoutHidden && workout.isPresented && workout.sets.isEmpty)
    #expect(outsideEvents(recorder) == ["gym_intent_opened intent=open_workout surface=shortcut"])
  }

  @Test func startWorkoutOpensRoutinesAtItsRootAndLeavesAnOpenSheet() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder)
    app.sheet = .you
    await handling(app) { WorkoutActivityIntentHandler.open(.routines, surface: .shortcut) }
    #expect(app.selectedRoom == .gym && !app.welcome && app.routinesRequested && app.sheet == .you && app.gym.openSession == nil)
    #expect(outsideEvents(recorder) == ["gym_intent_opened intent=start_workout surface=shortcut"])
  }

  @Test func startWorkoutWhileAWorkoutIsOpenOpensTheLogger() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), workout = try fixtures.begin(app.gym)
    #expect(app.gym.hideWorkout())
    await handling(app) { WorkoutActivityIntentHandler.open(.routines, surface: .shortcut) }
    #expect(app.selectedRoom == .gym && !app.routinesRequested && !app.gym.workoutHidden && workout.isPresented)
    #expect(outsideEvents(recorder) == ["gym_intent_opened intent=open_workout surface=shortcut"])
  }

  // The room a door from outside brings forward is the room the next launch opens, even one already in front.
  @Test(arguments: [WorkoutDoor.routines, .workout]) func theRoomAnOutsideDoorOpensIsTheNextLaunchsRoom(_ door: WorkoutDoor) async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder)
    #expect(app.selectedRoom == .journal && app.preferences.string(forKey: "lastRoom") == nil)
    await handling(app) { WorkoutActivityIntentHandler.open(door, surface: .shortcut) }
    #expect(app.preferences.string(forKey: "lastRoom") == "gym")
    let relaunched = try AppModel(runner: app.runner, preferences: app.preferences, telemetry: recorder)
    #expect(relaunched.selectedRoom == .gym && !relaunched.welcome)
    app.preferences.removeObject(forKey: "lastRoom")
    await handling(app) { WorkoutActivityIntentHandler.open(door, surface: .shortcut) }
    #expect(app.selectedRoom == .gym && app.preferences.string(forKey: "lastRoom") == "gym")
  }

  // A Log set the phone could not save logs nothing, opens the logger and is recorded as failed.
  @Test func anOutsideLogSetThePhoneCannotSaveIsRecordedFailed() async throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder()
    let app = try LineageFlowTests().fixture(JournalModelTransport(), crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw AppFailure(message: "private-fault-marker") }
    }, telemetry: recorder)
    #expect(app.gym.run(CreateExercise(Exercise(id: fixtures.first, name: "Workout squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    let workout = try fixtures.begin(app.gym), offer = try #require(workout.activityOffer())
    recorder.entries.withLock { $0.removeAll() }
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    let shortcut = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: nil, surface: .shortcut) }
    let activity = await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: offer, surface: .activity) }
    fault.point.withLock { $0 = nil }
    #expect(shortcut == .opened && activity == .opened && workout.sets.isEmpty)
    #expect(outsideEvents(recorder) == ["gym_activity_offer_refused outcome=failed surface=shortcut", "gym_activity_offer_refused outcome=failed surface=activity"])
  }

  // A Log set a rule of the log refuses, other than the rack having moved on, logs nothing and is recorded as refused. It
  // opens the workout, a door that closes a launch's introduction and clears its mark.
  @Test func anOutsideLogSetARuleRefusesIsRecordedRefused() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), gym = app.gym
    let launch = OnboardingLaunch(), appLaunch = OnboardingLaunch.current
    OnboardingLaunch.current = launch; defer { OnboardingLaunch.current = appLaunch }
    launch.decide(preferences: app.preferences)
    let earlier = try gym.runner.moment().now.ms - 7_200_000, kept = gym.runner.mint(TrainingSet.self)
    #expect(gym.run(ImportSession(id: gym.runner.mint(Session.self), startedAt: Instant(ms: earlier), finishedAt: Instant(ms: earlier + 600_000),
      sets: [ImportedSet(id: kept, exerciseId: fixtures.first, weightKg: 60, reps: 5, completedAt: Instant(ms: earlier + 60_000))]))?.refusal == nil)
    let workout = try fixtures.begin(gym), offer = try #require(workout.activityOffer())
    var record = try #require(try workout.activityRecord())
    let taken = WorkoutActivityOffer(ownerID: offer.ownerID, sessionID: offer.sessionID, movementID: offer.movementID,
                                     weightKg: offer.weightKg, reps: offer.reps, setID: kept.description)
    record.offer = taken
    #expect(workout.keepActivity(record) && workout.activityOffer() == taken)
    recorder.entries.withLock { $0.removeAll() }
    #expect(launch.presenting)
    #expect(await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: taken, surface: .activity) } == .opened)
    #expect(!launch.presenting && app.preferences.object(forKey: OnboardingLaunch.presentedKey) == nil)
    #expect(gym.refusal == .taken(kept.ref, .predicted) && workout.sets.isEmpty)
    #expect(outsideEvents(recorder) == ["gym_activity_offer_refused outcome=refused surface=activity"])
  }

  // A door an intent asks for before the app draws its first screen waits for it, and the launch, which decides in between,
  // presents no introduction and leaves the mark unset.
  @Test func aDoorAskedForBeforeTheFirstScreenWaitsForItAndTheLaunchPresentsNoIntroduction() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), welcome = app.welcome
    let launch = OnboardingLaunch(), appLaunch = OnboardingLaunch.current
    OnboardingLaunch.current = launch; defer { OnboardingLaunch.current = appLaunch }
    await handling(nil, presented: false) {
      WorkoutActivityIntentHandler.open(.routines, surface: .shortcut)
      #expect(app.welcome == welcome && !app.routinesRequested && outsideEvents(recorder).isEmpty)
      launch.decide(preferences: app.preferences)
      WorkoutActivityIntentHandler.present(app)
      #expect(WorkoutActivityIntentHandler.waiting == nil)
    }
    #expect(!launch.presenting && app.preferences.object(forKey: OnboardingLaunch.presentedKey) == nil)
    #expect(app.selectedRoom == .gym && !app.welcome && app.routinesRequested)
    #expect(outsideEvents(recorder) == ["gym_intent_opened intent=start_workout surface=shortcut"])
  }

  func board() -> WorkoutControlBoard {
    WorkoutControlBoard(url: FileManager.default.temporaryDirectory.appending(path: "workout-control-\(UUID().uuidString).json"))
  }

  @Test func theControlFollowsTheWorkoutFromOpenToHiddenToFinished() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), board = board()
    let controller = WorkoutActivityController(gym: app.gym, board: board)
    defer { try? FileManager.default.removeItem(at: board.url) }
    await controller.reconcile()
    #expect(board.read() == .startWorkout)
    let workout = try fixtures.begin(app.gym), session = try #require(workout.session)
    workout.weightKg = 100; workout.reps = 5
    await controller.reconcile()
    let offer = try #require(workout.activityOffer()), staleAt = try controller.clocks(session).staleAt
    #expect(board.read() == .logSet(WorkoutControlOffer(offer: offer, value: "100 × 5"), staleAt: staleAt))
    #expect(await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: offer, surface: .control) } == .logged(
      shown: "Logged 100 kg × 5 · Workout squat.", spoken: "Logged 100 kilograms, 5 reps, Workout squat."))
    await controller.reconcile()
    let next = try #require(workout.activityOffer()), nextStaleAt = try controller.clocks(session).staleAt
    #expect(next.setID != offer.setID)
    #expect(board.read() == .logSet(WorkoutControlOffer(offer: next, value: "100 × 5"), staleAt: nextStaleAt))
    #expect(app.gym.hideWorkout())
    await controller.reconcile()
    #expect(board.read() == .openWorkout(staleAt: nextStaleAt))
    #expect(app.gym.restoreWorkout())
    workout.finish()
    app.refresh(); await controller.reconcile()
    #expect(app.gym.openSession == nil && board.read() == .startWorkout)
    #expect(outsideEvents(recorder) == ["gym_activity_set_logged moved_on=false surface=control"])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.isEmpty })
  }

  // The control's Log set that completes its movement's plan moves the rack on, as the Live Activity's does, so the
  // control offers the next movement's first set.
  @Test func theControlsLogSetMovesOnPastACompletedPlan() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder), board = board()
    let controller = WorkoutActivityController(gym: app.gym, board: board)
    defer { try? FileManager.default.removeItem(at: board.url) }
    let workout = try fixtures.begin(app.gym, routine: try fixtures.routine(app.gym, planning: [1, 1, 0]))
    let session = try #require(workout.session)
    await controller.reconcile()
    let offer = try #require(workout.activityOffer())
    #expect(await handling(app) { await WorkoutActivityIntentHandler.logSet(offer: offer, surface: .control) } == .logged(
      shown: "Logged 60 kg × 5 · Workout squat.", spoken: "Logged 60 kilograms, 5 reps, Workout squat."))
    await controller.reconcile()
    let next = try #require(workout.activityOffer())
    #expect(workout.selected == fixtures.second && next.movementID == fixtures.second.description)
    #expect(board.read() == .logSet(WorkoutControlOffer(offer: next, value: "60 × 5"), staleAt: try controller.clocks(session).staleAt))
    #expect(outsideEvents(recorder) == ["gym_activity_set_logged moved_on=true surface=control"])
  }

  @Test func theControlsOpenAndStartTakeStartWorkoutsDoor() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder)
    await handling(app) { WorkoutActivityIntentHandler.open(.routines, surface: .control) }
    #expect(app.selectedRoom == .gym && app.routinesRequested)
    app.routinesRequested = false
    let workout = try fixtures.begin(app.gym)
    #expect(app.gym.hideWorkout())
    await handling(app) { WorkoutActivityIntentHandler.open(.routines, surface: .control) }
    #expect(!app.routinesRequested && !app.gym.workoutHidden && workout.isPresented)
    #expect(outsideEvents(recorder) == ["gym_intent_opened intent=start_workout surface=control",
                                        "gym_intent_opened intent=open_workout surface=control"])
  }

  @Test func aControlStateTheAppCannotWriteReportsOnceUntilItChanges() async throws {
    let recorder = TelemetryRecorder(), app = try app(recorder)
    let unwritable = WorkoutActivityController(gym: app.gym, board: WorkoutControlBoard(url: URL(filePath: "/nonexistent/workout-control.json")))
    await unwritable.reconcile(); await unwritable.reconcile()
    let missing = WorkoutActivityController(gym: app.gym, board: nil)
    await missing.reconcile(); await missing.reconcile()
    _ = try fixtures.begin(app.gym)
    await unwritable.reconcile()
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } == [
      ["operation": "gym_control_update", "failure_kind": "storage"], ["operation": "gym_control_update", "failure_kind": "unexpected"],
      ["operation": "gym_control_update", "failure_kind": "storage"]])
  }
}
