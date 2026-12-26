import Foundation
import Security
import DomainKit
import JournalDomain
import GymDomain
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncReplica
import SyncSchema
import SyncStore
import Synchronization
import WindmillPlatform

nonisolated struct BoardClock: WallClock {
  func nowMs() -> Int64 { 1_790_424_000_000 }
  func reading() -> ClockReading {
    let live = SystemClock().reading()
    return ClockReading(wall: nowMs(), mono: live.mono, boot: live.boot)
  }
}

// The clock of a board whose Coach the launch plays (Roadmap · iOS 11): the board's moment at launch, running on as the
// phone's own does, so the turns a board asks one after another are said in their order.
nonisolated struct RunningBoardClock: WallClock {
  let launched = SystemClock().nowMs()
  func nowMs() -> Int64 { BoardClock().nowMs() + SystemClock().nowMs() - launched }
  func reading() -> ClockReading {
    let live = SystemClock().reading()
    return ClockReading(wall: nowMs(), mono: live.mono, boot: live.boot)
  }
}

nonisolated struct FixedConnectivity: Connectivity {
  let isOnline: Bool
  func onChange(_ handler: @escaping @Sendable (Bool) -> Void) {}
}

#if DEBUG
// The model server's connection, which answers inside the app: online until a simulator board cuts it, as a phone that
// loses its network does, and online again when the board gives it back.
nonisolated final class BoardConnectivity: Connectivity {
  struct State {
    var online = true
    var handlers: [@Sendable (Bool) -> Void] = []
  }

  let state = Mutex(State())

  var isOnline: Bool { state.withLock(\.online) }

  func onChange(_ handler: @escaping @Sendable (Bool) -> Void) {
    state.withLock { $0.handlers.append(handler) }
  }

  func set(online: Bool) {
    let handlers = state.withLock { (state: inout State) -> [@Sendable (Bool) -> Void] in
      guard state.online != online else { return [] }
      state.online = online
      return state.handlers
    }
    for handler in handlers { handler(online) }
  }
}
#endif

nonisolated struct DeviceZone: Zone {
  func offsetSeconds(at instant: Instant) -> Int {
    TimeZone.autoupdatingCurrent.secondsFromGMT(for: Date(timeIntervalSince1970: Double(instant.ms) / 1000))
  }
}

struct AppSettings {
  // The one origin of Windmill's servers: the platform's doors, and each product's service under its own path.
  let baseURL: URL?
  let board: String?
  let restoreBoard: Bool
  let modelServer: Bool
  let appleFixture: String?
  let appleEnabled: Bool
  // A simulator's Debug launch that plays Coach's AI service inside the app (`-coach-play`, `PlayedAiService`).
  let playsCoach: Bool
  let scenario: String?
  let report: String?
  let codeFile: String?
  // A roadmap's address a simulator's Debug launch hands the app (`-roadmap-link`), as the system hands it one the app claims.
  let roadmapLink: URL?
  // The AI features a simulator's Debug launch leaves unasked (`-ai-services-unasked coach,echoes`); the others start on.
  let aiServicesUnasked: [AiFeature]
  let automated: Bool
  let telemetryInfo: [String: Any]
  // TestFlight offers this build's successor.
  static let updateDestination = URL(string: "itms-beta://")!
  // `bundle`: whose Info says the build's servers and switches, named by every caller: the app's own (`.main`) in the
  // app, so a test reads its own and never the host app's production server.
  init(arguments: [String] = RelaunchArguments.current, bundle: Bundle) {
    func argument(_ name: String) -> String? {
      guard let index = arguments.firstIndex(of: "-" + name), index + 1 < arguments.count else { return nil }
      return arguments[index + 1]
    }
    let configured = argument("server") ?? (bundle.object(forInfoDictionaryKey: "WMServerBaseURL") as? String ?? "")
    baseURL = configured.isEmpty ? nil : URL(string: configured)
    #if DEBUG && targetEnvironment(simulator)
    board = argument("board")
    restoreBoard = arguments.contains("-restore-board")
    modelServer = arguments.contains("-model-server") || board != nil
    appleFixture = argument("apple-fixture")
    scenario = argument("scenario")
    report = argument("report")
    codeFile = argument("code-file")
    roadmapLink = argument("roadmap-link").flatMap(URL.init(string:))
    playsCoach = arguments.contains("-coach-play")
    aiServicesUnasked = (argument("ai-services-unasked") ?? "").split(separator: ",").compactMap { AiFeature(rawValue: String($0)) }
    #else
    board = nil; restoreBoard = false; modelServer = false; appleFixture = nil; scenario = nil; report = nil; codeFile = nil; roadmapLink = nil
    playsCoach = false
    aiServicesUnasked = []
    #endif
    automated = modelServer || scenario != nil
    var info = bundle.infoDictionary ?? [:]
    #if DEBUG && targetEnvironment(simulator)
    if arguments.contains("-telemetry") { info["WMDebugTelemetry"] = "YES" }
    if let dsn = argument("sentry-dsn") { info["WMSentryDSN"] = dsn }
    if arguments.contains("-telemetry") { info["WMTelemetryEnvironment"] = "test" }
    #endif
    telemetryInfo = info
    appleEnabled = modelServer || (baseURL != nil && bundle.object(forInfoDictionaryKey: "WMAppleSignInEnabled") as? String == "YES")
  }

