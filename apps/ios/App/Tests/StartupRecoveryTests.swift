import Foundation
import Observation
import SwiftUI
import Testing
import UIKit
import DomainKit
import DomainKitTesting
import GymDomain
import SyncCore
import SyncEngine
import SyncStore
import Synchronization
@testable import Windmill

@Suite(.serialized) @MainActor struct StartupRecoveryTests {
  // A phone relaunched on a sign-in no service answered: work made signed out in the gym waits for the gym's hello, as a
  // store holding none would have joined the account without one. Simulator disposal removes UUID databases after engine
  // tasks and SQLite handles have ended.
  func pendingRuntime(transport: RecoveryTransport, directory: URL, service: String) async throws -> (AppRuntime, AuthIdentity) {
    let settings = AppSettings(arguments: ["app"], bundle: .tests)
    var initial: AppRuntime? = try AppRuntime(settings: settings, directory: directory, service: service, transports: transport)
    let identity = transport.base.identity(email: "startup@example.com"), gym = initial!.gymRunner
    #expect(try gym.run(CreateExercise(Exercise(id: gym.mint(Exercise.self), name: "Big squat", pattern: "squat", equipment: "barbell", stepKg: 2.5))).refusal == nil)
    await #expect(throws: EngineError.unreachable) { try await initial!.replicas.signIn(account: identity.account, token: identity.token) }
    #expect(try initial!.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == identity.account)
    initial = nil
    return (try AppRuntime(settings: settings, directory: directory, service: service, transports: transport), identity)
  }

  func waiting(_ transport: RecoveryTransport) async throws {
    for _ in 0..<200 {
      if await transport.gate.waiting { return }
      try await Task.sleep(for: .milliseconds(10))
    }
    Issue.record("Startup did not reach the delayed hello")
    throw CancellationError()
  }

  func completed(_ model: AppModel) async throws {
    for _ in 0..<500 {
      if model.syncStarted { return }
      try await Task.sleep(for: .milliseconds(10))
    }
    Issue.record("Pending sign-in did not resume")
    throw CancellationError()
  }

