import Foundation
import Observation
import Synchronization
import Testing
import DomainKit
import JournalDomain
import RoadmapDomain
import RoadmapSchema
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct AppRuntimeTests {
  // The composition is windmill's three registries at 16 / minimum 16, all three carried on one replica at `shared`.
  @Test func theEngineCarriesEveryProductOfTheComposition() throws {
    #expect(SyncSchema.registry.products.map(\.name) == ["gym", "journal", "roadmap"])
    #expect(SyncSchema.version == 16 && SyncSchema.registry.minVersion == 16)
    let recipes = try RoadmapRails.shared.replicas(shared: SyncSchema.registry, rails: { RoadmapSchema.registry },
                                                   platform: URL(string: "https://windmill.works")!, roadmapService: nil)
    #expect(recipes.map { $0.config(appVersion: AppSettings.appVersion).products(of: $0.registry) } == [["gym", "journal", "roadmap"]])
  }

  // Roadmap Coach is every build's: a launch with no argument, as a Release build's, makes the room's Coach, and the engine
  // awaits roadmap's binding as the seat changes, so a sign-in takes what is typed into the account (Coach D-10).
  @Test(.timeLimit(.minutes(1))) func aLaunchWithNoArgumentMakesTheRoomsCoachAndTheEngineAwaitsItAtASignIn() async throws {
    let server = JournalModelTransport(), identity = server.identity(email: "roadmap-coach@example.com")
    let suite = "roadmap-coach-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: GivenTransports(shared: server))
    defer { try? runtime.replicas.primary.tokens.delete(for: identity.account) }
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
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
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: GivenTransports(shared: JournalModelTransport()))
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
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
    let server = JournalModelTransport(), identity = server.identity(email: "roadmap-words@example.com")
    let suite = "roadmap-words-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: GivenTransports(shared: server))
    defer { try? runtime.replicas.primary.tokens.delete(for: identity.account) }
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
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

  // No migration: the store holds the registry's every type, and the products a build carries only choose the scopes it
  // pulls. A store an earlier build filled, whose engine carried gym and journal alone, opens under this one, which pulls
  // the account's roadmap.
  @Test(.timeLimit(.minutes(1))) func aStoreABuildWithoutRoadmapFilledOpensUnderThisOneAndPullsTheAccountsRoadmap() async throws {
    let server = JournalModelTransport(), identity = server.identity(email: "roadmap-upgrade@example.com")
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.roadmap-tests.\(UUID())"
    let suite = "roadmap-upgrade-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    defer { try? KeychainTokenStore(service: service).delete(for: identity.account) }

    let other = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                               service: "works.windmill.roadmap-tests.\(UUID())", transports: GivenTransports(shared: server))
    defer { try? other.replicas.primary.tokens.delete(for: identity.account) }
    _ = try await other.replicas.primary.signIn(account: identity.account, token: identity.token)
    let tree = try RoadmapFixture.plantLearnToSail(other.roadmapRunner).tree
    try other.replicas.primary.leave()
    for _ in 0..<40 where try other.replicas.primary.store.read({ try $0.device().activeReplica.outbox.contains { $0.state != .acked } }) {
      await other.replicas.primary.flushOnLeave()
    }

    do {
      let storage = try ProtectedStorage(directory: directory)
      let earlier = try SyncEngine(config: EngineConfig(appVersion: "0.2.0", surface: .ios, carried: ["gym", "journal"]),
                                   store: Store(path: storage.databasePath, registry: SyncSchema.registry, deviceHooks: AppRuntime.deviceHooks),
                                   transport: server, tokens: KeychainTokenStore(service: service), forkGuard: storage.forkGuard,
                                   clock: .system, random: SystemRandom(), connectivity: SwitchedConnectivity())
      let runner = ActionRunner(replica: earlier, registry: SyncSchema.registry, zone: DeviceZone(), holdRemovals: false)
      _ = try await earlier.signIn(account: identity.account, token: identity.token)
      await earlier.start()
      for _ in 0..<400 where try !runner.read(Journal.scope, { try $0.firstPullComplete() }) {
        try await Task.sleep(for: .milliseconds(10))
      }
      #expect(try runner.read(Journal.scope) { try $0.firstPullComplete() })
      #expect(try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn) }.isEmpty)
    }

    let upgraded = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: service, transports: GivenTransports(shared: server))
    let model = try AppModel(runner: upgraded.runner, preferences: preferences, runtime: upgraded)
    let roadmap = try #require(model.roadmap)
    await upgraded.replicas.primary.start()
    roadmap.roomOpened()
    var opened: RoadmapModel.OpenRoadmap?
    for _ in 0..<800 where opened == nil {
      if case .open(let open) = roadmap.phase { opened = open }
      try await Task.sleep(for: .milliseconds(10))
    }
    let open = try #require(opened)
    #expect(open.listed.id == tree.description && open.listed.title == "Learn to sail")
    #expect(open.board.overall.done == 3 && open.board.overall.total == 8)
  }

  // The room follows the engine's seat with no read asked for, the engine here the app's own, which the room observes: an
  // account that holds no roadmap reads the same empty list under every seat, so nothing its views hold moves. After a
  // sign-out with Keep, and after a sign-in back, New Roadmap plants a roadmap.
  @Test(.timeLimit(.minutes(1))) func anEmptyAccountsRoomPlantsAfterASignOutAndASignInBack() async throws {
    let server = JournalModelTransport(), identity = server.identity(email: "roadmap-empty@example.com")
    let suite = "roadmap-empty-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                                 service: "works.windmill.roadmap-tests.\(UUID())", transports: GivenTransports(shared: server))
    defer { try? runtime.replicas.primary.tokens.delete(for: identity.account) }
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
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