  // The version every store's engine reports as the app's.
  static let appVersion = TelemetryMetadata(info: Bundle.main.infoDictionary ?? [:]).version

  // How you sign in's footer: what adding Apple does, said to an account with email alone where this build offers Apple.
  func signInFooter(_ methods: [SignInMethod]) -> String? {
    guard appleEnabled, !methods.contains(where: { $0.kind == "apple" }) else { return nil }
    return String(localized: "Apple will open this same account.")
  }
}

// A launch with -keep-for-relaunch lends its arguments, board restored, to later Home Screen launches that carry none.
nonisolated enum RelaunchArguments {
  static let key = "relaunchArguments"
  static let current: [String] = {
    let arguments = ProcessInfo.processInfo.arguments
    #if DEBUG && targetEnvironment(simulator)
    let defaults = UserDefaults.standard
    if arguments.count == 1, let kept = defaults.stringArray(forKey: key) { return arguments + kept }
    if arguments.contains("-keep-for-relaunch") { defaults.set(Array(arguments.dropFirst()) + ["-restore-board"], forKey: key) }
    else { defaults.removeObject(forKey: key) }
    #endif
    return arguments
  }()
}

final class AppRuntime {
  let settings: AppSettings
  let telemetry: any Telemetry
  // A store for each product (engine.md §2.4 One registry a product), each reached through its own engine. The seat,
  // roadmap's, says whose account the phone holds (§7.10).
  let replicas: SyncReplicas
  let roadmapEngine: SyncEngine
  let gymEngine: SyncEngine
  let journalEngine: SyncEngine
  let gymBinding: GymBinding
  // Roadmap Coach's part in a change of seat.
  let roadmapBinding: RoadmapBinding
  // Each product's actions over its own store. A removal leaves as it is written: a room asks before it, and takes none back.
  let zone: any Zone
  lazy var roadmapRunner = ActionRunner(replica: roadmapEngine, registry: roadmapEngine.registry, zone: zone, holdRemovals: false)
  lazy var gymRunner = ActionRunner(replica: gymEngine, registry: gymEngine.registry, zone: zone, holdRemovals: false)
  lazy var journalRunner = ActionRunner(replica: journalEngine, registry: journalEngine.registry, zone: zone, holdRemovals: false)
  let auth: NativeAuth
  let lifecycle: AppLifecycle
  // The background time a Coach turn keeps the process alive within (Coach §4.5).
  let background: BackgroundActivity
  let revocations: any TokenStore
  let installation: AiInstallation
  let subscriptionStore: any SubscriptionStore
  let subscriptionTransport: any SubscriptionTransport
  let allowanceReader: AiAllowanceReader?
  let connectivity: (any Connectivity)?
  // The phone's clock, a board's standing still: the time a person's answer is given at, as the engine's own reads it.
  let wall: any WallClock
  var revoking = false
  var lastRevocationAttempt = Date.distantPast
  var revocationOnline = false

