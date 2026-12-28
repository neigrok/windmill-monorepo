import Foundation
import Observation
import Synchronization
import Testing
import DomainKit
import GymDomain
import JournalDomain
import RoadmapDomain
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import SyncIOS
import SyncSchema
import SyncStore
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct AppRuntimeTests {
  // engine.md §2.4 One registry a product: a store for each, named by its registry, and roadmap's the seat.
  @Test func aLaunchKeepsAStoreForEachProductAndTheSeatIsRoadmaps() throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory,
                                 service: "works.windmill.store-tests.\(UUID())", transports: ModelBackend())

    #expect(runtime.replicas.engines.map(\.registry.name) == ["roadmap", "gym", "journal"])
    #expect(runtime.replicas.primary === runtime.roadmapEngine)
    #expect(try FileManager.default.contentsOfDirectory(atPath: directory.path).sorted() == ["gym", "journal", "roadmap"])
  }

  // The store every build before this one kept for all three goes unread, and one that will not go says so.
  @Test func theStoreOfAllProductsIsDeletedUnreadAndAFailureIsReported() throws {
    let phone = URL.temporaryDirectory.appending(path: UUID().uuidString), old = phone.appending(path: "WindmillSync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: old, withIntermediateDirectories: true)
    try Data("not a database".utf8).write(to: old.appending(path: "sync.sqlite"))
    defer {
      try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: phone.path)
      try? FileManager.default.removeItem(at: phone)
    }
    let recorder = TelemetryRecorder()
    let failures = { recorder.failures.withLock { $0.map { [$0.name, $0.properties["failure_kind"]] } } }

    try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: phone.path)
    AppRuntime.deleteStoreOfAllProducts(at: old, telemetry: recorder)
    #expect(failures() == [["storage_delete", "storage"]])

    try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: phone.path)
    AppRuntime.deleteStoreOfAllProducts(at: old, telemetry: recorder)
    #expect(try FileManager.default.contentsOfDirectory(atPath: phone.path).isEmpty)

    AppRuntime.deleteStoreOfAllProducts(at: old, telemetry: recorder)
    #expect(failures().count == 1)
  }

  // A failure is told on the telemetry's own queue, so the report comes a moment after the launch that failed.
  @Test func aStoreThatDoesNotOpenIsReportedUnderItsProduct() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), journal = directory.appending(path: "journal")
    try FileManager.default.createDirectory(at: journal, withIntermediateDirectories: true)
    try Data(repeating: 0x41, count: 8_192).write(to: journal.appending(path: "sync.sqlite"))
    defer { try? FileManager.default.removeItem(at: directory) }
    let recorder = TelemetryRecorder()

    #expect(throws: (any Error).self) {
      try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), telemetry: recorder, directory: directory,
                     service: "works.windmill.store-tests.\(UUID())", transports: ModelBackend())
    }
    let products = { recorder.failures.withLock { $0.filter { $0.name == "storage_open" }.map { $0.properties["product"] } } }
    for _ in 0..<500 where products().isEmpty { try await Task.sleep(for: .milliseconds(10)) }
    #expect(products() == ["journal"])
  }

  // A store that never joined the account the seat holds (engine.md §7.10) joins it as the app starts, with the work it
  // took meanwhile, and syncs like the rest.
  @Test(.timeLimit(.minutes(1))) func aStoreThatNeverJoinedTheAccountJoinsItAsTheAppStarts() async throws {
    let server = ModelBackend(), identity = server.identity(email: "late-gym@example.com"), tokens = InMemoryTokenStore()
    let first = try AppRuntime.inMemory(server, tokens: tokens)
    #expect(try await first.replicas.signIn(account: identity.account, token: identity.token).isComplete)

    let stores = [first.roadmapEngine.store, try Store.inMemory(registry: Gym.registry, deviceHooks: AppRuntime.deviceHooks), first.journalEngine.store]
    let phone = try AppRuntime.inMemory(server, over: stores, tokens: tokens, seed: 41, drivesLoops: true)
    let movement = Exercise(id: phone.gymRunner.mint(Exercise.self), name: "Big squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)
    #expect(try phone.gymRunner.run(CreateExercise(movement)).refusal == nil)
    #expect(try phone.gymEngine.signedInAccount() == nil)

    let model = try AppModel(runtime: phone, preferences: UserDefaults(suiteName: UUID().uuidString)!)
    await model.start()
    defer { model.timerTask?.cancel(); phone.replicas.leave() }
    #expect(try phone.replicas.engines.map { try $0.signedInAccount() } == [identity.account, identity.account, identity.account])
    #expect(model.account == identity.account && model.sheet == nil)
    for _ in 0..<500 where phone.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
    #expect(phone.unsentChanges == 0)
  }

  // Every product's store speaks to its own service, under the number its own registry carries: one that moves on alone takes
  // no other with it.
  @Test func eachProductSpeaksToItsOwnServiceUnderItsOwnSchemaNumber() async throws {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [ServiceDoors.self]
    ServiceDoors.asked.withLock { $0 = [] }
    let services = HTTPServiceTransports(server: URL(string: "http://services.example.invalid")!, configuration: configuration)
    let early = try Registry(json: ["registry": "early", "version": 3, "minVersion": 3, "products": [:], "types": [], "commands": []])

    for registry in [Roadmap.registry, Gym.registry, Journal.registry, early] {
      _ = try await services.transport(for: registry, telemetry: NoopTelemetry()).hello(token: nil)
    }

    #expect(ServiceDoors.asked.withLock { $0 } == [
      "/roadmap/v1/sync/hello under \(Roadmap.registry.version)",
      "/gym/v1/sync/hello under \(Gym.registry.version)",
      "/journal/v1/sync/hello under \(Journal.registry.version)",
      "/early/v1/sync/hello under 3",
    ])
  }

  // One service that refuses the session, or needs a newer app, is heard by the shell whichever product's it is, and stops
  // its own store alone: the other two go on.
  @Test(.timeLimit(.minutes(1))) func aServiceThatStopsIsHeardByTheShellWhileTheOthersGoOn() async throws {
    for (stopped, status, code) in [(Gym.registry.name, 401, "unauthenticated"), (Journal.registry.name, 426, "upgrade-required")] {
      let services = StoppedService(product: stopped, failure: HTTPFailure(status: status, error: code))
      let model = try LineageFlowTests().fixture(services.base, syncTransport: services)
      let phone = try #require(model.runtime)
      defer { model.gym.stop(); phone.replicas.leave() }
      try await model.signIn(services.base.identity(email: "one-stops@example.com"))
      await phone.replicas.start()
      #expect(!model.authPaused && !model.updateRequired)

      services.stops.withLock { $0 = true }
      let movement = Exercise(id: phone.gymRunner.mint(Exercise.self), name: "Big squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)
      #expect(try phone.gymRunner.run(CreateExercise(movement)).refusal == nil)
      let page = SavePage(day: model.journal.today, document: PageDocument(body: "Big day"), typedOver: PageDocument())
      #expect(try model.journal.runner.run(page).refusal == nil)
      _ = try RoadmapFixture.plantLearnToSail(phone.roadmapRunner)
      let engines = phone.replicas.engines
      for _ in 0..<500 where !(model.authPaused || model.updateRequired) || engines.filter({ $0.status.ready + $0.status.sent > 0 }).count > 1 {
        try await Task.sleep(for: .milliseconds(10))
      }

      #expect(model.authPaused == (status == 401) && model.updateRequired == (status == 426))
      let stoppedStores = engines.filter { $0.status.authPaused || $0.status.upgradeRequired }
      #expect(stoppedStores.map(\.registry.name) == [stopped])
      let waiting = engines.filter { $0.status.ready + $0.status.sent > 0 }
      #expect(waiting.map(\.registry.name) == [stopped], "the others' work is confirmed")
    }
  }

  // Roadmap Coach is every build's: a launch with no argument, as a Release build's, makes the room's Coach, and the engine
  // awaits roadmap's binding as the seat changes, so a sign-in takes what is typed into the account (Coach D-10).
  @Test(.timeLimit(.minutes(1))) func aLaunchWithNoArgumentMakesTheRoomsCoachAndTheEngineAwaitsItAtASignIn() async throws {
    let server = ModelBackend(), identity = server.identity(email: "roadmap-coach@example.com")
    let suite = "roadmap-coach-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: server)
    defer { try? runtime.replicas.tokens.delete(for: identity.account) }
    let model = try AppModel(runtime: runtime, preferences: preferences)
    let room = try #require(model.roadmap)
    let coach = try #require(room.coach)
    #expect(coach.room === room && runtime.roadmapBinding.coach === coach)
    coach.chat(about: .init(treeId: nil)).field = "What’s next?"
    try await model.signIn(identity)
    #expect(coach.chat(about: .init(treeId: nil)).field == "What’s next?")
    coach.chats = [:]
    #expect(coach.chat(about: .init(treeId: nil)).field == "What’s next?", "the account's copy keeps it")
  }

  // You counts a roadmap made while it is open, signed out, as soon as the person's list on this phone holds it.
  @Test(.timeLimit(.minutes(1))) func youCountsARoadmapMadeWhileItIsOpen() async throws {
    let suite = "roadmap-count-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: ModelBackend())
    let model = try AppModel(runtime: runtime, preferences: preferences)
    model.roadmap?.start()
    #expect(model.phoneHoldings == nil && model.identityTitle == "Not signed in")

    let isTold = Mutex(false)
    withObservationTracking { _ = model.phoneHoldings } onChange: { isTold.withLock { $0 = true } }
    _ = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner)
    for _ in 0..<500 where !isTold.withLock({ $0 }) { try await Task.sleep(for: .milliseconds(10)) }
    #expect(isTold.withLock { $0 } && model.phoneHoldings == "1 roadmap" && model.identityTitle == "Only on this phone")
  }

  // An account's sign-out over the app's own engine. Called off, it loses neither what is typed to Coach nor the words an Apply
  // replaced. Finished with Keep, what is typed waits for the account's next sign-in, as the person asked, and the words an
  // Apply replaced are gone; finished with Discard, what is typed goes too.
  @Test(.timeLimit(.minutes(1))) func aSignOutTakesTheAccountsWordsOnlyOnceItFinishes() async throws {
    let server = ModelBackend(), identity = server.identity(email: "roadmap-words@example.com")
    let suite = "roadmap-words-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: server)
    defer { try? runtime.replicas.tokens.delete(for: identity.account) }
    let model = try AppModel(runtime: runtime, preferences: preferences)
    let coach = try #require(model.roadmap?.coach), runner = runtime.roadmapRunner
    try await model.signIn(identity)

    guard case .committed(let created, _) = try runner.runAct(CreateRoadmap(title: "Learn to sail", steps: RoadmapFixture.learnToSail())),
          case .committed(let turn, _) = try runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: created.tree.description), question: "Tidy this")) else {
      Issue.record("no roadmap or no turn")
      return
    }
    let rig = try #require(created.steps.first { $0.key == "rig" }?.id)
    let apply = { () throws in
      let proposal = try RoadmapFixture.mint([["op": "rename", "nodeId": .string(rig.description), "label": .string("Rig \(UUID().uuidString.prefix(8))")]], about: created.tree, in: turn, by: runner)
      _ = try runner.runAct(ApplyKeepingWords(proposal))
    }
    let kept = { () throws -> [Int] in
      try runner.read(RoadmapEntry.scope) { try [$0.devices(prefix: "replaced:").members.count, $0.devices(prefix: "chatDrafts:").members.count] }
    }
    let about = RoadmapCoach.About(treeId: created.tree.description)
    try apply()
    coach.chat(about: about).field = "Half a question"

    await model.beginSignOut()
    #expect(try kept() == [1, 1] && (model.signOutSession?.pending ?? 0) == 1)
    await model.cancelSignOut()
    #expect(try kept() == [1, 1] && coach.chat(about: about).field == "Half a question")

    await model.beginSignOut()
    await model.finishSignOut(.keep)
    #expect(try kept() == [0, 0] && coach.chat(about: about).isBlank)
    try await model.signIn(identity)
    #expect(try kept() == [0, 1] && coach.chat(about: about).field == "Half a question")

    for _ in 0..<500 where try runner.read(RoadmapEntry.scope, { try $0.repository(RoadmapEntry.self).find(created.tree, in: .drawn) }) == nil {
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(coach.chat(about: about).field == "Half a question", "nor is it let go of as the roadmap comes back")
    await model.beginSignOut()
    await model.finishSignOut(.discard)
    try await model.signIn(identity)
    #expect(try kept() == [0, 0] && coach.chat(about: about).isBlank)
  }

  // An earlier version of the app held a step's delete for its Undo. This one, opened on the store it left, lets the delete
  // go as its engines start, and its own runner holds none.
  @Test(.timeLimit(.minutes(1))) func aDeleteAnEarlierVersionHeldIsReleasedAsTheAppOpens() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.roadmap-tests.\(UUID())"
    let settings = AppSettings(arguments: ["app", "-model-server"], bundle: .tests)
    let planted = ImportedSteps(steps: ["Basics", "Ownership", "Traits"].map { ImportedStep(key: $0, RoadmapStep.Changes(label: $0)) })
    let stores = OpenStores()
    let created: CreateRoadmap.Result
    do {
      let earlier = try AppRuntime(settings: settings, directory: directory, service: service)
      stores.keep(earlier)
      let holding = ActionRunner(replica: earlier.roadmapEngine, registry: earlier.roadmapEngine.registry, zone: DeviceZone())
      guard case .committed(let result, _) = try holding.runAct(CreateRoadmap(title: "Learn Rust", steps: planted)),
            case .committed(_, let held) = try holding.runAct(DeleteStep(tree: result.tree, step: result.steps[1].id)) else {
        Issue.record("the roadmap was not created or Ownership not deleted")
        return
      }
      #expect(held.releaseAt != nil)
      created = result
    }
    try await stores.closed()

    let opened = try AppRuntime(settings: settings, directory: directory, service: service)
    await opened.replicas.start()
    #expect(opened.roadmapEngine.undoOffers.offers.isEmpty)
    guard case .committed(_, let gone) = try opened.roadmapRunner.runAct(DeleteStep(tree: created.tree, step: created.steps[2].id)) else {
      Issue.record("Traits was not deleted")
      return
    }
    #expect(gone.releaseAt == nil)
    let labels = try opened.roadmapRunner.read(created.tree.tree) { try $0.repository(RoadmapStep.self).all(in: .drawn).map(\.label) }
    #expect(labels == ["Basics"])
  }

  // The room follows the engine's seat with no read asked for, the engine here the app's own, which the room observes: an
  // account that holds no roadmap reads the same empty list under every seat, so nothing its views hold moves. After a
  // sign-out with Keep, and after a sign-in back, New Roadmap plants a roadmap.
  @Test(.timeLimit(.minutes(1))) func anEmptyAccountsRoomPlantsAfterASignOutAndASignInBack() async throws {
    let server = ModelBackend(), identity = server.identity(email: "roadmap-empty@example.com")
    let suite = "roadmap-empty-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: server)
    defer { try? runtime.replicas.tokens.delete(for: identity.account) }
    let model = try AppModel(runtime: runtime, preferences: preferences)
    let room = try #require(model.roadmap)
    try await model.signIn(identity)
    await runtime.replicas.start()
    room.roomOpened()
    let planted = { try runtime.roadmapRunner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn) }.count }
    let follows = { () async throws in
      for _ in 0..<500 where room.seat != runtime.replicas.primary.activeBinding() { try await Task.sleep(for: .milliseconds(10)) }
      #expect(room.seat == runtime.replicas.primary.activeBinding())
    }
    let plant = { (title: String) throws in
      let before = try planted()
      room.nameRoadmap(from: .menu)
      let draft = try #require(room.newRoadmap)
      draft.name = title
      draft.create()
      #expect(room.newRoadmap == nil)
      #expect(try planted() == before + 1)
    }
    try await follows()

    await model.beginSignOut()
    await model.finishSignOut(.keep)
    try await follows()
    try plant("Learn to cook")

    try await model.signIn(identity)
    try await follows()
    try plant("Learn to sail")
  }
}