  @Test func pendingHelloKeepsForegroundWorkoutControlsLocal() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let transport = RecoveryTransport()
    let (runtime, identity) = try await pendingRuntime(transport: transport, directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!
    let model = try AppModel(runtime: runtime, preferences: preferences)
    defer {
      model.timerTask?.cancel(); model.observationTask?.cancel(); model.gym.stop()
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    let id = try #require(model.gym.startWorkout(following: ID("bench-press"))), workout = model.gym.workout
    await transport.hold()
    let start = Task { await model.start() }
    defer { start.cancel() }
    try await waiting(transport)
    #expect(model.pendingSignIn != nil && !model.signInDeferred)
    #expect(!model.gym.accountTransition && workout.canLog)
    #expect(workout.activityOffer() == nil)
    workout.weightKg = 45; workout.reps = 7
    #expect(workout.logSet())
    let retained = workout.sets
    #expect(retained.count == 1 && retained.first?.weightKg == 45 && retained.first?.reps == 7)
    #expect(model.gym.hideWorkout() && model.gym.workoutHidden)
    #expect(model.gym.restoreWorkout() && !model.gym.workoutHidden && workout.isPresented)
    #expect(workout.sessionId == id && workout.sets == retained)
    start.cancel(); await transport.release(); await start.value
    let reopened = try AppModel(runtime: runtime, preferences: preferences)
    #expect(reopened.gym.workout.sessionId == id && reopened.gym.workout.sets == retained)
    #expect(!reopened.gym.accountTransition && reopened.gym.workout.canLog)
  }

  @Test(arguments: [false, true]) func authControlsDuringRestoredHelloKeepRecoveryUsable(close: Bool) async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let transport = RecoveryTransport()
    let (runtime, identity) = try await pendingRuntime(transport: transport, directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!
    let model = try AppModel(runtime: runtime, preferences: preferences)
    defer {
      model.timerTask?.cancel(); model.observationTask?.cancel(); model.gym.stop()
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    await transport.hold()
    let start = Task { await model.start() }
    try await waiting(transport)
    if close {
      model.closeSheet()
      await start.value
      #expect(model.signInDeferred && !model.editorReadOnly && !model.accountTransition)
      #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == identity.account)
      model.journal.type("Writing while recovery is deferred"); model.journal.done()
      await transport.release()
      model.sheet = .you
      model.performAuthentication { await model.retryAuthenticatedSignIn() }
      await model.authTask?.value
      #expect(model.journal.document.body == "Writing while recovery is deferred")
    } else {
      model.performAuthentication { await model.retryAuthenticatedSignIn() }
      await model.authTask?.value
      await transport.release()
      await start.value
    }
    #expect(model.syncStarted && model.account == identity.account && !model.accountTransition)
    #expect(!model.restoringSignIn && !model.signInDeferred && !model.editorReadOnly && model.pendingSignIn == nil && model.sheet == nil)
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
  }

  @Test func upgradedPreviouslyOpenedInstallDoesNotShowInkDuringRealStartup() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.ink-upgrade-tests.\(UUID())"
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: service,
                                 transports: ModelBackend())
    let preferences = UserDefaults(suiteName: service)!, recorder = TelemetryRecorder()
    preferences.set(true, forKey: "journalOpened")
    #expect(preferences.object(forKey: "inkShown") == nil)
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)
    defer {
      model.timerTask?.cancel(); model.observationTask?.cancel()
      preferences.removePersistentDomain(forName: service)
    }
    #expect(!model.welcome && model.journal.room?.firstRunKnown == true && model.journal.room?.stance == .empty && model.journal.room?.days.isEmpty == true)
    await model.start()
    #expect(model.syncStarted && !model.restoringSignIn && !model.editorReadOnly)
    #expect(!model.journal.inkVisible && preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.map(\.name) } == ["auth_restore"])
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["outcome": "anonymous"]])
    model.journal.automaticallyShowInk(); model.openJournal()
    #expect(!model.journal.inkVisible && preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.isEmpty })
  }

  @Test func pendingSignInSurvivesInactiveThenActiveDuringDelayedHello() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let transport = RecoveryTransport()
    let (runtime, identity) = try await pendingRuntime(transport: transport, directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!, recorder = TelemetryRecorder()
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)
    #expect(model.restoringSignIn && model.pendingSignIn != nil && model.sheet == .you && model.editorReadOnly)
    let phase = RecoveryPhase()
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: RecoveryHost(model: model, phase: phase))
    defer {
      window.isHidden = true; window.rootViewController = nil
      model.timerTask?.cancel(); model.observationTask?.cancel()
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    await transport.hold()
    window.isHidden = false
    try await waiting(transport)
    #expect(model.accountTransition && !model.syncStarted)
    phase.value = .inactive
    try await Task.sleep(for: .milliseconds(450))
    #expect(model.accountTransition && !model.syncStarted)
    #expect(transport.state.withLock { $0.active == 1 && $0.maximumActive == 1 })
    #expect(await transport.gate.cancelled == 0)
    phase.value = .active
    try await Task.sleep(for: .milliseconds(50))
    await transport.release()
    try await completed(model)
    #expect(model.account == identity.account && !model.accountTransition)
    #expect(!model.restoringSignIn && model.pendingSignIn == nil && model.sheet == nil)
    #expect(!model.journal.inkVisible && !preferences.bool(forKey: "inkShown"))
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(transport.state.withLock { $0.maximumActive } == 1)
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["outcome": "signed_in"]])
    #expect(await transport.gate.cancelled == 0)
  }

  @Test func youCarriesASignInCutShortFromTheNextLaunchOn() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let (runtime, identity) = try await pendingRuntime(transport: RecoveryTransport(), directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!, recorder = TelemetryRecorder()
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: YouSheet(model: model))
    window.makeKeyAndVisible()
    defer {
      window.isHidden = true; window.rootViewController = nil
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }

    func seen() -> [String?] { recorder.entries.withLock { $0.filter { $0.name == "first_run_screen_viewed" }.map { $0.properties["screen"] } } }
    for _ in 0..<200 where seen().isEmpty { try await Task.sleep(for: .milliseconds(20)) }
    #expect(seen() == ["auth_pending"])
  }

  @Test func cancelledRecoveryKeepsPendingSignInAndRetriesWithoutOverlap() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let transport = RecoveryTransport()
    let (runtime, identity) = try await pendingRuntime(transport: transport, directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!, recorder = TelemetryRecorder()
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)
    defer {
      model.timerTask?.cancel(); model.observationTask?.cancel()
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    await transport.hold()
    let first = Task { await model.start() }
    try await waiting(transport)
    let repeated = Task { await model.start() }
    await Task.yield()
    await model.resumeBackup()
    #expect(transport.state.withLock { $0.active == 1 && $0.maximumActive == 1 })
    first.cancel()
    await first.value
    await repeated.value
    #expect(!model.syncStarted && !model.accountTransition)
    #expect(model.restoringSignIn && model.pendingSignIn != nil && model.sheet == .you)
    #expect(!model.journal.inkVisible && !preferences.bool(forKey: "inkShown"))
    #expect(model.recoveryDue == nil && model.recoveryDelayMs == Constants.backoffBaseMs)
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == identity.account)
    #expect(recorder.entries.withLock { $0.isEmpty })
    #expect(await transport.gate.cancelled == 1)
    await transport.release()
    try await completed(model)
    model.refresh()
    #expect(model.account == identity.account && !model.accountTransition)
    #expect(!model.restoringSignIn && model.pendingSignIn == nil && model.sheet == nil)
    #expect(!model.journal.inkVisible && !preferences.bool(forKey: "inkShown"))
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(transport.state.withLock { $0.maximumActive } == 1)
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["outcome": "signed_in"]])
  }

  @Test func failedRecoveryRemainsRetryableUntilHelloSucceeds() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.startup-tests.\(UUID())"
    let transport = RecoveryTransport()
    let (runtime, identity) = try await pendingRuntime(transport: transport, directory: directory, service: service)
    let preferences = UserDefaults(suiteName: service)!, recorder = TelemetryRecorder()
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)
    defer {
      model.timerTask?.cancel(); model.observationTask?.cancel()
      try? runtime.replicas.tokens.delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    await model.start()
    #expect(!model.syncStarted && !model.accountTransition)
    #expect(model.restoringSignIn && model.pendingSignIn != nil && model.sheet == .you)
    #expect(!model.journal.inkVisible && !preferences.bool(forKey: "inkShown"))
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == identity.account)
    #expect(recorder.entries.withLock { $0.map(\.name) } == ["auth_restore"])
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["outcome": "failed"]])
    // Each recovery that fails doubles the wait for the next, so the wait says how many ran; a store no hello has named asks
    // beside them on its own (engine §9.2).
    try await Task.sleep(for: .milliseconds(500))
    #expect(model.recoveryDelayMs == 2_000)
    model.recoveryDue = ContinuousClock.now
    await model.resumeBackup()
    #expect(!model.syncStarted && !model.accountTransition)
    #expect(model.recoveryDelayMs == 4_000)
    await transport.release()
    try await completed(model)
    model.refresh()
    #expect(model.account == identity.account && !model.accountTransition)
    #expect(!model.restoringSignIn && model.pendingSignIn == nil && model.sheet == nil)
    #expect(!model.journal.inkVisible && !preferences.bool(forKey: "inkShown"))
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(model.recoveryDue == nil && model.recoveryDelayMs == Constants.backoffBaseMs)
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["outcome": "failed"], ["outcome": "signed_in"]])
  }

  // A phone seeded on the model server, then launched on every network the offline fixture plays. Startup runs first and
  // meets the network: with no path it asks nothing and settles offline, a refused connection fails its hello, and a
  // stalled one holds the hello in flight through everything after. Then writing, a routine, its workout and sets commit on
  // the phone, rooms switch, a resume changes nothing, You keeps or lacks the account and says why its doors wait, and a
  // cold launch on the same network finds all of it.
  @Test(.timeLimit(.minutes(1)), arguments: OfflineFixture.Mode.allCases, [false, true])
  func everyOfflineLaunchKeepsTheRoomsAndTheAccountOnThePhone(mode: OfflineFixture.Mode, signedIn: Bool) async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.offline-tests.\(UUID())"
    let preferences = UserDefaults(suiteName: service)!
    let tokens: any TokenStore, account: String?
    do {
      let seeded = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests), directory: directory, service: service)
      tokens = seeded.replicas.tokens
      let model = try AppModel(runtime: seeded, preferences: preferences)
      try await OfflineFixture.seed(model, signedIn: signedIn)
      account = model.account
    }
    defer {
      if let account { try? tokens.delete(for: account) }
      preferences.removePersistentDomain(forName: service)
    }
    #expect((account != nil) == signedIn)
    func launch() throws -> AppModel {
      let runtime = try #require(try OfflineFixture.runtime(mode, settings: AppSettings(arguments: ["app", "-server", "http://127.0.0.1:9"], bundle: .tests),
                                                            telemetry: NoopTelemetry(), directory: directory, service: service))
      return try AppModel(runtime: runtime, preferences: preferences)
    }

    let routine: ID<Routine>, session: ID<Session>
    do {
      let model = try launch()
      let before = OfflineLoader.asked.withLock { $0.count }
      let start = Task { await model.start() }
      let hellos = { OfflineLoader.asked.withLock { $0.dropFirst(before).filter { $0 == "/gym/v1/sync/hello" }.count } }
      // Each service is asked for itself. A stalled startup has one unanswered hello; an unreachable sender also checks fresh readiness.
      let met = { mode == .stalled ? hellos() == 1 && model.resumingBackup && !model.syncStarted
                                   : (mode == .noNetwork ? hellos() == 0 : hellos() >= 1) && model.syncStarted }
      for _ in 0..<300 where !met() { try await Task.sleep(for: .milliseconds(10)) }
      #expect(met() && model.observationTask != nil && model.timerTask != nil)
      #expect(model.account == account && model.runtime?.replicas.primary.status.online == (mode != .noNetwork))
      // Signed out, You draws its doors, and `offline` is the flag each door is disabled by, which the footer under them says.
      let you = YouSheet(model: model)
      #expect(you.signsIn == !signedIn && model.offline == (mode == .noNetwork))
      #expect(you.signInNote.map { String(localized: $0) } == (!signedIn && mode == .noNetwork ? "Sign-in needs a connection." : nil))
      model.openJournal()
      // Signed in, the page takes no words until the account's answers about AI are read or the read has failed.
      for _ in 0..<300 where !model.journal.editorEditable { try await Task.sleep(for: .milliseconds(10)) }
      model.journal.type(model.journal.document.body + " Cold."); model.journal.done()
      #expect(model.journal.document.body == "Saved on this phone. Cold." && !model.journal.dirty && !model.editorReadOnly)
      model.switchRoom(.gym)
      var draft = Draft(new: Routine(id: model.gym.runner.mint(Routine.self), name: "Offline routine", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
      #expect(saved(model.gym.save(&draft)))
      routine = draft.current.id
      session = try #require(model.gym.startWorkout(routineId: routine))
      model.gym.workout.weightKg = 60; model.gym.workout.reps = 8
      #expect(model.gym.workout.logSet() && model.gym.hideWorkout())
      model.scenePhaseChanged(.background); model.scenePhaseChanged(.active)
      #expect(model.gym.restoreWorkout() && model.gym.workout.sessionId == session && model.gym.workout.sets.count == 1)
      #expect(model.gym.workout.logSet() && model.gym.hideWorkout())
      model.switchRoom(.journal)
      model.journal.type(model.journal.document.body + " Resume."); model.journal.done()
      #expect(model.selectedRoom == .journal && model.account == account && !model.editorReadOnly)
      #expect(met())
      start.cancel(); await start.value
      model.timerTask?.cancel(); model.observationTask?.cancel(); model.gym.stop()
    }

    let reopened = try launch()
    defer { reopened.timerTask?.cancel(); reopened.observationTask?.cancel(); reopened.gym.stop() }
    #expect(reopened.account == account && reopened.journal.document.body == "Saved on this phone. Cold. Resume.")
    #expect(reopened.gym.routines.map(\.id) == [routine] && reopened.gym.openSession?.id == session && reopened.gym.workoutHidden)
    #expect(reopened.gym.workout.sessionId == session && reopened.gym.workout.sets.count == 2)
  }
}