  // `directory`: where the phone's stores are, the app's own unless a test or a fixture names one. `transports`: each
  // store's, the launch's own (HTTP, or the model backend inside the app) unless handed in.
  init(settings: AppSettings, telemetry: any Telemetry = NoopTelemetry(), directory: URL? = nil,
       service: String? = nil, transports: (any ServiceTransports)? = nil,
       connectivity: (any Connectivity)? = nil, authSession: URLSession? = nil, installation: AiInstallation? = nil,
       wall: (any WallClock)? = nil) throws {
    self.settings = settings; self.telemetry = telemetry
    gymBinding = GymBinding(); roadmapBinding = RoadmapBinding()
    zone = DeviceZone()
    let telemetry: any Telemetry = telemetry is NoopTelemetry ? telemetry : BoundedTelemetry(telemetry)
    if directory == nil && !settings.automated { Self.deleteStoreOfAllProducts(at: Self.storeOfAllProducts, telemetry: telemetry) }
    let stores = directory ?? URL.applicationSupportDirectory.appending(path: settings.board.map { "JournalBoards/\($0)" } ?? settings.scenario.map { "JournalVerification/\($0)" } ?? "WindmillStores")
    if directory == nil && ((settings.board != nil || settings.scenario != nil) && !settings.restoreBoard) {
      try? FileManager.default.removeItem(at: stores)
    }
    let keychainService = service ?? settings.board.map { "works.windmill.boards.\($0)" } ?? settings.scenario.map { "works.windmill.scenarios.\($0)" } ?? "works.windmill.app"
    // A scenario launched afresh finds none of an earlier launch's sessions or AI installation, as it finds none of its storage.
    if service == nil && settings.board == nil && settings.scenario != nil && !settings.restoreBoard {
      for kept in [keychainService, keychainService + ".signed-out-sessions", keychainService + ".ai-installation"] {
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: kept] as CFDictionary)
      }
    }
    revocations = KeychainTokenStore(service: keychainService + ".signed-out-sessions", telemetry: telemetry)
    var installationSession: URLSession?
    #if DEBUG && targetEnvironment(simulator)
    if settings.modelServer, settings.scenario?.hasPrefix("gym-e2e-anonymous") == true {
      let config = URLSessionConfiguration.ephemeral; config.protocolClasses = [CoachFixtureProtocol.self]
      installationSession = URLSession(configuration: config)
    }
    #endif
    self.installation = installation ?? AiInstallation(baseURL: settings.baseURL, credentials: KeychainInstallationCredentialStore(service: keychainService + ".ai-installation"), session: installationSession, telemetry: telemetry)
    if !settings.automated, let baseURL = settings.baseURL {
      subscriptionStore = StoreKitSubscriptionStore()
      subscriptionTransport = HTTPSubscriptionTransport(baseURL: baseURL)
      // The Plan page reads the account's AI allowance under gym Coach's use, which every account is issued: the AI service
      // answers the account's allowance whatever use names the pass. An origin the AI transport refuses reads none.
      allowanceReader = (try? AiURLSessionTransport(origin: baseURL, allowLoopbackHTTP: true)).map {
        AiAllowanceReader(transport: $0, use: AiUse(name: GymProfile.name, version: GymProfile.version, label: "coach"), telemetry: telemetry)
      }
    } else {
      subscriptionStore = NoopSubscriptionStore()
      subscriptionTransport = UnconfiguredSubscriptionTransport()
      allowanceReader = nil
    }
    // With no server configured, every store asks a closed port, and stays unreachable.
    let http = try HTTPServiceTransports(server: settings.baseURL ?? URL("http://127.0.0.1:1", strategy: .url))
    let launched: any ServiceTransports
    let boardClock = (settings.board != nil && settings.board?.contains("live-activity") != true) || OfflineFixture.argument != nil
    // The phone's clock, which the model backend reads too: a board's stands still, a board whose Coach the launch plays runs
    // on from launch, and a board named for a Live Activity keeps the phone's own.
    let phoneWall: any WallClock = if !boardClock { SystemClock() } else if settings.playsCoach { RunningBoardClock() } else { BoardClock() }
    #if DEBUG
    if settings.modelServer {
      // A Coach fixture's account outlives the app, so a launch again (`-restore-board`) is signed in still; and a Talk
      // board's server, as a real one does, so a launch again pulls the journal it left before a take's mark is recovered
      // (journal-talk.md §5.6).
      let persistsModel = settings.scenario == "gym-e2e-conflict" || ProcessInfo.processInfo.arguments.contains("-coach-fixture")
        || settings.board?.hasPrefix("journal-talk-") == true || settings.board?.hasPrefix("probe-") == true
      let snapshotURL = persistsModel ? stores.appending(path: "model-backend.json") : nil
      let model = ModelBackend(wall: phoneWall, snapshotURL: snapshotURL)
      if let snapshotURL, settings.restoreBoard, settings.board?.hasPrefix("probe-") != true || FileManager.default.fileExists(atPath: snapshotURL.path) { try model.restore() }
      model.state.withLock { state in
        if settings.appleFixture != nil || settings.board?.hasPrefix("23") == true || settings.board?.hasPrefix("24") == true {
          state.appleEmail = "sam@privaterelay.appleid.com"
        }
        if settings.appleFixture == "expired" { state.ticketLifetime = -1 }
        if settings.appleFixture == "offline" { state.offlineAfterApple = true }
        if settings.appleFixture == "hello-failure" { state.failHelloAfterApple = true }
        if settings.board == "update-required" && settings.restoreBoard { state.upgradeRequired = true }
        if settings.appleFixture == "taken" || settings.appleFixture == "empty" {
          state.emails["other@example.com"] = "model-other@example.com"
          state.appleDoors[state.appleSubject] = "model-other@example.com"
          state.appleEmails[state.appleSubject] = state.appleEmail
          if settings.appleFixture == "taken" { state.dataAccounts.insert("model-other@example.com") }
        }
      }
      launched = model
      auth = NativeAuth(baseURL: nil, fake: model, telemetry: telemetry)
    } else {
      launched = http
      auth = NativeAuth(baseURL: settings.baseURL, telemetry: telemetry, session: authSession)
    }
    #else
    launched = http
    auth = NativeAuth(baseURL: settings.baseURL, telemetry: telemetry, session: authSession)
    #endif

    let transports = transports ?? launched
    #if DEBUG
    // The model backend answers inside the app, so the device's network path never stands between them; a board may cut it.
    let reach: any Connectivity = connectivity ?? (transports is ModelBackend ? BoardConnectivity() : PathConnectivity())
    #else
    let reach: any Connectivity = connectivity ?? PathConnectivity()
    #endif
    self.connectivity = reach
    self.wall = wall ?? phoneWall

    // The seat first (engine.md §7.10 One account change over the iPhone's stores), all over the phone's one store of
    // session credentials.
    let tokens = KeychainTokenStore(service: keychainService, telemetry: telemetry)
    let clock = EngineClock(wall: wall ?? phoneWall, sleeper: ContinuousClock())
    let products: [(registry: Registry, bindings: [any ProductBinding])] = [
      (Roadmap.registry, [roadmapBinding]), (Gym.registry, [gymBinding]), (Journal.registry, []),
    ]
    let engines = try products.map { product in
      let telemetry = ProductTelemetry(sink: telemetry, product: product.registry.name)
      let transport = try transports.transport(for: product.registry, telemetry: telemetry)
      return try Self.engine(of: product.registry, in: stores, bindings: product.bindings, crashPoints: RoadmapFixture.faults(settings),
                             transport: transport, tokens: tokens, clock: clock, connectivity: reach, telemetry: telemetry)
    }
    replicas = try SyncReplicas(engines)
    roadmapEngine = try replicas.serving(Roadmap.registry.name)
    gymEngine = try replicas.serving(Gym.registry.name)
    journalEngine = try replicas.serving(Journal.registry.name)
    lifecycle = AppLifecycle(replicas: replicas, signals: .application, time: ApplicationBackgroundTime())
    background = BackgroundActivity(time: ApplicationBackgroundTime())
    updateTelemetryIdentity()
  }

  // The one store every build before this one kept for all three products. No service speaks its registry now, so what it
  // holds can reach none: the launch deletes it unread.
  static let storeOfAllProducts = URL.applicationSupportDirectory.appending(path: "WindmillSync", directoryHint: .isDirectory)

  static func deleteStoreOfAllProducts(at directory: URL, telemetry: any Telemetry) {
    guard FileManager.default.fileExists(atPath: directory.path) else { return }
    do { try FileManager.default.removeItem(at: directory) } catch { telemetry.failure("storage_delete", kind: "storage") }
  }

  // MARK: The account's state across every store, as the shell says it

  // Each store's last committed change: one that differs says a store moved.
  var lastChanges: [UInt64] { replicas.engines.map(\.lastChange) }

  // What no service has confirmed, in every store: entries ready to send and sent without an answer, and refused saves the
  // person has not dismissed.
  var unsentChanges: Int {
    let entries = replicas.engines.map { $0.status.ready + $0.status.sent }
    let refused = refusals.map { $0.notices.count + $0.unread }
    return (entries + refused).reduce(0, +)
  }

  // Every product's notices, as its store holds them.
  private lazy var refusals = replicas.engines.flatMap { engine in engine.servedProducts.map { engine.notices($0) } }

  // Work a sign-out with Keep left on this phone, in any store.
  var keptWork: Bool { replicas.engines.contains { $0.status.keptWork } }

  // A service refused the session: syncing waits for a sign-in again, wherever it was refused.
  var authPaused: Bool { replicas.engines.contains { $0.status.authPaused } }

  // A service needs a newer app: a 426, or a hello that names another registry or none (engine §2.4 The stop).
  var upgradeRequired: Bool { replicas.engines.contains { $0.status.upgradeRequired || $0.status.registryStop != nil } }

  // The device's network path, as the seat reports it: every store reads the one connectivity the runtime hands them.
  var online: Bool { replicas.primary.status.online }

  // One product's store on this phone, in the protected directory its registry names under the phone's `stores`, and the
  // engine over it.
  static func engine(of registry: Registry, in stores: URL, bindings: [any ProductBinding], crashPoints: CrashPoints,
                     transport: any SyncTransport, tokens: any TokenStore, clock: EngineClock, connectivity: any Connectivity,
                     telemetry: any Telemetry) throws -> SyncEngine {
    let storage = try ProtectedStorage(directory: StoreName(registry.name).directory(in: stores), telemetry: telemetry)
    let store: Store
    do {
      store = try Store(path: storage.databasePath, registry: registry, crashPoints: crashPoints, deviceHooks: deviceHooks)
    } catch {
      telemetry.failure("storage_open", kind: Store.failureKind(error) ?? "storage")
      throw error
    }

    return try SyncEngine(config: EngineConfig(appVersion: AppSettings.appVersion, surface: .ios), bindings: bindings, store: store,
                          transport: transport, tokens: tokens, forkGuard: storage.forkGuard, clock: clock, random: SystemRandom(),
                          connectivity: connectivity, telemetry: telemetry)
  }

  // Over stores made elsewhere, as the tests make them in memory.
  init(settings: AppSettings, replicas: SyncReplicas, auth: NativeAuth, revocations: any TokenStore, telemetry: any Telemetry = NoopTelemetry(),
       gymBinding: GymBinding = GymBinding(), roadmapBinding: RoadmapBinding = RoadmapBinding(), zone: any Zone = DeviceZone(),
       installation: AiInstallation? = nil, subscriptionStore: any SubscriptionStore = NoopSubscriptionStore(),
       subscriptionTransport: any SubscriptionTransport = UnconfiguredSubscriptionTransport()) throws {
    self.telemetry = telemetry
    self.gymBinding = gymBinding; self.roadmapBinding = roadmapBinding
    self.zone = zone
    connectivity = nil
    wall = SystemClock()
    self.replicas = replicas
    roadmapEngine = try replicas.serving(Roadmap.registry.name)
    gymEngine = try replicas.serving(Gym.registry.name)
    journalEngine = try replicas.serving(Journal.registry.name)
    self.settings = settings; self.auth = auth
    self.revocations = revocations
    self.installation = installation ?? AiInstallation(baseURL: settings.baseURL, credentials: KeychainInstallationCredentialStore(service: "works.windmill.tests.ai-installation." + UUID().uuidString), telemetry: telemetry)
    self.subscriptionStore = subscriptionStore
    self.subscriptionTransport = subscriptionTransport
    allowanceReader = nil
    lifecycle = AppLifecycle(replicas: replicas, signals: .application, time: ApplicationBackgroundTime())
    background = BackgroundActivity(time: ApplicationBackgroundTime())
  }

  // What every product does to its own device rows as its engine applies the service's answers: gym's coach-import
  // receipts follow a joined routine or movement, and its Live Activity record a joined workout; each product's key for a
  // row keyed by a write map's joined id, in turn, until one drops it, and roadmap's two landing notes become one (engine
  // §7.7); the result writes above; the work no entry holds, which the account's questions count: a step's words being
  // written, what was typed to Roadmap's Coach and the workouts saved for a sign-in; the words an Apply of Coach's replaced,
  // which end with the account's sign-out; and what was made signed out joined to the account's on Add (§7.10), of two
  // drafts under one key the words of both, of two sets of saved workouts every workout.
  nonisolated static let deviceHooks = DeviceHooks(
    rewriteValue: { product, key, value, type, from, to in
      WorkoutActivityRecord.rewriteDeviceValue(product, key, ImportCoachRoutineBatch.rewriteDeviceValue(product, key, value, type, from, to), type, from, to)
    },
    renameKey: { product, key, type, from, to in
      [WorkoutWalk.renameDeviceKey, RoadmapEntry.renameDeviceKey].reduce(key) { kept, rename in kept.flatMap { rename(product, $0, type, from, to) } }
    },
    mergeRow: RoadmapEntry.mergeDeviceRow, commandResultWrites: RoutineRemovalReceipt.resultWrites,
    pendingWork: RoadmapEntry.pendingWork.union(SignedOutWorkout.pendingWork), endsWithSignOut: RoadmapEntry.endsWithSignOut,
    adoptRows: { product, incoming, kept in
      RoadmapEntry.adoptDeviceRows(product, incoming, kept) ?? SignedOutWorkout.adoptDeviceRows(product, incoming, kept)
    })

  func prepareRevocation(account: String) throws -> String? {
    guard let token = replicas.tokens.token(for: account) else { return nil }
    let key = UUID().uuidString
    let data = try JSONSerialization.data(withJSONObject: ["account": account, "token": token.value])
    try revocations.save(SessionToken(String(decoding: data, as: UTF8.self)), for: key)
    return key
  }

  // Logs out every signed-out session owed it, but the one the signed-in account syncs with.
  func revokeSignedOutSessions(force: Bool = false) async {
    let online = replicas.primary.status.online
    defer { revocationOnline = online }
    guard !revoking, online, !revocations.accounts().isEmpty else { return }
    guard force || !revocationOnline || Date().timeIntervalSince(lastRevocationAttempt) >= 30 else { return }
    lastRevocationAttempt = Date()
    revoking = true
    defer { revoking = false }
    for key in revocations.accounts() {
      do {
        guard let saved = revocations.token(for: key),
              let item = try JSONSerialization.jsonObject(with: Data(saved.value.utf8)) as? [String: String],
              let account = item["account"], let value = item["token"] else { continue }
        let token = SessionToken(value)
        if try self.account() == account && replicas.tokens.token(for: account) == token { continue }
        try await auth.logout(token: token); try revocations.delete(for: key)
      } catch {}
    }
  }

  func updateTelemetryIdentity() {
    guard let telemetry = telemetry as? AppTelemetry else { return }
    do {
      let account = try account()
      telemetry.setIdentity(account: account, token: account.flatMap { replicas.tokens.token(for: $0) })
    } catch {
      telemetry.setIdentity(account: nil, token: nil)
      self.telemetry.event("auth_restore", properties: ["outcome": "failed"])
      if Store.failureKind(error) == nil { self.telemetry.failure("auth_restore", kind: "unexpected") }
    }
  }

  func storageRead<Value>(of engine: SyncEngine, _ body: (StoreTransaction) throws -> Value) throws -> Value {
    do { return try engine.store.read(body) }
    catch {
      if let kind = Store.failureKind(error) { telemetry.failure("storage_read", kind: kind, properties: ["product": engine.registry.name]) }
      throw error
    }
  }

  // The account the seat's active replica is bound to, read from the device row and the replica's: no entry is read.
  func account() throws -> String? {
    try storageRead(of: replicas.primary) { tx in
      let meta = try tx.meta(of: tx.activeReplica())
      return meta?.state == .bound ? meta?.account : nil
    }
  }
}

