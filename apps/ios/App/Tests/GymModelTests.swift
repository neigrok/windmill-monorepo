import Foundation
import Testing
import Synchronization
import DomainKit
import DomainKitTesting
import GymDomain
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import SyncModelServer
import SyncSchema
import SyncStore
import SyncTesting
import WindmillPlatform
@testable import Windmill

@Suite(.serialized) @MainActor struct GymModelTests {
  func fixture() -> (Harness, GymModel) {
    let harness = Harness(holdRemovals: false, registry: Gym.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: GymServerRules())
    return (harness, GymModel(runner: harness.runner, aiServices: .answered(on: [])))
  }

  func runtime(failing: GymStoreFault = GymStoreFault(), telemetry: any Telemetry = NoopTelemetry(), transport: any ServiceTransports = ModelBackend(), drivesLoops: Bool = false,
               connectivity: SwitchedConnectivity = SwitchedConnectivity(), installation: AiInstallation? = nil, gymBinding: GymBinding = GymBinding()) throws -> AppRuntime {
    try AppRuntime.inMemory(transport, drivesLoops: drivesLoops, connectivity: connectivity, crashPoints: CrashPoints { point in
      if failing.point.withLock({ $0 == point }) { throw AppFailure(message: "private injected storage detail") }
    }, gymBinding: gymBinding, installation: installation, telemetry: telemetry)
  }

  @Test func anonymousGymUsesEngineAndNeverPushes() throws {
    let (harness, gym) = fixture()
    let id = gym.runner.mint(Note.self)
    #expect(gym.isAnonymous && gym.account == nil && !gym.authPaused && !gym.readFailed)
    #expect(gym.catalogue.exercises.count == SeedExercises.all.count)
    #expect(gym.run(SaveNoteCall(Note(id: id, title: "Local", body: "Private")))?.receipt != nil)
    harness.sync(); gym.refresh()
    #expect(gym.notes.map(\.id) == [id])
    #expect(harness.server.rows(Gym.scope, of: nil).isEmpty)
    let reopened = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    #expect(reopened.notes.map(\.title) == ["Local"] && reopened.isAnonymous)
  }

  // A routine this phone lacks may be on its way from another device: the log asked for again answers only once it has come
  // whole, with what was written since, and never where the wait is called off.
  @Test func theLogAskedForAgainIsWholeAndReadBeforeARoutineIsSaidToBeGone() async throws {
    let server = ModelBackend(), identity = server.identity(email: "awaited-routine@example.com"), pulls = HeldPulls(server, of: "gym")
    let phone = try runtime(transport: pulls, drivesLoops: true)
    let gym = GymModel(runner: phone.gymRunner, aiServices: .answered(on: []), runtime: phone)
    _ = try await phone.replicas.signIn(account: identity.account, token: identity.token)
    await phone.gymEngine.start()
    #expect(await gym.pullLog())

    let laptop = try runtime(transport: server)
    _ = try await laptop.replicas.signIn(account: identity.account, token: identity.token)
    var draft = Draft(new: Routine(id: laptop.gymRunner.mint(Routine.self), name: "Elsewhere", entries: [RoutineEntry(exerciseId: ID("back-squat"))]))
    _ = laptop.gymRunner.save(&draft, SaveRoutine.self)
    await pulls.gate.setBlocked()
    try await laptop.sendAll()

    let calledOff = Task { await gym.pullLog() }
    for _ in 0..<500 where await !pulls.gate.waiting { try await Task.sleep(for: .milliseconds(10)) }
    calledOff.cancel()
    #expect(await !calledOff.value)
    #expect(gym.routines.isEmpty)

    let asked = Task { await gym.pullLog() }
    await pulls.gate.release()
    #expect(await asked.value)
    #expect(gym.routines.map(\.name) == ["Elsewhere"])
  }

  @Test func sessionStateFollowsStartAndFinishPredictions() throws {
    let (_, gym) = fixture(), id = gym.runner.mint(Session.self)
    #expect(gym.run(StartSession(id: id))?.receipt != nil)
    #expect(gym.openSession?.id == id && gym.sessions.count == 1)
    #expect(gym.run(FinishSession(id: id))?.receipt != nil)
    #expect(gym.openSession == nil && gym.sessions.first?.closedBy == "finish")
  }

