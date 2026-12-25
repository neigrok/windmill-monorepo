import Foundation
import Testing
import SwiftUI
import UIKit
import DomainKit
import GymDomain
import JournalDomain
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncStore
import Synchronization
import SyncReplica
import SyncSchema
import SyncTesting
import WindmillPlatform
@testable import Windmill

@Suite @MainActor struct AppModelTests {
  // Where to start?'s Roadmap window opens the room and reports the choice, each switch after it is told in order, the one
  // left before its frame with no time, and a launch reopens the room.
  @Test func theRoadmapWindowOpensTheRoomAndALaunchReopensIt() async throws {
    let suite = "roadmap-room-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests),
                                 directory: URL.temporaryDirectory.appending(path: UUID().uuidString), service: "works.windmill.roadmap-tests.\(UUID())")
    let model = try AppModel(runtime: runtime, preferences: preferences, telemetry: telemetry)
    #expect(model.roadmap != nil && model.welcome)
    model.openRoom(.roadmap)
    #expect(model.selectedRoom == .roadmap && !model.welcome && preferences.string(forKey: "lastRoom") == "roadmap")
    model.switchRoom(.gym); model.switchRoom(.roadmap)
    func rooms() -> [String] {
      telemetry.entries.withLock { $0.filter { ["first_run_choice", "room_switched"].contains($0.name) }.map {
        "\($0.name) \($0.properties["action"] ?? $0.properties["room"] ?? "")\($0.durationMs == nil ? "" : " timed")"
      } }
    }
    for _ in 0..<250 where rooms().count < 3 { try await Task.sleep(for: .milliseconds(20)) }
    model.switchRoom(.gym); model.scenePhaseChanged(.background)
    #expect(rooms() == ["first_run_choice open_roadmap", "room_switched gym", "room_switched roadmap timed", "room_switched gym"])
    model.switchRoom(.roadmap)
    #expect(try AppModel(runtime: runtime, preferences: preferences).selectedRoom == .roadmap)
  }

  @Test func ordinaryBackupPreservesAnUnfinishedAdoption() async throws {
    let (_, owner, model, localRoutine) = try await twoRooms()
    let session = try #require(model.signInSession)
    let pending = model.pendingAdoptions
    #expect(!model.syncStarted && !model.restoringSignIn && model.pendingSignIn == nil)
    await model.resumeBackup()
    #expect(model.signInSession === session && model.pendingAdoptions == pending && pending.map(\.product) == ["journal", "gym"])
    #expect(model.adoptionAnswers.isEmpty && model.account == nil && model.sheet == .adoption)
    await model.adopt(.add, asked: model.pendingAdoptions)
    #expect(model.account == owner.account && model.sheet == nil && !model.editorReadOnly)
    #expect(model.gym.routines.contains { $0.id == localRoutine })
    await model.resumeBackup()
    #expect(model.syncStarted)
    try await AppScenario.backedUp(model)
    #expect(model.journal.document.body == "Account page\n\nLocal page")
  }

  @Test func adoptionCanBeDeferredWithoutDiscardingLocalWork() async throws {
    let (_, _, model, _) = try await twoRooms()
    let session = try #require(model.signInSession)
    model.closeSheet()
    #expect(!model.editorReadOnly && !model.gym.accountTransition && model.account == nil)
    model.journal.type("Written while sign-in is deferred"); model.journal.done()
    #expect(model.journal.document.body == "Written while sign-in is deferred" && !model.journal.dirty)
    await model.retryAuthenticatedSignIn()
    #expect(model.sheet == .adoption && model.editorReadOnly && !model.gym.accountTransition && model.signInSession === session)
    #expect(model.account == nil)
  }

  @Test func stalledLaunchKeepsLocalEditingAndRoomSwitchingAvailable() async throws {
    let server = ModelBackend(), transport = DelayedJournalTransport(base: server, delayHello: true)
    let model = try LineageFlowTests().fixture(server, syncTransport: transport)
    model.openJournal()
    let start = Task { await model.start() }
    await transport.gate.untilWaiting()
    #expect(!model.editorReadOnly && !model.gym.accountTransition && model.timerTask != nil)
    model.journal.type("Saved while hello has no answer")
    model.journal.done()
    #expect(model.journal.document.body == "Saved while hello has no answer" && !model.journal.dirty)
    model.switchRoom(.gym)
    #expect(model.selectedRoom == .gym)
    model.scenePhaseChanged(.background); model.scenePhaseChanged(.active)
    model.switchRoom(.journal)
    #expect(model.selectedRoom == .journal && !model.editorReadOnly)
    await transport.gate.release(); await start.value
    model.timerTask?.cancel(); model.observationTask?.cancel(); model.gym.stop()
  }

  @Test func cancelledPendingHelloCannotSwitchAccountsOrLockOfflineWriting() async throws {
    let server = ModelBackend(), transport = DelayedJournalTransport(base: server, delayHello: true)
    let model = try LineageFlowTests().fixture(server, syncTransport: transport)
    model.openJournal(); model.sheet = .code; model.email = "offline@example.com"; model.code = "482913"
    let request = Task { await model.verifyCode() }
    model.authTask = request
    await transport.gate.untilWaiting()
    model.closeSheet()
    #expect(!model.editorReadOnly && model.signInDeferred)
    model.journal.type("Still local after cancel"); model.journal.done()
    await transport.gate.release(); await request.value
    #expect(model.account == nil && model.sheet == nil && model.journal.document.body == "Still local after cancel")
  }

  func routine(_ model: AppModel, name: String) throws -> ID<Routine> {
    let id = model.gym.runner.mint(Routine.self)
    var draft = Draft(new: Routine(id: id, name: name, entries: [RoutineEntry(exerciseId: ID("back-squat"))]))
    let result = model.gym.runner.save(&draft, SaveRoutine.self)
    let receipt: Receipt<CommitReceipt>? = if case .saved(let receipt) = result { receipt } else { nil }
    _ = try #require(receipt)
    model.refresh()
    return id
  }

  func twoRooms(telemetry: any Telemetry = NoopTelemetry()) async throws -> (ModelBackend, AuthIdentity, AppModel, ID<Routine>) {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "two-rooms@example.com")
    try await existing.signIn(owner)
    existing.journal.type("Account page"); existing.journal.done()
    _ = try routine(existing, name: "Account routine")
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let local = try LineageFlowTests().fixture(server, telemetry: telemetry)
    local.journal.type("Local page"); local.journal.done()
    let localRoutine = try routine(local, name: "Local routine")
    try await local.signIn(server.identity(email: "two-rooms@example.com"))
    return (server, owner, local, localRoutine)
  }

  // A workout stands confirmed on the phone and none of the phone's changes waits.
  func workoutSettled(_ model: AppModel, _ id: ID<Session>, line: Int = #line) async throws {
    let engine = try #require(model.runtime).gymEngine, began = ContinuousClock.now
    var confirmed = false
    for _ in 0..<1_000 {
      confirmed = try model.gym.runner.read(Gym.scope) { try $0.confirmed(Session.self, id) != nil }
      let pending = try engine.store.read { try !$0.device().activeReplica.outbox.isEmpty }
      if confirmed && !pending { model.refresh(); return }
      try await Task.sleep(for: .milliseconds(10))
    }
    let waited = ContinuousClock.now - began, standing = try standing(engine, in: Gym.scope)
    throw AppFailure(message: "Gym writes did not settle in \(waited), asked for at line \(line): confirmed \(confirmed), \(standing)")
  }

  // What a phone still sends and how its engine stands, for the error of a wait that ran out. An answered change whose result
  // lies past what its scope was read up to waits for a pull, and one with no result for its push.
  func standing(_ engine: SyncEngine, in scope: ScopeRef) throws -> String {
    let (outbox, readUpTo) = try engine.store.read { tx in
      let replica = try tx.device().activeReplica
      return (replica.outbox, replica.cursors[scope]?.cleanSeq)
    }
    let changes = outbox.map { entry in
      let name = entry.intent.command?.name ?? "\(entry.intent.deltas.count) deltas"
      return "\(name) \(entry.state), result \(entry.resultSeq.map(String.init) ?? "none")"
    }
    let status = engine.status
    return "changes \(changes), scope read up to \(readUpTo.map(String.init) ?? "nothing"), online \(status.online), "
      + "unreachable \(status.unreachable), paused \(status.authPaused), stopped \(status.upgradeRequired || status.registryStop != nil)"
  }

  @Test func adoptingFinishedAndOpenWorkoutsNeverLosesSetsOrJoinsAnotherDevice() async throws {
    let server = ModelBackend(), remote = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "workout-adoption@example.com")
    try await remote.signIn(identity)
    let accountWorkout = ID<Session>("remote-workout-01")
    let now = try remote.gym.runner.moment().now.ms
    _ = try remote.gym.runner.run(StartSession(id: accountWorkout, startedAt: Instant(ms: now - 60_000)))
    await remote.runtime?.replicas.start()
    try await workoutSettled(remote, accountWorkout)

    let connectivity = SwitchedConnectivity()
    let local = try LineageFlowTests().fixture(server, seed: 21, connectivity: connectivity)
    let finished = ID<Session>("anon-finished-01"), open = ID<Session>("anon-open-01")
    var expected: [TrainingSet] = []
    for (id, start) in [(finished, now - 40_000), (open, now - 10_000)] {
      _ = try local.gym.runner.run(StartSession(id: id, startedAt: Instant(ms: start)))
      for i in 0..<2 {
        let set = TrainingSet(id: local.gym.runner.mint(TrainingSet.self), sessionId: id, exerciseId: ID("bench-press"),
                              weightKg: Double(60 + i), reps: 8,
                              note: "Preserved set \(i)", completedAt: Instant(ms: start + Int64(i + 1) * 1_000))
        _ = try local.gym.runner.run(AppendSet(set)); expected.append(set)
      }
      if id == finished { _ = try local.gym.runner.run(FinishSession(id: id, finishedAt: Instant(ms: start + 3_000))) }
    }
    try await local.signIn(server.identity(email: identity.email))
    #expect(local.pendingAdoptions.map(\.product) == ["gym"])
    await local.adopt(.add, asked: local.pendingAdoptions)
    await local.runtime?.replicas.start()
    try await workoutSettled(local, finished)
    local.refresh()
    #expect(local.account == identity.account)
    #expect(local.gym.sessions.contains { $0.id == finished && !$0.isOpen })
    #expect(Set(local.gym.sets.filter { $0.sessionId == finished }.map(\.id)) == Set(expected.filter { $0.sessionId == finished }.map(\.id)))
    #expect(local.gym.sets.allSatisfy { $0.sessionId != accountWorkout })
    #expect(local.gym.openSession?.id == accountWorkout)
    #expect(try local.runtime!.gymEngine.store.read { try $0.device().activeReplica.outbox.allSatisfy { !$0.isQueued } })
    #expect(local.gym.adoptionWorkouts.map { $0.session.id } == [open])
    let captured = try #require(local.gym.adoptionWorkouts.first)
    #expect(captured.sets.map(\.fields) == expected.filter { $0.sessionId == open }.map(\.fields))
    for notice in local.gym.notices { local.gym.dismissNotice(notice.id) }
    local.gym.stop()
    let reopened = try AppModel(runtime: #require(local.runtime), preferences: local.preferences)
    #expect(reopened.gym.adoptionWorkouts == [captured])
    connectivity.set(online: false)
    for _ in 0..<100 where reopened.runtime!.gymEngine.status.online { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!reopened.runtime!.gymEngine.status.online)
    reopened.gym.keepAdoptedWorkout(open)
    reopened.gym.keepAdoptedWorkout(open)
    #expect(try reopened.gym.runner.read(Gym.scope) { try $0.commands().filter { $0.command.name == "gym.importSession" && $0.command.args["id"] == open.json }.count } == 1)
    connectivity.set(online: true)
    reopened.runtime!.replicas.foreground()
    try await workoutSettled(reopened, open)
    reopened.refresh()
    #expect(reopened.gym.adoptionWorkouts.isEmpty)
    #expect(reopened.gym.sessions.count == 3 && reopened.gym.openSession?.id == accountWorkout)
    #expect(reopened.gym.sessions.first { $0.id == open }?.finishedAt == captured.sets.last?.completedAt)
    #expect(Set(reopened.gym.sets.map(\.id)) == Set(expected.map(\.id)))
    for set in expected { #expect(reopened.gym.sets.first { $0.id == set.id }?.fields == set.fields) }
    remote.runtime?.replicas.foreground()
    for _ in 0..<1_000 {
      remote.refresh()
      if Set(remote.gym.sets.map(\.id)) == Set(expected.map(\.id)) { break }
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(Set(remote.gym.sets.map(\.id)) == Set(expected.map(\.id)))
    #expect(try reopened.runtime!.gymEngine.store.read { try $0.device().activeReplica.outbox.allSatisfy { !$0.isQueued } })
    remote.gym.stop(); reopened.gym.stop()
  }

  @Test func oneQuestionNamesBothRoomsAndOneAnswerBindsThem() async throws {
    let recorder = TelemetryRecorder()
    let (_, owner, model, localRoutine) = try await twoRooms(telemetry: recorder)
    #expect(model.account == nil && model.editorReadOnly && model.sheet == .adoption)
    #expect(model.pendingAdoptions.map(\.product) == ["journal", "gym"] && model.signedOutWork[.journal]?.counts[Page.type] == 1)
    #expect(model.adoptionAlertTitle == "Add to your account?")
    #expect(model.adoptionAlertMessage == "This phone has 1 routine and 1 journal page from before you signed in. Your account already has training and journal pages. Add them, or discard them from this phone.")
    #expect(model.adoptionButtons == [.add, .discard, .cancelSignIn] && model.adoptionButtons.map(\.title) == ["Add", "Discard", "Cancel sign-in"])
    await model.press(.discard, asked: model.pendingAdoptions)
    #expect(model.sheet == .discardAdoption && model.adoptionAlertTitle == "Discard 1 routine and 1 journal page?")
    #expect(model.adoptionAlertMessage == "They are deleted from this phone. You can’t undo this.")
    #expect(model.adoptionButtons == [.cancelDiscard, .confirmDiscard] && model.adoptionButtons.map(\.title) == ["Cancel", "Discard"])
    await model.press(.cancelDiscard, asked: model.pendingAdoptions)
    #expect(model.sheet == .adoption && model.adoptionAlertTitle == "Add to your account?" && model.adoptionButtons == [.add, .discard, .cancelSignIn])
    #expect(model.account == nil && model.pendingAdoptions.map(\.product) == ["journal", "gym"])
    #expect(model.journal.document.body == "Local page" && model.gym.routines.contains { $0.id == localRoutine })
    await model.press(.discard, asked: model.pendingAdoptions)
    await model.press(.confirmDiscard, asked: model.pendingAdoptions)
    #expect(model.account == owner.account && !model.editorReadOnly && model.sheet == nil)
    #expect(model.adoptionAnswers.isEmpty && model.preferences.data(forKey: "roomAdoption") == nil)
    #expect(!model.gym.routines.contains { $0.id == localRoutine })
    #expect(recorder.entries.withLock { $0.filter { $0.name == "room_adoption_answered" }.map(\.properties) } ==
            [["room": "journal", "action": "discard"], ["room": "gym", "action": "discard"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "first_run_choice" && $0.properties["screen"] != "journal" }.map(\.properties) } == [
      ["screen": "adoption", "action": "discard"], ["screen": "discard_adoption", "action": "cancel"], ["screen": "adoption", "action": "discard"],
      ["screen": "adoption", "action": "discard"],
    ])
  }

  @Test func partialAnswerSurvivesModelRelaunchWithoutAskingJournalAgain() async throws {
    let (_, owner, model, localRoutine) = try await twoRooms()
    try model.saveAdoptionAnswers(["journal": .add], session: try #require(model.signInSession))
    let restored = try AppModel(runtime: #require(model.runtime), preferences: model.preferences)
    await restored.start()
    defer {
      restored.timerTask?.cancel(); restored.observationTask?.cancel(); restored.gym.stop()
    }
    #expect(restored.account == nil && restored.sheet == .adoption && restored.editorReadOnly)
    #expect(restored.adoptionAnswers == ["journal": .add])
    #expect(restored.pendingAdoptions.map(\.product) == ["gym"] && restored.adoptionQuestion.phrase == "1 routine")
    #expect(restored.adoptionQuestion.joins == "Either way, 1 journal page will join your account.")
    await restored.adopt(.add, asked: restored.pendingAdoptions)
    #expect(restored.account == owner.account && restored.sheet == nil && restored.pendingAdoptions.isEmpty)
    #expect(restored.gym.routines.contains { $0.id == localRoutine })
  }

  @Test func changedGymWorkAsksAgainAboutTheGymAloneAndKeepsTheJournalAnswer() async throws {
    let (_, _, model, _) = try await twoRooms()
    _ = try routine(model, name: "Another local routine")
    await model.adopt(.discard, asked: model.pendingAdoptions)
    #expect(model.account == nil && model.sheet == .adoption && model.error != nil)
    #expect(model.adoptionAnswers == ["journal": .discard])
    #expect(model.pendingAdoptions.map(\.product) == ["gym"] && model.adoptionQuestion.phrase == "2 routines")
    #expect(model.adoptionQuestion.joins == nil, "the page answered Discard joins nothing")
    #expect(model.gym.routines.count == 2)
    await model.adopt(.discard, asked: model.pendingAdoptions)
    #expect(model.account != nil && model.sheet == nil)
    #expect(!model.gym.routines.contains { $0.name == "Local routine" || $0.name == "Another local routine" })
  }

  @Test func gymAdoptionNamesWeighInsButNeverPreferencesOrMovementNames() async throws {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    try await existing.signIn(server.identity(email: "gym-counts@example.com"))
    _ = try routine(existing, name: "Account routine")
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try LineageFlowTests().fixture(server)
    var weighIn = Draft(new: WeighIn(day: model.journal.today, kg: 82.4))
    let weighInResult = model.gym.runner.save(&weighIn, SaveWeighIn.self)
    let weighInReceipt: Receipt<CommitReceipt>? = if case .saved(let receipt) = weighInResult { receipt } else { nil }
    _ = try #require(weighInReceipt)
    var preferences = Draft(new: GymPreferences())
    preferences.current.units = "lb"
    let preferencesResult = model.gym.runner.save(&preferences, SavePreferences.self)
    let preferencesReceipt: Receipt<CommitReceipt>? = if case .saved(let receipt) = preferencesResult { receipt } else { nil }
    _ = try #require(preferencesReceipt)
    _ = try #require(try model.gym.runner.run(RenameExercise(ID("back-squat"), name: "Renamed squat")).receipt)
    try await model.signIn(server.identity(email: "gym-counts@example.com"))
    #expect(model.account == nil && model.pendingAdoptions.map(\.product) == ["gym"])
    #expect(model.signedOutWork == [.gym: SignedOutWork(counts: [WeighIn.type: 1, GymPreferences.type: 1, ExerciseName.type: 1])])
    #expect(model.adoptionAlertMessage == "This phone has 1 weigh-in from before you signed in. Your account already has training. Add it, or discard it from this phone.")
    model.sheet = .discardAdoption
    #expect(model.adoptionAlertTitle == "Discard 1 weigh-in?")
    #expect(model.adoptionAlertMessage == "It is deleted from this phone. You can’t undo this.")
  }

  // A roadmap stands confirmed on the phone once the server holds it, and the server has acknowledged every change the
  // phone sent.
  func roadmapSettled(_ model: AppModel, _ tree: ID<RoadmapEntry>, line: Int = #line) async throws {
    let runtime = try #require(model.runtime), began = ContinuousClock.now
    var confirmed = false
    for _ in 0..<1_000 {
      confirmed = try runtime.roadmapRunner.read(RoadmapEntry.scope) { try $0.confirmed(RoadmapEntry.self, tree) != nil }
      let pending = try runtime.roadmapEngine.store.read { try $0.device().activeReplica.outbox.contains { $0.state != .acked } }
      if confirmed && !pending { return }
      try await Task.sleep(for: .milliseconds(10))
    }
    let waited = ContinuousClock.now - began, standing = try standing(runtime.roadmapEngine, in: RoadmapEntry.scope)
    throw AppFailure(message: "The roadmap did not settle in \(waited), asked for at line \(line): confirmed \(confirmed), \(standing)")
  }

  func roadmaps(_ model: AppModel) throws -> Set<ID<RoadmapEntry>> {
    try Set(#require(model.runtime).roadmapRunner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).map(\.id) })
  }

  // Roadmap · iOS 10.7: a roadmap made on a phone signed out is named in the sign-in question of an account that holds
  // roadmaps. Add joins it to the account, which then holds it beside its own; Discard deletes it from the phone and
  // leaves the account's own alone.
  @Test(arguments: [LineageAnswer.add, .discard])
  func aRoadmapMadeSignedOutIsNamedAtSignInAndAddJoinsItToTheAccount(answer: LineageAnswer) async throws {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "roadmap-adoption@example.com")
    try await existing.signIn(owner)
    let sail = try RoadmapFixture.plantLearnToSail(try #require(existing.runtime).roadmapRunner).tree
    await existing.runtime?.replicas.start()
    try await roadmapSettled(existing, sail)
    await existing.beginSignOut(); await existing.finishSignOut(.keep)

    let recorder = TelemetryRecorder()
    let local = try LineageFlowTests().fixture(server, telemetry: recorder)
    guard case .committed(let made, _) = try #require(local.runtime).roadmapRunner.runAct(CreateRoadmap(title: "Learn to cook")) else {
      Issue.record("Learn to cook was not made")
      return
    }
    try await local.signIn(server.identity(email: owner.email))
    #expect(local.account == nil && local.sheet == .adoption && local.pendingAdoptions.map(\.product) == ["roadmap"])
    #expect(local.signedOutWork[.roadmap]?.counts[RoadmapEntry.type] == 1)
    #expect(local.adoptionAlertMessage == "This phone has 1 roadmap from before you signed in. Your account already has roadmaps. Add it, or discard it from this phone.")
    if answer == .discard {
      await local.press(.discard, asked: local.pendingAdoptions)
      #expect(local.adoptionAlertTitle == "Discard 1 roadmap?")
    }
    await local.adopt(answer, asked: local.pendingAdoptions)
    #expect(local.account == owner.account && local.sheet == nil && local.pendingAdoptions.isEmpty)
    await local.runtime?.replicas.start()
    try await roadmapSettled(local, sail)
    if answer == .add { try await roadmapSettled(local, made.tree) }
    #expect(try roadmaps(local) == (answer == .add ? [sail, made.tree] : [sail]))
    #expect(recorder.entries.withLock { $0.filter { $0.name == "room_adoption_answered" }.map(\.properties) } == [["room": "roadmap", "action": answer.rawValue]])
  }

  // What is typed to Coach about no one roadmap is kept under one key, so the account's draft and the one typed signed out
  // meet in it. With no roadmap made signed out nothing is asked, as on the web, and the words of both are kept.
  @Test func whatWasTypedToCoachSignedOutGoesOnUnderTheAccountsWords() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server), runner = try #require(model.runtime).roadmapRunner
    func type(_ words: String) throws {
      let kept = try runner.runAct(KeepChatDraft(ChatDraft(step: nil, text: words, picture: nil), in: nil, photo: nil))
      #expect(kept.refusal == nil)
    }
    func typed() throws -> String? {
      try runner.read(RoadmapEntry.scope) { try ChatDrafts(of: nil, in: $0).draft(about: nil)?.text }
    }

    try await model.signIn(server.identity(email: "two-drafts@example.com"))
    let sail = try RoadmapFixture.plantLearnToSail(runner).tree
    await model.runtime?.replicas.start()
    try await roadmapSettled(model, sail)
    try type("Which boat first?")
    await model.beginSignOut(); await model.finishSignOut(.keep)
    #expect(try typed() == nil)

    try type("Which knots first?")
    try await model.signIn(server.identity(email: "two-drafts@example.com"))
    #expect(model.account != nil && model.sheet == nil)
    #expect(try typed() == "Which boat first?\n\nWhich knots first?")
  }

  // Roadmap · iOS 10.8: roadmap changes the account has not confirmed are counted in the sign-out question. Keep leaves
  // them on the phone until the account signs in here again, which sends them; Discard deletes them from the phone, so
  // the account never has them. Either way the phone signed out holds none of the account's roadmaps.
  @Test(arguments: [SignOutChoice.keep, .discard])
  func roadmapChangesTheAccountHasNotConfirmedAreCountedAtSignOutAndKeptOrDiscarded(choice: SignOutChoice) async throws {
    let server = ModelBackend(), connectivity = SwitchedConnectivity()
    let model = try LineageFlowTests().fixture(server, connectivity: connectivity)
    let owner = server.identity(email: "roadmap-sign-out@example.com")
    try await model.signIn(owner)
    let runner = try #require(model.runtime).roadmapRunner
    let sail = try RoadmapFixture.plantLearnToSail(runner, done: [])
    await model.runtime?.replicas.start()
    try await roadmapSettled(model, sail.tree)
    connectivity.set(online: false)
    for _ in 0..<100 where model.runtime!.replicas.primary.status.online { try await Task.sleep(for: .milliseconds(5)) }
    for step in ["choose", "parts", "rig"] { try RoadmapFixture.complete(step, of: sail, by: runner) }
    let marks = { try runner.read(sail.tree.overlay) { try $0.repository(StepMark.self).all(in: .drawn).count } }
    #expect(try marks() == 3)

    await model.beginSignOut()
    let session = try #require(model.signOutSession)
    #expect(session.unsent == 3 && model.signOutChanges == 3)
    #expect(AppModel.signOutMessage(unsent: model.signOutChanges)
            == "3 changes haven’t been confirmed by your account yet. Keep them on this phone until you sign in again, or discard them from this phone.")
    connectivity.set(online: true)
    await model.finishSignOut(choice)
    #expect(model.account == nil && model.signOutSession == nil)
    #expect(try roadmaps(model).isEmpty)

    // The sign-out revoked the session, so the account signs in here again with a new one.
    try await model.signIn(server.identity(email: owner.email))
    await model.runtime?.replicas.start()
    try await roadmapSettled(model, sail.tree)
    #expect(try roadmaps(model) == [sail.tree])
    #expect(try marks() == (choice == .keep ? 3 : 0))
  }

  // Roadmap · iOS 10.8: the sign-out question counts what the person did, each act once. A journal page and a routine
  // count as they always have, one change each, and a roadmap made, which writes its entry and its steps apart, counts
  // as one change though the engine holds two entries for it.
  @Test func theSignOutQuestionCountsEachActOnceSoARoadmapMadeIsOneChange() async throws {
    let server = ModelBackend(), connectivity = SwitchedConnectivity()
    let model = try LineageFlowTests().fixture(server, connectivity: connectivity)
    defer { model.gym.stop() }
    try await model.signIn(server.identity(email: "roadmap-acts@example.com"))
    await model.runtime?.replicas.start()
    connectivity.set(online: false)
    for _ in 0..<100 where model.runtime!.replicas.primary.status.online { try await Task.sleep(for: .milliseconds(5)) }
    model.journal.type("A page written offline."); model.journal.done()
    _ = try routine(model, name: "Offline routine")

    await model.beginSignOut()
    let before = try #require(model.signOutSession)
    #expect(before.unsent >= 2 && model.signOutChanges == before.unsent)
    await model.cancelSignOut()
    #expect(model.signOutSession == nil && model.signOutChanges == 0)

    guard case .committed = try #require(model.runtime).roadmapRunner.runAct(CreateRoadmap(title: "Learn to cook")) else {
      Issue.record("Learn to cook was not made")
      return
    }
    await model.beginSignOut()
    let after = try #require(model.signOutSession)
    #expect(after.unsent == before.unsent + 2 && model.signOutChanges == before.unsent + 1)
    await model.cancelSignOut()
  }

  // Roadmap · iOS 10.7: a roadmap made and deleted on a phone signed out is not named at sign-in, though the engine counts
  // it: added or discarded it stays deleted. Beside a roadmap that stands, the question names that one alone.
  @Test func aRoadmapMadeAndDeletedSignedOutIsNotNamedAtSignIn() async throws {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "roadmap-deleted@example.com")
    try await existing.signIn(owner)
    let sail = try RoadmapFixture.plantLearnToSail(try #require(existing.runtime).roadmapRunner).tree
    await existing.runtime?.replicas.start()
    try await roadmapSettled(existing, sail)
    await existing.beginSignOut(); await existing.finishSignOut(.keep)

    let local = try LineageFlowTests().fixture(server)
    let runner = try #require(local.runtime).roadmapRunner
    guard case .committed(let kept, _) = try runner.runAct(CreateRoadmap(title: "Learn to cook")),
          case .committed(let gone, _) = try runner.runAct(CreateRoadmap(title: "Learn to knit")),
          case .committed = try runner.runAct(DeleteRoadmap(tree: gone.tree)) else {
      Issue.record("the roadmaps were not made, or one not deleted")
      return
    }
    try await local.signIn(server.identity(email: owner.email))
    #expect(local.sheet == .adoption && local.pendingAdoptions.map(\.product) == ["roadmap"])
    #expect(local.pendingAdoptions.first?.counts[RoadmapEntry.type] == 2 && local.signedOutWork[.roadmap]?.counts[RoadmapEntry.type] == 1)
    #expect(local.adoptionAlertMessage == "This phone has 1 roadmap from before you signed in. Your account already has roadmaps. Add it, or discard it from this phone.")
    await local.adopt(.add, asked: local.pendingAdoptions)
    await local.runtime?.replicas.start()
    try await roadmapSettled(local, kept.tree)
    #expect(try roadmaps(local) == [sail, kept.tree])
  }

  // Roadmap · iOS 10.7: Coach's conversations made on a phone signed out are named beside its roadmaps, those that still
  // stand: one withdrawn before its answer began is not, though the engine counts it. Add takes them to the account with
  // the roadmap they are about.
  @Test func conversationsMadeSignedOutAreNamedBesideTheRoadmapsAtSignIn() async throws {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "roadmap-conversations@example.com")
    try await existing.signIn(owner)
    let sail = try RoadmapFixture.plantLearnToSail(try #require(existing.runtime).roadmapRunner).tree
    await existing.runtime?.replicas.start()
    try await roadmapSettled(existing, sail)
    await existing.beginSignOut(); await existing.finishSignOut(.keep)

    let local = try LineageFlowTests().fixture(server)
    let runner = try #require(local.runtime).roadmapRunner
    guard case .committed(let made, _) = try runner.runAct(CreateRoadmap(title: "Learn to cook")), let cook = made.tree.record.string,
          case .committed(let asked, _) = try runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: cook), question: "Where do I start?")),
          case .committed = try runner.runAct(RoadmapDomain.EndTurn(asked.coach, state: .completed, text: "Boil water.")),
          case .committed(let next, _) = try runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: nil), question: "What should I learn next?")),
          case .committed = try runner.runAct(RoadmapDomain.EndTurn(next.coach, state: .completed, text: "Sailing.")),
          case .committed(let withdrawn, _) = try runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: cook), question: "Never asked")),
          case .committed = try runner.runAct(RoadmapDomain.WithdrawTurn(turn: withdrawn)) else {
      Issue.record("the roadmap or its conversations were not made")
      return
    }
    try await local.signIn(server.identity(email: owner.email))
    #expect(local.sheet == .adoption && local.pendingAdoptions.map(\.product) == ["roadmap"])
    #expect(local.pendingAdoptions.first?.counts[RoadmapDomain.CoachThread.type] == 3 && local.signedOutWork[.roadmap]?.counts[RoadmapDomain.CoachThread.type] == 2)
    #expect(local.adoptionAlertMessage
            == "This phone has 1 roadmap and 2 conversations from before you signed in. Your account already has roadmaps. Add them, or discard them from this phone.")
    await local.press(.discard, asked: local.pendingAdoptions)
    #expect(local.adoptionAlertTitle == "Discard 1 roadmap and 2 conversations?")
    await local.adopt(.add, asked: local.pendingAdoptions)
    #expect(local.account == owner.account && local.pendingAdoptions.isEmpty)
    let about = try #require(local.runtime).roadmapRunner.read(RoadmapDomain.CoachThread.scope) { try $0.repository(RoadmapDomain.CoachThread.self).all(in: .drawn).map(\.treeId).sorted { ($0 ?? "") < ($1 ?? "") } }
    #expect(about == [nil, cook])
  }

  // With no roadmap made signed out left standing, the roadmap work joins the account unasked, as the journal's does with
  // no page written, and the roadmap deleted stays deleted.
  @Test func roadmapWorkWithNoRoadmapStandingJoinsTheAccountUnasked() async throws {
    let server = ModelBackend(), existing = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "roadmap-none-standing@example.com")
    try await existing.signIn(owner)
    let sail = try RoadmapFixture.plantLearnToSail(try #require(existing.runtime).roadmapRunner).tree
    await existing.runtime?.replicas.start()
    try await roadmapSettled(existing, sail)
    await existing.beginSignOut(); await existing.finishSignOut(.keep)

    let local = try LineageFlowTests().fixture(server)
    let runner = try #require(local.runtime).roadmapRunner
    guard case .committed(let gone, _) = try runner.runAct(CreateRoadmap(title: "Learn to knit")),
          case .committed = try runner.runAct(DeleteRoadmap(tree: gone.tree)) else {
      Issue.record("Learn to knit was not made and deleted")
      return
    }
    try await local.signIn(server.identity(email: owner.email))
    #expect(local.account == owner.account && local.sheet == nil && local.signInSession == nil)
    await local.runtime?.replicas.start()
    try await roadmapSettled(local, sail)
    #expect(try roadmaps(local) == [sail])
  }

  @Test func existingGymAloneSuppressesWelcome() throws {
    let model = try OnboardingLaunchTests().model()
    _ = try routine(model, name: "A routine already here")
    #expect(model.journal.room?.days.isEmpty == true && model.preferences.string(forKey: "lastRoom") == nil)
    let restored = try AppModel.again(model)
    #expect(restored.gym.hasData && !restored.welcome)
  }

  @Test func anonymousLastRoomPersistsWithoutGymOrJournalWriting() throws {
    let model = try OnboardingLaunchTests().model()
    model.openRoom(.gym)
    let gymLaunch = try AppModel.again(model)
    #expect(gymLaunch.account == nil && gymLaunch.selectedRoom == .gym && !gymLaunch.welcome)
    #expect(!gymLaunch.gym.hasData && gymLaunch.journal.room?.days.isEmpty == true)
    gymLaunch.switchRoom(.journal)
    let journalLaunch = try AppModel.again(model)
    #expect(journalLaunch.account == nil && journalLaunch.selectedRoom == .journal && !journalLaunch.welcome)
  }

  @Test func leavingTheAppleRemovalQuestionCountsAsOneCancel() throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try JournalModelTests().fixture(telemetry: recorder)
    let cancels = { recorder.entries.withLock { $0.filter { $0.name == "first_run_choice" && $0.properties == ["screen": "24c", "action": "cancel"] }.count } }
    model.askToRemoveApple()
    #expect(model.removingApple)
    model.cancelAppleRemoval(); model.cancelAppleRemoval()
    #expect(!model.removingApple && cancels() == 1)
    model.askToRemoveApple(); model.confirmAppleRemoval(); model.cancelAppleRemoval()
    #expect(!model.removingApple && cancels() == 1)
  }

  @Test func failedGymReadBlocksSignInUntilRoomCanBeFlushed() async throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder()
    let runtime = try GymModelTests().runtime(failing: fault, telemetry: recorder)
    let model = try AppModel(runtime: runtime, preferences: UserDefaults(suiteName: UUID().uuidString)!, telemetry: recorder)
    fault.point.withLock { $0 = .read }; model.gym.refresh()
    #expect(model.gym.readFailed)
    let identity = AuthIdentity(account: "blocked-account", token: SessionToken("unused-token"), name: "You", email: "blocked@example.com")
    await #expect(throws: AppFailure.self) { try await model.signIn(identity) }
    #expect(model.account == nil && model.signInSession == nil && !model.accountTransition)
    #expect(model.gym.readFailed && model.error == "Gym could not be read from this phone. Try again.")
    fault.point.withLock { $0 = nil }
    #expect(model.flushRooms() && !model.gym.readFailed)
    #expect(try runtime.account() == nil)
  }

  @Test func updateRequiredAtSignInAsksOnceKeepsTheSignInPendingAndTheRoomsOpen() async throws {
    let recorder = TelemetryRecorder()
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let updates = { recorder.entries.withLock { $0.filter { $0.name == "client_update_required" }.map(\.properties) } }
    model.openJournal()
    server.state.withLock { $0.upgradeRequired = true }
    model.sheet = .code; model.email = "update@example.com"; model.code = "482913"
    await model.verifyCode()
    #expect(model.updateAlert && model.updateRequired && model.updateTrigger == "sign_in" && model.signInPending)
    #expect(model.error == nil && model.sheet == .you && model.pendingSignIn != nil && model.account == nil)
    #expect(model.updateMessage == "Update Windmill to sign in. Your work is saved on this phone.")
    #expect(!model.editorReadOnly && recorder.entries.withLock { !$0.contains { $0.name == "client_error" } })
    // Asking records nothing; the alert is recorded by the presenter once it is on screen.
    #expect(updates().isEmpty)
    model.updateAlertPresented()
    model.keepWorkingWithoutUpdate(); model.noticeUpdateRequired()
    #expect(!model.updateAlert)
    model.journal.type("Written while the update waits"); model.journal.done()
    #expect(model.journal.document.body == "Written while the update waits" && !model.journal.dirty)
    model.getUpdate(); model.updateOpened(false)
    #expect(model.updateOpenFailed)
    model.dismissUpdateFailure()
    #expect(!model.updateOpenFailed)
    #expect(updates() == [["state": "shown", "status": "426", "trigger": "sign_in"], ["action": "keep", "trigger": "sign_in"],
                          ["action": "update", "trigger": "sign_in"], ["action": "update", "outcome": "failed", "trigger": "sign_in"]])
  }

  // Signed out nothing syncs, so the alert names what the update unlocks.
  @Test func theUpdateAlertNamesSyncingOnlyForAnAccount() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    #expect(model.updateMessage == "Update Windmill to sign in. Your work is saved on this phone.")
    try await model.signIn(server.identity(email: "message@example.com"))
    #expect(model.updateMessage == "Update Windmill to keep syncing. Your work is saved on this phone.")
  }

  // A sign-in an old app cannot finish is not a dead end: You stays You, and the sign-in can be given up,
  // which revokes the verified session and leaves nothing for the next launch to resume.
  @Test func aPendingSignInIsASectionOfYouAndCanBeCancelled() async throws {
    let recorder = TelemetryRecorder()
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let runtime = try #require(model.runtime)
    model.openJournal()
    server.state.withLock { $0.upgradeRequired = true }
    model.sheet = .code; model.email = "update@example.com"; model.code = "482913"
    await model.verifyCode()
    #expect(model.signInPending && model.updateRequired && model.sheet == .you)
    #expect(model.identityTitle == "Not signed in" && model.identityStatus == "Syncing paused" && model.syncingPaused)
    let pending = try #require(model.pendingSignIn)
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == pending.identity.account)
    #expect(runtime.replicas.tokens.token(for: pending.identity.account) == pending.identity.token)
    model.openYou()
    #expect(model.sheet == .you)
    await model.cancelSignIn()
    #expect(!model.signInPending && model.sheet == .you && model.error == nil && !model.editorReadOnly)
    #expect(model.identityStatus == nil && !model.syncingPaused, "Signed out with nothing finishing, the identity has no status")
    // The engine heard the server's 426 at the sign-in hello and keeps it; only the sign-in's own flag is cleared.
    #expect(!model.updateRequiredAtSignIn && model.updateTrigger == "sync")
    #expect(model.preferences.string(forKey: "pendingAuthMethod") == nil)
    #expect(try runtime.replicas.primary.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(runtime.replicas.tokens.token(for: pending.identity.account) == nil)
    for _ in 0..<100 where server.state.withLock({ $0.sessions[pending.identity.token.value] != nil }) { try await Task.sleep(for: .milliseconds(20)) }
    #expect(server.state.withLock { $0.sessions[pending.identity.token.value] } == nil, "the verified session is revoked")
    #expect(recorder.entries.withLock { $0.filter { $0.name == "auth_signed_in" }.map(\.properties) } ==
            [["method": "email", "outcome": "failed"], ["method": "email", "outcome": "cancelled"]])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "first_run_choice" }.map(\.properties) }.contains(["screen": "auth_pending", "action": "cancel"]))
    let relaunched = try AppModel(runtime: runtime, preferences: model.preferences, telemetry: recorder)
    #expect(relaunched.pendingSignIn == nil && !relaunched.restoringSignIn && relaunched.sheet == nil)
  }

  // Sign out raises one question over You and answers it there; its choices are You's.
  @Test func signOutAsksOverYouAndCountsWhatTheAccountHasNotConfirmed() async throws {
    let recorder = TelemetryRecorder()
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server, telemetry: recorder)
    try await model.signIn(server.identity(email: "asks-once@example.com"))
    model.sheet = .you
    recorder.entries.withLock { $0.removeAll() }
    await model.beginSignOut()
    #expect(model.sheet == .you && model.signOutSession != nil)
    await model.cancelSignOut()
    #expect(model.sheet == .you && model.signOutSession == nil && model.account != nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "first_run_choice" }.map(\.properties) } ==
            [["screen": "you", "action": "sign_out"], ["screen": "you", "action": "cancel"]])
    #expect([0, 1, 3].map(AppModel.signOutMessage(unsent:)) == [
      "Your pages and log stay in your account and leave this phone.",
      "1 change hasn’t been confirmed by your account yet. Keep it on this phone until you sign in again, or discard it from this phone.",
      "3 changes haven’t been confirmed by your account yet. Keep them on this phone until you sign in again, or discard them from this phone."])
  }

  // An answer the sign-out cannot carry out closes the question, keeps the account and says why under Sign out until it is tapped again.
  @Test func aRefusedSignOutEndsItsQuestionAndKeepsTheReasonUntilSignOutIsTappedAgain() async throws {
    let recorder = TelemetryRecorder()
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let identity = server.identity(email: "refused@example.com")
    try await model.signIn(identity)
    model.journal.type("Counted"); model.journal.save(); model.journal.done()
    model.sheet = .you
    await model.beginSignOut()
    let asked = try #require(model.signOutSession)
    #expect(try model.journal.runner.run(SavePage(day: model.journal.today, document: PageDocument(body: "Written while asked"), typedOver: PageDocument(body: "Counted"))).refusal == nil)
    recorder.entries.withLock { $0.removeAll() }
    await model.finishSignOut(.discard)
    #expect(model.account == identity.account && model.sheet == .you && model.signOutSession == nil && !model.editorReadOnly)
    #expect(model.signOutRefusal == "Something changed while you chose. Sign out again." && model.error == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "auth_signed_out" || $0.name == "first_run_choice" }.map(\.properties) } ==
            [["screen": "you", "action": "discard"], ["outcome": "refused"]])
    await model.beginSignOut()
    let askedAnew = try #require(model.signOutSession)
    #expect(model.signOutRefusal == nil && askedAnew !== asked, "Sign out asks anew, counting what changed")
    await model.finishSignOut(.discard)
    #expect(model.account == nil && model.signOutRefusal == nil)
  }

  // A sign-out that cannot begin says why under Sign out and records the refusal after the tap: a room that cannot save
  // says so in its own words, and any other failure is one written sentence. Nothing waits in the sign-in steps' error.
  @Test(arguments: [(TxName.commit, "Couldn't save on this phone. Your writing stays in the editor. Try again."),
                    (TxName.signOutRelease, "Couldn't sign out. Try again.")])
  func aSignOutThatCannotBeginSaysWhyUnderSignOut(_ failing: TxName, _ reason: String) async throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder(), server = ModelBackend()
    let model = try LineageFlowTests().fixture(server, crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw AppFailure(message: "private-fault-marker") }
    }, telemetry: recorder)
    let identity = server.identity(email: "cannot-begin@example.com")
    try await model.signIn(identity)
    model.journal.type("Not saved yet")
    model.sheet = .you
    recorder.entries.withLock { $0.removeAll() }
    fault.point.withLock { $0 = .beforeCommit(failing) }
    await model.beginSignOut()
    fault.point.withLock { $0 = nil }
    #expect(model.account == identity.account && model.sheet == .you && model.signOutSession == nil && !model.editorReadOnly)
    #expect(model.signOutRefusal == reason && model.error == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "auth_signed_out" || $0.name == "first_run_choice" }.map(\.properties) } ==
            [["screen": "you", "action": "sign_out"], ["outcome": "refused"]])
    await model.beginSignOut()
    #expect(model.signOutSession != nil && model.signOutRefusal == nil, "Sign out asks anew once the phone can begin it")
  }

  // An answer that fails for a reason of the phone's own is one written sentence under Sign out, never the error's own text.
  @Test func aSignOutAnswerThatFailsSaysOneWrittenSentence() async throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder(), server = ModelBackend()
    let model = try LineageFlowTests().fixture(server, crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw AppFailure(message: "private-fault-marker") }
    }, telemetry: recorder)
    let identity = server.identity(email: "answer-fails@example.com")
    try await model.signIn(identity)
    model.sheet = .you
    await model.beginSignOut()
    _ = try #require(model.signOutSession)
    recorder.entries.withLock { $0.removeAll() }
    fault.point.withLock { $0 = .beforeCommit(.signOutFinish) }
    await model.finishSignOut(.keep)
    fault.point.withLock { $0 = nil }
    #expect(model.account == identity.account && model.signOutSession == nil && !model.editorReadOnly)
    #expect(model.signOutRefusal == "Couldn't sign out. Try again." && model.error == nil)
    #expect(recorder.entries.withLock { $0.filter { ["auth_signed_out", "first_run_choice", "client_error"].contains($0.name) }.map(\.properties) } == [
      ["screen": "you", "action": "keep"], ["operation": "auth_sign_out", "failure_kind": "unexpected"], ["outcome": "refused"]])
  }

  // A finished sign-out takes the account's name and address off this phone, whichever way it ends, and the sign-in steps
  // open blank for whoever signs in next.
  @Test(arguments: [SignOutChoice.keep, .discard]) func aFinishedSignOutLeavesNoNameOrAddressOnThePhone(_ choice: SignOutChoice) async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "residue@example.com")
    let residue = { ["accountName:", "accountEmail:"].map { model.preferences.string(forKey: $0 + identity.account) } }
    let steps = { [model.email, model.code, model.appleReceiptEmail, model.codeSentAt == nil ? "-" : "sent"] }
    model.email = "residue@example.com"; model.code = "482913"; model.codeSentAt = Date(); model.appleReceiptEmail = "residue@example.com"
    model.preferences.set("first-workout", forKey: GymModel.keepReceipt)
    try await model.signIn(identity)
    #expect(residue() == ["Sam", "residue@example.com"])
    await model.beginSignOut(); await model.finishSignOut(choice)
    #expect(model.account == nil && residue() == [nil, nil])
    #expect(model.preferences.string(forKey: GymModel.keepReceipt) == "first-workout", "the receipt's Keep it is offered once per phone")
    #expect(steps() == ["", "", "", "-"])
  }

  // You's identity is the account's name, or its email, never "You"; its one line is the account's backup, paused or not.
  @Test func youNamesTheAccountAndStatesWhetherItIsBackedUp() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    #expect(model.identityTitle == "Not signed in" && model.identityStatus == nil)
    let identity = server.identity(email: "named@example.com")
    try await model.signIn(identity)
    model.journal.type("Waiting to send"); model.journal.save(); model.journal.done()
    for _ in 0..<100 where model.identityStatus != "Not backed up yet" { try await Task.sleep(for: .milliseconds(20)) }
    #expect(model.identityTitle == "Sam" && model.identityStatus == "Not backed up yet")
    await model.runtime?.replicas.start()
    for _ in 0..<200 where model.identityStatus != "Backed up" { try await Task.sleep(for: .milliseconds(20)) }
    #expect(model.identityStatus == "Backed up" && !model.syncingPaused)
    let relaunched = try AppModel(runtime: #require(model.runtime), preferences: model.preferences)
    #expect(relaunched.identityTitle == "Sam" && relaunched.accountEmail == "named@example.com")
    model.preferences.removeObject(forKey: "accountName:\(try #require(model.account))")
    let unnamed = try AppModel(runtime: #require(model.runtime), preferences: model.preferences)
    #expect(unnamed.identityTitle == "named@example.com")
    server.state.withLock { $0.sessions[identity.token.value] = nil }
    model.journal.type("Waiting on the sign-in"); model.journal.save(); model.journal.done()
    await model.runtime?.replicas.start()
    for _ in 0..<100 where !model.authPaused { try await Task.sleep(for: .milliseconds(20)) }
    #expect(model.identityTitle == "Sam" && model.identityStatus == "Syncing paused" && model.syncingPaused)
  }

  // Signed out, You says in one line what this phone keeps, one count for each room that holds something; a phone that
  // holds nothing is only not signed in. The Roadmap room follows its list from launch, unopened; the test bundle's copy of
  // the engine notifies no observer in the app's, so its reads are asked for.
  @Test func signedOutYouSaysInOneLineWhatThisPhoneKeeps() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    let identity = { [model.identityTitle, model.identityStatus] }
    #expect(identity() == ["Not signed in", nil])
    _ = try routine(model, name: "Push A")
    #expect(identity() == ["Only on this phone", "1 routine"])
    model.journal.type("A page"); model.journal.save(); model.journal.done(); model.refresh()
    #expect(identity() == ["Only on this phone", "1 page, 1 routine"])

    let room = try #require(model.roadmap)
    room.start()
    _ = try RoadmapFixture.plantLearnToSail(try #require(model.runtime).roadmapRunner)
    for _ in 0..<200 where room.rootCount == 0 {
      try await Task.sleep(for: .milliseconds(10))
      room.observe()
    }
    #expect(identity() == ["Only on this phone", "1 page, 1 routine, 1 roadmap"])
  }

  // A paused account signs in again from You: the step stands over it, closing the step leaves You paused, and the account's
  // own sign-in brings back You, backed up.
  @Test func aPausedAccountSignsInAgainOverYou() async throws {
    let recorder = TelemetryRecorder(), server = ModelBackend()
    let model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let identity = server.identity(email: "again@example.com")
    try await model.signIn(identity)
    model.sheet = .you
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    model.signInAgain()
    #expect(model.sheet == .you && !model.signingInAgain, "A session in force has nothing to sign in again")

    server.state.withLock { $0.sessions[identity.token.value] = nil }
    model.journal.type("Waiting on the sign-in"); model.journal.save(); model.journal.done()
    await model.runtime?.replicas.start()
    for _ in 0..<100 where !model.authPaused { try await Task.sleep(for: .milliseconds(20)) }
    recorder.entries.withLock { $0.removeAll() }

    model.signInAgain()
    #expect(model.sheet == .roomSignIn && model.signingInAgain)
    model.closeSignInAgain()
    #expect(model.sheet == .you && !model.signingInAgain && model.authPaused)

    model.signInAgain()
    model.email = "again@example.com"; model.sheet = .address
    #expect(model.signingInAgain, "Its steps stand over You as the doors do")
    await model.sendCode(); model.code = "482913"; await model.verifyCode()
    #expect(model.sheet == .you && !model.signingInAgain && model.account == identity.account)
    #expect(!model.authPaused, "The step stays up until the pause has cleared, so You never draws it again")
    await model.loadSignInMethods()
    #expect(model.signInMethods.map(\.kind) == ["email", "apple"], "You reads the account's doors as it returns")
    for _ in 0..<200 where model.identityStatus != "Backed up" { try await Task.sleep(for: .milliseconds(20)) }
    #expect(model.identityStatus == "Backed up")
    #expect(recorder.entries.withLock { $0.filter { $0.name == "first_run_choice" }.map(\.properties) } == [
      ["action": "sign_in", "screen": "you"], ["action": "close", "screen": "room_sign_in"], ["action": "sign_in", "screen": "you"]])
  }

  // A pause that clears while You stands open: You reads again what needs the account's token, as its first read had none.
  // The app builds the runtime: the test bundle links its own copy of the engine, whose changes no view of the app observes.
  @Test func youReadsTheAccountsDoorsOnceItsPauseClears() async throws {
    let service = "works.windmill.you-tests.\(UUID())", preferences = UserDefaults(suiteName: service)!
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests),
                                 directory: URL.temporaryDirectory.appending(path: UUID().uuidString), service: service)
    let server = try #require(runtime.auth.fake), identity = server.identity(email: "again@example.com")
    let model = try AppModel(runtime: runtime, preferences: preferences)
    defer {
      model.gym.stop(); runtime.replicas.leave()
      try? KeychainTokenStore(service: service).delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    try await model.signIn(identity)
    server.state.withLock { $0.sessions[identity.token.value] = nil }
    await runtime.replicas.start()
    for _ in 0..<100 where !model.authPaused { try await Task.sleep(for: .milliseconds(20)) }
    model.sheet = .you

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: YouSheet(model: model))
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }
    try await Task.sleep(for: .milliseconds(200))
    #expect(model.authPaused && model.signInMethods.isEmpty)

    _ = try await runtime.replicas.signIn(account: identity.account, token: server.identity(email: "again@example.com").token)
    for _ in 0..<200 where model.signInMethods.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
    #expect(!model.authPaused && model.error == nil && model.signInMethods.map(\.kind) == ["email"])
  }

  // A page still fading out as the keyboard comes can stop the app for good, so none is left by then, however quickly the steps
  // followed each other.
  @Test func aStepWithAFieldReplacesThePageAtOnce() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.sheet = .you

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: AccountSheet(model: model))
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }

    func views<Kind: UIView>(_ kind: Kind.Type, in view: UIView) -> [Kind] {
      view.subviews.flatMap { child in ((child as? Kind).map { [$0] } ?? []) + views(kind, in: child) }
    }
    for _ in 0..<200 where views(UINavigationBar.self, in: window).isEmpty { try await Task.sleep(for: .milliseconds(10)) }
    try #require(views(UINavigationBar.self, in: window).count == 1)

    model.sheet = .address
    for _ in 0..<200 where views(UITextField.self, in: window).isEmpty { try await Task.sleep(for: .milliseconds(10)) }
    #expect(views(UITextField.self, in: window).count == 1)
    #expect(views(UINavigationBar.self, in: window).count == 1, "You has gone as the address asks for the keyboard")

    model.sheet = .appleNoAccount
    try await Task.sleep(for: .milliseconds(80))
    model.sheet = .code
    func fields() -> [String?] { views(UITextField.self, in: window).map(\.placeholder) }
    for _ in 0..<200 where !fields().contains("6-digit code") { try await Task.sleep(for: .milliseconds(10)) }
    #expect(fields() == ["6-digit code"], "The address, two steps back, has gone too")
  }

  @Test func theEnginesUpdateFlagSpeaksOncePerLaunch() async throws {
    let recorder = TelemetryRecorder()
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server, telemetry: recorder)
    try await model.signIn(server.identity(email: "flag@example.com"))
    model.noticeUpdateRequired()
    #expect(!model.updateAlert && !model.updateRequired)
    server.state.withLock { $0.upgradeRequired = true }
    await model.runtime?.replicas.start()
    for _ in 0..<100 where model.runtime?.upgradeRequired != true { try await Task.sleep(for: .milliseconds(20)) }
    model.noticeUpdateRequired()
    #expect(model.updateAlert && model.updateTrigger == "sync" && model.identityStatus == "Syncing paused")
    #expect(model.updateMessage == "Update Windmill to keep syncing. Your work is saved on this phone.")
    model.updateAlertPresented()
    model.getUpdate(); model.updateOpened(true); model.noticeUpdateRequired()
    #expect(!model.updateAlert && !model.updateOpenFailed)
    let relaunched = try AppModel(runtime: #require(model.runtime), preferences: model.preferences, telemetry: recorder)
    relaunched.noticeUpdateRequired()
    #expect(relaunched.updateAlert)
    relaunched.updateAlertPresented()
    #expect(recorder.entries.withLock { $0.filter { $0.name == "client_update_required" }.map(\.properties) } ==
            [["state": "shown", "status": "426", "trigger": "sync"], ["action": "update", "trigger": "sync"], ["state": "shown", "status": "426", "trigger": "sync"]])
  }

  // The choice is the window's interface style, so every room, sheet and keyboard answers it; System leaves it to the phone.
  @Test func appearanceIsChosenOnceAndRemembered() throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try JournalModelTests().fixture(telemetry: recorder)
    #expect(model.appearance == .system)
    model.chooseAppearance(.dark); model.chooseAppearance(.dark)
    #expect(try AppModel.again(model).appearance == .dark)
    #expect(AppModel.Appearance.allCases.map(\.style) == [.light, .dark, .unspecified])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "appearance_chosen" }.map(\.properties) } == [["appearance": "dark"]])
  }

  // Signing out, the Roadmap room keeps nothing of the account: neither the ids of the notices it told nor, in memory, a
  // roadmap's name or a change set aside. The test bundle's copy of the engine notifies no observer in the app's, so each
  // read is asked for.
  @Test func signOutLeavesTheRoadmapRoomNothingOfTheAccount() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    defer { model.gym.stop() }
    try await model.signIn(server.identity(email: "roadmap-signing-out@example.com"))
    let room = try #require(model.roadmap)
    _ = try RoadmapFixture.plantLearnToSail(try #require(model.runtime).roadmapRunner)
    await model.runtime?.replicas.start()
    room.roomOpened()
    for _ in 0..<800 where room.roadmaps.isEmpty {
      try await Task.sleep(for: .milliseconds(10))
      room.observe()
    }
    model.preferences.set(["notice:g1/0"], forKey: RoadmapModel.toldNotices)
    room.landed.listOpen = true
    #expect(!room.landed.remembered.isEmpty)
    await model.beginSignOut(); await model.finishSignOut(.keep)
    #expect(model.account == nil)
    #expect(model.preferences.object(forKey: RoadmapModel.toldNotices) == nil)
    #expect(room.landed.remembered.isEmpty && !room.landed.listOpen && room.landed.told.isEmpty && room.landed.waiting.isEmpty)
  }

  // Signing out with Discard, and a launch after, leave the answers on the phone as they stood: mirrored from the account, never given signed out.
  @Test func signingOutWithDiscardKeepsTheAnswersMirroredFromTheAccount() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    defer { model.gym.stop() }
    try await model.signIn(server.identity(email: "answers-kept@example.com"))
    let account = try #require(model.account)
    model.aiServices.change(.coach, to: .on, from: .settings)
    let echoes = try #require(model.aiServices.ask(at: .openJournal))
    _ = model.aiServices.answer(echoes, with: .leaveOff)
    let answered = AiServicesModelTests.line(model.aiServices.copy)

    await model.beginSignOut()
    await model.finishSignOut(.discard)
    let relaunched = AiServicesModel(door: UnreachableAiServicesDoor(), preferences: model.preferences, account: nil, clock: SystemClock(), telemetry: NoopTelemetry())

    #expect(model.account == nil)
    #expect(answered.replacing(/@\d+/, with: "@t") == "coach=on@t talk=unasked echoes=off@t pending \(account): coach,echoes")
    #expect(AiServicesModelTests.line(model.aiServices.copy) == answered)
    #expect(AiServicesModelTests.line(relaunched.copy) == answered)
  }

  // Roadmap on iOS §4: a roadmap's address the system hands the app while the account is changing waits for the change to
  // end. Then You, standing over the journal, closes, the Roadmap room comes to the front, and the step's page opens on the
  // roadmap the address names, not on the one the room last showed. The app builds the runtime, so the room comes to its
  // list as in the app: told by its views, with no read asked for.
  @Test func aRoadmapLinkWaitsOutAnAccountChangeThenClosesYouAndOpensItsStepInTheRoadmapRoom() async throws {
    let service = "works.windmill.roadmap-link-tests.\(UUID())", preferences = try #require(UserDefaults(suiteName: service))
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server", "-server", "http://127.0.0.1:1"], bundle: .tests),
                                 directory: URL.temporaryDirectory.appending(path: UUID().uuidString), service: service)
    let identity = try #require(runtime.auth.fake).identity(email: "roadmap-link@example.com")
    let model = try AppModel(runtime: runtime, preferences: preferences)
    defer {
      model.gym.stop(); runtime.replicas.leave()
      try? KeychainTokenStore(service: service).delete(for: identity.account)
      preferences.removePersistentDomain(forName: service)
    }
    try await model.signIn(identity)
    let sail = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner)
    let reefing = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner, titled: "Reefing course")
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id.description)
    preferences.set(reefing.tree.description, forKey: RoadmapModel.lastOpen)

    await runtime.replicas.start()
    let room = try #require(model.roadmap)
    room.roomOpened()
    for _ in 0..<800 where !room.listArrived || room.shown == nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(room.shown?.listed.title == "Reefing course")

    model.switchRoom(.journal)
    model.openYou()
    model.accountTransition = true
    model.open(try #require(URL(string: "http://127.0.0.1:1/#/app/\(sail.tree)?step=\(wind)")))
    #expect(model.selectedRoom == .journal && model.sheet == .you && room.path == [])

    model.accountTransition = false
    for _ in 0..<100 where model.sheet != nil { await Task.yield() }
    #expect(model.selectedRoom == .roadmap && model.sheet == nil && !model.welcome)
    #expect(room.shown?.listed.title == "Learn to sail" && room.path == [.step(wind, by: .link)])
  }

  // A URL the system hands the app opens the door it names: the workout by the app's own scheme, the Roadmap room by an
  // address on the site. Any other host of the app's own scheme opens nothing and is told, the host never sent. The phone
  // signed out pulls nothing, so the room follows an address in the person's own form at once: one it does not hold raises
  // a cover.
  @Test func aURLOpensTheWorkoutByTheAppsSchemeTheRoadmapRoomByTheSiteAndNothingByAnotherHost() async throws {
    let server = ModelBackend(), telemetry = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: telemetry)
    defer { model.gym.stop() }
    let roadmap = try #require(model.roadmap)
    let links = try #require(roadmap.links)
    model.switchRoom(.journal)

    model.open(try #require(URL(string: "windmill://elsewhere")))
    #expect(model.selectedRoom == .journal)

    model.open(try #require(URL(string: "windmill://workout")))
    #expect(model.selectedRoom == .gym)

    model.open(try #require(URL(string: "http://127.0.0.1:1/#/app/t_00000000000000aa")))
    for _ in 0..<300 where links.pending != nil {
      try await Task.sleep(for: .milliseconds(10))
      roadmap.observe()
    }
    #expect(model.selectedRoom == .roadmap && model.pendingDoor == nil)
    #expect(links.pending == nil && links.pullWait == nil && links.cover?.address == RoadmapAddress(tree: "t_00000000000000aa", step: nil))
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "app_url_refused" }.map(\.properties) } == [[:]])
  }

  // A roadmap's link that comes while a sign-in's arrival (02c) stands on screen waits for the arrival to open its room,
  // and is followed then. A door that comes meanwhile takes its place: a quick action opens at once, as it always has,
  // and the link it overtook is told so and never followed.
  @Test func aLinkWaitsOutASignInsArrivalAndALaterDoorTakesItsPlace() async throws {
    let server = ModelBackend(), telemetry = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: telemetry)
    defer { model.gym.stop() }
    let roadmap = try #require(model.roadmap)
    let links = try #require(roadmap.links)
    let link = try #require(URL(string: "http://127.0.0.1:1/t/t_00000000000000aa"))
    model.switchRoom(.gym)

    model.restore = SignInRestore(method: "email", holdings: ["journal": .init(count: 1, lastWrittenAt: 1)], at: Date())
    model.open(link)
    #expect(model.pendingDoor == .roadmapLink(link) && model.selectedRoom == .gym)

    model.restore?.opened = true
    for _ in 0..<300 where model.pendingDoor != nil || links.pending != nil {
      try await Task.sleep(for: .milliseconds(10))
      roadmap.observe()
    }
    #expect(model.pendingDoor == nil && model.selectedRoom == .roadmap && links.cover != nil)

    model.switchRoom(.gym)
    model.restore = SignInRestore(method: "email", holdings: ["journal": .init(count: 1, lastWrittenAt: 1)], at: Date())
    model.open(link)
    model.open(.quickAction(.write))
    #expect(model.pendingDoor == nil && model.selectedRoom == .journal)

    model.restore?.opened = true
    for _ in 0..<20 { await Task.yield() }
    #expect(model.selectedRoom == .journal)
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "quick_action" }.map(\.properties) } == [["item": "write"]])
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "roadmap_link_opened" }.map(\.properties) } == [
      ["address": "share", "target": "roadmap", "mine": "false"],
      ["address": "share", "target": "roadmap", "outcome": "overtaken"],
    ])
  }

  // A door onto another room overtakes a link the Roadmap room still holds, waiting for the room's first read: the link is
  // told so, and once the room has read, it is never followed.
  @Test func aQuickActionOvertakesALinkTheRoadmapRoomHoldsAndItNeverLands() async throws {
    let server = ModelBackend(), telemetry = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: telemetry)
    defer { model.gym.stop() }
    let roadmap = try #require(model.roadmap)
    let links = try #require(roadmap.links)

    model.open(try #require(URL(string: "http://127.0.0.1:1/t/t_00000000000000aa")))
    #expect(model.selectedRoom == .roadmap && links.pending != nil)

    model.open(.quickAction(.write))
    #expect(model.selectedRoom == .journal && links.pending == nil)

    for _ in 0..<50 {
      try await Task.sleep(for: .milliseconds(10))
      roadmap.observe()
    }
    #expect(links.cover == nil)
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "roadmap_link_opened" }.map(\.properties) } == [
      ["address": "share", "target": "roadmap", "outcome": "overtaken"],
    ])
  }

  // A door outside the app never closes a changed form unasked: each form in front is asked once for each door, the one under
  // it once that one has gone, and the door opens when none holds words. A question rises only from the form in front, so an
  // unchanged one over changed words is asked to go first. A door that leaves the forms standing asks nothing: Routines from
  // the gym, and the workout already in front.
  @Test func aDoorAsksEachChangedFormOnceAndOpensWhenNoneHoldsWords() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    defer { model.gym.stop() }
    let bigDay = try routine(model, name: "Big day")
    model.switchRoom(.gym)
    var asked: [String] = []
    func hold(_ form: String, changed: Bool = true) {
      model.gym.forms.stand(OpenForm(id: form, holdsWords: changed) { asked.append(form) })
    }
    func settle() async { for _ in 0..<100 { await Task.yield() } }

    hold("routine"); hold("movement", changed: false)
    model.open(.quickAction(.write))
    await settle()
    #expect(asked == ["movement"] && model.selectedRoom == .gym)

    model.gym.forms.close("movement")
    await settle()
    #expect(asked == ["movement", "routine"] && model.selectedRoom == .gym)

    model.open(.routines)
    #expect(asked == ["movement", "routine"] && model.routinesRequested && model.pendingDoor == nil)

    model.open(.quickAction(.start(bigDay, name: "Big day")))
    await settle()
    #expect(asked == ["movement", "routine", "routine"] && model.gym.openSession == nil)

    model.gym.forms.close("routine")
    await settle()
    #expect(model.gym.openSession?.routineId == bigDay && model.pendingDoor == nil)

    hold("set")
    model.open(try #require(URL(string: "windmill://workout")))
    #expect(asked == ["movement", "routine", "routine"] && model.pendingDoor == nil && model.selectedRoom == .gym)

    model.open(.quickAction(.write))
    #expect(asked == ["movement", "routine", "routine", "set"] && model.selectedRoom == .gym)
    hold("set", changed: false)
    await settle()
    #expect(asked == ["movement", "routine", "routine", "set"] && model.selectedRoom == .journal)
  }

  // New Roadmap holding a name asks before a door closes it, as a guide does, and Keep Editing leaves the door waiting; with
  // nothing typed the sheet is no form a door waits on.
  @Test func aDoorAsksANewRoadmapThatHoldsAName() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    defer { model.gym.stop() }
    let room = try #require(model.roadmap)
    let links = try #require(room.links)
    func settle() async { for _ in 0..<100 { await Task.yield() } }

    model.switchRoom(.roadmap)
    let blank = NewRoadmapDraft(in: room)
    room.newRoadmap = blank
    model.open(.quickAction(.write))
    #expect(model.selectedRoom == .journal && !blank.asksDiscard)

    model.switchRoom(.roadmap)
    let named = NewRoadmapDraft(in: room)
    named.name = "Big plan"
    room.newRoadmap = named
    let link = try #require(URL(string: "http://127.0.0.1:1/t/t_00000000000000aa"))
    model.open(link)
    #expect(named.asksDiscard && model.pendingDoor == .roadmapLink(link))

    named.asksDiscard = false
    await settle()
    #expect(!named.asksDiscard && room.newRoadmap === named && model.pendingDoor == .roadmapLink(link))

    named.discard()
    for _ in 0..<300 where model.pendingDoor != nil || links.pending != nil {
      try await Task.sleep(for: .milliseconds(10))
      room.observe()
    }
    #expect(room.newRoadmap == nil && model.pendingDoor == nil && links.cover?.address == RoadmapAddress(tree: "t_00000000000000aa", step: nil))
  }

  // A workout trained signed out is asked about as the workout it is, never also as a change, and one deleted since an earlier
  // sign-in saved it is not asked about (engine.md §7.10). Added, it waits on the phone until the account takes it: one piece
  // of work beside the changes no service confirmed, in the sign-out's question and in the deletion's. Keep keeps it, and the
  // account's next sign-in here sends it.
  @Test func aWorkoutSavedForASignInIsCountedOnceAndWaitsForTheAccount() async throws {
    let server = ModelBackend(), remote = try LineageFlowTests().fixture(server)
    let identity = server.identity(email: "saved-workouts@example.com")
    defer { remote.gym.stop() }
    try await remote.signIn(identity)
    _ = try routine(remote, name: "Account routine")
    let account = try #require(remote.runtime)
    await account.replicas.start()
    for _ in 0..<500 where account.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
    #expect(account.unsentChanges == 0)

    let connectivity = SwitchedConnectivity()
    let phone = try LineageFlowTests().fixture(server, seed: 21, connectivity: connectivity)
    defer { phone.gym.stop() }
    let now = try phone.gym.runner.moment().now.ms
    let deleted = ID<Session>("deleted-workout-01"), kept = ID<Session>("kept-workout-01")
    for (id, start) in [(deleted, now - 40_000), (kept, now - 20_000)] {
      _ = try phone.gym.runner.run(StartSession(id: id, startedAt: Instant(ms: start)))
      _ = try phone.gym.runner.run(AppendSet(TrainingSet(id: phone.gym.runner.mint(TrainingSet.self), sessionId: id, exerciseId: ID("bench-press"),
                                                         weightKg: 60, reps: 8, note: "", completedAt: Instant(ms: start + 1_000))))
      _ = try phone.gym.runner.run(FinishSession(id: id, finishedAt: Instant(ms: start + 3_000)))
    }

    try await phone.signIn(server.identity(email: identity.email))
    #expect(phone.adoptionQuestion.phrase == "2 workouts")

    await phone.cancelSignIn()
    #expect(try phone.gym.runner.run(DiscardSession(deleted)).refusal == nil)
    try await phone.signIn(server.identity(email: identity.email))
    #expect(phone.adoptionQuestion.phrase == "1 workout")

    connectivity.set(online: false)
    await phone.adopt(.add, asked: phone.pendingAdoptions)
    phone.refresh()
    let runtime = try #require(phone.runtime)
    #expect(phone.account == identity.account && phone.gym.adoptionWorkouts.map(\.session.id) == [kept])
    #expect(phone.unsentChanges == runtime.unsentChanges + 1)

    await phone.beginSignOut()
    #expect(phone.signOutSession?.pending == 1)
    await phone.finishSignOut(.keep)
    #expect(phone.account == nil && phone.gym.sessions.isEmpty)

    connectivity.set(online: true)
    try await phone.signIn(server.identity(email: identity.email))
    await runtime.replicas.start()
    try await workoutSettled(phone, kept)
    #expect(await WorkoutStateTests.until { phone.refresh(); return phone.gym.adoptionWorkouts.isEmpty })
    #expect(phone.gym.sessions.map(\.id) == [kept])
  }

  // What was typed to gym's Coach and not sent is in the account's archive on the phone: the sign-out's question counts it,
  // Keep leaves it to the account's next sign-in here, and Discard deletes it, for the open room as for the next launch.
  @Test(arguments: [SignOutChoice.keep, .discard])
  func wordsNotSentToGymsCoachAreCountedAtSignOutAndKeptOrDiscarded(choice: SignOutChoice) async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "coach-words-\(choice.rawValue)@example.com")
    let archives = model.gym.coachArchives, coach = CoachConversation(gym: model.gym)
    defer { try? archives.delete(owner.account) }
    try await model.signIn(owner)
    coach.activate()
    coach.edit("How big a squat today?")

    await model.beginSignOut()
    #expect(model.signOutChanges == 1)
    await model.finishSignOut(choice)
    #expect(model.account == nil)
    let unsent = try [archives, CoachArchives(directory: archives.directory)].map { try $0.archive(owner.account).unsent }
    #expect(unsent == (choice == .keep ? [1, 1] : [0, 0]))
  }

  @Test func signOutKeepPreservesBothRoomsForTheirAccountOnly() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    let owner = server.identity(email: "gym-lineage@example.com")
    try await model.signIn(owner)
    model.journal.type("Owner page before autosave"); model.journal.saveTask?.cancel()
    let id = try routine(model, name: "Owner routine")
    await model.beginSignOut(); await model.finishSignOut(.keep)
    #expect(model.account == nil && model.journal.document.body.isEmpty && model.gym.routines.isEmpty)
    try await model.signIn(server.identity(email: "other-gym-lineage@example.com"))
    #expect(model.journal.document.body.isEmpty && model.gym.routines.isEmpty)
    await model.beginSignOut(); await model.finishSignOut(.keep)
    try await model.signIn(server.identity(email: "gym-lineage@example.com"))
    await model.runtime?.replicas.start(); try await AppScenario.backedUp(model)
    model.refresh()
    #expect(model.account == owner.account && model.journal.document.body == "Owner page before autosave")
    #expect(model.gym.routines.map(\.id) == [id])
    #expect(model.journal.room?.days.first?.backup == .backedUp)
  }
}