nonisolated struct AuthIdentity: Sendable {
  let account: String
  let token: SessionToken
  let name: String
  var email = ""
  var appleAttached = false
}

nonisolated struct AppleTicket: Sendable, Equatable {
  let secret: String
  let expiresAt: Date
}

nonisolated enum AppleAuthResponse: Sendable {
  case signedIn(AuthIdentity)
  case ticket(AppleTicket)
  case attached
}

nonisolated struct SignInMethod: Sendable, Equatable {
  let kind: String
  let email: String
  var relay = false
}

nonisolated struct AuthRefusal: Error, LocalizedError, Equatable {
  let code: String
  let message: String
  var errorDescription: String? { message }
  static let expired = AuthRefusal(code: "apple-ticket-expired", message: String(localized: "Apple's sign-in lasts 15 minutes, and this one ran out. Nothing was created."))
  static let wrongCode = AuthRefusal(code: "invalid-code", message: String(localized: "That code didn't work. Check the digits, or send a fresh one."))
  static let identityTaken = AuthRefusal(code: "identity-taken", message: String(localized: "It opens another Windmill account with its own data. Windmill doesn't merge accounts. Remove Apple there first."))
  static let offline = AuthRefusal(code: "offline", message: String(localized: "Sign-in needs a connection. Your work stays on this phone."))
  static let updateRequired = AuthRefusal(code: "upgrade-required", message: String(localized: "Update Windmill to keep syncing. Your work is saved on this phone."))
}