  @Test func refusalsRemainTypedAndShowBoundedCopy() throws {
    let (_, gym) = fixture()
    let invalid = Note(id: gym.runner.mint(Note.self), title: String(repeating: "Private title", count: 100))
    let outcome = gym.run(SaveNoteCall(invalid))
    guard case .invalid = outcome?.refusal else { Issue.record("Expected a validation refusal"); return }
    #expect(gym.refusal == outcome?.refusal && gym.error == "Check the values and try again.")
    #expect(gym.notes.isEmpty)
    let missing = gym.runner.mint(Session.self)
    #expect(gym.run(FinishSession(id: missing))?.refusal == .gone(missing.ref, .predicted))
    #expect(gym.error == "This is no longer available.")
  }

  @Test func failedCommitKeepsStateAndAllowsRetry() throws {
    let (harness, gym) = fixture()
    let action = SaveNoteCall(Note(id: gym.runner.mint(Note.self), title: "Still mine"))
    harness.failNextCommit()
    #expect(gym.run(action) == nil && gym.notes.isEmpty && gym.refusal == nil)
    #expect(gym.error == "Gym could not save this change. Try again.")
    #expect(gym.run(action)?.receipt != nil && gym.notes.map(\.title) == ["Still mine"] && gym.error == nil)
  }

  @Test func deletionPersistsImmediatelyAcrossRelaunch() throws {
    let (harness, gym) = fixture(), id = gym.runner.mint(Note.self)
    gym.run(SaveNoteCall(Note(id: id, title: "Kept")))
    let receipt = try #require(gym.run(DeleteNote(id))?.receipt)
    #expect(receipt.releaseAt == nil && gym.notes.isEmpty)
    #expect(try harness.stored(Note.self).isEmpty)
    #expect(GymModel(runner: harness.runner, aiServices: .answered(on: [])).notes.isEmpty)
    #expect(try !gym.runner.cancelHeld(receipt.gestureId))
  }

  @Test func accountTransitionBlocksActionsAndSaves() throws {
    let (_, gym) = fixture()
    var draft = Draft(new: Note(id: gym.runner.mint(Note.self), title: "Pending"))
    gym.accountChanging = true
    #expect(gym.rest.blocked)
    #expect(gym.run(SaveNoteCall(draft.current)) == nil)
    guard case .failed = gym.save(&draft) else { Issue.record("Expected account transition to block draft save"); return }
    #expect(draft.isNew && gym.notes.isEmpty)
    gym.accountChanging = false
    #expect(!gym.rest.blocked)
    guard case .saved = gym.save(&draft) else { Issue.record("Expected draft save after transition"); return }
    #expect(!draft.isNew && gym.notes.map(\.title) == ["Pending"])
  }

