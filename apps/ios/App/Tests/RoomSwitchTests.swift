import Foundation
import Testing
import DomainKit
import GymDomain
import JournalDomain
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncReplica
import SyncSchema
import SyncTesting
import WindmillPlatform
@testable import Windmill

// What a switch of rooms, a return to the app and another room's news ask of the store, and what still reaches a room that
// asks nothing. The app builds the runtime: the test bundle links its own copy of the engine, whose changes no room of the
// app observes.
@Suite(.serialized) @MainActor struct RoomSwitchTests {
  // The app running over its own engine and a server inside it, the store's reads counted: the journal's and the gym's
  // together, and the roadmap's.
  @MainActor final class Phone {
    let app: AppModel
    let runtime: AppRuntime
    let server: JournalModelTransport
    let rooms: ReadCountingReplica
    let roadmap: ReadCountingReplica
    private let service = "works.windmill.room-switch-tests.\(UUID())"

    init() throws {
      runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests),
                               directory: URL.temporaryDirectory.appending(path: UUID().uuidString), service: service)
      server = try #require(runtime.auth.fake)
      rooms = ReadCountingReplica(runtime.journalEngine)
      roadmap = ReadCountingReplica(runtime.roadmapEngine)
      runtime.roadmapRunner = ActionRunner(replica: roadmap, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
      let preferences = try #require(UserDefaults(suiteName: service))
      AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
      app = try AppModel(runner: ActionRunner(replica: rooms, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
                         preferences: preferences, runtime: runtime)
      app.openJournal()
    }

    // Signed in where named, and running as the app runs in front, its first reads and pulls behind it.
    func start(as email: String? = nil) async throws {
      if let email { try await app.signIn(server.identity(email: email)) }
      await app.start()
      try await quiet()
    }

    // Every entry sent, answered and read back, and the rooms drawn over what came. An answered entry stays pending until a
    // pull brings its record back, which is the journal's own news. The server here opens no live channel to bring it, so
    // the pull is asked for as a return to the front asks, not left to the channel's next try, seconds later.
    func quiet() async throws {
      try await wait("every entry was answered") { runtime.unsentChanges == 0 }
      runtime.replicas.foreground()
      try await wait("the journal was read back") { try app.account == nil || app.journal.room?.firstRunKnown == true && !journalPending() }
      try await Task.sleep(for: .milliseconds(1_000))
    }

    // Read past the counted store.
    private func journalPending() throws -> Bool {
      try runtime.runner.read(Journal.scope) { read in
        let records = try read.repository(Page.self).records(in: .drawn) + read.repository(JournalState.self).records(in: .drawn)
        return records.contains(where: \.isPending)
      }
    }

    func wait(_ comment: Comment? = nil, for condition: () throws -> Bool) async throws {
      for _ in 0..<1_500 {
        if try condition() { return }
        try await Task.sleep(for: .milliseconds(20))
      }
      Issue.record(comment ?? "The wait ran out")
    }

    func forget() { rooms.forget(); roadmap.forget() }

    func leave() {
      app.timerTask?.cancel(); app.observationTask?.cancel(); app.gym.stop()
      app.journal.saveTask?.cancel()
      runtime.replicas.leave()
      if let account = app.account { try? KeychainTokenStore(service: service).delete(for: account) }
      app.preferences.removePersistentDomain(forName: service)
    }
  }

