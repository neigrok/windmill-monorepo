import Foundation
import SwiftUI
import Testing
import UIKit
import Synchronization
import DomainKit
import RoadmapDomain
import RoadmapSchema
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import enum SyncEngine.Reply
import struct SyncModelServer.ComposedServerRules
import enum SyncModelServer.Credential
import struct SyncModelServer.ModelServer
import struct SyncModelServer.ServerState
@testable import Windmill

// engine.md §2.4 Product rails on the iPhone: the build's switch names where roadmap syncs, each position keeps the
// replicas the registries say, each product served by one, each replica through the transport made for its recipe, and
// the shell reads the account's state across every replica.
@Suite(.serialized) @MainActor struct RoadmapRailsTests {
  // The switch reads `shared` or `own`; a bundle the build did not prepare reads `shared`, and any other value refuses the
  // launch before a store opens, with the value it was given. The in-app model server plays the shared composition alone,
  // so a model-server launch at `own` is refused too, a board's among them, saying which asked. A runtime made with no
  // position is at `shared`, whatever the app hosting it was built at.
  @Test func theBuildsSettingNamesWhereRoadmapSyncs() async throws {
    #expect(try RoadmapRails(setting: nil) == .shared)
    #expect(try RoadmapRails(setting: "shared") == .shared)
    #expect(try RoadmapRails(setting: "own") == .own)
    #expect(throws: RoadmapRailsError.unknown(setting: "bogus")) { try RoadmapRails(setting: "bogus") }
    #expect(throws: RoadmapRailsError.unknown(setting: "")) { try RoadmapRails(setting: "") }
    #expect(throws: RoadmapRailsError.unknown(setting: "Own")) {
      try AppRuntime.launch(settings: AppSettings(arguments: ["app", "-roadmap-rails", "Own"], bundle: .tests), telemetry: NoopTelemetry())
    }
    #expect(RoadmapRailsError.unknown(setting: "bogus").localizedDescription
      == #"WMRoadmapRails is "bogus", where roadmap syncs on the "shared" composition or on its "own" rails"#)

    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let refused = #expect(throws: RoadmapRailsError.self) {
      try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests), rails: .own, directory: directory,
                     service: "works.windmill.rails-tests.\(UUID())")
    }
    let board = #expect(throws: RoadmapRailsError.self) {
      try AppRuntime(settings: AppSettings(arguments: ["app", "-board", "Big board"], bundle: .tests), rails: .own, directory: directory,
                     service: "works.windmill.rails-tests.\(UUID())")
    }
    #expect(!FileManager.default.fileExists(atPath: directory.path))
    #expect([refused, board] == [.modelServer, .board("Big board")])
    #expect(refused?.localizedDescription
      == #"-model-server plays the model server, which serves the "shared" composition alone, so it does not launch with roadmap on its "own" rails; launch it with -roadmap-rails shared"#)
    #expect(board?.localizedDescription
      == #"The board "Big board" plays the model server, which serves the "shared" composition alone, so it does not launch with roadmap on its "own" rails; launch it with -roadmap-rails shared"#)

    let stores = OpenStores()
    do {
      let unsaid = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: "works.windmill.rails-tests.\(UUID())")
      stores.keep(unsaid)
      #expect(unsaid.rails == .shared)
    }
    try await stores.closed()
  }

  // What each replica serves follows from the registries: at `shared` the shared one serves every product it composes; at
  // `own` it serves those the rails registry does not, which roadmap's replica serves, at the roadmap service's `/roadmap`,
  // the platform's base when no service base is set. A product the rails took from the shared composition (gym here, as a
  // stand-in) leaves the shared replica with no edit. Each replica takes the bindings of what it serves. The rails
  // registry is read at `own` alone.
  @Test func eachPositionServesWhatTheRegistriesSay() throws {
    let platform = URL(string: "https://api.example.com")!
    let service = URL(string: "http://127.0.0.1:18106")!
    let described = { (recipes: [ReplicaRecipe]) in
      recipes.map { "\($0.name) \($0.registry.name) \($0.registry.version) \($0.products.sorted()) \($0.server.absoluteString)" }
    }
    let replicas = { (rails: RoadmapRails, shared: Registry, moved: Registry, service: URL?) in
      try rails.replicas(shared: shared, rails: { moved }, platform: platform, roadmapService: service)
    }

    #expect(try described(replicas(.shared, SyncSchema.registry, RoadmapSchema.registry, service)) == [
      #"shared windmill 16 ["gym", "journal", "roadmap"] https://api.example.com"#,
    ])
    #expect(try described(replicas(.own, SyncSchema.registry, RoadmapSchema.registry, service)) == [
      #"shared windmill 16 ["gym", "journal"] https://api.example.com"#,
      #"roadmap roadmap 18 ["roadmap"] http://127.0.0.1:18106/roadmap"#,
    ])
    #expect(try described(replicas(.own, SyncSchema.registry, RoadmapSchema.registry, nil)).last
      == #"roadmap roadmap 18 ["roadmap"] https://api.example.com/roadmap"#)

    let gym = try Registry(json: ["registry": "gym", "version": 16, "minVersion": 16, "products": ["gym": [:]], "types": [], "commands": []])
    #expect(try replicas(.own, SyncSchema.registry, gym, nil).map { $0.products.sorted() } == [["journal", "roadmap"], ["gym"]])

    var railsReads = 0
    func readRails() -> Registry {
      railsReads += 1
      return gym
    }
    _ = try RoadmapRails.shared.replicas(shared: SyncSchema.registry, rails: readRails, platform: platform, roadmapService: nil)
    #expect(railsReads == 0)
    _ = try RoadmapRails.own.replicas(shared: SyncSchema.registry, rails: readRails, platform: platform, roadmapService: nil)
    #expect(railsReads == 1)

    let bindings: [any ProductBinding] = [GymBinding(), RoadmapBinding()]
    #expect(try replicas(.shared, SyncSchema.registry, RoadmapSchema.registry, nil).map { $0.bindings(bindings).map(\.product) }
      == [["gym", "roadmap"]])
    #expect(try replicas(.own, SyncSchema.registry, RoadmapSchema.registry, nil).map { $0.bindings(bindings).map(\.product) }
      == [["gym"], ["roadmap"]])

    #expect(RoadmapRails.shared.roadmapRequests(platform: platform, roadmapService: service) == platform)
    #expect(RoadmapRails.own.roadmapRequests(platform: platform, roadmapService: service) == service)
    #expect(RoadmapRails.own.roadmapRequests(platform: platform, roadmapService: nil) == platform)
  }

  // The app's transports speak §9 to each recipe's server under its registry's version: roadmap's at its rails' doors at
  // 18, the shared one's at the platform's at 16.
  @Test func eachReplicaSpeaksToItsOwnDoorsAtItsOwnVersion() async throws {
    SyncDoors.requests.withLock { $0 = [] }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncDoors.self]
    let recipes = try RoadmapRails.own.replicas(shared: SyncSchema.registry, rails: { RoadmapSchema.registry },
                                                platform: URL(string: "http://127.0.0.1:8091")!, roadmapService: URL(string: "http://127.0.0.1:18106"))

    for recipe in recipes {
      _ = await HTTPReplicaTransports(configuration: configuration).transport(for: recipe, telemetry: NoopTelemetry()).hello(token: nil)
    }

    #expect(SyncDoors.requests.withLock { $0 } == [
      "http://127.0.0.1:8091/v1/sync/hello 16", "http://127.0.0.1:18106/roadmap/v1/sync/hello 18",
    ])
  }

  // The runtime at each position: at `shared` one store under today's names serves every room, and roadmap's requests go
  // to the platform; at `own` roadmap's room runs on its own store, beside the shared one's directory and Keychain
  // service, made through the transport for its recipe, whose every report names its rails; a roadmap made there is not in
  // the shared store, and roadmap's requests go to the roadmap service while the share link stays on the platform's site.
  @Test func theRuntimeAtEachPositionGivesRoadmapItsReplica() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let service = "works.windmill.rails-tests.\(UUID())"
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1", "-roadmap-server", "http://127.0.0.1:2"], bundle: .tests)
    let stores = OpenStores()

    do {
      let shared = try AppRuntime(settings: settings, directory: directory.appending(path: "shared"), service: service + ".s")
      stores.keep(shared)
      #expect(shared.replicas.engines.map(\.servedProducts) == [["gym", "journal", "roadmap"]])
      #expect(shared.roadmapEngine === shared.gymEngine)
      #expect((shared.gymEngine.tokens as? KeychainTokenStore)?.service == service + ".s")
      #expect(FileManager.default.fileExists(atPath: directory.appending(path: "shared/sync.sqlite").path))
      #expect(!FileManager.default.fileExists(atPath: directory.appending(path: "shared.rails.roadmap").path))
      #expect((RoadmapFixture.sources(shared, telemetry: NoopTelemetry()).requests as? SharingRequests)?.baseURL == URL(string: "http://127.0.0.1:1"))

      let transports = RecordingTransports()
      let own = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: "own"), service: service,
                               transports: transports)
      stores.keep(own)
      #expect(transports.made.withLock { $0.map { "\($0.recipe) \($0.rails ?? "unlabelled")" } } == [
        "shared http://127.0.0.1:1 unlabelled", "roadmap http://127.0.0.1:2/roadmap roadmap",
      ])
      #expect(own.replicas.engines.map(\.registry.name) == ["windmill", "roadmap"])
      #expect(own.replicas.engines.map(\.servedProducts) == [["gym", "journal"], ["roadmap"]])
      #expect(own.replicas.primary === own.gymEngine && own.journalEngine === own.gymEngine)
      #expect(own.roadmapEngine === own.replicas.engines[1])
      #expect((own.roadmapEngine.tokens as? KeychainTokenStore)?.service == "\(service).rails.roadmap")
      #expect((own.gymEngine.tokens as? KeychainTokenStore)?.service == service)
      #expect(FileManager.default.fileExists(atPath: directory.appending(path: "own.rails.roadmap/sync.sqlite").path))
      let sources = RoadmapFixture.sources(own, telemetry: NoopTelemetry())
      #expect((sources.requests as? SharingRequests)?.baseURL == URL(string: "http://127.0.0.1:2"))
      #expect(sources.site == URL(string: "http://127.0.0.1:1"))

      let made = try RoadmapFixture.plantLearnToSail(own.roadmapRunner).tree
      let roadmaps = { (runner: ActionRunner) in
        try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).map(\.id.description) }
      }
      #expect(try roadmaps(own.roadmapRunner) == [made.description])
      #expect(try roadmaps(own.runner) == [])
    }
    try await stores.closed()
  }

  // A scenario launched afresh at `own` finds neither store nor any session of an earlier launch: the rails store goes with
  // the shared one, and its Keychain service with the shared one's.
  @Test func aFreshScenarioClearsEveryReplica() async throws {
    let scenario = "rails-tests-\(UUID().uuidString)"
    let settings = AppSettings(arguments: ["app", "-scenario", scenario], bundle: .tests)
    let shared = URL.applicationSupportDirectory.appending(path: "JournalVerification/\(scenario)")
    let rails = URL.applicationSupportDirectory.appending(path: "JournalVerification/\(scenario).rails.roadmap")
    let railsTokens = KeychainTokenStore(service: "works.windmill.scenarios.\(scenario).rails.roadmap")
    defer {
      try? FileManager.default.removeItem(at: shared)
      try? FileManager.default.removeItem(at: rails)
      try? railsTokens.delete(for: "John Doe")
    }
    let stores = OpenStores()

    do {
      stores.keep(try AppRuntime(settings: settings, rails: .own))
    }
    try await stores.closed()
    try Data("Original entity".utf8).write(to: rails.appending(path: "left-behind"))
    try Data("Original entity".utf8).write(to: shared.appending(path: "left-behind"))
    try railsTokens.save(SessionToken("token-1"), for: "John Doe")

    do {
      stores.keep(try AppRuntime(settings: settings, rails: .own))
      #expect(!FileManager.default.fileExists(atPath: rails.appending(path: "left-behind").path))
      #expect(!FileManager.default.fileExists(atPath: shared.appending(path: "left-behind").path))
      #expect(railsTokens.token(for: "John Doe") == nil)
    }
    try await stores.closed()
  }

  // At `own` the shell reads the account across both replicas: the adoption question counts the roadmaps made signed out in
  // roadmap's store; Backed up waits for roadmap's unsent work, and a sign-out with Keep that leaves it says so.
  @Test(.timeLimit(.minutes(1))) func theShellCountsRoadmapsOwnStore() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let identity = server.identity(email: "john.doe@example.com")
    // The platform's REST doors on a port that refuses at once, so the model's own requests (AI services) reach no real
    // server; sync goes through the given transports.
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests)
    let transports = GivenTransports(shared: server, rails: ["roadmap": service])
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap", keychain + ".other", keychain + ".other.rails.roadmap"] {
        try? KeychainTokenStore(service: service).delete(for: identity.account)
      }
    }
    let suite = "rails-tests-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let stores = OpenStores()

    do {
      let other = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: "other"),
                                 service: keychain + ".other", transports: transports)
      stores.keep(other)
      _ = try await other.replicas.signIn(account: identity.account, token: identity.token)
      _ = try RoadmapFixture.plantLearnToSail(other.roadmapRunner)
      await other.replicas.start()
      for _ in 0..<300 where other.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
      #expect(other.unsentChanges == 0)
      other.replicas.leave()
    }
    try await stores.closed()
    try FileManager.default.removeItem(at: directory.appending(path: "other"))

    // A model keeps its runtime, and so its stores, open past the test (its AI services outlive it), so the phone's
    // directory stays in the app's tmp rather than be deleted under an open database.
    do {
      let runtime = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: "phone"),
                                   service: keychain, transports: transports)
      let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
      _ = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner)
      try await model.signIn(identity, presentResult: false)
      #expect(model.roadmapsMadeSignedOut == 1)
      let session = try #require(model.signInSession)
      for decision in session.decisions { model.adoptionAnswers[decision.product] = .add }
      try await model.completeAdoption(session)
      #expect(model.signInSession == nil)

      service.answersPushes.withLock { $0 = false }
      _ = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner)
      for _ in 0..<200 where runtime.unsentChanges == 0 { try await Task.sleep(for: .milliseconds(10)) }
      #expect(runtime.replicas.primary.status.ready + runtime.replicas.primary.status.sent == 0)
      #expect(runtime.unsentChanges > 0)
      #expect(model.identityStatus == "Not backed up yet")

      let signOut = try await runtime.replicas.signOut()
      try await signOut.finish(.keep)
      for _ in 0..<200 where !model.keptWork { try await Task.sleep(for: .milliseconds(10)) }
      #expect(runtime.replicas.primary.status.keptWork == false)
      #expect(model.keptWork)
      runtime.replicas.leave()
    }
  }

  // A paused account's sign-in again can end in the question: at `own`, opened after `shared` signed the phone in, roadmap's
  // store is signed out and holds a roadmap of its own. The step leaves once the seat's account is back, You stands under the
  // question, which rises over it, and the answer leaves You standing with nothing pending.
  @Test(.timeLimit(.minutes(1))) func aSignInAgainThatEndsInTheQuestionAsksItOverYou() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let identity = server.identity(email: "john.doe@example.com")
    // The platform's REST doors on a port that refuses at once, so the model's own requests (AI services) reach no real
    // server; sync goes through the given transports.
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests)
    let transports = GivenTransports(shared: server, rails: ["roadmap": service])
    // A model keeps its runtime, and so its stores, open past the test (its AI services outlive it), so the directory
    // stays in the app's tmp rather than be deleted under an open database.
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap", keychain + ".other", keychain + ".other.rails.roadmap"] {
        try? KeychainTokenStore(service: service).delete(for: identity.account)
      }
    }
    let suite = "rails-tests-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let stores = OpenStores()

    do {
      let other = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: "other"),
                                 service: keychain + ".other", transports: transports)
      stores.keep(other)
      _ = try await other.replicas.signIn(account: identity.account, token: identity.token)
      _ = try RoadmapFixture.plantLearnToSail(other.roadmapRunner)
      await other.replicas.start()
      for _ in 0..<300 where other.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
      #expect(other.unsentChanges == 0)
      other.replicas.leave()
    }
    try await stores.closed()

    do {
      let shared = try AppRuntime(settings: settings, directory: directory.appending(path: "phone"), service: keychain, transports: transports)
      stores.keep(shared)
      _ = try await shared.replicas.signIn(account: identity.account, token: identity.token)
    }
    try await stores.closed()

    let runtime = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: "phone"), service: keychain,
                                 transports: transports)
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
    _ = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner, titled: "Learn to cook")
    server.state.withLock { _ = $0.sessions.removeValue(forKey: identity.token.value) }
    await runtime.replicas.start()
    for _ in 0..<300 where !model.authPaused { try await Task.sleep(for: .milliseconds(10)) }
    #expect(model.account == identity.account && model.authPaused)

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    model.sheet = .you
    window.rootViewController = UIHostingController(rootView: AccountSheet(model: model))
    window.makeKeyAndVisible()
    defer { window.rootViewController?.dismiss(animated: false); window.isHidden = true; window.rootViewController = nil }
    let host = try #require(window.rootViewController)

    model.signInAgain(); model.sheet = .code
    for _ in 0..<500 where host.presentedViewController?.isBeingPresented != false { try await Task.sleep(for: .milliseconds(10)) }
    #expect(model.signingInAgain && host.presentedViewController != nil)

    try await model.signIn(server.identity(email: "john.doe@example.com"))
    #expect(model.sheet == .adoption && !model.signingInAgain && model.signsInOverYou && !model.authPaused)
    #expect(model.pendingAdoptions.map(\.product) == ["roadmap"])
    for _ in 0..<500 where !(host.presentedViewController is UIAlertController) { try await Task.sleep(for: .milliseconds(10)) }
    let question = try await GymRowsTests().presented(over: host)
    #expect(question.message
            == "This phone has 1 roadmap from before you signed in. Your account already has roadmaps. Add it, or discard it from this phone.")

    try await GymRowsTests().press("Add", in: question, over: host)
    for _ in 0..<500 where model.sheet != .you { try await Task.sleep(for: .milliseconds(10)) }
    #expect(model.sheet == .you && !model.signInPending && model.account == identity.account)
    runtime.replicas.leave()
  }

  // The seat leads from the moment the stores open. A build at `own` signs in as A and makes a roadmap there; a build at
  // `shared` (the way back) switches the shared store to B, never opening roadmap's; the next build at `own` opens its
  // stores. Before anything reads, roadmap's store holds no account, no roadmap of A's and no token of A's, A's work kept
  // for A; the catch-up signs it in as B, and a sign-out leaves the phone signed out, never signed in as A again.
  @Test(.timeLimit(.minutes(1))) func aStoreTheWayBackLeftOnTheFormerAccountIsSetAsideBeforeAnythingReadsIt() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let former = server.identity(email: "original.account@example.com")
    let current = server.identity(email: "new.account@example.com")
    let transports = GivenTransports(shared: server, rails: ["roadmap": service])
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString).appending(path: "phone")
    defer { try? FileManager.default.removeItem(at: directory.deletingLastPathComponent()) }
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap"] {
        for account in [former.account, current.account] { try? KeychainTokenStore(service: service).delete(for: account) }
      }
    }
    let roadmaps = { (runner: ActionRunner) in
      try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).map(\.id.description) }
    }
    let stores = OpenStores()

    do {
      let own = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), rails: .own, directory: directory, service: keychain,
                               transports: transports)
      stores.keep(own)
      _ = try await own.replicas.signIn(account: former.account, token: former.token)
      let made = try RoadmapFixture.plantLearnToSail(own.roadmapRunner).tree
      #expect(try roadmaps(own.roadmapRunner) == [made.description])
    }
    try await stores.closed()

    do {
      let shared = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: keychain, transports: transports)
      stores.keep(shared)
      let signOut = try await shared.replicas.signOut()
      try await signOut.finish(.keep)
      _ = try await shared.replicas.signIn(account: current.account, token: current.token)
    }
    try await stores.closed()

    do {
      let reopened = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), rails: .own, directory: directory, service: keychain,
                                    transports: transports)
      stores.keep(reopened)

      #expect(try reopened.replicas.engines.map { try $0.signedInAccount() } == [current.account, nil])
      #expect(try roadmaps(reopened.roadmapRunner) == [])
      #expect(try reopened.roadmapEngine.dormantReplicas().map(\.account) == [former.account])
      #expect(reopened.roadmapEngine.tokens.token(for: former.account) == nil)

      #expect(try await reopened.replicas.catchUp()?.account == current.account)
      #expect(try reopened.replicas.engines.map { try $0.signedInAccount() } == [current.account, current.account])
      #expect(try roadmaps(reopened.roadmapRunner) == [])

      let leaving = try await reopened.replicas.signOut()
      try await leaving.finish(.keep)
      #expect(try await reopened.replicas.catchUp() == nil)
      #expect(try reopened.replicas.engines.map { try $0.signedInAccount() } == [nil, nil])
    }
    try await stores.closed()
  }

  // roadmap-service.md §10: both replicas send the same session credential. A build at `own` signs A in under token 1 on
  // both stores; a build at `shared` (the way back) signs A in again under token 2 once token 1 is revoked, which reaches
  // the shared store alone; the next build at `own` opens its stores. Roadmap's takes the seat's token as they open, with
  // nothing left behind for the app's catch-up, so a roadmap made there syncs, and nothing asks for a sign-in again.
  @Test(.timeLimit(.minutes(1))) func aWayBackSignInAgainKeepsRoadmapSyncingUnderTheSeatsToken() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let first = server.identity(email: "john.doe@example.com")
    // The platform's REST doors on a port that refuses at once, so the model's own requests (AI services) reach no real
    // server; sync goes through the given transports.
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests)
    let transports = GivenTransports(shared: server, rails: ["roadmap": service])
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString).appending(path: "phone")
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap"] { try? KeychainTokenStore(service: service).delete(for: first.account) }
    }
    let suite = "rails-tests-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let stores = OpenStores()

    do {
      let own = try AppRuntime(settings: settings, rails: .own, directory: directory, service: keychain,
                               transports: transports)
      stores.keep(own)
      _ = try await own.replicas.signIn(account: first.account, token: first.token)
    }
    try await stores.closed()

    let second = server.identity(email: "john.doe@example.com")
    #expect(second.account == first.account)
    server.state.withLock { _ = $0.sessions.removeValue(forKey: first.token.value) }
    do {
      let shared = try AppRuntime(settings: settings, directory: directory, service: keychain, transports: transports)
      stores.keep(shared)
      _ = try await shared.replicas.signIn(account: second.account, token: second.token)
    }
    try await stores.closed()

    // A model keeps its runtime, and so its stores, open past the test (its AI services outlive it), so the directory
    // stays in the app's tmp rather than be deleted under an open database.
    do {
      let reopened = try AppRuntime(settings: settings, rails: .own, directory: directory, service: keychain,
                                    transports: transports)
      let model = try AppModel(runner: reopened.runner, preferences: preferences, runtime: reopened)
      #expect(reopened.replicas.engines.map { $0.tokens.token(for: first.account) } == [second.token, second.token])
      #expect(try reopened.replicas.leftBehind().isEmpty)

      await reopened.replicas.start()
      _ = try RoadmapFixture.plantLearnToSail(reopened.roadmapRunner)
      for _ in 0..<300 where reopened.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
      #expect(reopened.unsentChanges == 0)
      #expect(reopened.roadmapEngine.status.authPaused == false)
      #expect(model.authPaused == false)
      #expect(model.identityStatus == "Backed up")
      reopened.replicas.leave()
    }
  }

  // The way back with roadmap's sign-in left pending: at `own` roadmap's service refuses the hello during A's sign-in under
  // token 1, so roadmap's store keeps it pending; at `shared` A signs in again under token 2, token 1's revocation owed;
  // at `own` again the pending sign-in takes the seat's token as the stores open, so engine start binds it under token 2,
  // and once token 1 is revoked roadmap still syncs, and nothing asks for a sign-in again.
  @Test(.timeLimit(.minutes(1))) func aPendingRailsSignInTakesTheSeatsTokenAndSyncsOnceTheFormerIsRevoked() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let first = server.identity(email: "john.doe@example.com")
    // The platform's REST doors on a port that refuses at once, so the model's own requests (AI services) reach no real
    // server; sync goes through the given transports.
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests)
    let transports = GivenTransports(shared: server, rails: ["roadmap": service])
    // A model keeps its runtime, and so its stores, open past the test (its AI services outlive it), so the directory
    // stays in the app's tmp rather than be deleted under an open database.
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString).appending(path: "phone")
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap"] { try? KeychainTokenStore(service: service).delete(for: first.account) }
    }
    let suite = "rails-tests-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let stores = OpenStores()

    do {
      let own = try AppRuntime(settings: settings, rails: .own, directory: directory, service: keychain, transports: transports)
      stores.keep(own)
      service.refusesSessions.withLock { $0 = true }
      await #expect(throws: EngineError.self) { try await own.replicas.signIn(account: first.account, token: first.token) }
      service.refusesSessions.withLock { $0 = false }
      #expect(try own.roadmapEngine.pendingSignIn() == first.account)
    }
    try await stores.closed()

    let second = server.identity(email: "john.doe@example.com")
    #expect(second.account == first.account)
    do {
      let shared = try AppRuntime(settings: settings, directory: directory, service: keychain, transports: transports)
      stores.keep(shared)
      _ = try await shared.replicas.signIn(account: second.account, token: second.token)
    }
    try await stores.closed()

    let reopened = try AppRuntime(settings: settings, rails: .own, directory: directory, service: keychain, transports: transports)
    let model = try AppModel(runner: reopened.runner, preferences: preferences, runtime: reopened)
    #expect(reopened.replicas.engines.map { $0.tokens.token(for: first.account) } == [second.token, second.token])

    await reopened.replicas.start()
    #expect(try reopened.replicas.engines.map { try $0.signedInAccount() } == [first.account, first.account])
    #expect(reopened.replicas.engines.map { $0.tokens.token(for: first.account) } == [second.token, second.token])
    #expect(try reopened.replicas.leftBehind().isEmpty)

    server.state.withLock { _ = $0.sessions.removeValue(forKey: first.token.value) }
    _ = try RoadmapFixture.plantLearnToSail(reopened.roadmapRunner)
    for _ in 0..<300 where reopened.unsentChanges > 0 { try await Task.sleep(for: .milliseconds(10)) }
    #expect(reopened.unsentChanges == 0)
    #expect(reopened.roadmapEngine.status.authPaused == false)
    #expect(model.authPaused == false)
    #expect(model.identityStatus == "Backed up")
    reopened.replicas.leave()
  }

  // A signed-out session owed a logout stays owed while a replica still holds its token for the signed-in account: here
  // the seat's Keychain lost the token, so the seat has none to hand on, and roadmap's store keeps it. A sign-in again
  // hands every replica the new token, and the next call logs the former session out.
  @Test func aSessionARailsReplicaStillHoldsStaysOwedUntilASignInAgainReKeysIt() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let identity = server.identity(email: "john.doe@example.com")
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap"] { try? KeychainTokenStore(service: service).delete(for: identity.account) }
      for key in KeychainTokenStore(service: keychain + ".signed-out-sessions").accounts() {
        try? KeychainTokenStore(service: keychain + ".signed-out-sessions").delete(for: key)
      }
    }
    SyncDoors.requests.withLock { $0 = [] }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncDoors.self]
    let stores = OpenStores()

    do {
      let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests), rails: .own,
                                   directory: directory, service: keychain, transports: GivenTransports(shared: server, rails: ["roadmap": service]),
                                   authSession: URLSession(configuration: configuration))
      stores.keep(runtime)
      _ = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
      let owed = try #require(try runtime.prepareRevocation(account: identity.account))
      try runtime.replicas.primary.tokens.delete(for: identity.account)

      await runtime.revokeSignedOutSessions(force: true)

      #expect(SyncDoors.requests.withLock { $0 } == [])
      #expect(runtime.revocations.accounts() == [owed])

      let again = server.identity(email: "john.doe@example.com")
      _ = try await runtime.replicas.signIn(account: again.account, token: again.token)
      await runtime.revokeSignedOutSessions(force: true)

      #expect(runtime.replicas.engines.map { $0.tokens.token(for: identity.account) } == [again.token, again.token])
      #expect(SyncDoors.requests.withLock { $0 } == ["http://127.0.0.1:1/v1/auth/logout "])
    }
    try await stores.closed()
  }

  // Only the signed-in account's sessions wait on the replicas: once the account signs out, its session is logged out even
  // while roadmap's store still holds the token, as a Keychain delete that failed at the sign-out leaves it.
  @Test func aSignedOutAccountsSessionIsRevokedThoughAStoreStillHoldsItsToken() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    let identity = server.identity(email: "john.doe@example.com")
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for service in [keychain, keychain + ".rails.roadmap"] { try? KeychainTokenStore(service: service).delete(for: identity.account) }
      for key in KeychainTokenStore(service: keychain + ".signed-out-sessions").accounts() {
        try? KeychainTokenStore(service: keychain + ".signed-out-sessions").delete(for: key)
      }
    }
    SyncDoors.requests.withLock { $0 = [] }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncDoors.self]
    let stores = OpenStores()

    do {
      let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests), rails: .own,
                                   directory: directory, service: keychain, transports: GivenTransports(shared: server, rails: ["roadmap": service]),
                                   authSession: URLSession(configuration: configuration))
      stores.keep(runtime)
      _ = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
      _ = try #require(try runtime.prepareRevocation(account: identity.account))
      let signOut = try await runtime.replicas.signOut()
      try await signOut.finish(.keep)
      try runtime.roadmapEngine.tokens.save(identity.token, for: identity.account)

      await runtime.revokeSignedOutSessions(force: true)

      #expect(try runtime.account() == nil)
      #expect(SyncDoors.requests.withLock { $0 } == ["http://127.0.0.1:1/v1/auth/logout "])
    }
    try await stores.closed()
  }

  // A server that refuses the session, or needs a newer app, pauses the account wherever it answers: roadmap's service
  // alone says so through the shell as the platform does.
  @Test(.timeLimit(.minutes(1))) func theShellHearsRoadmapsServerRefuseOrNeedAnUpdate() async throws {
    let server = JournalModelTransport(), service = RailsModelTransport(platform: server)
    // The platform's REST doors on a port that refuses at once, so the model's own requests (AI services) reach no real
    // server; sync goes through the given transports.
    let settings = AppSettings(arguments: ["app", "-server", "http://127.0.0.1:1"], bundle: .tests)
    let identity = server.identity(email: "john.doe@example.com")
    // A model keeps its runtime, and so its stores, open past the test (its AI services outlive it), so the directory
    // stays in the app's tmp rather than be deleted under an open database.
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let suite = "rails-tests-\(UUID().uuidString)", preferences = UserDefaults(suiteName: suite)!
    defer { preferences.removePersistentDomain(forName: suite) }
    let keychain = "works.windmill.rails-tests.\(UUID())"
    defer {
      for name in ["refused", "outdated"] {
        for service in ["\(keychain).\(name)", "\(keychain).\(name).rails.roadmap"] {
          try? KeychainTokenStore(service: service).delete(for: identity.account)
        }
      }
    }
    var phones: [(runtime: AppRuntime, model: AppModel)] = []
    for name in ["refused", "outdated"] {
      let runtime = try AppRuntime(settings: settings, rails: .own, directory: directory.appending(path: name),
                                   service: "\(keychain).\(name)", transports: GivenTransports(shared: server, rails: ["roadmap": service]))
      let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
      try await model.signIn(identity, presentResult: false)
      model.refresh()
      phones.append((runtime, model))
    }
    #expect(phones.map { "\($0.model.authPaused) \($0.model.updateRequired)" } == ["false false", "false false"])

    service.refusesSessions.withLock { $0 = true }
    let refused = phones[0]
    await refused.runtime.replicas.start()
    for _ in 0..<300 where !refused.model.authPaused { try await Task.sleep(for: .milliseconds(10)) }
    #expect(refused.runtime.replicas.primary.status.authPaused == false)
    #expect(refused.model.authPaused)
    #expect(refused.model.identityStatus == "Syncing paused")
    refused.runtime.replicas.leave()

    service.refusesSessions.withLock { $0 = false }
    service.needsUpdate.withLock { $0 = true }
    let outdated = phones[1]
    await outdated.runtime.replicas.start()
    for _ in 0..<300 where !outdated.model.updateRequired { try await Task.sleep(for: .milliseconds(10)) }
    #expect(outdated.runtime.replicas.primary.status.upgradeRequired == false)
    #expect(outdated.model.updateRequired)
    #expect(outdated.model.identityStatus == "Syncing paused")
    outdated.runtime.replicas.leave()
  }

  // A rails replica's every report names its rails, the app keeps that label, and the shared replica's go out as before.
  @Test func aRailsReplicasReportsNameItsRails() throws {
    let recorder = TelemetryRecorder()

    StoreName.shared.telemetry(recorder).event("sync_hello", properties: ["outcome": "ok"], durationMs: nil)
    try StoreName(rails: "roadmap").telemetry(recorder).event("sync_hello", properties: ["outcome": "ok"], durationMs: nil)
    try StoreName(rails: "roadmap").telemetry(recorder).failure("storage_read", kind: "decode", properties: ["reads_failed": "1"], durationMs: nil)

    #expect(recorder.entries.withLock { $0.filter { $0.name == "sync_hello" }.map(\.properties) } == [
      ["outcome": "ok"], ["outcome": "ok", "rails": "roadmap"],
    ])
    #expect(recorder.failures.withLock { $0.map(\.name) } == ["storage_read"])
    #expect(recorder.failures.withLock { $0.map(\.properties) } == [["reads_failed": "1", "rails": "roadmap", "failure_kind": "decode"]])
    #expect(TelemetryPrivacy.properties(["rails": "roadmap"]) == ["rails": .label("roadmap")])
    #expect(TelemetryPrivacy.properties(["rails": "journal"]).isEmpty)
  }
}