  @Test func inactiveThenActivePreservesLiveConnectionAndSavesWhatWasTyped() async throws {
    let transport = GymLifecycleTransport(), runtime = try runtime(transport: transport, drivesLoops: true)
    let identity = transport.base.identity(email: "gym-inactive@example.com")
    #expect(try await runtime.replicas.signIn(account: identity.account, token: identity.token).isComplete)
    let suite = "gym-inactive-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let model = try AppModel(runtime: runtime, preferences: preferences)
    let gym = model.gym, id = gym.runner.mint(Note.self)
    gym.start()
    await runtime.gymEngine.start()
    for _ in 0..<100 where transport.socket.sent.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!transport.socket.sent.isEmpty && !transport.socket.isClosed)
    gym.run(SaveNoteCall(Note(id: id, title: "Deleted note")))
    let receipt = try #require(gym.run(DeleteNote(id))?.receipt)
    model.journal.type("Saved during the interruption")
    model.journal.saveTask?.cancel()
    #expect(model.journal.dirty && receipt.releaseAt == nil)
    let restGeneration = gym.rest.generation
    model.scenePhaseChanged(.inactive)
    #expect(!model.journal.dirty)
    let restored = try JournalModel(runner: runtime.journalRunner, preferences: preferences, aiServices: .answered(on: []), runtime: runtime)
    #expect(!restored.dirty && restored.document.body == "Saved during the interruption")
    try await Task.sleep(for: .milliseconds(20))
    #expect(!transport.socket.isClosed && transport.opens.withLock { $0 } == 1)
    #expect(gym.rest.generation == restGeneration)
    #expect(gym.notes.isEmpty)
    #expect(try runtime.gymEngine.store.read { try $0.device().activeReplica.outbox.filter { $0.gestureId == receipt.gestureId }.allSatisfy { $0.state != .held } })
    model.scenePhaseChanged(.active)
    #expect(!transport.socket.isClosed && transport.opens.withLock { $0 } == 1)
    #expect(gym.notes.isEmpty)
    model.scenePhaseChanged(.background)
    await runtime.gymEngine.flushOnLeave()
    #expect(transport.socket.isClosed)
    gym.stop()
  }

  @Test func backgroundKeepsImmediateDeletesDurable() throws {
    let runtime = try runtime(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    let id = gym.runner.mint(Note.self)
    gym.run(SaveNoteCall(Note(id: id, title: "Gone")))
    let receipt = try #require(gym.run(DeleteNote(id))?.receipt)
    gym.background()
    #expect(receipt.releaseAt == nil && gym.notes.isEmpty)
    #expect(try runtime.gymEngine.store.read { try $0.device().activeReplica.outbox.allSatisfy { $0.state != .held } })
    #expect(GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime).notes.isEmpty)
  }

  @Test func failedFlushReportsFailureAndCanRetry() throws {
    let fault = GymStoreFault(), runtime = try runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime), id = gym.runner.mint(Note.self)
    gym.run(SaveNoteCall(Note(id: id, title: "Pending delete")))
    let receipt = try #require(gym.run(DeleteNote(id))?.receipt)
    fault.point.withLock { $0 = .beforeCommit(.release) }
    #expect(!gym.flush() && receipt.releaseAt == nil && gym.notes.isEmpty)
    #expect(gym.error == "Gym could not keep pending changes. Try again.")
    fault.point.withLock { $0 = nil }
    #expect(gym.flush() && gym.notes.isEmpty)
  }

  @Test func failedReadPreservesLastStateAndReportsOnlyBoundedFailure() throws {
    let fault = GymStoreFault(), telemetry = TelemetryRecorder()
    let runtime = try runtime(failing: fault, telemetry: telemetry)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry), id = gym.runner.mint(Note.self)
    gym.run(SaveNoteCall(Note(id: id, title: "Private title")))
    fault.point.withLock { $0 = .read }; gym.refresh()
    #expect(gym.readFailed && gym.notes.map(\.id) == [id])
    #expect(gym.error == "Gym could not be read from this phone. Try again.")
    #expect(telemetry.entries.withLock { entries in entries.allSatisfy { !$0.properties.values.contains(where: { $0.contains("private") || $0.contains("Private") }) } })
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.notes.map(\.id) == [id] && gym.error == nil)
  }

  // The app builds the runtime, so its views tell the room as in the app: the test bundle's copy of the engine notifies no
  // observer in the app's.
  @Test func observesGymChangesFromTheSharedRuntime() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory,
                                 service: "works.windmill.gym-model-tests.\(UUID())", transports: ModelBackend())
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    gym.start()

    let id = runtime.gymRunner.mint(Note.self)
    _ = try runtime.gymRunner.run(SaveNoteCall(Note(id: id, title: "Observed")))
    for _ in 0..<100 where gym.notes.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
    #expect(gym.notes.map(\.id) == [id])
    gym.stop(); #expect(gym.observationTask == nil)
  }

  // Fix set closes as its save returns, so the session behind it shows the fix from the save alone: no tick, event or sync runs between.
  @Test func aFixedSetIsOnTheLogTheMomentItSaves() throws {
    let runtime = try runtime(), gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    gym.start(); defer { gym.stop() }
    let now = try runtime.gymRunner.moment().now.ms, session = gym.runner.mint(Session.self)
    let set = ImportedSet(id: gym.runner.mint(TrainingSet.self), exerciseId: SeedExercises.all.first!.id, weightKg: 107.5, reps: 5,
                          completedAt: Instant(ms: now - 86_400_000))
    let imported = try #require(gym.run(ImportSession(id: session, startedAt: Instant(ms: now - 87_000_000),
                                                      finishedAt: Instant(ms: now - 86_000_000), sets: [set])))
    #expect(imported.refusal == nil)
    let original = try #require(gym.log?.sets(session: session).first), draft = SetFixDraft(original, account: gym.account)
    draft.weightKg = 90
    #expect(draft.save(gym))
    var fixed = original; fixed.weightKg = 90
    #expect(gym.log?.sets(session: session) == [fixed])
  }

  @Test func restRejectsAnonymousRequestsWithoutNetwork() async throws {
    let runtime = try runtime(), rest = GymRESTClient(runtime: runtime, telemetry: NoopTelemetry())
    await #expect(throws: AppFailure.self) { try await rest.request("/gym/v1/sessions/sesAAAAAAAAAAAA1/share", method: "POST") }
    #expect(rest.tasks.isEmpty)
  }

  @Test func serverRefusalRemainsVisibleUntilDismissed() async throws {
    let transport = ModelBackend(), runtime = try runtime(transport: transport)
    let identity = transport.identity(email: "gym-owner@example.com")
    let signIn = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
    #expect(signIn.isComplete)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    transport.state.withLock { $0.gym.refuse(code: .cap, detail: ["type": .string(Note.type), "cap": 10]) }
    gym.run(SaveNoteCall(Note(id: gym.runner.mint(Note.self), title: "Refused by server")))
    await runtime.gymEngine.flushOnLeave(); gym.refresh()
    #expect(gym.notices.count == 1 && gym.refusal == .full(type: Note.type, cap: 10, .notice))
    #expect(gym.error == "There is room for 10. Remove one before adding another.")
    #expect(gym.notes.isEmpty)
    gym.dismissNotice(try #require(gym.notices.first?.id))
    #expect(gym.notices.isEmpty && gym.refusal == nil && gym.error == nil)
  }

  func rest(_ reply: GymWireProtocol.Reply, telemetry: TelemetryRecorder) async throws -> (GymRESTClient, AppRuntime) {
    let transport = ModelBackend(), runtime = try runtime(telemetry: telemetry, transport: transport)
    let identity = transport.identity(email: "gym-rest@example.com")
    _ = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
    GymWireProtocol.state.withLock { $0 = GymWireProtocol.State(reply: reply) }
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [GymWireProtocol.self]; config.httpShouldSetCookies = false; config.httpCookieStorage = nil
    return (GymRESTClient(runtime: runtime, telemetry: telemetry, session: URLSession(configuration: config)), runtime)
  }

  @Test func restUsesCurrentBearerAndKeepsRefusalPayloadOutOfTelemetry() async throws {
    let telemetry = TelemetryRecorder()
    let body = #"{"code":"not-found","error":"Private refusal detail"}"#
    let (rest, runtime) = try await rest(.http(404, body), telemetry: telemetry)
    do {
      _ = try await rest.request("/gym/v1/sessions/sesAAAAAAAAAAAA1/share", method: "POST")
      Issue.record("Expected REST refusal")
    } catch let refusal as GymRESTFailure {
      #expect(refusal.status == 404 && refusal.body == Data(body.utf8) && refusal.message == "Private refusal detail")
    }
    let token = try #require(try runtime.account().flatMap { runtime.replicas.tokens.token(for: $0) })
    #expect(GymWireProtocol.state.withLock { $0.requests.map(\.authorization) } == ["Bearer \(token.value)"])
    #expect(GymWireProtocol.state.withLock { $0.requests.map(\.schema) } == [String(Gym.registry.version)])
    let entries = telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" } }
    #expect(entries.map(\.name) == ["api_request_failed"])
    #expect(entries[0].properties == ["method": "POST", "route": "/gym/v1", "operation": "gym_rest", "failure_kind": "http", "status": "404"])
  }

  @Test(arguments: [URLError.Code.notConnectedToInternet, .timedOut])
  func restClassifiesOfflineAndTimeoutWithoutContent(code: URLError.Code) async throws {
    let telemetry = TelemetryRecorder(), (rest, _) = try await rest(.failure(code), telemetry: telemetry)
    await #expect(throws: URLError.self) { try await rest.request("/gym/v1/threads") }
    let entries = telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" } }
    #expect(entries.map(\.name) == (code == .notConnectedToInternet ? ["api_request_failed"] : ["api_request_failed", "client_error"]))
    #expect(entries.first?.properties["failure_kind"] == (code == .notConnectedToInternet ? "offline" : "timeout"))
    #expect(rest.tasks.isEmpty)
  }

  @Test func restUpdateRequiredKeepsTheServerSentenceAndReportsOnlyTheExpectedEvent() async throws {
    let telemetry = TelemetryRecorder(), body = #"{"code":"client-update-required","error":"Update Windmill to keep using Gym."}"#
    let (rest, _) = try await rest(.http(426, body), telemetry: telemetry)
    do { _ = try await rest.request("/gym/v1/threads"); Issue.record("Expected update refusal") }
    catch let failure as GymRESTFailure {
      #expect(failure.status == 426 && failure.body == Data(body.utf8) && failure.message == "Update Windmill to keep using Gym.")
    }
    #expect(GymWireProtocol.state.withLock { $0.requests.map(\.schema) } == [String(Gym.registry.version)])
    #expect(telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" }.map(\.name) } == ["api_request_failed"])
  }

  // The service's sentence is in English, and it refused nothing: the sheet says in the person's language what stands.
  @Test func aBusyServiceMakesOrEndsNoLinkInTheSheetsWordsAndIsNoIssue() async throws {
    let telemetry = TelemetryRecorder(), body = #"{"code":"busy","error":"the gym service is busy for now: send the request again shortly"}"#
    let (rest, runtime) = try await rest(.http(503, body), telemetry: telemetry)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry, rest: rest)
    let workout = gym.runner.mint(Session.self), link = SessionPublicLink(token: "public-token", expiresAt: 1_756_992_000_000)
    let sharing = SessionShareModel(mint: { try await gym.mintSessionShare(workout) }, revoke: { try await gym.revokeSessionShare(workout) })

    await sharing.getLink()?.value
    #expect(sharing.state == .closed(note: "the log didn’t answer — the link wasn’t made"))

    sharing.state = .live(link)
    await sharing.revokeLink()?.value
    #expect(sharing.state == .live(link, note: "the log didn’t answer — the link is still live"))

    let told = telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" || $0.properties["screen"] == "session_share" } }
    #expect(told.map(\.name) == ["api_request_failed", "gym_action", "api_request_failed", "gym_action"])
    #expect(told.compactMap { $0.properties["outcome"] } == ["failed", "failed"])

    // A 503 without the service's word is an edge's, and is reported.
    GymWireProtocol.state.withLock { $0 = GymWireProtocol.State(reply: .http(503, "Bad gateway")) }
    await #expect(throws: GymRESTFailure.self) { try await rest.request("/gym/v1/sessions/\(workout)/share", method: "POST") }
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "client_error" }.count } == 1)
  }

  @Test func restReportsHTTP408AsUnexpected() async throws {
    let telemetry = TelemetryRecorder(), (rest, _) = try await rest(.http(408, #"{"error":"private timeout detail"}"#), telemetry: telemetry)
    await #expect(throws: GymRESTFailure.self) { try await rest.request("/gym/v1/threads") }
    let entries = telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" } }
    #expect(entries.map(\.name) == ["api_request_failed", "client_error"])
    #expect(entries.first?.properties == ["method": "GET", "route": "/gym/v1", "operation": "gym_rest", "failure_kind": "http", "status": "408"])
  }

  // A seat change the gym cannot read after leaves Coach no seat, never the one before it, until a read succeeds.
  @Test func aSeatChangeThatCannotBeReadLeavesNoSeatUntilARead() async throws {
    let fault = GymStoreFault(), runtime = try runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime), coach = CoachConversation(gym: gym)
    let seat = gym.seat

    try await runtime.gymBinding.seatWillChange()
    fault.point.withLock { $0 = .read }
    await runtime.gymBinding.seatChangeFinished()
    #expect(gym.readFailed && !gym.accountTransition && gym.seat == GymSeat() && coach.seat == nil)

    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.seat == seat && coach.seat == seat.owner && seat.owner != nil)
  }

  @Test func cancelStopsStalledRestWorkAndEmitsNoFailure() async throws {
    let telemetry = TelemetryRecorder(), (rest, _) = try await rest(.stalled, telemetry: telemetry)
    let request = Task { try await rest.request("/gym/v1/threads") }
    for _ in 0..<100 where GymWireProtocol.state.withLock({ $0.requests.isEmpty }) { try await Task.sleep(for: .milliseconds(5)) }
    #expect(GymWireProtocol.state.withLock { $0.requests.count } == 1)
    rest.cancel()
    await #expect(throws: (any Error).self) { try await request.value }
    #expect(rest.tasks.isEmpty && telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" }.isEmpty })
  }

  @Test func aReadThatKeepsFailingReportsOncePerLaunch() throws {
    let fault = GymStoreFault(), telemetry = TelemetryRecorder()
    let gym = GymModel(runner: try runtime(failing: fault, telemetry: telemetry).gymRunner, aiServices: .answered(on: []), telemetry: telemetry)
    let reports = { telemetry.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } }
    #expect(reports().isEmpty)
    fault.point.withLock { $0 = .read }
    for _ in 0..<3 { gym.refresh(); #expect(gym.readFailed) }
    #expect(reports() == [["operation": "gym_read", "failure_kind": "unexpected"]])
    for _ in 0..<2 { gym.report("gym_action", AppFailure(message: "private injected storage detail")) }
    #expect(reports() == [["operation": "gym_read", "failure_kind": "unexpected"], ["operation": "gym_action", "failure_kind": "unexpected"],
                          ["operation": "gym_action", "failure_kind": "unexpected"]])
  }

  // Hiding the workout and each way back record one content-free event; a return the room cannot make says so and records nothing.
  @Test func aHiddenWorkoutRecordsItsHideAndTheDoorItCameBackThrough() throws {
    let recorder = TelemetryRecorder(), workouts = WorkoutStateTests()
    let (harness, gym) = try workouts.fixture(telemetry: recorder)
    _ = try workouts.begin(gym)
    #expect(gym.hideWorkout() && gym.openHiddenWorkout(from: .accessory) && gym.workout.isPresented)
    #expect(gym.hideWorkout())
    harness.failNextCommit()
    #expect(!gym.openHiddenWorkout(from: .row) && gym.workoutHidden && gym.error == "Gym could not restore this workout. Try again.")
    #expect(gym.openHiddenWorkout(from: .row) && !gym.workoutHidden)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "gym_hidden_workout" }.map(\.properties) } ==
            [["action": "hide"], ["action": "open", "door": "accessory"], ["action": "hide"], ["action": "open", "door": "row"]])
  }

  @Test func lateSuccessIsRejectedAfterRequestGenerationChanges() async throws {
    let telemetry = TelemetryRecorder(), (rest, _) = try await rest(.stalled, telemetry: telemetry)
    let request = Task { try await rest.request("/gym/v1/threads") }
    for _ in 0..<100 where GymWireProtocol.state.withLock({ $0.active == nil }) { try await Task.sleep(for: .milliseconds(5)) }
    let transport = try #require(GymWireProtocol.state.withLock { $0.active })
    // A transport completing during cancellation can deliver success; the captured generation must still refuse it.
    rest.generation += 1
    transport.respond(200, #"{"threads":["private old account"]}"#)
    await #expect(throws: CancellationError.self) { try await request.value }
    #expect(rest.tasks.isEmpty && telemetry.entries.withLock { $0.filter { $0.properties["operation"] == "gym_rest" }.isEmpty })
  }
}