@Observable @MainActor final class RecoveryPhase {
  var value = ScenePhase.active
}

private struct RecoveryHost: View {
  let model: AppModel
  let phase: RecoveryPhase
  var body: some View {
    Color.clear
      .onChange(of: phase.value) { _, value in model.scenePhaseChanged(value) }
      .modifier(AppStartup(model: model))
      .environment(\.scenePhase, phase.value)
  }
}

actor RecoveryGate {
  var waiting = false
  var cancelled = 0
  var blocked = false
  var continuations: [UUID: CheckedContinuation<Bool, Never>] = [:]

  func setBlocked() { blocked = true }

  func wait() async -> Bool {
    guard blocked else { return !Task.isCancelled }
    let id = UUID()
    return await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        guard !Task.isCancelled else { cancelled += 1; continuation.resume(returning: false); return }
        waiting = true
        continuations[id] = continuation
      }
    } onCancel: {
      Task { await self.cancel(id) }
    }
  }

  func cancel(_ id: UUID) {
    guard let continuation = continuations.removeValue(forKey: id) else { return }
    cancelled += 1; waiting = !continuations.isEmpty
    continuation.resume(returning: false)
  }

  func release() {
    blocked = false; waiting = false
    let waiting = continuations.values
    continuations.removeAll()
    for continuation in waiting { continuation.resume(returning: true) }
  }
}

// Services out of reach until `online`; the gym's hello, which the pending sign-in waits for, is counted and held.
nonisolated final class RecoveryTransport: StagedServices {
  struct State { var online = false; var active = 0; var maximumActive = 0 }
  let state = Mutex(State())
  let base = ModelBackend()
  let gate = RecoveryGate()

  func hold() async { state.withLock { $0.online = true }; await gate.setBlocked() }
  func release() async { state.withLock { $0.online = true }; await gate.release() }

  func hello(_ product: String, token: SessionToken?) async -> Reply<HelloResponse> {
    guard product == "gym" else { return state.withLock(\.online) ? await base.service(product).hello(token: token) : .unreachable }
    let online = state.withLock { state in
      state.active += 1; state.maximumActive = max(state.maximumActive, state.active)
      return state.online
    }
    defer { state.withLock { $0.active -= 1 } }
    guard online, await gate.wait() else { return .unreachable }
    return await base.service(product).hello(token: token)
  }
}
