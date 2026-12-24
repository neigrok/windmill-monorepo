import Foundation
import SQLite3
import SwiftUI
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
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
    let harness = Harness(registry: Journal.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: JournalServerRules())
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    AiServicesModel.keep(answeredOn: answered, in: preferences)
    return (harness, try AppModel.overRooms(journal: harness.runner, preferences: preferences, telemetry: telemetry))
  }

  func inkFixture(account: String? = nil, telemetry: any Telemetry = NoopTelemetry()) throws -> (Harness, JournalModel) {
    let harness = Harness(registry: Journal.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: JournalServerRules())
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
    let app = try AppModel.overRooms(journal: harness.runner, preferences: preferences, telemetry: recorder)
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
    let engine = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: nil,
                              rules: JournalServerRules())
    let runner = ActionRunner(replica: engine.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    let day = try runner.moment().today
    try runner.write(PageDocument(body: "Earlier writing."), on: day)
    let suite = "journal-ink-history-tests.\(UUID())", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    #expect(preferences.object(forKey: "journalOpened") == nil && preferences.object(forKey: "inkShown") == nil)
    let recorder = TelemetryRecorder()
    let model = try JournalModel(runner: runner, preferences: preferences, aiServices: .answered(on: []), telemetry: recorder)
    #expect(preferences.bool(forKey: "journalOpened") && preferences.object(forKey: "inkShown") == nil)
    #expect(model.room?.days.count == 1 && model.document.body == "Earlier writing.")
    #expect(try runner.run(DeletePage(day: day)).refusal == nil)
    model.refresh(); model.refresh()
    #expect(model.room?.stance == .empty && model.room?.days.isEmpty == true && !model.document.isWritten)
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

  @Test func existingAnonymousWritingNeverShowsInkWhenPreferenceIsAbsent() throws {
    let (harness, _) = try inkFixture()
    try harness.runner.write(PageDocument(body: "Writing already on this phone."), on: try harness.runner.moment().today)

    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    preferences.set(true, forKey: "journalOpened")
    let reopened = try JournalModel(runner: harness.runner, preferences: preferences, aiServices: .answered(on: []))
    #expect(reopened.document.body == "Writing already on this phone." && !reopened.dirty)
    #expect(reopened.room?.stance == .holding && reopened.room?.days.count == 1)

    reopened.automaticallyShowInk(); reopened.openJournal()
    #expect(!reopened.inkVisible && !reopened.preferences.bool(forKey: "inkShown"))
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

  // A save whose store failed is reported once, by the engine as `storage_write`; the room files nothing more. The phone is
  // the app's own over a file that refuses the write, as only the store's own error names a failure of the store.
  @Test func aSaveWhoseStoreFailedReportsOnceByTheEngine() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), recorder = TelemetryRecorder()
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), telemetry: recorder, directory: directory,
                                 service: "works.windmill.journal-tests.\(UUID())", transports: ModelBackend())
    let model = try AppModel(runtime: runtime, preferences: UserDefaults(suiteName: UUID().uuidString)!, telemetry: recorder)
    defer { model.gym.stop() }
    model.journal.type("Still mine"); model.journal.saveTask?.cancel()

    var journal: OpaquePointer?
    #expect(sqlite3_open(directory.appending(path: "journal/sync.sqlite").path, &journal) == SQLITE_OK)
    #expect(sqlite3_exec(journal, "CREATE TRIGGER refuses BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT, 'refused'); END", nil, nil, nil) == SQLITE_OK)
    #expect(sqlite3_close(journal) == SQLITE_OK)
    #expect(!model.journal.save())
    #expect(model.journal.dirty && model.journal.document.body == "Still mine")

    let failures = { recorder.failures.withLock { $0.map { [$0.name, $0.properties["product"], $0.properties["failure_kind"]] } } }
    #expect(await WorkoutStateTests.until { !failures().isEmpty })
    #expect(failures() == [["storage_write", "journal", "sqlite"]])
  }

  // Ratings written elsewhere ride along untouched when the phone saves the page's words: one set mid-sentence arrives
  // through sync, and the next save of the words keeps it.
  @Test func aRatingThatArrivesMidEditSurvivesTheWordsSavedHere() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let web = harness.device()
    harness.sync(); model.refresh()
    model.journal.editing = true
    model.journal.type("Morning."); #expect(model.journal.save())
    harness.sync()
    let day = model.journal.editorDay
    model.journal.type("Morning. Eve"); model.journal.saveTask?.cancel()
    try web.runner.write(PageDocument(body: "Morning.", mood: 7, energy: 3), on: day)
    harness.sync(); model.refresh()
    #expect(model.journal.document == PageDocument(body: "Morning. Eve"), "The editor keeps what is typed until it is saved")
    model.journal.type("Morning. Evening."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, web.runner] {
      let page = try runner.pages().first { $0.day == day }?.document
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
    try talk.runner.write(PageDocument(body: "Morning.\n\nSpoken words.", source: "spoken"), on: day)
    harness.sync(); model.refresh()
    #expect(model.journal.document.source == "spoken", "The open editor takes the page while nothing typed is unsaved")
    model.journal.type("Morning.\n\nSpoken words. Typed after."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, talk.runner] {
      let page = try runner.pages().first { $0.day == day }?.document
      #expect(page == PageDocument(body: "Morning.\n\nSpoken words. Typed after.", source: "spoken"))
    }
  }

  // Another surface puts the page back to typed, as the web's Undo of a take does, while the editor stands open on it spoken; typing saves it typed.
  @Test func typingAfterThePageIsTypedBackElsewhereSavesItTyped() throws {
    let (harness, model) = try fixture(account: "account-a")
    model.account = "account-a"
    let talk = harness.device()
    harness.sync(); model.refresh()
    let day = model.journal.editorDay
    try talk.runner.write(PageDocument(body: "Morning.\n\nSpoken words.", source: "spoken"), on: day)
    harness.sync(); model.refresh()
    #expect(model.journal.document.source == "spoken", "The editor opens the page as Talk left it")
    model.journal.editing = true
    try talk.runner.write(PageDocument(body: "Morning.", source: "typed"), on: day)
    harness.sync(); model.refresh()
    model.journal.type("Morning. Typed."); #expect(model.journal.save())
    harness.sync()
    for runner in [harness.runner, talk.runner] {
      let page = try runner.pages().first { $0.day == day }?.document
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
    try web.runner.write(PageDocument(body: "Morning.", mood: 7), on: model.journal.editorDay)
    harness.sync(); model.refresh()
    model.journal.type(""); #expect(model.journal.save()); harness.sync()
    #expect(try web.runner.pages().isEmpty)
  }

  @Test func aBlankBodyLeavesNoDayAndNothingUnsaved() throws {
    let (_, model) = try fixture()
    model.journal.type(" \n\u{a0}"); model.journal.saveTask?.cancel()
    #expect(model.journal.save())
    #expect(!model.journal.dirty && model.journal.error == nil && model.journal.room?.days.isEmpty == true && !model.journal.keepDue)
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

  // Signed out a day is one write that waits for a sign-in, whatever its saves, and it outlives the app.
  @Test func savesOfADayMadeSignedOutWaitAsOneWriteAndSurviveTheApp() throws {
    let (_, model) = try fixture()
    model.journal.type("Old"); model.journal.save(); model.journal.type("Latest"); model.journal.save()
    let recreated = try AppModel.again(model)
    #expect(recreated.journal.document.body == "Latest")
    #expect(!recreated.welcome)
    let today = ID<Page>(model.journal.today)
    let waiting = try model.journal.runner.read(Journal.scope) { try $0.unsentWrites(today) }
    #expect(waiting.count == 1)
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

  // Words the account refused stand in the page they were typed on, which says it is not backed up; the next save carries
  // them, and once the account takes it nothing speaks of the refusal.
  @Test func wordsTheAccountRefusedStandInThePageUntilTheNextSaveCarriesThem() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    defer { model.gym.stop() }
    let runtime = try #require(model.runtime)
    try await model.signIn(server.identity(email: "refused-words@example.com"))
    model.journal.type("Account words."); #expect(model.journal.save())
    await runtime.replicas.start(); try await AppScenario.backedUp(model)

    server.state.withLock { $0.journal.refuse(code: .tooLarge) }
    model.journal.type("Account words. More."); #expect(model.journal.save())
    for _ in 0..<500 where model.journal.room?.days.first?.backup != .refused {
      try await Task.sleep(for: .milliseconds(10)); model.refresh()
    }
    #expect(model.journal.document.body == "Account words. More." && model.journal.room?.days.first?.backup == .refused)
    #expect(model.journal.error == "Your writing is still on this phone. This page hasn't been backed up.")

    model.journal.type("Account words. Shorter."); #expect(model.journal.save())
    #expect(model.journal.error == nil && model.journal.room?.days.first?.backup != .refused)
    try await AppScenario.backedUp(model)
    #expect(model.journal.document.body == "Account words. Shorter." && model.journal.error == nil)
  }

  // The second save, typed over the first, waits as the account refuses the first, so the device draws the words of both. A
  // letter typed and taken back saves the page as it stands, which writes none of them: the refusal goes on speaking, no words
  // leave the page, and the next save carries them all. Taking refused words away ends their refusal.
  @Test func refusedWordsTheDeviceStillDrawsOutliveASaveOfThePageAsItStands() async throws {
    let server = ModelBackend(), pushes = JournalPushesInTurn(base: server)
    let model = try LineageFlowTests().fixture(server, syncTransport: pushes)
    defer { model.gym.stop() }
    let runtime = try #require(model.runtime), journal = model.journal
    func untilRefused() async throws {
      for _ in 0..<500 where journal.room?.days.first?.backup != .refused {
        try await Task.sleep(for: .milliseconds(10))
        model.refresh()
      }
      #expect(journal.room?.days.first?.backup == .refused)
    }
    func words(_ page: PageDocument) -> Set<Substring> { Set(page.body.split(whereSeparator: \.isWhitespace)) }
    func drawn() throws -> PageDocument { try journal.runner.read(Journal.scope) { try PageDocument.drawn($0, on: journal.editorDay) } }
    try await model.signIn(server.identity(email: "refused-and-drawn@example.com"))
    journal.type("Today."); #expect(journal.save())
    await runtime.replicas.start(); try await AppScenario.backedUp(model)

    pushes.hold()
    server.state.withLock { $0.journal.refuse(code: .tooLarge) }
    journal.type("Today. Morning."); #expect(journal.save())
    try await pushes.untilWaiting()
    journal.type("Today. Morning. Evening."); #expect(journal.save())
    pushes.letOneThrough()
    try await untilRefused()
    #expect(journal.document.body == "Today. Morning. Evening.")

    journal.type("Today. Morning. Evening."); #expect(journal.save())
    #expect(journal.room?.days.first?.backup == .refused)
    pushes.letAllThrough()
    for _ in 0..<500 where try words(drawn()) != ["Today.", "Evening."] { try await Task.sleep(for: .milliseconds(10)) }
    model.refresh()
    #expect(try words(drawn()) == ["Today.", "Evening."])
    #expect(words(journal.document) == ["Today.", "Morning.", "Evening."] && journal.room?.days.first?.backup == .refused)

    journal.type("Today. Morning. Evening. Night."); #expect(journal.save())
    try await AppScenario.backedUp(model)
    #expect(journal.document.body == "Today. Morning. Evening. Night." && journal.error == nil)

    server.state.withLock { $0.journal.refuse(code: .tooLarge) }
    journal.type("Today. Morning. Evening. Night. Late."); #expect(journal.save())
    try await untilRefused()
    journal.type("Today. Morning. Evening. Night."); #expect(journal.save())
    #expect(journal.room?.days.first?.backup == .backedUp && journal.error == nil)
  }

  // Words a save could not keep stay in the editor through another room, and nothing says meanwhile that they are kept: You does
  // not say Backed up, and the line under them gives their own reason, though the account refuses an earlier page. A sign-out
  // saves them first, and its question counts them beside the refused page, whose words stand in its notice alone.
  @Test func wordsNoSaveCouldKeepOutliveTheRoomAndNothingCallsThemSaved() async throws {
    let fault = GymStoreFault(), server = ModelBackend(), connectivity = SwitchedConnectivity()
    let model = try LineageFlowTests().fixture(server, connectivity: connectivity, crashPoints: CrashPoints { point in
      if fault.point.withLock({ $0 == point }) { throw AppFailure(message: "private-fault-marker") }
    })
    defer { model.gym.stop() }
    let runtime = try #require(model.runtime)
    try await model.signIn(server.identity(email: "unkept-words@example.com"))
    // The first page's placeholder retires with the first letter, a change of its own that syncs.
    model.journal.liftFirstRunNotes()
    try await runtime.sendAll()

    model.openJournal()
    model.journal.type("Still mine")
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    model.switchRoom(.gym)
    model.journal.refresh()
    model.switchRoom(.journal)
    #expect(model.journal.document.body == "Still mine")
    #expect(runtime.unsentChanges == 0 && model.identityStatus == "Not backed up yet")

    fault.point.withLock { $0 = nil }
    server.state.withLock { $0.journal.refuse(code: .tooLarge) }
    try model.journal.runner.write(body: "An earlier page.", on: model.journal.today.adding(days: -1))
    try await runtime.sendAll()
    #expect(await WorkoutStateTests.until { model.refresh(); return model.journal.room?.days.map(\.backup) == [.refused] && runtime.unsentChanges == 1 })
    #expect(model.journal.error == "Couldn't save on this phone. Your writing stays in the editor. Try again.")

    connectivity.set(online: false)
    await model.beginSignOut()
    #expect(model.signOutSession?.unsent == 2 && model.signOutChanges == 2 && !model.journal.dirty)
  }

  // A page that came while the editor was open with nothing unsaved is the one the next words go on over; writing done, it stands.
  @Test func anOpenEditorTakesThePageThatCameAndItsNextWordsGoOnOverIt() throws {
    let (harness, app) = try fixture()
    let model = app.journal
    app.openJournal()
    model.editing = true
    model.type("Typed here."); #expect(model.save())
    try harness.runner.write(body: "Written elsewhere.", on: model.editorDay)
    model.refresh()
    #expect(model.document.body == "Written elsewhere.")

    model.done()
    model.type(model.document.body + " More."); model.done()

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
      let engine = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: nil, rules: JournalServerRules())
      let replica = ReadCountingReplica(engine.replica)
      let runner = ActionRunner(replica: replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
      for _ in 0..<pages {
        try runner.write(body: "An earlier walk.", on: try runner.moment().today)
        engine.advance(ms: 86_400_000)
      }

      replica.forget()
      let room = try runner.read(Journal.scope) { try JournalRoom($0, refused: []) }
      #expect(room.days.count == pages)
      return replica.asked
    }
    let few = try asked(pages: 2)
    let many = try asked(pages: 200)
    #expect(few == many)
  }

  // A phone signed in and not yet read: words written on today there join the page the account holds, once and account first,
  // in whichever order they are saved and the page arrives. The service joins them, so the phone draws its own words until it
  // has answered. Words an input method still holds stay as they are until they are finished.
  @Test(arguments: ["saved, then read", "read, then saved", "saved while composed, then read", "read, then saved while composed"])
  func wordsOnADayThePhoneHasNotReadJoinTheAccountsPage(_ order: String) throws {
    let elsewhere = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: JournalServerRules())
    let account = ActionRunner(replica: elsewhere.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    try account.write(PageDocument(body: "Account words."), on: try account.moment().today)
    elsewhere.sync(); elsewhere.advance(ms: 60_000)

    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: here, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.editing = true
    model.composing = order.contains("composed")
    model.type("Early words")

    if order.hasPrefix("saved") {
      #expect(model.save())
      elsewhere.sync(); model.refresh()
    } else {
      elsewhere.sync()
      #expect(model.save())
    }

    if model.composing {
      #expect(model.document.body == "Early words")
      model.type("Early words, finished"); model.composing = false
      #expect(model.save())
    }
    let typed = "Early words" + (order.contains("composed") ? ", finished" : "")
    let joined = "Account words.\n\n" + typed
    elsewhere.sync(); model.refresh()
    #expect(model.document.body == joined)

    model.type(joined + ". More."); #expect(model.save())
    elsewhere.sync(); model.refresh()
    #expect(model.room?.days.map(\.document.body) == [joined + ". More."] && model.room?.days.first?.backup == .backedUp)
    #expect(try account.pages().map(\.document.body) == [joined + ". More."])
  }

  // The day turns under a composition: the input method keeps its words, and finished they are saved on the day they were
  // typed; then the new day's page opens as it stands.
  @Test func wordsComposedAcrossMidnightAreSavedOnTheDayTheyWereTyped() throws {
    let elsewhere = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: JournalServerRules())
    let account = ActionRunner(replica: elsewhere.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()

    let model = try JournalModel(runner: here, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    let evening = model.editorDay
    model.editing = true; model.composing = true
    model.type("Evening \u{306B}"); #expect(model.save())

    elsewhere.advance(ms: 43_260_000)
    try account.write(PageDocument(body: "Morning words."), on: try account.moment().today)
    elsewhere.sync(); model.refresh()
    #expect(model.document.body == "Evening \u{306B}" && model.editorDay == evening)

    model.type("Evening \u{65E5}\u{672C}"); model.composing = false
    #expect(model.save())
    #expect(model.editorDay == model.today && model.document.body == "Morning words.")
    #expect(model.room?.days.map(\.document.body) == ["Evening \u{65E5}\u{672C}", "Morning words."])
  }

  // Nobody clears a page this phone never showed: words written before the day was read and emptied again leave the account's.
  @Test(arguments: [true, false]) func emptyingADayThePhoneHasNotReadLeavesTheAccountsPage(_ savedFirst: Bool) throws {
    let elsewhere = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: JournalServerRules())
    let account = ActionRunner(replica: elsewhere.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    try account.write(PageDocument(body: "Account words.", mood: 4), on: try account.moment().today)
    elsewhere.sync(); elsewhere.advance(ms: 60_000)

    let phone = elsewhere.device()
    let here = ActionRunner(replica: phone.replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    let model = try JournalModel(runner: here, preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []))
    model.editing = true
    model.type("Early words"); if savedFirst { #expect(model.save()) }
    model.type("")
    if !savedFirst { elsewhere.sync() }
    #expect(model.save())
    elsewhere.sync(); model.refresh(); elsewhere.sync()

    let kept = PageDocument(body: "Account words.", mood: 4)
    #expect(model.document == kept && model.room?.days.map(\.document) == [kept])
    #expect(try account.pages().map(\.document) == [kept])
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
    _ = try harness.runner.run(SavePage(day: model.journal.today, document: PageDocument(body: "Existing"), typedOver: PageDocument()))
    harness.sync()
    let reopened = try AppModel.overRooms(journal: harness.runner, preferences: model.preferences)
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

  // Words typed on a day are saved on it, though the day turned before the save.
  @Test func whatWasTypedBeforeMidnightIsSavedOnItsDayAndTheNewDayOpensEmpty() throws {
    let (harness, model) = try fixture()
    model.journal.type("Saved prefix"); model.journal.save(); model.journal.editing = true
    let yesterday = model.journal.editorDay
    harness.advance(ms: 43_199_000)
    model.journal.type("Saved prefix plus unsaved words"); model.journal.saveTask?.cancel()

    harness.advance(ms: 2_000); model.refresh()
    #expect(model.journal.editorDay == yesterday.adding(days: 1) && !model.journal.dirty && model.journal.document == PageDocument())
    #expect(model.journal.room?.days.map(\.day) == [yesterday])
    #expect(try AppModel.again(model).journal.room?.days.map(\.document.body) == ["Saved prefix plus unsaved words"])
  }

  @Test func aChangeOfZoneLeavesWhatWasTypedOnItsDay() throws {
    let zone = ChangingZone()
    let harness = Harness(registry: Journal.registry, start: Instant(ms: 1_790_424_000_000), zone: zone, account: nil,
                          rules: JournalServerRules())
    let model = try AppModel.overRooms(journal: harness.runner)
    model.journal.type("Page at home"); model.journal.save()
    zone.seconds.withLock { $0 = 14 * 3_600 }; model.refresh()
    model.journal.editing = true; model.journal.type("Page where tomorrow has begun"); model.journal.saveTask?.cancel()

    zone.seconds.withLock { $0 = 0 }
    model.background()
    #expect(!model.journal.dirty && model.journal.editorDay == model.journal.today && model.journal.document.body == "Page at home")
    #expect(try AppModel.again(model).journal.room?.days.map(\.document.body) == ["Page at home", "Page where tomorrow has begun"])
  }

  // Nothing asks before the app leaves the front, so what was typed a moment before is saved as it does, and is there
  // though the app never came back: the store here is a file, opened again by another launch a day later.
  @Test(arguments: [ScenePhase.inactive, .background]) func whatWasTypedIsSavedAsTheAppLeavesTheFront(_ phase: ScenePhase) throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let clock = SimClock(wallMs: 1_790_424_000_000), tokens = InMemoryTokenStore(), guardStore = InMemoryForkGuardStore()
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    func launch() throws -> AppModel {
      let store = try Store(path: directory.appending(path: "sync.sqlite").path, registry: Journal.registry)
      let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store,
                                  transport: ModelBackend().service("journal"), tokens: tokens, forkGuard: guardStore,
                                  clock: EngineClock(wall: clock, sleeper: ContinuousClock()), random: SeededRandomSource(seed: 71),
                                  connectivity: SwitchedConnectivity())
      return try AppModel.overRooms(journal: ActionRunner(replica: engine, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0)), preferences: preferences)
    }
    var model: AppModel? = try launch()
    model?.journal.editing = true; model?.journal.type("Typed a moment before"); model?.journal.saveTask?.cancel()
    model?.scenePhaseChanged(phase)
    model = nil

    clock.advance(ms: 86_400_000)
    let reopened = try launch()
    #expect(reopened.journal.room?.days.map(\.document.body) == ["Typed a moment before"])
    #expect(reopened.journal.document == PageDocument() && !reopened.journal.dirty)
  }
}