nonisolated final class GymStoreFault: Sendable {
  let point = Mutex<CrashPoint?>(nil)
}

nonisolated final class GymWireProtocol: URLProtocol, @unchecked Sendable {
  enum Reply: Sendable { case http(Int, String), failure(URLError.Code), stalled }
  struct Request: Sendable { let authorization: String?; let schema: String? }
  struct State: Sendable { var reply: Reply; var requests: [Request] = []; var active: GymWireProtocol? }
  static let state = Mutex(State(reply: .stalled))
  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
  override func startLoading() {
    let reply = Self.state.withLock { state in
      state.requests.append(Request(authorization: request.value(forHTTPHeaderField: "Authorization"), schema: request.value(forHTTPHeaderField: "Sync-Schema")))
      state.active = self
      return state.reply
    }
    switch reply {
    case .http(let status, let body): respond(status, body)
    case .failure(let code): client?.urlProtocol(self, didFailWithError: URLError(code))
    case .stalled: break
    }
  }
  func respond(_ status: Int, _ body: String) {
    client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: Data(body.utf8)); client?.urlProtocolDidFinishLoading(self)
  }
  override func stopLoading() { Self.state.withLock { if $0.active === self { $0.active = nil } } }
}

nonisolated final class GymLifecycleTransport: StagedServices {
  let base = ModelBackend()
  let socket = FakeLiveConnection()
  let opens = Mutex(0)
  func openLive(_ product: String, token: SessionToken) async -> Reply<any LiveConnection> {
    guard product == "gym" else { return .unreachable }
    opens.withLock { $0 += 1 }
    return .answered(.ok(socket))
  }
}