  // Each of the six switches, with every room's own first reads behind it, and again with a chat of Coach's standing open
  // in the Roadmap room.
  @Test func aSwitchReadsNothingInAnyDirection() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    try await phone.start()
    guard case .committed = try phone.runtime.roadmapRunner.runAct(CreateRoadmap(title: "Night sailing")) else { throw AppFailure(message: "no roadmap") }
    let directions: [(from: AppModel.Room, to: AppModel.Room)] = [(.journal, .gym), (.gym, .journal), (.journal, .roadmap), (.roadmap, .journal),
                                                                  (.gym, .roadmap), (.roadmap, .gym)]
    func readsOfEach() async throws -> [Int] {
      var reads: [Int] = []
      for (from, to) in directions {
        phone.app.switchRoom(from)
        try await Task.sleep(for: .milliseconds(100))
        phone.forget()
        phone.app.switchRoom(to)
        reads.append(phone.rooms.asked.reads + phone.roadmap.asked.reads)
      }
      return reads
    }
    let roadmap = try #require(phone.app.roadmap), coach = try #require(roadmap.coach)
    phone.app.switchRoom(.roadmap)
    roadmap.roomOpened()
    try await phone.wait("the roadmap opened") { roadmap.shown != nil }

    let bare = try await readsOfEach()
    phone.app.switchRoom(.roadmap)
    coach.ask(in: roadmap, from: .foot)
    #expect(!roadmap.path.isEmpty)
    let overAChat = try await readsOfEach()

