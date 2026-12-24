import Foundation
import DomainKit
import DomainKitTesting
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import SyncModelServer
import SyncSchema
import SyncStore
import SyncTesting
@testable import Windmill

// A phone made for one test: a store in memory for each product, over the services given. The stores loop as the app's do
// only where the test says so.
extension AppRuntime {
  static func inMemory(_ services: any ServiceTransports, server: String = "http://127.0.0.1:1", modelServer: Bool = false, auth: NativeAuth? = nil,
                       tokens: InMemoryTokenStore = InMemoryTokenStore(), revocations: InMemoryTokenStore = InMemoryTokenStore(), seed: UInt64 = 17,
                       drivesLoops: Bool = false, connectivity: SwitchedConnectivity = SwitchedConnectivity(), clock: EngineClock = .system,
                       crashPoints: CrashPoints = .none, gymBinding: GymBinding = GymBinding(), bindings: [any ProductBinding] = [],
                       installation: AiInstallation? = nil, telemetry: any Telemetry = NoopTelemetry()) throws -> AppRuntime {
    let stores = try [Roadmap.registry, Gym.registry, Journal.registry].map { registry in
      try Store.inMemory(registry: registry, crashPoints: crashPoints, deviceHooks: AppRuntime.deviceHooks)
    }
    return try inMemory(services, over: stores, server: server, modelServer: modelServer, auth: auth, tokens: tokens, revocations: revocations, seed: seed,
                        drivesLoops: drivesLoops, connectivity: connectivity, clock: clock, gymBinding: gymBinding, bindings: bindings, installation: installation,
                        telemetry: telemetry)
  }

  // Launched again over the stores of a phone launched before, whose fork guards it finds as they were left.
  static func inMemory(_ services: any ServiceTransports, over stores: [Store], server: String = "http://127.0.0.1:1", modelServer: Bool = false,
                       auth: NativeAuth? = nil, tokens: InMemoryTokenStore = InMemoryTokenStore(), revocations: InMemoryTokenStore = InMemoryTokenStore(),
                       seed: UInt64 = 17, drivesLoops: Bool = false, connectivity: SwitchedConnectivity = SwitchedConnectivity(),
                       clock: EngineClock = .system, gymBinding: GymBinding = GymBinding(), bindings: [any ProductBinding] = [],
                       installation: AiInstallation? = nil, telemetry: any Telemetry = NoopTelemetry()) throws -> AppRuntime {
    let roadmap = RoadmapBinding()
    let engines = try stores.enumerated().map { index, store in
      let registry = store.registry
      let guarded = try store.read { try $0.deviceMeta()?.meta.forkGuard }
      return try SyncEngine(
        config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: drivesLoops),
        bindings: ([gymBinding, roadmap] + bindings).filter { $0.product == registry.name }, store: store,
        transport: services.transport(for: registry, telemetry: telemetry), tokens: tokens, forkGuard: InMemoryForkGuardStore(guarded),
        clock: clock, random: SeededRandomSource(seed: seed + UInt64(index)), connectivity: connectivity, telemetry: telemetry)
    }

    let arguments = ["app"] + (modelServer ? ["-model-server"] : []) + ["-server", server]
    let aiInstallation = installation ?? AiInstallation(baseURL: URL(string: server), credentials: InstallationMemoryStore(), telemetry: telemetry)
    return try AppRuntime(
      settings: AppSettings(arguments: arguments, bundle: .tests), replicas: SyncReplicas(engines), auth: auth ?? NativeAuth(baseURL: URL(string: server)),
      revocations: revocations, telemetry: telemetry, gymBinding: gymBinding, roadmapBinding: roadmap, zone: FixedZone(offsetSeconds: 0),
      installation: aiInstallation)
  }
}

// The app over its journal and its gym alone, with no runtime: a room the test does not name is signed out and empty.
extension AppModel {
  static func overRooms(journal: ActionRunner? = nil, gym: ActionRunner? = nil, preferences: UserDefaults = UserDefaults(suiteName: UUID().uuidString)!,
                        telemetry: any Telemetry = NoopTelemetry(), subscriptionStore: (any SubscriptionStore)? = nil,
                        subscriptionTransport: (any SubscriptionTransport)? = nil) throws -> AppModel {
    let start = Instant(ms: 1_790_424_000_000)
    let journal = journal ?? Harness(holdRemovals: false, registry: Journal.registry, start: start, account: nil, rules: JournalServerRules()).runner
    let gym = gym ?? Harness(holdRemovals: false, registry: Gym.registry, start: start, account: nil, rules: GymServerRules()).runner
    return try AppModel(journal: journal, gym: gym, preferences: preferences, telemetry: telemetry, subscriptionStore: subscriptionStore,
                        subscriptionTransport: subscriptionTransport)
  }

  // Launched again over the rooms and the preferences of a launch before.
  static func again(_ earlier: AppModel, telemetry: any Telemetry = NoopTelemetry()) throws -> AppModel {
    try AppModel(journal: earlier.journal.runner, gym: earlier.gym.runner, preferences: earlier.preferences, telemetry: telemetry)
  }
}

// Every service's tables, in the services' order, as a test compares them before and after.
extension ModelBackend.State {
  var tables: [ServerState] { ModelBackend.services.map { self[keyPath: $0.tables].state } }
}

// What a test stages between a phone's stores and the model backend's services: a door it writes is asked before the
// service, by the name of the product asking, and one it leaves out is the service's own.
nonisolated protocol StagedServices: ServiceTransports, Sendable {
  var base: ModelBackend { get }

  func hello(_ product: String, token: SessionToken?) async -> Reply<HelloResponse>
  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse>
  func pull(_ product: String, _ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse>
  func openLive(_ product: String, token: SessionToken) async -> Reply<any LiveConnection>
}

nonisolated extension StagedServices {
  func hello(_ product: String, token: SessionToken?) async -> Reply<HelloResponse> { await base.service(product).hello(token: token) }

  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    await base.service(product).push(request, token: token)
  }

  func pull(_ product: String, _ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    await base.service(product).pull(request, token: token)
  }

  func openLive(_ product: String, token: SessionToken) async -> Reply<any LiveConnection> { await base.service(product).openLive(token: token) }

  func transport(for registry: Registry, telemetry: any Telemetry) -> any SyncTransport { StagedService(services: self, product: registry.name) }
}

nonisolated struct StagedService: SyncTransport {
  let services: any StagedServices
  let product: String

  func hello(token: SessionToken?) async -> Reply<HelloResponse> { await services.hello(product, token: token) }
  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> { await services.push(product, request, token: token) }
  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> { await services.pull(product, request, token: token) }
  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { await services.openLive(product, token: token) }
}
