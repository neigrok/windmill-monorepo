import Foundation
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
import SyncStore
import Observation
import Synchronization
import WindmillPlatform
@testable import Windmill

@Suite @MainActor struct JournalModelTests {
  // The app over a fresh store, its AI features turned on past their asks but those left out of `answered`.
  func fixture(account: String? = nil, telemetry: any Telemetry = NoopTelemetry(), answered: [AiFeature] = AiFeature.allCases) throws -> (Harness, AppModel) {
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    AiServicesModel.keep(answeredOn: answered, in: preferences)
    return (harness, try AppModel(runner: harness.runner, preferences: preferences, telemetry: telemetry))
  }

  func inkFixture(account: String? = nil, telemetry: any Telemetry = NoopTelemetry()) throws -> (Harness, JournalModel) {
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    return (harness, try JournalModel(runner: harness.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []), telemetry: telemetry))
  }

  @Test func firstOpenShowsThePlaceholderAndNothingToKeepYet() throws {
    let (_, model) = try fixture()
    #expect(model.journal.showPlaceholder)
    #expect(model.journal.document.mood == nil && model.journal.document.energy == nil)
    #expect(!model.journal.keepDue && model.journal.room?.days.isEmpty == true)
  }

  @Test func firstJournalOpenShowsInkAndConsumesItAtPresentation() throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try inkFixture(telemetry: recorder)
    #expect(!model.inkVisible && !model.preferences.bool(forKey: "inkShown"))
    model.openJournal()
    #expect(model.inkVisible && model.preferences.bool(forKey: "inkShown"))
    #expect(!model.welcome && !model.editing && model.document.body.isEmpty)
    model.automaticallyShowInk()
    #expect(recorder.entries.withLock { $0.map(\.name) } == ["first_run_choice", "first_run_screen_viewed"])
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [
      ["screen": "welcome", "action": "open_journal"], ["screen": "ink_notes"]
    ])
  }

  // Echoes unasked: the journal asks, blocking, before its ink notes; Leave off is told by label, the notes draw, and it asks once.
  @Test func theJournalAsksAboutEchoesBeforeItsInkNotesAndOnlyOnce() throws {
    let recorder = TelemetryRecorder()
    let (_, app) = try fixture(telemetry: recorder, answered: [])
    app.selectedRoom = .journal
    app.welcome = false

    app.journal.openJournal()
    let ask = try #require(app.journal.aiAsk)

    #expect(ask == AiAsk(feature: .echoes, kind: .blocking) && !app.journal.inkVisible)

    let answer = app.aiServices.answer(ask, with: .leaveOff)
    app.journal.aiAskAnswered(ask)

    #expect(answer == .off && app.journal.aiAsk == nil && app.journal.inkVisible)
    #expect(recorder.entries.withLock { $0.filter { $0.name.hasPrefix("ai_consent") }.map(\.name) } == ["ai_consent_answered", "ai_consent_changed"])
    #expect(recorder.entries.withLock { $0.filter { $0.name.hasPrefix("ai_consent") }.map(\.properties) } == [
      ["feature": "echoes", "answer": "leave_off"], ["feature": "echoes", "to": "off", "where": "ask"]
    ])
  }

  // Signed in, a read of the account's answers in flight holds the page and the ink notes; once it lands the ask rises and stands until answered.
  @Test func signedInTheJournalWaitsForTheAccountsAnswersAndThenAsksUntilAnswered() async throws {
    let (harness, app) = try fixture(answered: [])
    app.selectedRoom = .journal
    app.welcome = false

    let door = PlayedAiServicesDoor()
    door.holdsReads = true
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil, clock: SimClock(wallMs: 5_000),
                                   telemetry: NoopTelemetry())
    services.accountChanged(to: "account-A")
    let journal = try JournalModel(runner: harness.runner, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), aiServices: services)
    journal.app = app
    for _ in 0..<100 where door.heldReads.isEmpty { await Task.yield() }

    journal.openJournal()
    journal.type("Typed while the answers are read")
    let heldAsk = journal.aiAsk
    let heldEditable = journal.editorEditable
    let heldBody = journal.document.body
    let heldInk = journal.inkVisible

    door.releaseReads()
    for _ in 0..<100 where journal.aiAsk == nil { await Task.yield() }
    let ask = try #require(journal.aiAsk)

    door.holdsReads = true
    let readAgain = Task { await services.read() }
    for _ in 0..<100 where door.heldReads.isEmpty { await Task.yield() }
    let standing = journal.aiAsk

    _ = services.answer(ask, with: .turnOn)
    journal.aiAskAnswered(ask)
    door.releaseReads()
    await readAgain.value

    #expect(heldAsk == nil && !heldEditable && heldBody.isEmpty && !heldInk)
    #expect(ask == AiAsk(feature: .echoes, kind: .blocking) && standing == ask)
    #expect(journal.aiAsk == nil && journal.editorEditable && journal.inkVisible)
    #expect(door.requests == ["GET account-A", "GET account-A", "PUT account-A echoes on 5000"])
  }

  @Test(arguments: [false, true]) func previouslyOpenedInstallNeverShowsInkWithoutPresentationPreference(clearOpenedMarker: Bool) throws {
    let (harness, _) = try inkFixture()
    let suite = "journal-ink-upgrade-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    preferences.set(true, forKey: "journalOpened")
    #expect(preferences.object(forKey: "inkShown") == nil)
    let recorder = TelemetryRecorder()
    let model = try JournalModel(runner: harness.runner, preferences: preferences, aiServices: .answered(on: []), telemetry: recorder)
    #expect(!model.welcome && model.room?.firstRunKnown == true && model.room?.stance == .empty && model.room?.days.isEmpty == true)
    if clearOpenedMarker { preferences.removeObject(forKey: "journalOpened") }
    model.automaticallyShowInk(); model.openJournal()
    #expect(!model.inkVisible && preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["screen": "welcome", "action": "open_journal"]])
  }

  @Test(arguments: [false, true]) func emptyAuthEntryRecordsVisitWithoutRearmingInkOnRelaunch(showBeforeExit: Bool) throws {
    let (harness, _) = try inkFixture(account: "empty-auth-account")
    harness.sync()
    let suite = "journal-ink-auth-entry-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let recorder = TelemetryRecorder()
    let app = try AppModel(runner: harness.runner, preferences: preferences, telemetry: recorder)
    let first = app.journal
    #expect(app.welcome && preferences.object(forKey: "journalOpened") == nil && preferences.object(forKey: "inkShown") == nil)
    #expect(first.room?.firstRunKnown == true && first.room?.stance == .empty && first.room?.days.isEmpty == true && first.room?.isAnonymous == false)
    app.sheet = .code
    app.presentSignInResult()
    #expect(!first.welcome && first.sheet == nil && preferences.bool(forKey: "journalOpened") && preferences.object(forKey: "inkShown") == nil)
    if showBeforeExit {
      first.automaticallyShowInk()
      #expect(first.inkVisible && preferences.bool(forKey: "inkShown"))
    }
    let reopened = try JournalModel(runner: harness.runner, preferences: UserDefaults(suiteName: suite)!, aiServices: .answered(on: []), telemetry: recorder)
    reopened.automaticallyShowInk(); reopened.openJournal()
    #expect(!reopened.welcome && !reopened.inkVisible && preferences.bool(forKey: "inkShown") == showBeforeExit)
    if !showBeforeExit { #expect(preferences.object(forKey: "inkShown") == nil) }
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.map(\.properties) } ==
            (showBeforeExit ? [["screen": "ink_notes"]] : []))
  }

  @Test func priorWritingRetiresInkEligibilityEvenAfterHistoryIsClearedAndFlagsAreAbsent() throws {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: nil,
                              rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                              deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let runner = ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let pending = PendingClaim(day: try runner.moment().today, claimId: "prior-ink-history", document: PageDocument(body: "Earlier writing."), retirements: [:])
    _ = try engine.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: pending.key, value: pending.json)]))
    let suite = "journal-ink-history-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    #expect(preferences.object(forKey: "journalOpened") == nil && preferences.object(forKey: "inkShown") == nil)
    let recorder = TelemetryRecorder()
    let model = try JournalModel(runner: runner, preferences: preferences, aiServices: .answered(on: []), telemetry: recorder)
    #expect(preferences.bool(forKey: "journalOpened") && preferences.object(forKey: "inkShown") == nil)
    #expect(model.room?.days.count == 1 && model.document.body == "Earlier writing.")
    _ = try engine.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: pending.key, value: nil)]))
    model.refresh(); model.refresh()
    #expect(model.room?.stance == .empty && model.room?.days.isEmpty == true && model.room?.state.firstPage == "pending" && !model.document.isWritten)
    let reopened = try JournalModel(runner: runner, preferences: UserDefaults(suiteName: suite)!, aiServices: .answered(on: []), telemetry: recorder)
    #expect(!reopened.welcome && reopened.room?.days.isEmpty == true && !reopened.document.isWritten)
    reopened.automaticallyShowInk(); reopened.openJournal()
    #expect(!reopened.inkVisible && preferences.object(forKey: "inkShown") == nil)
    model.automaticallyShowInk(); model.openJournal()
    #expect(!model.inkVisible && preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.isEmpty })
  }

  @Test func retiredFirstPageSuppressesInkInEmptyRoomWithoutInstallFlags() throws {
    let (harness, _) = try inkFixture()
    _ = try harness.runner.run(RetireJournalInvitation("firstPage"))
    let suite = "journal-ink-retired-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    #expect(preferences.object(forKey: "journalOpened") == nil && preferences.object(forKey: "inkShown") == nil)
    let recorder = TelemetryRecorder()
    let model = try JournalModel(runner: harness.runner, preferences: preferences, aiServices: .answered(on: []), telemetry: recorder)
    #expect(preferences.bool(forKey: "journalOpened") && preferences.object(forKey: "inkShown") == nil)
    #expect(model.room?.stance == .empty && model.room?.days.isEmpty == true && model.room?.state.firstPage == "retired" && !model.document.isWritten)
    model.automaticallyShowInk(); model.openJournal()
    #expect(!model.inkVisible && preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.isEmpty })
  }

  @Test(arguments: [false, true]) func inkNeverReturnsAcrossPreferencesAndModelRecreation(dismissBeforeExit: Bool) throws {
    let (harness, _) = try inkFixture()
    let suite = "journal-ink-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let first = try JournalModel(runner: harness.runner, preferences: preferences, aiServices: .answered(on: []))
    first.openJournal()
    #expect(first.inkVisible)
    if dismissBeforeExit { first.liftInk() }
    let restoredPreferences = UserDefaults(suiteName: suite)!
    #expect(restoredPreferences.bool(forKey: "inkShown"))
    let reopened = try JournalModel(runner: harness.runner, preferences: restoredPreferences, aiServices: .answered(on: []))
    reopened.automaticallyShowInk(); reopened.openJournal()
    #expect(!reopened.inkVisible && !reopened.welcome && reopened.document.body.isEmpty)
  }

  @Test(arguments: [false, true]) func writingAndTapLiftInkOnce(writing: Bool) throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try inkFixture(telemetry: recorder)
    model.openJournal()
    if writing { model.type("A line.") } else { model.liftInk() }
    #expect(!model.inkVisible && model.document.body == (writing ? "A line." : ""))
    model.liftInk(); model.automaticallyShowInk(); model.type("")
    model.saveTask?.cancel()
    #expect(!model.inkVisible && model.document.body.isEmpty)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.map(\.name) } ==
            ["first_run_screen_viewed", "first_run_choice"])
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.map(\.properties) } ==
            [["screen": "ink_notes"], ["screen": "ink_notes", "action": "dismiss_ink"]])
  }

  @Test(arguments: [false, true]) func inputWhileInkIsDeferredPreventsLatePresentation(writeThenDelete: Bool) throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try inkFixture(telemetry: recorder)
    model.readFailed = true
    model.automaticallyShowInk()
    #expect(!model.inkVisible && model.preferences.object(forKey: "inkShown") == nil)
    if writeThenDelete {
      model.type("Temporary writing."); model.type("")
      model.saveTask?.cancel()
    } else { model.liftInk() }
    #expect(model.readFailed && !model.document.isWritten)
    model.readFailed = false
    model.refresh()
    #expect(model.room?.firstRunKnown == true && model.room?.stance == .empty && model.room?.days.isEmpty == true && model.room?.state.firstPage == "pending")
    model.automaticallyShowInk(); model.openJournal()
    #expect(!model.inkVisible && model.preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.isEmpty })
  }

  @Test func inkWaitsForKnownEmptyRoom() throws {
    let (harness, model) = try inkFixture(account: "new-account")
    #expect(model.room?.firstRunKnown == false && model.room?.stance == .unknown)
    model.automaticallyShowInk()
    #expect(!model.inkVisible && !model.preferences.bool(forKey: "inkShown"))
    harness.sync(); model.refresh(); model.automaticallyShowInk()
    #expect(model.room?.firstRunKnown == true && model.room?.stance == .empty)
    #expect(model.inkVisible && model.preferences.bool(forKey: "inkShown"))
  }

  @Test(arguments: [false, true]) func existingAnonymousWritingNeverShowsInkWhenPreferenceIsAbsent(saved: Bool) throws {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: nil,
                              rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                              deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let runner = ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.preferences.set(true, forKey: "journalOpened")
    if saved {
      let pending = PendingClaim(day: model.today, claimId: "ink-existing-claim", document: PageDocument(body: "Writing already on this phone."),
                                 retirements: ["placeholder": "retired", "privacyLine": "retired", "firstPage": "retired"])
      let command = try ClaimPageCommand(day: pending.day, document: pending.base, claimId: pending.claimId)
      _ = try engine.replica.commit(Journal.scope, Gesture(changes: [],
        command: Command(name: ClaimPageCommand.name, args: .object(JSON.Object(uniqueKeysWithValues: command.args.map { ($0.key, $0.value) }))),
        local: [DeviceWrite(key: pending.key, value: pending.json)]))
    } else {
      model.type("Writing already on this phone.")
      model.saveTask?.cancel()
    }
    #expect(!model.preferences.bool(forKey: "inkShown"))
    let reopened = try JournalModel(runner: runner, preferences: model.preferences, aiServices: .answered(on: []))
    #expect(reopened.document.body == "Writing already on this phone.")
    #expect(reopened.dirty == !saved && reopened.room?.stance == .empty)
    if saved { #expect(reopened.room?.days.count == 1) }
    reopened.automaticallyShowInk(); reopened.openJournal()
    #expect(!reopened.inkVisible && !reopened.preferences.bool(forKey: "inkShown"))
    #expect(reopened.document.body == "Writing already on this phone.")
  }

  @Test func failedReadDoesNotConsumeInkFromPreviouslyKnownEmptyRoom() throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try inkFixture(telemetry: recorder)
    #expect(model.room?.firstRunKnown == true && model.room?.stance == .empty)
    model.readFailed = true
    model.automaticallyShowInk()
    #expect(!model.inkVisible && !model.preferences.bool(forKey: "inkShown"))
    #expect(recorder.entries.withLock { $0.isEmpty })
    model.readFailed = false
    model.automaticallyShowInk()
    #expect(model.inkVisible && model.preferences.bool(forKey: "inkShown"))
    #expect(recorder.entries.withLock { $0.map(\.properties) } == [["screen": "ink_notes"]])
  }

  @Test func gymFirstVisitLeavesInkForTheFirstExplicitJournalVisit() throws {
    let recorder = TelemetryRecorder()
    let (_, app) = try fixture(telemetry: recorder)
    app.openRoom(.gym)
    app.refresh(); app.journal.automaticallyShowInk()
    #expect(app.selectedRoom == .gym && !app.welcome && !app.journal.inkVisible)
    #expect(app.preferences.object(forKey: "journalOpened") == nil && app.preferences.object(forKey: "inkShown") == nil)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.isEmpty })
    app.switchRoom(.journal)
    #expect(app.selectedRoom == .journal && app.journal.inkVisible)
    #expect(app.preferences.bool(forKey: "journalOpened") && app.preferences.bool(forKey: "inkShown"))
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.map(\.properties) } == [["screen": "ink_notes"]])
  }

  @Test func choosingTheJournalAgainInTheRoomMenuLiftsItsInk() throws {
    let (_, app) = try fixture(telemetry: TelemetryRecorder())
    app.openJournal()
    #expect(app.journal.inkVisible)
    app.switchRoom(.journal)
    #expect(app.selectedRoom == .journal && !app.journal.inkVisible)
  }

  @Test(arguments: [false, true]) func journalInkNeverReplaysAfterAccountOrRoomNavigation(accountDoor: Bool) throws {
    let recorder = TelemetryRecorder()
    let (_, app) = try fixture(telemetry: recorder)
    app.openJournal()
    #expect(app.journal.inkVisible)
    if accountDoor { app.sheet = .you; app.sheet = nil }
    else { app.switchRoom(.gym); app.switchRoom(.journal) }
    #expect(!app.journal.inkVisible && !app.journal.editing && app.journal.document.body.isEmpty)
    app.journal.automaticallyShowInk(); app.openJournal(); app.refresh()
    #expect(!app.journal.inkVisible && app.preferences.bool(forKey: "inkShown"))
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "ink_notes" }.map(\.properties) } == [
      ["screen": "ink_notes"], ["screen": "ink_notes", "action": "dismiss_ink"]
    ])
  }

  @Test func firstInputRetiresPlaceholderEvenWhenDeleted() throws {
    let (_, model) = try fixture()
    model.journal.type("a"); model.journal.type("")
    #expect(!model.journal.showPlaceholder)
    model.journal.saveTask?.cancel()
  }

  // The phone asks no scales question: the first kept page offers Keep at once, and the scales invitation stays as stored.
  @Test func durableFirstPageRetiresCopyAndOffersKeep() throws {
    let (_, model) = try fixture()
    model.journal.type("One line."); #expect(model.journal.save()); model.journal.done()
    #expect(model.journal.firstKept)
    #expect(model.journal.keepDue && model.journal.room?.days.first?.backup == .savedHere)
    #expect(model.journal.room?.state.scales == "pending")
  }

  @Test func failedSaveRetainsWritingAndDoesNotRetireFirstPage() throws {
    let (harness, model) = try fixture()
    model.journal.type("Still mine"); harness.failNextCommit()
    #expect(!model.journal.save())
    #expect(model.journal.document.body == "Still mine" && model.journal.dirty && model.journal.error != nil)
    #expect(model.journal.room?.state.firstPage == "pending" && model.journal.dirty)
    model.refresh(); #expect(model.journal.document.body == "Still mine")
    #expect(model.journal.save()); #expect(!model.journal.dirty)
  }

  // A save whose store failed is reported once, by the engine as `storage_write`; the room files nothing more.
  @Test func aSaveWhoseStoreFailedReportsOnceByTheEngine() async throws {
    let fault = GymStoreFault(), recorder = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(JournalModelTransport(), crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw StoreError.corrupt("private injected storage detail") }
    }, telemetry: recorder)
    defer { model.gym.stop() }
    let failures = { recorder.entries.withLock { $0.filter { $0.name == "client_error" }.map(\.properties) } }
    model.journal.type("Still mine"); model.journal.saveTask?.cancel()
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    #expect(!model.journal.save())
    #expect(model.journal.dirty && model.journal.document.body == "Still mine")
    for _ in 0..<500 where !failures().contains(where: { $0["operation"] == "storage_write" }) { try await Task.sleep(for: .milliseconds(10)) }
    #expect(failures() == [["operation": "storage_write", "failure_kind": "storage"]])
  }

  // Ratings written elsewhere ride along untouched when the phone saves the page's words.
  // A rating another surface sets mid-sentence arrives through sync, and the next save of the words keeps it.
  @Test func aRatingThatArrivesMidEditSurvivesTheWordsSavedHere() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let web = harness.device()
    harness.sync(); model.refresh()
    model.journal.editing = true
    model.journal.type("Morning."); #expect(model.journal.save())
    harness.sync()
    let day = model.journal.editorDay
    _ = try web.runner.run(SavePage(day: day, document: PageDocument(body: "Morning.", mood: 7, energy: 3)))
    harness.sync(); model.refresh()
    #expect(model.journal.document.mood == nil, "The open editor still holds the page as it opened")
    model.journal.type("Morning. Evening."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, web.runner] {
      let page = try runner.read(Journal.scope, JournalRoom.init).days.first { $0.day == day }?.document
      #expect(page?.body == "Morning. Evening." && page?.mood == 7 && page?.energy == 3)
    }
  }

  // Words another surface spoke into the page arrive mid-edit, and the phone's typing over them keeps the page spoken.
  @Test func typingOverWordsSpokenElsewhereKeepsThePageSpoken() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let talk = harness.device()
    harness.sync(); model.refresh()
    model.journal.editing = true
    model.journal.type("Morning."); #expect(model.journal.save())
    harness.sync()
    let day = model.journal.editorDay
    _ = try talk.runner.run(SavePage(day: day, document: PageDocument(body: "Morning.\n\nSpoken words.", source: "spoken")))
    harness.sync(); model.refresh()
    #expect(model.journal.document.source == "typed", "The open editor still holds the page as it opened")
    model.journal.type("Morning.\n\nSpoken words. Typed after."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, talk.runner] {
      let page = try runner.read(Journal.scope, JournalRoom.init).days.first { $0.day == day }?.document
      #expect(page == PageDocument(body: "Morning.\n\nSpoken words. Typed after.", source: "spoken"))
    }
  }

  // Another surface puts the page back to typed, as the web's Undo of a take does, while the editor still holds it spoken; typing saves it typed.
  @Test func typingAfterThePageIsTypedBackElsewhereSavesItTyped() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let talk = harness.device()
    harness.sync(); model.refresh()
    let day = model.journal.editorDay
    _ = try talk.runner.run(SavePage(day: day, document: PageDocument(body: "Morning.\n\nSpoken words.", source: "spoken")))
    harness.sync(); model.refresh()
    #expect(model.journal.document.source == "spoken", "The editor opens the page as Talk left it")
    model.journal.editing = true
    _ = try talk.runner.run(SavePage(day: day, document: PageDocument(body: "Morning.", source: "typed")))
    harness.sync(); model.refresh()
    model.journal.type("Morning. Typed."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, talk.runner] {
      let page = try runner.read(Journal.scope, JournalRoom.init).days.first { $0.day == day }?.document
      #expect(page == PageDocument(body: "Morning. Typed.", source: "typed"))
    }
  }

  // Erasing every word removes the page whole, so ratings another surface set go with it; the domain keeps that rule.
  @Test func erasingTheWordsRemovesThePageWithItsRatings() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let web = harness.device()
    harness.sync(); model.refresh()
    model.journal.type("Morning."); #expect(model.journal.save()); harness.sync()
    _ = try web.runner.run(SavePage(day: model.journal.editorDay, document: PageDocument(body: "Morning.", mood: 7)))
    harness.sync(); model.refresh()
    model.journal.type(""); #expect(model.journal.save()); harness.sync()
    #expect(try web.runner.read(Journal.scope, JournalRoom.init).days.isEmpty)
  }

  // A blank body leaves no day and discards the editor's draft, so nothing waits unsaved.
  @Test func aBlankBodyLeavesNoDayOrUnsavedDraft() throws {
    let (_, model) = try fixture()
    model.journal.type(" \n\u{a0}"); model.journal.saveTask?.cancel()
    #expect(model.journal.save())
    #expect(!model.journal.dirty && model.journal.error == nil && model.journal.room?.days.isEmpty == true && !model.journal.keepDue)
    #expect(try model.runner.read(Journal.scope) { try $0.device(EditorDraft.key) } == nil)
  }

  @Test func closingKeepQuietsItsOffer() throws {
    let (_, model) = try fixture()
    model.journal.type("A"); model.journal.save(); model.journal.done()
    #expect(model.journal.keepDue)
    model.keep(); #expect(model.sheet == .keep)
    model.closeKeep(); #expect(!model.journal.keepDue)
  }

  // A room's sign-in, Fork's on a shared roadmap's cover, is a sheet of its own: closing it leaves the journal's offer to
  // keep its pages as it was, and tells no choice of keeping.
  @Test func closingARoomsSignInLeavesTheJournalsKeepOffer() throws {
    let telemetry = TelemetryRecorder()
    let (_, model) = try fixture(telemetry: telemetry)
    model.journal.type("A"); model.journal.save(); model.journal.done()
    #expect(model.journal.keepDue)
    model.signIn(for: .fork); #expect(model.sheet == .roomSignIn && model.signInFor == .fork)
    model.closeSheet(); model.dismissSheet()
    #expect(model.sheet == nil && model.signInFor == nil && model.journal.keepDue && !model.keepDismissed)
    #expect(!telemetry.entries.withLock { $0.contains { $0.name == "first_run_choice" && $0.properties["screen"] == "keep" } })
  }

  @Test func editingSuppressesTheKeepOffer() throws {
    let (_, model) = try fixture()
    model.journal.type("A"); model.journal.save(); model.journal.editing = true
    #expect(!model.journal.keepDue)
    model.journal.done(); #expect(model.journal.keepDue)
  }

  @Test func signedInPagesNeverOfferKeepAndBackupWaitsForSync() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    harness.sync(); model.refresh()
    model.journal.type("Bound writing"); model.journal.save(); model.journal.done()
    #expect(!model.journal.keepDue && model.journal.room?.days.first?.backup == .pending)
    harness.sync(); model.refresh()
    #expect(model.journal.room?.days.first?.backup == .backedUp && !model.journal.keepDue)
  }

  @Test func anonymousSnapshotCoalescesAndSurvivesModelRecreation() throws {
    let (_, model) = try fixture()
    model.journal.type("Old"); model.journal.save(); model.journal.type("Latest"); model.journal.save()
    let recreated = try AppModel(runner: model.runner, preferences: model.preferences)
    #expect(recreated.journal.document.body == "Latest")
    #expect(!recreated.welcome)
    let commands = try model.runner.read(Journal.scope) { try $0.commands() }
    #expect(commands.filter { $0.command.name == Journal.Commands.claimPage }.count == 1)
  }

  // A save the log's rules refuse keeps the writing unsaved and is counted by its reason alone.
  @Test func refusedSaveRetainsDocumentAsUnsavedAndCountsItsReason() throws {
    let recorder = TelemetryRecorder()
    let (_, model) = try fixture(telemetry: recorder)
    model.journal.type("Writing\u{0}to retain"); model.journal.saveTask?.cancel()
    #expect(!model.journal.save())
    #expect(model.journal.dirty && model.journal.error != nil && model.journal.document.body == "Writing\u{0}to retain")
    #expect(model.journal.room?.days.isEmpty == true)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "journal_save_refused" }.map(\.properties) } == [["reason": "invalid"]])
  }

  @Test func pastDayDomainWriteRemainsReadOnly() throws {
    let (_, model) = try fixture()
    let result = try model.runner.run(SavePage(day: model.journal.today.adding(days: -1), document: PageDocument(body: "Past")))
    #expect(result.refusal != nil && model.journal.room?.days.isEmpty == true)
  }

  // Delete Page removes an earlier page whole and today's words waiting unsaved stay; the menu's steps are told by label.
  @Test func deletingAnEarlierPageTakesItFromTheCanvasAndKeepsTodaysTyping() throws {
    let recorder = TelemetryRecorder()
    let (harness, model) = try fixture(telemetry: recorder)
    model.journal.type("Yesterday"); #expect(model.journal.save())
    harness.advance(ms: 86_400_000)
    model.refresh()
    model.journal.type("Today, unsaved"); model.journal.saveTask?.cancel()
    let yesterday = model.journal.today.adding(days: -1)
    #expect(model.journal.room?.days.map(\.day) == [yesterday] && model.journal.echoBodies[yesterday.text] == "Yesterday")

    model.journal.pageMenuStep("ask")
    model.journal.deletePage(yesterday)

    #expect(model.journal.room?.days.isEmpty == true && model.journal.echoBodies[yesterday.text] == nil)
    #expect(model.journal.document.body == "Today, unsaved" && model.journal.dirty && !model.journal.deleteFailed)
    #expect(recorder.entries.withLock { $0.filter { $0.name == "journal_page_menu" }.map(\.properties) } == [
      ["step": "ask"], ["step": "confirm", "outcome": "ok"]
    ])
  }

  // A delete the phone's store does not take leaves the page as it was and says so until it is dismissed.
  @Test func aDeleteTheStoreDoesNotTakeKeepsThePageAndSaysSo() throws {
    let recorder = TelemetryRecorder()
    let (harness, model) = try fixture(telemetry: recorder)
    model.journal.type("Yesterday"); #expect(model.journal.save())
    harness.advance(ms: 86_400_000)
    model.refresh()
    let yesterday = model.journal.today.adding(days: -1)

    harness.failNextCommit()
    model.journal.deletePage(yesterday)

    #expect(model.journal.deleteFailed && model.journal.room?.days.map(\.document.body) == ["Yesterday"])
    #expect(recorder.entries.withLock { $0.filter { $0.name == "journal_page_menu" }.map(\.properties) } == [["step": "confirm", "outcome": "failed"]])
    model.journal.dismissDeleteFailure()
    #expect(!model.journal.deleteFailed)
  }

  // Words the account refused hold their day until the person empties the page, a line break alone included: the account's own
  // page then comes back under the keyboard, so the next words join it and nothing says it is not backed up.
  @Test(arguments: ["", "\n"]) func emptyingAPageTheAccountRefusedGivesTheEditorTheAccountsPage(_ emptied: String) throws {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                               deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let runner = ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.type("Account words."); #expect(model.save())
    engine.sync()

    var refused = PendingClaim(day: model.today, claimId: "refused-claim", document: PageDocument(body: "Refused words."), retirements: [:])
    refused.refusal = "too-large"
    _ = try engine.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: refused.key, value: refused.json)]))
    model.refresh()
    #expect(model.document.body == "Refused words." && model.error != nil)

    model.editing = true
    model.type(emptied); #expect(model.save())
    #expect(model.document.body == "Account words." && model.error == nil)

    model.type(model.document.body + " More."); #expect(model.save())
    engine.sync(); model.refresh()
    #expect(model.room?.days.map(\.document.body) == ["Account words. More."] && model.room?.days.first?.backup == .backedUp)
  }

  // A page that came while the editor was open and held its words stands once writing is done, and the next words go on over it.
  @Test func doneTakesThePageThatStands() throws {
    let (harness, app) = try fixture()
    let model = app.journal
    app.openJournal()
    model.editing = true
    model.type("Typed here."); #expect(model.save())
    _ = try harness.runner.run(SavePage(day: model.editorDay, document: PageDocument(body: "Written elsewhere.")))
    model.refresh()
    let whileWriting = model.document.body

    model.done()
    let done = model.document.body
    model.type(done + " More."); model.done()

    #expect([whileWriting, done] == ["Typed here.", "Written elsewhere."])
    #expect(model.room?.days.map(\.document.body) == ["Written elsewhere. More."] && !model.dirty)
  }

  // A read that finds what the room holds already changes nothing the canvas draws, and Done after it neither.
  @Test func aReadThatFindsNothingNewTellsNobody() throws {
    let (_, app) = try fixture()
    let model = app.journal
    app.openJournal()
    model.type("A page on this phone."); model.done()
    let told = Mutex(0)
    withObservationTracking {
      _ = (model.room, model.document, model.editing, model.error, model.readFailed, model.keepInvitationShown, model.pageHold, model.editorDay)
    } onChange: { told.withLock { $0 += 1 } }

    model.refresh(); model.done()

    #expect(told.withLock { $0 } == 0)
  }

  // What a read of the journal asks of the store does not grow with its pages.
  @Test func aJournalReadAsksAsOftenForTwoPagesAsForTwoHundred() throws {
    func asked(pages: Int) throws -> ReadCountingReplica.Counts {
      let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: nil,
                                 rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                 deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
      let replica = ReadCountingReplica(engine.replica)
      let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
      for _ in 0..<pages {
        _ = try runner.run(SavePage(day: try runner.moment().today, document: PageDocument(body: "An earlier walk.")))
        engine.advance(ms: 86_400_000)
      }
      let claims = try runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").keys }
      for claim in claims { _ = try engine.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: claim, value: nil)])) }
      replica.forget()
      let room = try runner.read(Journal.scope, JournalRoom.init)
      #expect(room.days.count == pages)
      return replica.asked
    }
    let few = try asked(pages: 2)
    let many = try asked(pages: 200)
    #expect(few == many)
  }

  // The account takes a claim while its page is being written: the editor goes on over the page its words have joined.
  @Test func aClaimTheAccountTakesWhileItsPageIsWrittenGivesTheEditorTheJoinedPage() throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let writer = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let today = try writer.moment().today
    _ = try writer.run(SavePage(day: today, document: PageDocument(body: "Account words.")))

    let here = elsewhere.device()
    let written = PendingClaim(day: today, claimId: "early-words", document: PageDocument(body: "Early words."), retirements: [:])
    let claim = try ClaimPageCommand(day: today, document: written.latest, claimId: written.claimId)
    _ = try here.replica.commit(Journal.scope, Gesture(changes: [], command: Command(name: ClaimPageCommand.name,
      args: .object(JSON.Object(uniqueKeysWithValues: claim.args.map { ($0.key, $0.value) }))), local: [DeviceWrite(key: written.key, value: written.json)]))

    let runner = ActionRunner(replica: here.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.editing = true
    #expect(model.document.body == "Early words.")

    elsewhere.sync(); model.refresh()
    #expect(model.document.body == "Account words.\n\nEarly words.")
    model.type(model.document.body + " More."); #expect(model.save())
    elsewhere.sync(); model.refresh()
    #expect(model.room?.days.map(\.document.body) == ["Account words.\n\nEarly words. More."] && model.room?.days.first?.backup == .backedUp)
  }

  // A phone signed in and not yet read: words written on today there join the page the account holds, once and account first,
  // in whichever order they are saved and the page arrives, and across a relaunch.
  @Test(arguments: ["saved, then read", "read, then saved", "saved while composed, then read", "read, then saved while composed", "unsaved at a relaunch, then read"])
  func wordsOnADayThePhoneHasNotReadJoinTheAccountsPage(_ order: String) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    _ = try account.run(SavePage(day: try account.moment().today, document: PageDocument(body: "Account words.")))
    elsewhere.sync(); elsewhere.advance(ms: 60_000)

    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    var model = try JournalModel(runner: here, preferences: preferences, aiServices: .answered(on: []))
    model.editing = true
    model.composing = order.contains("composed")
    model.type("Early words")
    #expect(model.document.body == "Early words")

    switch order {
    case "saved, then read", "saved while composed, then read":
      #expect(model.save())
      elsewhere.sync(); model.refresh()
    case "read, then saved", "read, then saved while composed":
      elsewhere.sync()
      #expect(model.save())
    default:
      model.saveTask?.cancel()
      model = try JournalModel(runner: here, preferences: preferences, aiServices: .answered(on: []))
      model.editing = true
      elsewhere.sync(); model.refresh()
      #expect(model.document.body == "Early words" && model.save())
    }

    if model.composing {
      #expect(model.document.body == "Early words")
      model.type("Early words, finished"); model.composing = false
      #expect(model.save())
    }
    let joined = "Account words.\n\nEarly words" + (order.contains("composed") ? ", finished" : "")
    #expect(model.document.body == joined)

    model.type(joined + ". More."); #expect(model.save())
    elsewhere.sync(); model.refresh()
    #expect(model.room?.days.map(\.document.body) == [joined + ". More."] && model.room?.days.first?.backup == .backedUp)
    #expect(try account.read(Journal.scope) { try JournalRoom($0).days.map(\.document.body) } == [joined + ". More."])
  }

  // The day turns under a composition: the input method keeps its words, and finished they join what the new day holds, the
  // account's page or a claim of this phone's own, written there before its clock was set back.
  @Test(arguments: [false, true]) func wordsComposedAcrossMidnightJoinWhatTheNewDayHolds(claimStands: Bool) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()

    let model = try JournalModel(runner: here, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.editing = true; model.composing = true
    model.type("Evening \u{306B}"); #expect(model.save())

    elsewhere.advance(ms: 43_260_000)
    if claimStands {
      let written = PendingClaim(day: try here.moment().today, claimId: "morning-words", document: PageDocument(body: "Morning words."), retirements: [:])
      _ = try phone.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: written.key, value: written.json)]))
    } else {
      _ = try account.run(SavePage(day: try account.moment().today, document: PageDocument(body: "Morning words.")))
      elsewhere.sync()
    }
    model.refresh()
    #expect(model.document.body == "Evening \u{306B}")

    model.type("Evening \u{65E5}\u{672C}"); model.composing = false
    #expect(model.save())
    #expect(model.document.body == "Morning words.\n\nEvening \u{65E5}\u{672C}")
    #expect(model.room?.days.map(\.document.body) == ["Evening \u{306B}", "Morning words.\n\nEvening \u{65E5}\u{672C}"])
  }

  // The app ends before what is typed on a day it has not read is saved, and the account's page arrives before it is opened
  // again: the draft says what it was typed over, so its words join that page and an emptied one leaves it as it is. A draft
  // an older build kept does not say, and joins too.
  @Test(arguments: ["Early words", ""], [false, true])
  func aDraftFoundAtARelaunchJoinsTheAccountsPage(typed: String, olderBuild: Bool) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    _ = try account.run(SavePage(day: try account.moment().today, document: PageDocument(body: "Account words.", mood: 4)))
    elsewhere.sync(); elsewhere.advance(ms: 60_000)

    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    let ended = try JournalModel(runner: here, preferences: preferences, aiServices: .answered(on: []))
    ended.editing = true
    ended.type("Early words"); ended.type(typed)
    ended.saveTask?.cancel()
    if olderBuild {
      let draft: JSON = ["day": .string(ended.editorDay.text), "document": .object(JSON.Object(uniqueKeysWithValues: PageDocument(body: typed).fields.map { ($0.key, $0.value) }))]
      _ = try phone.replica.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: EditorDraft.key, value: draft)]))
    }
    elsewhere.sync()

    let reopened = try JournalModel(runner: here, preferences: preferences, aiServices: .answered(on: []))
    #expect(reopened.document.body == typed && reopened.dirty)
    reopened.background()
    elsewhere.sync(); reopened.refresh(); elsewhere.sync()

    let kept = PageDocument(body: typed.isEmpty ? "Account words." : "Account words.\n\nEarly words", mood: 4)
    #expect(reopened.document == kept && !reopened.dirty && reopened.room?.days.map(\.document) == [kept])
    #expect(try account.read(Journal.scope) { try JournalRoom($0).days.map(\.document) } == [kept])
  }

  // Nobody clears a page this phone never showed: words written before the day was read and emptied again leave the account's.
  @Test(arguments: [true, false]) func emptyingADayThePhoneHasNotReadLeavesTheAccountsPage(_ savedFirst: Bool) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    _ = try account.run(SavePage(day: try account.moment().today, document: PageDocument(body: "Account words.", mood: 4)))
    elsewhere.sync(); elsewhere.advance(ms: 60_000)

    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: here, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.editing = true
    model.type("Early words"); if savedFirst { #expect(model.save()) }
    model.type("")
    if !savedFirst { elsewhere.sync() }
    #expect(model.save())
    elsewhere.sync(); model.refresh(); elsewhere.sync()

    let kept = PageDocument(body: "Account words.", mood: 4)
    #expect(model.document == kept && model.room?.days.map(\.document) == [kept])
    #expect(try account.read(Journal.scope) { try JournalRoom($0).days.map(\.document) } == [kept])
  }

  // Write stands over a page the person can write now, and steps aside for a read-only page and an account sheet.
  @Test func writeStandsOnlyOverAWritablePageWithNoAccountSheetInFront() throws {
    let (_, model) = try fixture()
    #expect(model.journal.writable)
    model.working = true
    #expect(model.editorReadOnly && !model.journal.writable)
    model.working = false; model.keep()
    #expect(model.sheet == .keep && model.compactAccountSheet && !model.journal.writable)
    model.sheet = nil
    #expect(model.journal.writable)
  }

  @Test func accountWithPagesHasNoReonboarding() throws {
    let (harness, model) = try fixture(account: "returning")
    harness.sync()
    _ = try harness.runner.run(SavePage(day: model.journal.today, document: PageDocument(body: "Existing"), retiring: ["scales"]))
    harness.sync()
    let reopened = try AppModel(runner: harness.runner, preferences: model.preferences)
    #expect(!reopened.journal.showPlaceholder && !reopened.journal.keepDue)
  }

  @Test func closingYouDoesNotDismissTheKeepInvitation() throws {
    let (_, model) = try fixture()
    model.journal.type("A page"); model.journal.save(); model.journal.done()
    model.sheet = .you; model.sheet = nil; model.dismissSheet()
    #expect(model.journal.keepDue)
    model.keep(); model.closeKeep(); model.dismissSheet()
    #expect(!model.journal.keepDue)
  }
  @Test func midnightCarriesOpenDraftDurablyAndLeavesYesterdayReadOnly() throws {
    let (harness, model) = try fixture()
    model.journal.type("Saved prefix"); model.journal.save(); model.journal.editing = true
    let yesterday = model.journal.editorDay
    harness.advance(ms: 43_199_000)
    model.journal.type("Saved prefix plus unsaved words"); model.journal.saveTask?.cancel()
    harness.advance(ms: 2_000); model.refresh()
    #expect(model.journal.editorDay == model.journal.today && !model.journal.dirty)
    #expect(model.journal.document.body == "Saved prefix plus unsaved words")
    #expect(model.journal.room?.days.first(where: { $0.day == yesterday })?.document.body == "Saved prefix")
    let reopened = try AppModel(runner: model.runner, preferences: model.preferences)
    #expect(reopened.journal.document.body == "Saved prefix plus unsaved words")
  }

  @Test func timezoneChangeCombinesOpenDraftWithDestinationAndBackgroundSaveSurvivesRelaunch() throws {
    let zone = ChangingZone()
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), zone: zone, account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let model = try AppModel(runner: harness.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
    model.journal.type("Destination page"); model.journal.save()
    zone.seconds.withLock { $0 = 14 * 3_600 }; model.refresh()
    model.journal.editing = true; model.journal.type("Draft before zone change"); model.journal.saveTask?.cancel()
    zone.seconds.withLock { $0 = 0 }
    model.background()
    #expect(!model.journal.dirty)
    let reopened = try AppModel(runner: model.runner, preferences: model.preferences)
    #expect(reopened.journal.document.body == "Destination page\n\nDraft before zone change")
    #expect(!reopened.journal.dirty && reopened.journal.editorDay == reopened.journal.today)
  }

  @Test(arguments: [false, true]) func diskDraftSurvivesTerminationAcrossMidnightAndBackground(background: Bool) throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let clock = SimClock(wallMs: 1_790_424_000_000), tokens = InMemoryTokenStore(), guardStore = InMemoryForkGuardStore()
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    func reopen() throws -> AppModel {
      let store = try Store(path: directory.appending(path: "sync.sqlite").path, registry: SyncSchema.registry,
                            deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
      let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store, transport: JournalModelTransport(),
                                  tokens: tokens, forkGuard: guardStore, clock: EngineClock(wall: clock, sleeper: ContinuousClock()),
                                  random: SeededRandomSource(seed: 71), connectivity: SwitchedConnectivity())
      return try AppModel(runner: ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0)), preferences: preferences)
    }
    var model: AppModel? = try reopen()
    model?.journal.editing = true; model?.journal.type("Not yet autosaved"); model?.journal.saveTask?.cancel()
    clock.advance(ms: 86_400_000)
    if background { model?.background() }
    model = nil
    let restored = try reopen()
    #expect(restored.journal.document.body == "Not yet autosaved" && restored.journal.editorDay == restored.journal.today && !restored.journal.dirty)
  }

  @Test func oversizedDayCarryKeepsBothTextsDurablyUntilShortened() throws {
    let zone = ChangingZone()
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), zone: zone, account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let model = try AppModel(runner: harness.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
    let destination = String(repeating: "A", count: 80_000), draft = String(repeating: "B", count: 80_000)
    model.journal.type(destination); model.journal.save()
    zone.seconds.withLock { $0 = 14 * 3_600 }; model.refresh()
    model.journal.editing = true; model.journal.type(draft); model.journal.saveTask?.cancel()
    zone.seconds.withLock { $0 = 0 }; model.background()
    #expect(model.journal.dirty && model.journal.error != nil)
    let reopened = try AppModel(runner: model.runner, preferences: model.preferences)
    #expect(reopened.journal.document.body == destination + "\n\n" + draft && reopened.journal.dirty)
    reopened.journal.type("Shortened with both memories"); #expect(reopened.journal.save())
    #expect(try reopened.runner.read(Journal.scope) { try $0.device(EditorDraft.key) } == nil)
  }

}

nonisolated final class ChangingZone: Zone {
  let seconds = Mutex(0)
  func offsetSeconds(at instant: Instant) -> Int { seconds.withLock { $0 } }
}