// The stores a test's runtime opens, held weakly: once the test lets the runtime go, `closed()` waits until each store is
// released and its database closed, so no directory is opened again or deleted with a database open in it.
@MainActor final class OpenStores {
  struct Held {
    weak var store: SyncStore.Store?
  }
  var held: [Held] = []

  func keep(_ runtime: AppRuntime) {
    held += runtime.replicas.engines.map { Held(store: $0.store) }
  }

  func closed() async throws {
    for _ in 0..<500 where held.contains(where: { $0.store != nil }) { try await Task.sleep(for: .milliseconds(10)) }
    #expect(held.allSatisfy { $0.store == nil })
  }
}

// The services' doors, each request told by its path and the schema number it came under, and none answered.
nonisolated final class ServiceDoors: URLProtocol, @unchecked Sendable {
  static let asked = Mutex<[String]>([])

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    let schema = request.value(forHTTPHeaderField: "Sync-Schema") ?? "none"
    Self.asked.withLock { $0.append("\(request.url!.path()) under \(schema)") }
    client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
  }

  override func stopLoading() {}
}

// One product's service, answering every push and pull with one status once it stops.
nonisolated final class StoppedService: StagedServices {
  let base = ModelBackend()
  let product: String
  let failure: HTTPFailure
  let stops = Mutex(false)

  init(product: String, failure: HTTPFailure) {
    self.product = product
    self.failure = failure
  }

  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    guard product == self.product, stops.withLock({ $0 }) else { return await base.service(product).push(request, token: token) }
    return .answered(.failed(failure))
  }

  func pull(_ product: String, _ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    guard product == self.product, stops.withLock({ $0 }) else { return await base.service(product).pull(request, token: token) }
    return .answered(.failed(failure))
  }
}
