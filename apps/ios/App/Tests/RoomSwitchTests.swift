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
  // The app running over its own stores and a server inside it, each store's reads counted.
  @MainActor final class Phone {
    let app: AppModel
    let runtime: AppRuntime
    let server: ModelBackend
    let journal: ReadCountingReplica
    let gym: ReadCountingReplica
    let roadmap: ReadCountingReplica
    private let service = "works.windmill.room-switch-tests.\(UUID())"

    init() throws {
      runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests),
                               directory: URL.temporaryDirectory.appending(path: UUID().uuidString), service: service)
      server = try #require(runtime.auth.fake)
      journal = ReadCountingReplica(runtime.journalEngine)
      gym = ReadCountingReplica(runtime.gymEngine)
      roadmap = ReadCountingReplica(runtime.roadmapEngine)
      runtime.journalRunner = ActionRunner(replica: journal, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
      runtime.gymRunner = ActionRunner(replica: gym, registry: Gym.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
      runtime.roadmapRunner = ActionRunner(replica: roadmap, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
      let preferences = try #require(UserDefaults(suiteName: service))
      AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
      app = try AppModel(runtime: runtime, preferences: preferences)
      app.openJournal()
    }

    // Signed in where named, and running as the app runs in front, its first reads and pulls behind it.
    func start(as email: String? = nil) async throws {
      if let email { try await app.signIn(server.identity(email: email)) }
      await app.start()
      try await quiet()
    }

    // Every entry sent, answered and read back, and the rooms drawn over what came. An answered entry stays in its store until
    // a pull brings its record back, which is news to its room. The server here opens no live channel to bring it, so the pull
    // is asked for as a return to the front asks, not left to the channel's next try, seconds later. Roadmap's store is not
    // waited for: it follows a roadmap's scope only while its page is open.
    func quiet() async throws {
      try await wait("every entry was answered") { runtime.unsentChanges == 0 }
      runtime.replicas.foreground()
      try await wait("the journal and the gym were read back") {
        guard app.account != nil else { return true }
        let engines = [runtime.journalEngine, runtime.gymEngine]
        return try app.journal.room?.firstRunKnown == true && engines.allSatisfy { try $0.store.read { try $0.device().activeReplica.outbox.isEmpty } }
      }
      try await Task.sleep(for: .milliseconds(1_000))
    }

    func wait(_ comment: Comment? = nil, for condition: () throws -> Bool) async throws {
      for _ in 0..<1_500 {
        if try condition() { return }
        try await Task.sleep(for: .milliseconds(20))
      }
      Issue.record(comment ?? "The wait ran out")
    }

    func forget() { journal.forget(); gym.forget(); roadmap.forget() }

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
        reads.append(phone.journal.asked.reads + phone.gym.asked.reads + phone.roadmap.asked.reads)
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

    let asked = [phone.journal, phone.gym].map(\.asked)
    #expect(asked.map(\.reads) == [0, 0] && asked.map(\.commits) == [0, 0], "\(asked)")
  }

  // A message of Coach's in the Roadmap room, opened, streamed into, ended, sent and settled: the journal and the gym read
  // nothing.
  @Test func aStreamedAnswerReadsNoOtherRoom() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    phone.app.journal.type("A page on this phone."); phone.app.journal.done()
    try await phone.start(as: "answer@example.com")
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

    #expect([phone.journal, phone.gym].map(\.asked.reads) == [0, 0], "\(phone.journal.asked), \(phone.gym.asked)")
  }

  // A page another device wrote reaches the journal while the gym stands, so it is there as the journal opens.
  @Test func aPageWrittenElsewhereStandsWhenTheJournalOpens() async throws {
    let phone = try Phone()
    defer { phone.leave() }
    try await phone.start(as: "two-phones@example.com")
    phone.app.switchRoom(.gym)

    let elsewhere = try LineageFlowTests().fixture(phone.server)
    try await elsewhere.signIn(phone.server.identity(email: "two-phones@example.com"))
    try elsewhere.journal.runner.write(body: "Written elsewhere", on: elsewhere.journal.today)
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
    let (harness, _) = GymModelTests().fixture(), app = try AppModel.overRooms(gym: harness.runner)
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
    let (harness, _) = GymModelTests().fixture(), app = try AppModel.overRooms(gym: harness.runner)
    app.openJournal()
    app.switchRoom(.gym)
    let evening = try app.gym.runner.moment()
    let saidThatEvening = app.gym.dates.day(evening.now)

    app.scenePhaseChanged(.background)
    harness.advance(ms: 86_400_000)
    app.scenePhaseChanged(.active)

    #expect([saidThatEvening, app.gym.dates.day(evening.now)] == ["Today", "Yesterday"])
    #expect(app.gym.bodyweight?.today == evening.today.adding(days: 1))
  }

  @Test func aSwitchToTheGymTurnsItsDay() throws {
    let (harness, _) = GymModelTests().fixture(), app = try AppModel.overRooms(gym: harness.runner)
    app.openJournal()
    let evening = try app.gym.runner.moment()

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

    let app = try AppModel.overRooms(journal: harness.runner, preferences: preferences, telemetry: recorder)
    app.openJournal()
    app.journal.editing = true
    app.journal.type("The first page")
    let whileWriting = offers()
    app.journal.done()
    let onDone = offers()
    app.switchRoom(.gym)
    let inTheGym = offers()

    let relaunched = try AppModel.overRooms(journal: harness.runner, preferences: preferences, telemetry: recorder)
    let atLaunch = offers()
    relaunched.switchRoom(.journal)
    let onEntry = offers()
    relaunched.switchRoom(.gym); relaunched.switchRoom(.journal)

    let said: [Int] = [whileWriting, onDone, inTheGym, atLaunch, onEntry, offers()]
    #expect(said == [0, 1, 1, 1, 2, 2], "while writing, on Done, in the gym, at launch, on entry, on a second entry: \(said)")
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
