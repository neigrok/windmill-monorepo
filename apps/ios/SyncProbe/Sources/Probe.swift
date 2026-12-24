import Foundation
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncReplica
import SyncStore

// The probe app's composition (design §10): the real engine and every SyncIOS adapter (Keychain tokens, the protected
// store and fork guard, the app lifecycle) over the probe product alone, the corpus's registry, talking HTTP to the
// server `-backend` names through the faults in front of the network and the device clock.
final class Probe {
  let settings: LaunchSettings
  let registry: Registry
  let storage: ProtectedStorage
  let store: Store
  let clock: FaultClock
  let transport: FaultInjectingTransport
  let tokens: KeychainTokenStore
  let engine: SyncEngine
  let replicas: SyncReplicas
  let lifecycle: AppLifecycle

  init(settings: LaunchSettings) throws {
    self.settings = settings
    registry = try Self.probeRegistry()
    storage = try ProtectedStorage(directory: URL.applicationSupportDirectory.appending(path: "SyncProbe"))
    store = try Store(path: storage.databasePath, registry: registry, limits: Limits(holdMs: settings.holdMs))
    clock = FaultClock(skewMs: settings.skewMs)
    transport = FaultInjectingTransport(HTTPTransport(baseURL: settings.backend, schema: registry.version))
    tokens = KeychainTokenStore()
    engine = try SyncEngine(
      config: EngineConfig(appVersion: "probe", surface: .ios), store: store, transport: transport, tokens: tokens,
      forkGuard: storage.forkGuard, clock: EngineClock(wall: clock, sleeper: ContinuousClock()), random: SystemRandom(),
      connectivity: transport.connectivity)
    replicas = try SyncReplicas([engine])
    lifecycle = AppLifecycle(replicas: replicas, signals: .application, time: ApplicationBackgroundTime())
  }

  // The registry the app carries as a resource: probe.registry.json from the sync contract.
  static func probeRegistry() throws -> Registry {
    guard let url = Bundle.main.url(forResource: "probe.registry", withExtension: "json") else {
      throw ProbeError("the app carries no probe.registry.json")
    }
    return try Registry(json: JSON(parsing: [UInt8](try Data(contentsOf: url))))
  }

  // Dev sign-in by launch arguments, before anything else the launch does: a replica bound to `-account` takes `-token` as
  // its session token, which clears a pause a 401 set. A replica signed out waits for the Lifecycle screen.
  func reauthenticate() async throws {
    let meta = try snapshot().activeReplica.meta
    guard let account = settings.account, let token = settings.token, meta.state == .bound, meta.account == account else { return }
    _ = try await replicas.signIn(account: account, token: SessionToken(token))
  }

  // MARK: The store as it stands

  // Every replica, whole: meta, outbox, rows, cursors, known scopes and notices.
  func snapshot() throws -> LoadedDevice {
    try store.read { try $0.device(rows: true) }
  }
}

// What the app was launched with: `-name value` pairs. Each name takes the argument after it verbatim, since a session
// token may begin with "-", which UserDefaults' argument domain would read as the next name.
struct LaunchSettings {
  let account: String?
  let token: String?
  let backend: URL
  let skewMs: Int64
  let holdMs: Int64

  init(arguments: [String] = ProcessInfo.processInfo.arguments) {
    var values: [String: String] = [:]
    var index = 1
    while index + 1 < arguments.count {
      guard arguments[index].hasPrefix("-") else {
        index += 1
        continue
      }
      values[String(arguments[index].dropFirst())] = arguments[index + 1]
      index += 2
    }
    account = values["account"]
    token = values["token"]
    backend = values["backend"].flatMap(URL.init(string:)) ?? URL(string: "http://127.0.0.1:8089")!
    skewMs = values["skewMs"].flatMap { Int64($0) } ?? 0
    holdMs = values["holdMs"].flatMap { Int64($0) } ?? Constants.holdMs
  }
}

struct ProbeError: Error, CustomStringConvertible {
  let description: String

  init(_ description: String) {
    self.description = description
  }
}