nonisolated struct AppFailure: Error, LocalizedError {
  let message: String
  var errorDescription: String? { message }
}

final class NativeAuth {
  let baseURL: URL?
  let telemetry: any Telemetry
  let session: URLSession
  static func nativeSession() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.httpShouldSetCookies = false; configuration.httpCookieStorage = nil
    configuration.waitsForConnectivity = false
    configuration.timeoutIntervalForRequest = 8
    configuration.timeoutIntervalForResource = 15
    return URLSession(configuration: configuration)
  }

  nonisolated static func data(for request: URLRequest, session: URLSession) async throws -> (Data, URLResponse) {
    let operation = Task { try await session.data(for: request) }
    let deadline = Task {
      try await Task.sleep(for: .seconds(session.configuration.timeoutIntervalForResource))
      operation.cancel()
    }
    defer { deadline.cancel() }
    do {
      let response = try await withTaskCancellationHandler { try await operation.value } onCancel: { operation.cancel() }
      try Task.checkCancellation()
      return response
    } catch {
      try Task.checkCancellation()
      if operation.isCancelled { throw URLError(.timedOut) }
      throw error
    }
  }
  #if DEBUG
  let fake: ModelBackend?
  init(baseURL: URL?, fake: ModelBackend? = nil, telemetry: any Telemetry = NoopTelemetry(), session: URLSession? = nil) { self.baseURL = baseURL; self.fake = fake; self.telemetry = telemetry; self.session = session ?? Self.nativeSession() }
  #else
  init(baseURL: URL?, telemetry: any Telemetry = NoopTelemetry(), session: URLSession? = nil) { self.baseURL = baseURL; self.telemetry = telemetry; self.session = session ?? Self.nativeSession() }
  #endif

  func requestCode(email: String) async throws {
    #if DEBUG
    if let fake { try modelExchange("auth_request_code") { try fake.requestCode(email: email) }; return }
    #endif
    _ = try await exchange("v1/auth/magic-link", operation: "auth_request_code", body: ["email": email, "door": "app"]) { $0 }
  }

  func verifyCode(email: String, code: String, appleTicket: AppleTicket? = nil) async throws -> AuthIdentity {
    #if DEBUG
    if let fake { return try modelExchange("auth_verify_code") { try fake.verifyCode(email: email, code: code, ticket: appleTicket) } }
    #endif
    var body = ["email": email, "code": code, "sessionTransport": "bearer"]
    if let appleTicket { body["appleTicket"] = appleTicket.secret }
    return try await exchange("v1/auth/verify-code", operation: "auth_verify_code", body: body) {
      if appleTicket != nil, $0["appleAttached"] as? Bool != true { throw URLError(.cannotParseResponse) }
      return try self.identity($0)
    }
  }

  // The mailed link holds its token behind the `#`, in the address of the web's page.
  static func linkToken(_ input: String) throws -> String {
    let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
    let token: String
    if trimmed.contains("://") {
      let link = URLComponents(string: trimmed), page = link?.fragment.flatMap { URLComponents(string: $0) }
      guard let link, ["https", "http"].contains(link.scheme),
            let value = ((page?.queryItems ?? []) + (link.queryItems ?? [])).first(where: { $0.name == "token" })?.value else {
        throw AppFailure(message: String(localized: "Paste the full sign-in link or its token."))
      }
      token = value
    } else { token = trimmed }
    guard !token.isEmpty, token.count <= 1024,
          token.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "-_".contains($0)) }) else {
      throw AppFailure(message: String(localized: "Paste the full sign-in link or its token."))
    }
    return token
  }

  func verifyLink(_ input: String) async throws -> AuthIdentity {
    let token = try Self.linkToken(input)
    return try await exchange("v1/auth/verify", operation: "auth_verify_code",
                              body: ["token": token, "sessionTransport": "bearer"]) { try self.identity($0) }
  }

  // Apple redeems an authorization code once: a sign-in replayed after a paused session sends its code no second time,
  // and the token the first redemption kept follows the sign-in on the server.
  private var sentAppleCodes: Set<String> = []

  func apple(identityToken: String, nonce: String, authorizationCode: String?, name: String, token: SessionToken? = nil) async throws -> AppleAuthResponse {
    var body = ["identityToken": identityToken, "nonce": nonce, "name": name]
    if let authorizationCode, sentAppleCodes.insert(authorizationCode).inserted { body["authorizationCode"] = authorizationCode }
    return try await exchange("v1/auth/apple/native", operation: "auth_apple", body: body, token: token) { try self.appleResponse($0, attaching: token != nil) }
  }

  func authorizeFakeApple(token: SessionToken? = nil) throws -> AppleAuthResponse {
    #if DEBUG
    if let fake { return try modelExchange("auth_apple") { try fake.apple(token: token) } }
    #endif
    throw AppFailure(message: "Simulator Apple sign-in requires the local model server.")
  }

  // Existing lineage fixtures need an already-created Apple account.
  func fakeApple() throws -> AuthIdentity {
    #if DEBUG
    if let fake { return fake.identity(email: "apple@example.com") }
    #endif
    throw AppFailure(message: "Simulator Apple sign-in requires the local model server.")
  }

  func createApple(ticket: AppleTicket) async throws -> AuthIdentity {
    #if DEBUG
    if let fake { return try modelExchange("auth_apple_create") { try fake.createApple(ticket: ticket) } }
    #endif
    return try await exchange("v1/auth/apple/create", operation: "auth_apple_create", body: ["appleTicket": ticket.secret]) {
      guard $0["created"] as? Bool == true else { throw URLError(.cannotParseResponse) }
      return try self.identity($0)
    }
  }

  func signInMethods(token: SessionToken) async throws -> [SignInMethod] {
    #if DEBUG
    if let fake { return try modelExchange("auth_methods", method: "GET") { try fake.signInMethods(token: token) } }
    #endif
    return try await exchange("v1/me", operation: "auth_methods", body: nil, token: token, method: "GET") { body in
      guard let methods = body["signInMethods"] as? [[String: Any]] else { throw URLError(.cannotParseResponse) }
      return try methods.map { item in
        guard let kind = item["kind"] as? String, let email = item["email"] as? String else { throw URLError(.cannotParseResponse) }
        return SignInMethod(kind: kind, email: email, relay: item["relay"] as? Bool ?? false)
      }
    }
  }

  func removeApple(token: SessionToken) async throws {
    #if DEBUG
    if let fake {
      do { try modelExchange("auth_apple_remove", method: "DELETE") { try fake.removeApple(token: token) } }
      catch let refusal as AuthRefusal where refusal.code == "not-found" { return }
      return
    }
    #endif
    _ = try await exchange("v1/me/sign-in-methods/apple", operation: "auth_apple_remove", body: nil, token: token, allowNotFound: true, method: "DELETE") { $0 }
  }

  // DELETE /v1/me names the signed-in user id, never a typed address, and answers when the account closes for good. A
  // session already gone answers 401: the refusal `unauthorized`, like the 409 `account-mismatch` of another account.
  func deleteAccount(_ account: String, token: SessionToken) async throws -> Date {
    #if DEBUG
    if let fake {
      if let held = fake.state.withLock({ $0.closeHeldSeconds }) { try await Task.sleep(for: .seconds(held)) }
      return try modelExchange("account_delete", method: "DELETE") { try fake.closeAccount(account, token: token) }
    }
    #endif
    return try await exchange("v1/me", operation: "account_delete", body: ["account": account], token: token, allowUnauthorized: true, method: "DELETE") { body in
      guard !body.isEmpty else { throw AuthRefusal(code: "unauthorized", message: String(localized: "Sign in again to delete your account.")) }
      guard let closes = body["closesMs"] as? NSNumber else { throw URLError(.cannotParseResponse) }
      return Date(timeIntervalSince1970: closes.doubleValue / 1000)
    }
  }

  func appleResponse(_ body: [String: Any], attaching: Bool) throws -> AppleAuthResponse {
    guard body["created"] == nil || body["created"] as? Bool == false else {
      throw AppFailure(message: String(localized: "Couldn't continue with Apple. Use email instead. Your pages stay on this phone."))
    }
    if attaching {
      guard body["attached"] as? Bool == true else { throw URLError(.cannotParseResponse) }
      return .attached
    }
    if let secret = body["appleTicket"] as? String, !secret.isEmpty, let expires = body["expiresAt"] as? NSNumber {
      return .ticket(AppleTicket(secret: secret, expiresAt: Date(timeIntervalSince1970: expires.doubleValue / 1000)))
    }
    return .signedIn(try identity(body))
  }

  #if DEBUG
  func modelExchange<Value>(_ operation: String, method: String = "POST", perform: () throws -> Value) throws -> Value {
    do { return try perform() }
    catch {
      let code = (error as? AuthRefusal)?.code ?? ""
      let status: Int? = switch code {
      case "apple-ticket-expired": 410
      case "identity-taken", "account-mismatch": 409
      case "no-account", "not-found": 404
      case "invalid-code", "unverified-email": 400
      case "unauthorized": 401
      case "upgrade-required": 426
      default: nil
      }
      let kind = code == "offline" ? "offline" : status == nil ? "unexpected" : "http"
      var properties = ["operation": operation, "method": method, "route": ["auth_methods", "auth_apple_remove", "account_delete"].contains(operation) ? "/v1/me" : "/v1/auth", "failure_kind": kind]
      if let status { properties["status"] = String(status) }
      telemetry.event("api_request_failed", properties: properties)
      if kind == "unexpected" { telemetry.failure(operation, kind: kind, properties: properties) }
      throw error
    }
  }
  #endif

  func logout(token: SessionToken) async throws {
    #if DEBUG
    if let fake { try fake.revoke(token); return }
    #endif
    _ = try await exchange("v1/auth/logout", operation: "auth_logout", body: nil, token: token, allowUnauthorized: true) { $0 }
  }

  func identity(_ body: [String: Any]) throws -> AuthIdentity {
    guard let user = body["user"] as? [String: Any], let id = user["id"] as? String,
          let token = body["session"] as? String, !token.isEmpty else {
      throw AppFailure(message: String(localized: "Sign-in did not finish. Your pages are still on this phone."))
    }
    return AuthIdentity(account: id, token: SessionToken(token), name: (user["name"] as? String)?.nilIfEmpty ?? (user["email"] as? String)?.nilIfEmpty ?? "", email: user["email"] as? String ?? "", appleAttached: body["appleAttached"] as? Bool ?? false)
  }

  func exchange<T>(_ path: String, operation: String, body: [String: String]?, token: SessionToken? = nil,
                   allowUnauthorized: Bool = false, allowNotFound: Bool = false, method: String = "POST", decode: ([String: Any]) throws -> T) async throws -> T {
    let start = ContinuousClock.now
    var kind = "encode"
    var status: Int?
    do {
      guard let baseURL else { kind = "offline"; throw AppFailure(message: String(localized: "Backup is not connected in this build. Your pages are saved on this phone.")) }
      var request = URLRequest(url: baseURL.appending(path: path))
      request.httpMethod = method
      if let body { request.setValue("application/json", forHTTPHeaderField: "Content-Type"); request.httpBody = try JSONSerialization.data(withJSONObject: body) }
      if let token { request.setValue("Bearer " + token.value, forHTTPHeaderField: "Authorization") }
      kind = "transport"
      let (data, response) = try await Self.data(for: request, session: session)
      guard let response = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
      status = response.statusCode
      if response.statusCode == 204 || (allowUnauthorized && response.statusCode == 401) || (allowNotFound && response.statusCode == 404) {
        kind = response.statusCode == 204 ? "decode" : "http"
        return try decode([:])
      }
      guard (200..<300).contains(response.statusCode) else {
        kind = "http"
        let refusal = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        let code = refusal["code"] as? String ?? ""
        if code == "apple-ticket-expired" { throw AuthRefusal.expired }
        if code == "identity-taken" { throw AuthRefusal.identityTaken }
        if code == "no-account" { throw AuthRefusal(code: code, message: String(localized: "No account at this email")) }
        if response.statusCode == 426 { throw AuthRefusal.updateRequired }
        if path == "v1/auth/verify-code", [400, 401, 422].contains(response.statusCode) { throw AuthRefusal.wrongCode }
        if let message = refusal["error"] as? String, !message.isEmpty {
          let detail = refusal["detail"] as? String ?? ""
          throw AuthRefusal(code: code, message: message + (detail.isEmpty ? "" : ". " + detail))
        }
        throw AppFailure(message: String(localized: "Can't complete sign-in right now. Your writing is still on this phone."))
      }
      kind = "decode"
      guard let result = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw URLError(.cannotParseResponse) }
      return try decode(result)
    } catch {
      if error is CancellationError { throw error }
      if let failure = error as? URLError {
        if failure.code == .cancelled { throw error }
        if [.notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .networkConnectionLost].contains(failure.code) { kind = "offline" }
        if failure.code == .timedOut { kind = "timeout" }
        if [.secureConnectionFailed, .serverCertificateHasBadDate, .serverCertificateUntrusted, .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid, .clientCertificateRejected, .clientCertificateRequired].contains(failure.code) { kind = "tls" }
      }
      let elapsed = start.duration(to: .now).components
      let ms = elapsed.seconds * 1_000 + elapsed.attoseconds / 1_000_000_000_000_000
      var properties = ["method": method, "route": path.hasPrefix("v1/me") ? "/v1/me" : "/v1/auth", "operation": operation, "failure_kind": kind]
      if let status { properties["status"] = String(status) }
      telemetry.event("api_request_failed", properties: properties, durationMs: ms)
      if kind != "offline" && !ExpectedStatuses.contains(status) {
        telemetry.failure(operation, kind: kind, properties: properties, durationMs: ms)
      }
      throw error
    }
  }

}

extension String {
  var nilIfEmpty: String? { isEmpty ? nil : self }
}
