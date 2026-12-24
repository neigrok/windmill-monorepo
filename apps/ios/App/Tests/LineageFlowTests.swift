import Foundation
import Testing
import DomainKit
import GymDomain
import JournalDomain
import SyncCore
import SyncAPI
import SyncReplica
import SyncEngine
import struct SyncModelServer.ScopeKey
import SyncSchema
import SyncStore
import SyncTesting
import Synchronization
@testable import Windmill

@Suite @MainActor struct LineageFlowTests {
  func fixture(_ transport: JournalModelTransport, syncTransport: (any SyncTransport)? = nil, tokens: InMemoryTokenStore = InMemoryTokenStore(), revocations: InMemoryTokenStore = InMemoryTokenStore(), auth: NativeAuth? = nil, seed: UInt64 = 17, connectivity: SwitchedConnectivity = SwitchedConnectivity(), crashPoints: CrashPoints = .none, bindings: [any ProductBinding] = [], telemetry: any Telemetry = NoopTelemetry(), authRetryNow: @escaping () -> Date = Date.init) throws -> AppModel {
    let store = try Store.inMemory(registry: SyncSchema.registry, crashPoints: crashPoints, deviceHooks: AppRuntime.deviceHooks)
    let binding = GymBinding()
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios), bindings: [binding] + bindings, store: store,
                                transport: syncTransport ?? transport, tokens: tokens, forkGuard: InMemoryForkGuardStore(),
                                clock: .system, random: SeededRandomSource(seed: seed), connectivity: connectivity, telemetry: telemetry)
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-model-server", "-server", "http://127.0.0.1:1"], bundle: .tests), engine: engine, auth: auth ?? NativeAuth(baseURL: nil, fake: transport), runner: runner, revocations: revocations, telemetry: telemetry, gymBinding: binding)
    return try AppModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, runtime: runtime, telemetry: telemetry, authRetryNow: authRetryNow)
  }

  @Test func modelServerSnapshotRetainsWorkoutsAndAuthenticationAcrossRelaunch() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let file = directory.appending(path: "model-server.json")
    let transport = JournalModelTransport(wall: BoardClock(), snapshotURL: file)
    let identity = transport.identity(email: "snapshot@example.com")
    let id = ID<Session>("snapshot-workout"), at = Instant(ms: BoardClock().nowMs())
    let start = StartSessionCommand(id: id, routineId: nil, startedAt: at)
    let push = PushRequest(replica: "rp_00000000000000000000000000000001", account: identity.account, ackThrough: 0,
      intents: [Intent(n: 1, scope: Gym.scope, command: Command(name: StartSessionCommand.name, args: .object(omittingNil: start.args)))])
    guard case .answered(.ok) = await transport.push(push, token: identity.token) else {
      Issue.record("The workout was not accepted by the model server"); return
    }
    let expected = transport.state.withLock { ($0.server.state, $0.sessions, $0.emails) }
    let scope = ScopeKey(.product(account: identity.account, name: "gym"))
    #expect(expected.0.rows[scope]?[RecordKey(Session.type, id.record)]?.lattice.fields["startedAt"]?.value == .of(at))
    let restored = JournalModelTransport(wall: BoardClock(), snapshotURL: file)
    try restored.restore()
    let actual = restored.state.withLock { ($0.server.state, $0.sessions, $0.emails) }
    #expect(actual.0 == expected.0 && actual.1 == expected.1 && actual.2 == expected.2)
    guard case .answered(.ok(let hello)) = await restored.hello(token: identity.token) else {
      Issue.record("The restored model server did not recognize its bearer session"); return
    }
    #expect(hello.servedAs == identity.account)
    #expect(try restored.signInMethods(token: identity.token) == [SignInMethod(kind: "email", email: identity.email)])
  }

  @Test(arguments: [nil, "not JSON", "{}"] as [String?])
  func unreadableModelSnapshotDoesNotReplaceLiveState(contents: String?) throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let file = directory.appending(path: "model-server.json")
    if let contents { try Data(contents.utf8).write(to: file) }
    let transport = JournalModelTransport(snapshotURL: file)
    let identity = transport.identity(email: "retained@example.com")
    let before = transport.state.withLock { $0.server.state }
    #expect(throws: (any Error).self) { try transport.restore() }
    #expect(transport.state.withLock { $0.server.state == before && $0.sessions == [identity.token.value: identity.account] && $0.emails == [identity.email: identity.account] })
  }

  @Test func modelSnapshotWriteFailureCannotAcknowledgeLaterRequests() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let file = directory.appending(path: "model-server.json")
    try FileManager.default.createDirectory(at: file, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let transport = JournalModelTransport(snapshotURL: file), identity = transport.identity(email: "unwritable@example.com")
    guard case .unreachable = await transport.hello(token: identity.token) else {
      Issue.record("A model snapshot that could not be written was acknowledged"); return
    }
    #expect(transport.state.withLock { $0.persistenceFailed })
    try FileManager.default.removeItem(at: file)
    let push = PushRequest(replica: "rp_00000000000000000000000000000001", account: identity.account, ackThrough: 0, intents: [])
    guard case .unreachable = await transport.push(push, token: identity.token),
          case .unreachable = await transport.pull(PullRequest(scopes: []), token: identity.token),
          case .unreachable = await transport.hello(token: identity.token) else {
      Issue.record("A model server with a lost snapshot acknowledged later requests"); return
    }
    #expect(transport.state.withLock { $0.persistenceFailed })
    #expect(!FileManager.default.fileExists(atPath: file.path))
  }

  @Test func emptyAccountAdoptsSilently() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    model.journal.type("Local"); model.journal.save(); model.journal.done()
    try await model.signIn(transport.identity(email: "empty@example.com"))
    #expect(model.account == "model-empty@example.com" && model.sheet == nil)
    #expect(model.journal.document.body == "Local" && !model.journal.keepDue && model.journal.room?.days.first?.backup != .backedUp)
  }

  @Test(arguments: [true, false]) func occupiedAccountRequiresExplicitDecision(add: Bool) async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    let identity = transport.identity(email: "occupied@example.com")
    try await existing.signIn(identity)
    existing.journal.type("Account"); existing.journal.save(); existing.journal.done()
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try fixture(transport)
    model.journal.type("Local"); model.journal.save(); model.journal.done()
    try await model.signIn(transport.identity(email: "occupied@example.com"))
    #expect(model.sheet == .adoption && model.account == nil && model.adoptionCounts[.journal]?[Page.type] == 1)
    #expect(model.journal.document.body == "Local")
    await model.adopt(add ? .add : .discard, asked: model.pendingAdoptions)
    #expect(model.account == identity.account && model.sheet == nil)
    let pending = try model.runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").members.count }
    #expect(pending == (add ? 1 : 0))
  }

  // Coach's signed-out conversation is this phone's until the person answers what becomes of the gym's work: a cancelled
  // sign-in leaves it where it was, and Discard takes it with that work.
  @Test func coachsConversationWaitsForTheAnswerAndGoesWithADiscard() async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    try await existing.signIn(transport.identity(email: "coach@example.com"))
    let kept = Note(id: existing.gym.runner.mint(Note.self), title: "Account note", body: "Synthetic")
    #expect(existing.gym.run(SaveNoteCall(kept))?.receipt != nil)
    await existing.beginSignOut(); await existing.finishSignOut(.keep)

    let model = try fixture(transport), runtime = try #require(model.runtime)
    let drafts = CoachDraftStore(directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString))
    defer { try? FileManager.default.removeItem(at: drafts.directory) }
    runtime.gymBinding.adoption = CoachAdoption(phone: model.preferences, drafts: drafts)
    let local = Note(id: model.gym.runner.mint(Note.self), title: "Phone note", body: "Synthetic")
    #expect(model.gym.run(SaveNoteCall(local))?.receipt != nil)
    let coach = CoachConversation(gym: model.gym, store: drafts), phoneSeat = model.gym.seat
    await coach.activate()
    coach.edit("Make it three days")

    try await model.signIn(transport.identity(email: "coach@example.com"))
    #expect(model.sheet == .adoption && model.gym.seat == phoneSeat && coach.seat == phoneSeat.owner)
    await model.cancelSignIn()
    await coach.activate()
    #expect(model.account == nil && coach.allowed && coach.saved.text == "Make it three days")

    try await model.signIn(transport.identity(email: "coach@example.com"))
    await model.adopt(.discard, asked: model.pendingAdoptions)
    await coach.activate()
    #expect(model.account == "model-coach@example.com" && coach.allowed && !coach.saved.hasContent)
    #expect(try FileManager.default.contentsOfDirectory(atPath: drafts.directory.path).isEmpty)
    #expect(model.gym.seat == GymSeat(replica: try runtime.gymEngine.activeReplica(), isAnonymous: false, account: "model-coach@example.com"))

    await model.beginSignOut(); await model.finishSignOut(.discard)
    #expect(model.gym.seat == GymSeat(replica: try runtime.gymEngine.activeReplica()))
    #expect(model.gym.seat == phoneSeat, "The phone's own replica, which the Discard emptied, is signed out again")
  }

  // A sign-in that ends before the phone is the account's leaves the gym the seat it had. Coach has none while the seat may
  // change, and this phone's own again once it did not.
  @Test func aSignInThatFailsLeavesTheGymItsSeat() async throws {
    let transport = JournalModelTransport(), gate = WorkoutSeatGate(), model = try fixture(transport, bindings: [gate])
    let coach = CoachConversation(gym: model.gym), phoneSeat = model.gym.seat
    #expect(phoneSeat == GymSeat(replica: try model.runtime?.gymEngine.activeReplica()) && coach.seat == phoneSeat.owner)

    let signingIn = Task { try await model.signIn(transport.identity(email: "failed@example.com")) }
    await gate.gate.untilWaiting()
    #expect(model.gym.seat == phoneSeat && coach.seat == nil)

    signingIn.cancel(); await gate.gate.release()
    await #expect(throws: CancellationError.self) { try await signingIn.value }
    #expect(model.gym.seat == phoneSeat && coach.seat == phoneSeat.owner && phoneSeat.owner != nil)
  }

  @Test(arguments: [false, true], [false, true]) func unwrittenAnonymousWorkAdoptsSilentlyWithoutChangingAccountWriting(legacyClaim: Bool, restoring: Bool) async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    let identity = transport.identity(email: "unwritten@example.com")
    try await existing.signIn(identity)
    // The account's page carries ratings another surface set; the phone writes words alone.
    _ = try existing.runner.run(SavePage(day: existing.journal.editorDay, document: PageDocument(body: "Account writing", mood: 3, energy: 4)))
    existing.refresh()
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    var model = try fixture(transport)
    if legacyClaim {
      let pending = PendingClaim(day: model.journal.editorDay, claimId: "legacy-blank", document: PageDocument(body: " \n\u{a0}\u{feff}", mood: 0, energy: 10, source: "spoken"), retirements: [:])
      let command = try ClaimPageCommand(day: pending.day, document: pending.base, claimId: pending.claimId)
      _ = try #require(model.runtime).replicas.primary.commit(Journal.scope, Gesture(changes: [],
        command: Command(name: ClaimPageCommand.name, args: .object(JSON.Object(uniqueKeysWithValues: command.args.map { ($0.key, $0.value) }))),
        local: [DeviceWrite(key: pending.key, value: pending.json)]))
    } else {
      model.journal.type("Temporary writing"); model.journal.save(); model.journal.done()
      model.journal.type(" \n\u{a0}"); model.journal.save(); model.journal.done()
      #expect(model.journal.room?.days.isEmpty == true)
    }
    let signIn = transport.identity(email: "unwritten@example.com")
    if restoring {
      let runtime = try #require(model.runtime)
      let pending = try await runtime.replicas.signIn(account: signIn.account, token: signIn.token)
      #expect(!pending.isComplete)
      model = try AppModel(runner: model.runner, preferences: model.preferences, runtime: runtime)
      #expect(model.restoringSignIn)
      await model.resumeBackup()
      #expect(!model.restoringSignIn)
    } else { try await model.signIn(signIn) }
    #expect(model.account == identity.account && model.sheet == nil && model.pendingAdoptions.isEmpty)
    await model.runtime?.replicas.start(); try await AppScenario.backedUp(model)
    #expect(model.journal.document == PageDocument(body: "Account writing", mood: 3, energy: 4))
    #expect(model.journal.room?.days.count == 1)
    if !legacyClaim { #expect(model.journal.room?.state.firstPage == "retired") }
  }

  @Test func adoptionCountsWrittenDaysWithoutLegacyBlankClaims() async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    let identity = transport.identity(email: "mixed-pages@example.com")
    try await existing.signIn(identity)
    existing.journal.type("Account writing"); existing.journal.save(); existing.journal.done()
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try fixture(transport)
    model.journal.type("Local writing"); model.journal.save(); model.journal.done()
    let day = try #require(LocalDay("2026-01-01"))
    let pending = PendingClaim(day: day, claimId: "legacy-blank", document: PageDocument(body: "\n\u{a0}", mood: 0, energy: 10), retirements: [:])
    let command = try ClaimPageCommand(day: day, document: pending.base, claimId: pending.claimId)
    _ = try #require(model.runtime).replicas.primary.commit(Journal.scope, Gesture(changes: [],
      command: Command(name: ClaimPageCommand.name, args: .object(JSON.Object(uniqueKeysWithValues: command.args.map { ($0.key, $0.value) }))),
      local: [DeviceWrite(key: pending.key, value: pending.json)]))
    try await model.signIn(transport.identity(email: "mixed-pages@example.com"))
    #expect(model.sheet == .adoption && model.account == nil)
    #expect(model.adoptionCounts[.journal]?[Page.type] == 1 && model.adoptionQuestion.phrase == "1 journal page" && model.adoptionQuestion.single)
    #expect(model.journal.document.body == "Local writing")
  }

  @Test func changedAdoptionWorkRequiresNewQuestion() async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    let identity = transport.identity(email: "occupied@example.com")
    try await existing.signIn(identity); existing.journal.type("Account"); existing.journal.save(); existing.journal.done()
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try fixture(transport)
    model.journal.type("One"); model.journal.save(); model.journal.done(); try await model.signIn(transport.identity(email: identity.account.replacingOccurrences(of: "model-", with: "")))
    model.journal.document.body = "Changed after question"; model.journal.dirty = true
    await model.adopt(.discard, asked: model.pendingAdoptions)
    #expect(model.account == nil && model.sheet == .adoption && model.error != nil)
    #expect(model.journal.document.body == "Changed after question")
  }

  @Test func keepSignOutPreservesPendingEditsOnlyForSameAccount() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    let identity = transport.identity(email: "owner@example.com")
    model.journal.type("Frozen"); model.journal.save(); model.journal.done(); try await model.signIn(transport.identity(email: identity.account.replacingOccurrences(of: "model-", with: "")))
    model.journal.type("Latest"); model.journal.save(); model.journal.done()
    await model.beginSignOut()
    #expect((model.signOutSession?.pending ?? 0) > 0)
    await model.finishSignOut(.keep)
    // Kept work is the engine's status, which reads the change off the main actor after the sign-out returns.
    for _ in 0..<100 where !model.keptWork { try await Task.sleep(for: .milliseconds(10)) }
    #expect(model.account == nil && model.journal.document.body.isEmpty && model.keptWork)
    try await model.signIn(transport.identity(email: "other@example.com"))
    #expect(model.journal.document.body.isEmpty)
    await model.beginSignOut(); await model.finishSignOut(.keep)
    try await model.signIn(transport.identity(email: identity.account.replacingOccurrences(of: "model-", with: "")))
    #expect(model.journal.document.body == "Latest")
  }

  @Test func discardSignOutRemovesRetainedEdits() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    let identity = transport.identity(email: "owner@example.com")
    model.journal.type("Frozen"); model.journal.save(); model.journal.done(); try await model.signIn(transport.identity(email: identity.account.replacingOccurrences(of: "model-", with: "")))
    model.journal.type("Latest"); model.journal.save(); model.journal.done(); await model.beginSignOut(); await model.finishSignOut(.discard)
    try await model.signIn(transport.identity(email: identity.account.replacingOccurrences(of: "model-", with: "")))
    let pending = try model.runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").members.count }
    #expect(pending == 0)
  }

  @Test func signOutCancelKeepsAccountAndWriting() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    try await model.signIn(transport.identity(email: "owner@example.com"))
    model.journal.type("Writing"); model.journal.save(); model.journal.done(); await model.beginSignOut(); await model.cancelSignOut()
    #expect(model.account != nil && model.journal.document.body == "Writing" && model.sheet == .you)
  }

  @Test func nativeResponseRequiresBodyToken() throws {
    let auth = NativeAuth(baseURL: nil)
    let identity = try auth.identity(["user": ["id": "a", "name": "Person"], "session": "body-token"])
    #expect(identity.account == "a" && identity.token.value == "body-token")
    #expect(try auth.identity(["user": ["id": "a", "name": "", "email": "person@example.com"], "session": "body-token"]).name == "person@example.com")
    #expect(try auth.identity(["user": ["id": "a"], "session": "body-token"]).name.isEmpty, "An account with no name or email is never called You")
    let unfinished = #expect(throws: AppFailure.self) { try auth.identity(["user": ["id": "a"]]) }
    #expect(unfinished?.message == "Sign-in did not finish. Your pages are still on this phone.")
  }
  @Test func adoptionFlushesDirtyBufferBeforeAdd() async throws {
    let transport = JournalModelTransport(), existing = try fixture(transport)
    let owner = transport.identity(email: "adoption-buffer@example.com")
    try await existing.signIn(owner); existing.journal.type("Account"); existing.journal.save(); existing.journal.done()
    await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try fixture(transport)
    model.journal.type("Persisted"); model.journal.save(); model.journal.done()
    try await model.signIn(transport.identity(email: "adoption-buffer@example.com"))
    model.journal.document.body = "Newest before autosave"; model.journal.dirty = true; model.journal.saveTask?.cancel()
    await model.adopt(.add, asked: model.pendingAdoptions)
    if model.sheet == .adoption { await model.adopt(.add, asked: model.pendingAdoptions) }
    #expect(model.account == owner.account)
    #expect(model.journal.document.body == "Newest before autosave")
  }

  @Test func signOutKeepFlushesDirtyBufferBeforeClearingEditor() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    try await model.signIn(transport.identity(email: "keep-buffer@example.com"))
    model.journal.type("Persisted"); model.journal.save(); model.journal.done(); await model.beginSignOut()
    model.journal.document.body = "Newest before autosave"; model.journal.dirty = true; model.journal.saveTask?.cancel()
    await model.finishSignOut(.keep)
    try await model.signIn(transport.identity(email: "keep-buffer@example.com"))
    await model.runtime?.replicas.start(); try await AppScenario.backedUp(model)
    #expect(model.journal.document.body == "Newest before autosave")
  }

  @Test func revokedSessionShowsPausedBackupAndSameAccountSignInKeepsLineage() async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    let identity = transport.identity(email: "paused@example.com")
    try await model.signIn(identity); model.journal.type("Keep this replica"); model.journal.save(); model.journal.done()
    let runtime = try #require(model.runtime)
    let before = try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica }
    transport.state.withLock { $0.sessions[identity.token.value] = nil }
    await runtime.replicas.start(); model.refresh()
    #expect(model.journal.authPaused)
    try await model.signIn(transport.identity(email: "paused@example.com")); model.refresh()
    let after = try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica }
    #expect(after == before && model.account == identity.account && model.journal.document.body == "Keep this replica")
    for _ in 0..<100 where model.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!model.journal.authPaused)
  }

  @Test(arguments: [SignOutChoice.keep, .discard]) func confirmedSignOutRevokesNativeSession(choice: SignOutChoice) async throws {
    let transport = JournalModelTransport(), model = try fixture(transport)
    let identity = transport.identity(email: "logout@example.com")
    try await model.signIn(identity); await model.beginSignOut(); await model.finishSignOut(choice)
    for _ in 0..<100 where model.runtime?.revocations.accounts().isEmpty == false { try await Task.sleep(for: .milliseconds(5)) }
    let replay = await transport.hello(token: identity.token)
    if case .answered(.failed(let failure)) = replay { #expect(failure.status == 401) }
    else { Issue.record("Signed-out token still authenticates") }
  }

  @Test func delayedSignInLocksEditorAndAdoptsAllPreAutosaveWriting() async throws {
    let server = JournalModelTransport(), existing = try fixture(server)
    try await existing.signIn(server.identity(email: "delayed-add@example.com"))
    existing.journal.type("Account"); existing.journal.done(); await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let delayed = DelayedJournalTransport(base: server, delayHello: true)
    let model = try fixture(server, syncTransport: delayed)
    model.journal.type("Before autosave"); model.journal.saveTask?.cancel()
    model.email = "delayed-add@example.com"; model.code = "482913"
    let signIn = Task { await model.verifyCode() }
    await delayed.gate.untilWaiting()
    #expect(model.editorReadOnly && model.working)
    model.journal.type("Writing during account transition")
    #expect(model.journal.document.body == "Before autosave")
    await delayed.gate.release(); await signIn.value
    #expect(model.sheet == .adoption && model.editorReadOnly)
    await model.adopt(.add, asked: model.pendingAdoptions)
    #expect(model.journal.document.body == "Before autosave" && !model.journal.dirty && !model.editorReadOnly)
  }

  @Test func delayedSignOutLocksEditorAndKeepsPreAutosaveWriting() async throws {
    let server = JournalModelTransport(), delayed = DelayedJournalTransport(base: server, delayHello: false)
    let model = try fixture(server, syncTransport: delayed)
    try await model.signIn(server.identity(email: "delayed-keep@example.com"))
    model.journal.type("Before autosave"); model.journal.saveTask?.cancel()
    let signOut = Task { await model.beginSignOut() }
    await delayed.gate.untilWaiting()
    #expect(model.editorReadOnly)
    model.journal.type("Writing during sign-out")
    #expect(model.journal.document.body == "Before autosave")
    await delayed.gate.release(); await signOut.value
    await model.finishSignOut(.keep)
    try await model.signIn(server.identity(email: "delayed-keep@example.com"))
    await model.runtime?.replicas.start(); try await AppScenario.backedUp(model)
    #expect(model.journal.document.body == "Before autosave")
  }

  @Test func closingAnUnansweredSignOutKeepsTheAccountAndNeverReopensItsSheet() async throws {
    let server = JournalModelTransport(), transport = DelayedJournalTransport(base: server, delayHello: false)
    let model = try fixture(server, syncTransport: transport)
    try await model.signIn(server.identity(email: "cancel-signout@example.com"))
    model.journal.type("Local writing"); model.journal.done(); model.sheet = .you
    model.performAuthentication { await model.beginSignOut() }
    let request = try #require(model.authTask)
    await transport.gate.untilWaiting()
    model.closeSheet()
    await transport.gate.release(); await request.value
    #expect(model.account == "model-cancel-signout@example.com" && model.signOutSession == nil && model.sheet == nil)
    #expect(!model.editorReadOnly && model.journal.document.body == "Local writing")
  }

  @Test func offlineSignOutQueuesEveryCredentialAndNextRuntimeRevokesBoth() async throws {
    let server = JournalModelTransport(), tokens = InMemoryTokenStore(), queue = InMemoryTokenStore()
    let model = try fixture(server, tokens: tokens, revocations: queue)
    server.state.withLock { $0.logoutOnline = false }
    let first = server.identity(email: "offline@example.com")
    try await model.signIn(first); await model.beginSignOut(); await model.finishSignOut(.keep)
    let second = server.identity(email: "offline@example.com")
    try await model.signIn(second); await model.beginSignOut(); await model.finishSignOut(.discard)
    #expect(queue.accounts().count == 2)
    server.state.withLock { $0.logoutOnline = true }
    let recreated = try fixture(server, tokens: tokens, revocations: queue)
    await recreated.runtime?.revokeSignedOutSessions(force: true)
    #expect(queue.accounts().isEmpty)
    for token in [first.token, second.token] {
      if case .answered(.failed(let failure)) = await server.hello(token: token) { #expect(failure.status == 401) }
      else { Issue.record("Offline logout token survived launch retry") }
    }
  }

  @Test func canceledSignOutNeverRevokesAndPreparedCurrentCredentialWaits() async throws {
    let server = JournalModelTransport(), model = try fixture(server)
    let identity = server.identity(email: "cancel-revocation@example.com")
    try await model.signIn(identity); await model.beginSignOut(); await model.cancelSignOut()
    let runtime = try #require(model.runtime)
    #expect(runtime.revocations.accounts().isEmpty)
    let key = try #require(try runtime.prepareRevocation(account: identity.account))
    await runtime.revokeSignedOutSessions(force: true)
    if case .answered(.ok) = await server.hello(token: identity.token) {} else { Issue.record("Unconfirmed sign-out revoked current credential") }
    #expect(runtime.revocations.accounts() == [key])
  }

  @Test func restoredBoundDatabaseWithoutTokenOffersSameAccountReauthentication() async throws {
    let server = JournalModelTransport(), tokens = InMemoryTokenStore(), model = try fixture(server, tokens: tokens)
    let identity = server.identity(email: "restore@example.com")
    try await model.signIn(identity)
    let runtime = try #require(model.runtime), store = runtime.replicas.primary.store
    let replica = try store.read { try $0.device().activeReplica.meta.replica }
    tokens.delete(for: identity.account)
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store, transport: server,
                                tokens: tokens, forkGuard: InMemoryForkGuardStore(try store.read { try $0.device().meta.forkGuard }),
                                clock: .system, random: SeededRandomSource(seed: 31), connectivity: SwitchedConnectivity())
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let restoredRuntime = AppRuntime(settings: runtime.settings, engine: engine, auth: runtime.auth, runner: runner, revocations: runtime.revocations)
    let restored = try AppModel(runner: runner, preferences: model.preferences, runtime: restoredRuntime)
    #expect(restored.account == identity.account && restored.authPaused && restored.journal.authPaused)
    #expect(YouSheet(model: restored).signsIn && !restored.offline)
    restored.email = "restore@example.com"; restored.code = "482913"; await restored.verifyCode()
    for _ in 0..<100 where restored.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!restored.authPaused && restored.account == identity.account)
    #expect(!YouSheet(model: restored).signsIn)
    #expect(try store.read { try $0.device().activeReplica.meta.replica } == replica)
    let other = server.identity(email: "different@example.com")
    do { try await restored.signIn(other); Issue.record("Different account reauthenticated") } catch {}
    #expect(restored.account == identity.account)
    #expect(try store.read { try $0.device().activeReplica.meta.replica } == replica)
  }

  @Test func shorteningRestoredOversizedDraftStartsBackupWithoutRelaunch() async throws {
    let server = JournalModelTransport(), model = try fixture(server)
    model.journal.type(String(repeating: "x", count: 131_073)); model.journal.saveTask?.cancel()
    let restored = try AppModel(runner: model.runner, preferences: model.preferences, runtime: model.runtime)
    await restored.start()
    #expect(restored.journal.dirty && !restored.syncStarted && restored.timerTask != nil)
    restored.journal.type("Now it fits"); #expect(restored.journal.save())
    for _ in 0..<100 where !restored.syncStarted { try await Task.sleep(for: .milliseconds(10)) }
    #expect(restored.syncStarted)
    restored.timerTask?.cancel(); restored.observationTask?.cancel()
  }

  @Test func pausedAppleReauthenticationLocksEditorAndRetainsReplica() async throws {
    let server = JournalModelTransport(), model = try fixture(server)
    let runtime = try #require(model.runtime), original = try runtime.auth.fakeApple()
    try await model.signIn(original); model.journal.type("Apple account writing"); model.journal.save()
    let replica = try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica }
    try await runtime.auth.logout(token: original.token); await runtime.replicas.start()
    #expect(model.authPaused)
    let gate = TransportGate()
    let reauthentication = Task {
      await model.authenticateApple { _ in await gate.wait(); return .signedIn(try runtime.auth.fakeApple()) }
    }
    await gate.untilWaiting(); model.journal.type("During Apple verification")
    #expect(model.editorReadOnly && model.journal.document.body == "Apple account writing")
    await gate.release(); await reauthentication.value
    for _ in 0..<100 where model.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!model.authPaused && model.account == original.account && !model.editorReadOnly)
    #expect(try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica } == replica)
  }

}

actor TransportGate {
  var waiting = false
  var released = false
  var continuation: CheckedContinuation<Void, Never>?
  func wait() async {
    guard !released else { return }
    waiting = true
    await withCheckedContinuation { continuation = $0 }
  }
  func untilWaiting() async { while !waiting { await Task.yield() } }
  func release() { released = true; continuation?.resume(); continuation = nil }
}

nonisolated final class DelayedJournalTransport: SyncTransport {
  let base: JournalModelTransport
  let delayHello: Bool
  let gate = TransportGate()
  init(base: JournalModelTransport, delayHello: Bool) { self.base = base; self.delayHello = delayHello }
  func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    if delayHello { await gate.wait() }
    return await base.hello(token: token)
  }
  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    if !delayHello { await gate.wait() }
    return await base.push(request, token: token)
  }
  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> { await base.pull(request, token: token) }
  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
}
