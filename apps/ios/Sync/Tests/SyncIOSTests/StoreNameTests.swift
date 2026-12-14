import Foundation
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import SyncTesting
import Testing

// Where each replica lives on the phone: the shared composition's under every name the app has used, a rails one's under
// names of its own, its store beside the shared one's; and the shared replica beside the probe's, each over files, a lock
// and a Keychain service of its own.
struct StoreNameTests {
  // A hello served as `account` that holds nothing in any of the registry's products.
  private static func signedIn(as account: String, registry: Registry) -> JSON {
    let holds = JSON.Object(uniqueKeysWithValues: registry.products.map { ($0.name, JSON.bool(false)) })
    return .object(["serverTime": 1_700_000_000_000, "epoch": "ep-1", "as": .string(account), "schema": JSON(registry.version),
                    "minSchema": JSON(registry.minVersion), "holdsRecords": .object(holds)])
  }

  @Test func theSharedReplicaKeepsTheAppsNamesAndARailsOneTakesItsOwn() throws {
    let shared = URL(filePath: "/phone/Library/Application Support/WindmillSync", directoryHint: .isDirectory)
    let server = try #require(URL(string: "https://windmill.test"))
    let rails = try StoreName(rails: "roadmap")

    #expect(StoreName.shared.directory(beside: shared).path == "/phone/Library/Application Support/WindmillSync")
    #expect(StoreName.shared.keychainService(base: "works.windmill.app") == "works.windmill.app")
    #expect(StoreName.shared.doorBase(server).absoluteString == "https://windmill.test")

    #expect(rails.directory(beside: shared).path == "/phone/Library/Application Support/WindmillSync.rails.roadmap")
    #expect(rails.keychainService(base: "works.windmill.app") == "works.windmill.app.rails.roadmap")
    #expect(rails.doorBase(server).absoluteString == "https://windmill.test/roadmap")

    let refusal = #expect(throws: StoreNameError.self) { try StoreName(rails: "../roadmap") }
    #expect(refusal?.description
      == "\"../roadmap\" is no rails name: it starts with a lowercase letter, then has only lowercase letters, digits and dashes")
  }

  @Test func theSharedReplicaAndTheProbesRunSideBySideOverFilesOfTheirOwn() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: "StoreNameTests-\(UUID().uuidString)", directoryHint: .isDirectory)
    defer { try? FileManager.default.removeItem(at: root) }
    let probe = try Corpus.probeRegistry()

    let sharedDirectory = root.appending(path: "WindmillSync", directoryHint: .isDirectory)
    let sharedStorage = try ProtectedStorage(directory: StoreName.shared.directory(beside: sharedDirectory))
    let sharedTransport = ScriptedTransport()
    let sharedTokens = InMemoryTokenStore()
    let shared = try SyncEngine(
      config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false),
      store: try Store(path: sharedStorage.databasePath, registry: SyncSchema.registry), transport: sharedTransport, tokens: sharedTokens,
      forkGuard: sharedStorage.forkGuard, clock: SimClock(wallMs: 1_700_000_000_000).engineClock, random: SeededRandomSource(seed: 1),
      connectivity: SwitchedConnectivity())

    let probeStorage = try ProtectedStorage(directory: try StoreName(rails: "probe").directory(beside: sharedDirectory))
    let probeTransport = ScriptedTransport()
    let probeTokens = InMemoryTokenStore()
    let rails = try SyncEngine(
      config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false),
      store: try Store(path: probeStorage.databasePath, registry: probe), transport: probeTransport, tokens: probeTokens,
      forkGuard: probeStorage.forkGuard, clock: SimClock(wallMs: 1_700_000_000_000).engineClock, random: SeededRandomSource(seed: 2),
      connectivity: SwitchedConnectivity())

    sharedTransport.willAnswerHello(200, Self.signedIn(as: "A", registry: SyncSchema.registry))
    probeTransport.willAnswerHello(200, Self.signedIn(as: "A", registry: probe))
    let replicas = try SyncReplicas([shared, rails])
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(signIn.isComplete)
    #expect(try [shared.signedInAccount(), rails.signedInAccount()] == ["A", "A"])
    #expect([sharedTokens.token(for: "A"), probeTokens.token(for: "A")] == [SessionToken("token-1"), SessionToken("token-1")])
    #expect(sharedTransport.calls == [.hello(token: SessionToken("token-1"))])
    #expect(probeTransport.calls == [.hello(token: SessionToken("token-1"))])
    #expect(try shared.activeReplica() != rails.activeReplica())
    #expect(try replicas.serving("gym") === shared)
    #expect(try replicas.serving("probe") === rails)

    let files = try FileManager.default.subpathsOfDirectory(atPath: root.path).filter { !$0.hasSuffix("-wal") && !$0.hasSuffix("-shm") }.sorted()
    #expect(files == [
      "WindmillSync", "WindmillSync.rails.probe", "WindmillSync.rails.probe/fork-guard", "WindmillSync.rails.probe/sync.sqlite",
      "WindmillSync/fork-guard", "WindmillSync/sync.sqlite",
    ])

    // A launch that clears the shared store's directory, as a scenario's does, leaves the probe's store where it was.
    try FileManager.default.removeItem(at: sharedDirectory)
    let left = try FileManager.default.subpathsOfDirectory(atPath: root.path).filter { !$0.hasSuffix("-wal") && !$0.hasSuffix("-shm") }.sorted()
    #expect(left == ["WindmillSync.rails.probe", "WindmillSync.rails.probe/fork-guard", "WindmillSync.rails.probe/sync.sqlite"])
  }
}