// What another device of the account does with its journal: a day's page saved over the one it draws, and the pages it draws.
extension ActionRunner {
  func write(_ document: PageDocument, on day: LocalDay) throws {
    let drawn = try read(Journal.scope) { try JournalRoom($0, refused: []).page(on: day).document }
    #expect(try run(SavePage(day: day, document: document, typedOver: drawn)).refusal == nil)
  }

  // The words of a day's page changed, whoever wrote it, and nothing else of it.
  func write(body: String, on day: LocalDay) throws {
    var page = try read(Journal.scope) { try JournalRoom($0, refused: []).page(on: day).document }
    page.body = body
    try write(page, on: day)
  }

  func pages() throws -> [JournalRoom.Day] { try read(Journal.scope) { try JournalRoom($0, refused: []).days } }
}

// Journal's pushes wait at their service's door while a test holds them, and go on one at a time or all together.
nonisolated final class JournalPushesInTurn: StagedServices {
  struct Door {
    var isHeld = false
    var waiting = 0
    var passes = 0
  }

  let base: ModelBackend
  let door = Mutex(Door())

  init(base: ModelBackend) { self.base = base }

  func hold() { door.withLock { $0.isHeld = true } }
  func letOneThrough() { door.withLock { $0.passes += 1 } }
  func letAllThrough() { door.withLock { $0.isHeld = false } }

  func untilWaiting() async throws {
    for _ in 0..<500 where door.withLock({ $0.waiting == 0 }) { try await Task.sleep(for: .milliseconds(10)) }
    #expect(door.withLock { $0.waiting == 1 })
  }

  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    guard product == Journal.registry.name else { return await base.service(product).push(request, token: token) }

    door.withLock { $0.waiting += 1 }
    defer { door.withLock { $0.waiting -= 1 } }
    while !passes() {
      guard (try? await Task.sleep(for: .milliseconds(5))) != nil else { return .unreachable }
    }
    return await base.service(product).push(request, token: token)
  }

  func passes() -> Bool {
    door.withLock { door in
      guard door.isHeld else { return true }
      guard door.passes > 0 else { return false }

      door.passes -= 1
      return true
    }
  }
}

nonisolated final class ChangingZone: Zone {
  let seconds = Mutex(0)
  func offsetSeconds(at instant: Instant) -> Int { seconds.withLock { $0 } }
}