    #expect(bare == [0, 0, 0, 0, 0, 0])
    #expect(overAChat == [0, 0, 0, 0, 0, 0])
  }

  @Test func comingBackReadsNothingWhenNothingChanged() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    phone.app.journal.type("A page on this phone."); phone.app.journal.done()
    try await phone.start(as: "back@example.com")

    phone.app.scenePhaseChanged(.background)
    try await phone.quiet()
    phone.forget()
    phone.app.scenePhaseChanged(.active)

    #expect(phone.rooms.asked.reads == 0 && phone.rooms.asked.commits == 0)
  }

  // A message of Coach's in the Roadmap room, opened, streamed into, ended, sent and settled: the journal reads nothing. The
  // gym's own following is left out, stopped.
  @Test func aStreamedAnswerReadsNoOtherRoom() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    phone.app.journal.type("A page on this phone."); phone.app.journal.done()
    try await phone.start(as: "answer@example.com")
    phone.app.gym.stop()
    phone.forget()

    let runner = phone.runtime.roadmapRunner
    guard case .committed(let turn, _) = try runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: nil), question: "What is next?")) else {
      throw AppFailure(message: "The turn was not opened.")
    }
    for words in ["Start", "Start with", "Start with the first open step."] {
      _ = try runner.runAct(RoadmapDomain.StreamTurnText(turn.coach, text: words))
      try await Task.sleep(for: .milliseconds(400))
    }
    _ = try runner.runAct(RoadmapDomain.EndTurn(turn.coach, state: .completed, text: "Start with the first open step."))
    try await phone.quiet()

    #expect(phone.rooms.asked.reads == 0, "\(phone.rooms.asked)")
  }

  // A page another device wrote reaches the journal while the gym stands, so it is there as the journal opens.
  @Test func aPageWrittenElsewhereStandsWhenTheJournalOpens() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    try await phone.start(as: "two-phones@example.com")
    phone.app.switchRoom(.gym)

    let elsewhere = try LineageFlowTests().fixture(phone.server)
    try await elsewhere.signIn(phone.server.identity(email: "two-phones@example.com"))
    _ = try elsewhere.runner.run(SavePage(day: elsewhere.journal.today, document: PageDocument(body: "Written elsewhere")))
    await elsewhere.runtime?.replicas.start()
    try await phone.wait("the other phone's page was sent") { elsewhere.runtime?.unsentChanges == 0 }

    phone.runtime.replicas.leave()
    phone.runtime.replicas.foreground()
    try await phone.wait("the page came") { phone.app.journal.document.body == "Written elsewhere" }
    phone.app.switchRoom(.journal)

    #expect(phone.app.journal.document.body == "Written elsewhere")
    #expect(phone.app.journal.room?.days.map(\.document.body) == ["Written elsewhere"])
  }

  // The day turned while the app was away: the journal comes back on the new day's empty page, the last one kept.
  @Test func aDayThatTurnedWhileAwayOpensTheNewPage() throws {
    let (harness, app) = try JournalModelTests().fixture()
    app.openJournal()
    app.journal.type("The evening before"); app.journal.done()
    let evening = app.journal.editorDay

    app.scenePhaseChanged(.background)
    harness.advance(ms: 43_200_000)
    app.scenePhaseChanged(.active)

    #expect(app.journal.editorDay == app.journal.today && app.journal.editorDay != evening)
    #expect(app.journal.document.body.isEmpty)
    #expect(app.journal.room?.days.map { "\($0.day.text) \($0.document.body)" } == ["\(evening.text) The evening before"])
  }

  // The gym's clock stood still while the app was away: a workout left open past its four hours is closed at the return.
  @Test func aReturnClosesAWorkoutGoneStale() throws {
    let (harness, app) = try JournalModelTests().fixture()
    app.openJournal()
    app.switchRoom(.gym)
    let workout = try #require(app.gym.startWorkout(following: ID("bench-press")))

    app.scenePhaseChanged(.background)
    harness.advance(ms: SessionRules.staleAfterMs + 60_000)
    app.scenePhaseChanged(.active)

    #expect(app.gym.openSession == nil)
    #expect(app.gym.sessions.map { "\($0.id) \($0.closedBy ?? "open")" } == ["\(workout) stale"])
  }

  @Test func aReturnTurnsTheGymsDay() throws {
    let (harness, app) = try JournalModelTests().fixture()
    app.openJournal()
    app.switchRoom(.gym)
    let evening = try app.runner.moment()
    let saidThatEvening = app.gym.dates.day(evening.now)

    app.scenePhaseChanged(.background)
    harness.advance(ms: 86_400_000)
    app.scenePhaseChanged(.active)

    #expect([saidThatEvening, app.gym.dates.day(evening.now)] == ["Today", "Yesterday"])
    #expect(app.gym.bodyweight?.today == evening.today.adding(days: 1))
  }

  @Test func aSwitchToTheGymTurnsItsDay() throws {
    let (harness, app) = try JournalModelTests().fixture()
    app.openJournal()
    let evening = try app.runner.moment()

    harness.advance(ms: 86_400_000)
    app.switchRoom(.gym)

    #expect(app.gym.dates.day(evening.now) == "Yesterday")
    #expect(app.gym.bodyweight?.today == evening.today.adding(days: 1))
  }

  // A gym whose last read failed is read again as it comes to the front, and as the app comes back.
  @Test func aGymThatCouldNotBeReadIsReadAgain() throws {
    let (_, app) = try JournalModelTests().fixture()
    app.openJournal()
    app.gym.readFailed = true
    app.switchRoom(.gym)
    let failedAfterTheSwitch = app.gym.readFailed

    app.gym.readFailed = true
    app.scenePhaseChanged(.active)

    #expect([failedAfterTheSwitch, app.gym.readFailed] == [false, false])
  }

  // Keep's offer is told once as the first page is done, and once by the next launch as the journal is entered with it due:
  // not by a launch that opens the gym.
  @Test func keepIsSaidOnDoneAndOnEntry() throws {
    let recorder = TelemetryRecorder(), suite = "keep-on-entry-\(UUID().uuidString)"
    let preferences = try #require(UserDefaults(suiteName: suite))
    defer { preferences.removePersistentDomain(forName: suite) }
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let (harness, _) = try JournalModelTests().fixture()
    func offers() -> Int { recorder.entries.withLock { $0.filter { $0.name == "first_run_screen_viewed" && $0.properties["screen"] == "keep" }.count } }

    let app = try AppModel(runner: harness.runner, preferences: preferences, telemetry: recorder)
    app.openJournal()
    app.journal.editing = true
    app.journal.type("The first page")
    let whileWriting = offers()
    app.journal.done()
    let onDone = offers()
    app.switchRoom(.gym)
    let inTheGym = offers()

    let relaunched = try AppModel(runner: harness.runner, preferences: preferences, telemetry: recorder)
    let atLaunch = offers()
    relaunched.switchRoom(.journal)
    let onEntry = offers()
    relaunched.switchRoom(.gym); relaunched.switchRoom(.journal)

    let said: [Int] = [whileWriting, onDone, inTheGym, atLaunch, onEntry, offers()]
    #expect(said == [0, 1, 1, 1, 2, 2], "while writing, on Done, in the gym, at launch, on entry, on a second entry: \(said)")
  }

  // A claim the account took leaves once the account's journal has been read past it, though that touches no record: the
  // news is only that an entry of the phone's ended. Once a read has let a claim go, an entry that ends is no news here.
  @Test(.timeLimit(.minutes(2))) func aClaimLeavesWhenOnlyTheCursorMoves() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    try await phone.start(as: "claims@example.com")
    phone.app.journal.type("The account's page"); phone.app.journal.done()
    try await phone.quiet()

    let day = phone.app.journal.editorDay
    let checkpoint = try phone.runtime.runner.read(Journal.scope) { try $0.checkpoint() }
    let epoch = try #require(checkpoint.epoch), read = try #require(checkpoint.cleanSeq)
    func hold(_ claim: PendingClaim, answeredAt seq: Int64) throws {
      var answered = claim
      answered.result = ["seq": JSON(seq), "epoch": .string(epoch)]
      _ = try phone.runtime.journalEngine.commit(Journal.scope, Gesture(changes: [], local: [DeviceWrite(key: claim.key, value: answered.json)]))
    }
    func claims() throws -> Int {
      try phone.runtime.runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").members.count }
    }
    let claim = PendingClaim(day: day, claimId: "early-words", document: PageDocument(body: "The account's page"), retirements: [:])
    try hold(claim, answeredAt: read + 1)
    phone.app.journal.refresh()
    let standing = try claims()

    try hold(claim, answeredAt: read)
    var routine = Draft(new: Routine(id: phone.app.runner.mint(Routine.self), name: "Evening", entries: [RoutineEntry(exerciseId: ID("back-squat"))]))
    _ = phone.app.runner.save(&routine, SaveRoutine.self)
    try await phone.wait("the claim left") { try claims() == 0 }

    phone.app.gym.stop()
    try hold(claim, answeredAt: read)
    phone.app.journal.refresh()
    let left = try claims()
    phone.forget()
    let events = phone.runtime.journalEngine.events()
    guard case .committed = try phone.runtime.roadmapRunner.runAct(CreateRoadmap(title: "Night sailing")) else { throw AppFailure(message: "no roadmap") }
    try await phone.quiet()
    for await event in events { if case .ended = event { break } }
    try await phone.quiet()

    #expect(standing == 1 && left == 0)
    #expect(phone.app.journal.document.body == "The account's page")
    #expect(phone.rooms.asked.reads == 0, "\(phone.rooms.asked)")
  }

  // The Windmill One sheet stands for an account whose session the server takes: a pause and a sign-out each close it.
  @Test func aSignOutClosesWindmillOne() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    let identity = phone.server.identity(email: "one@example.com")
    try await phone.app.signIn(identity)
    await phone.app.start()
    phone.app.windmillOneOpen = true
    phone.server.state.withLock { $0.sessions[identity.token.value] = nil }
    phone.app.journal.type("Waiting on the sign-in"); phone.app.journal.done()
    try await phone.wait("the account paused") { phone.app.authPaused }
    try await phone.wait("a pause closed the sheet") { !phone.app.windmillOneOpen }

    try await phone.app.signIn(phone.server.identity(email: "one@example.com"))
    try await phone.wait("the pause cleared") { !phone.app.authPaused }
    phone.app.windmillOneOpen = true
    await phone.app.beginSignOut()
    await phone.app.finishSignOut(.keep)
    #expect(phone.app.account == nil && !phone.app.windmillOneOpen)
  }
}