// The room's unreadable line comes down once the read recovers, whoever put those words up, unless other words replaced it.
extension GymModelTests {
  func faulted() throws -> (GymStoreFault, GymModel, Routine) {
    let fault = GymStoreFault(), runtime = try runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    let exercise = Exercise(id: ID("cause-squat"), name: "Cause squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)
    #expect(try runtime.gymRunner.run(CreateExercise(exercise)).receipt != nil)
    gym.refresh()
    var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Cause A", entries: [RoutineEntry(exerciseId: exercise.id)]))
    #expect(gym.saveRoutine(&draft))
    return (fault, gym, draft.current)
  }

  @Test func theUnreadableLineComesDownWhenTheReadRecovers() throws {
    let (fault, gym, _) = try faulted()
    fault.point.withLock { $0 = .read }; gym.refresh()
    #expect(gym.readFailed && gym.error == "Gym could not be read from this phone. Try again.")
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.error == nil)
  }

  @Test func anotherErrorThatReplacedTheUnreadableLineStaysWhenTheReadRecovers() throws {
    let (fault, gym, _) = try faulted()
    fault.point.withLock { $0 = .read }; gym.refresh()
    gym.error = "Another line"
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.error == "Another line")
  }

  @Test func aDismissedUnreadableLineStaysDownWhenTheReadRecovers() throws {
    let (fault, gym, _) = try faulted()
    fault.point.withLock { $0 = .read }; gym.refresh()
    gym.error = nil
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.error == nil)
  }

  @Test func aRefusedStartThatCouldNotReadPutsBackTheUnreadableLineWhichComesDownWhenTheReadRecovers() throws {
    let (fault, gym, routine) = try faulted()
    #expect(gym.startWorkout(routineId: routine.id) != nil && gym.openSession != nil)
    fault.point.withLock { $0 = .read }
    _ = gym.startWorkout(routineId: routine.id)
    #expect(gym.readFailed && gym.refusal != nil && gym.error == "Gym could not be read from this phone. Try again.")
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(!gym.readFailed && gym.error == nil)
  }

  @Test func theUnreadableWordsComeDownWhenTheReadRecoversWhoeverPutThemUp() throws {
    let (fault, gym, _) = try faulted()
    fault.point.withLock { $0 = .read }; gym.refresh()
    gym.error = GymModel.unreadable
    fault.point.withLock { $0 = nil }; gym.refresh()
    #expect(gym.error == nil)
  }
}