// The transports a runtime asked for: each recipe's store and server, and the rails the telemetry it was handed names.
nonisolated final class RecordingTransports: ReplicaTransports, Sendable {
  struct Made: Sendable {
    let recipe: String
    let rails: String?
  }
  let made = Mutex<[Made]>([])

  func transport(for recipe: ReplicaRecipe, telemetry: any Telemetry) -> any SyncTransport {
    let made = Made(recipe: "\(recipe.name) \(recipe.server.absoluteString)", rails: (telemetry as? RailsTelemetry)?.rails)
    self.made.withLock { $0.append(made) }
    return HTTPReplicaTransports().transport(for: recipe, telemetry: telemetry)
  }
}

// Roadmap's own rails as the in-app model server plays the platform: the roadmap composition's model server, resolving
// the sessions the platform's model server holds, as the roadmap service resolves the platform's. It can refuse every
// session, need a newer app, or leave pushes unanswered.
nonisolated final class RailsModelTransport: SyncTransport, Sendable {
  let platform: JournalModelTransport
  let server = Mutex(ModelServer(registry: RoadmapSchema.registry, rules: ComposedServerRules.windmill(registry: RoadmapSchema.registry),
                                 state: ServerState(epoch: "rails-model-1")))
  let refusesSessions = Mutex(false)
  let needsUpdate = Mutex(false)
  let answersPushes = Mutex(true)

  init(platform: JournalModelTransport) {
    self.platform = platform
  }

  func credential(_ token: SessionToken?) -> Credential {
    guard let token else { return .absent }
    guard !refusesSessions.withLock({ $0 }) else { return .unresolved }
    return platform.state.withLock { $0.sessions[token.value] }.map(Credential.account) ?? .unresolved
  }

  func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    if token != nil && needsUpdate.withLock({ $0 }) { return Reply(status: 426, body: ["error": "upgrade-required"]) }
    let credential = credential(token)
    let reply = server.withLock { $0.hello(credential: credential, at: platform.now) }
    return Reply(status: reply.status, body: reply.body)
  }

  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    guard answersPushes.withLock({ $0 }) else { return .unreachable }
    let credential = credential(token)
    let reply = server.withLock { $0.push(request.json, credential: credential, at: platform.now) }
    return Reply(status: reply.status, body: reply.body)
  }

  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    let credential = credential(token)
    let reply = server.withLock { $0.pull(request.json, credential: credential, at: platform.now) }
    return Reply(status: reply.status, body: reply.body)
  }

  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
}

// The sync doors a transport asked, each as its URL and the schema it sent, answered as a server out of reach.
nonisolated final class SyncDoors: URLProtocol, @unchecked Sendable {
  static let requests = Mutex<[String]>([])

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    let asked = "\(request.url?.absoluteString ?? "") \(request.value(forHTTPHeaderField: "Sync-Schema") ?? "")"
    Self.requests.withLock { $0.append(asked) }
    client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
  }

  override func stopLoading() {}
}

// The stores a test's runtimes open, held weakly: once the test lets its runtimes go, `closed()` waits until each store is
// released and its database closed, so no directory is deleted with a database open in it.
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
