import Foundation
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import SyncTesting
import Testing

// Where each product's replica lives on the phone: a directory and doors named by its registry; and the three products'
// stores side by side, each over files of its own and its own service, under the phone's one session credential.
struct StoreNameTests {
  // A hello served as `account` that holds nothing in any of the registry's products.
  private static func signedIn(as account: String, registry: Registry) -> JSON {
    let holds = JSON.Object(uniqueKeysWithValues: registry.products.map { ($0.name, JSON.bool(false)) })
    return [
      "serverTime": 1_700_000_000_000, "epoch": "ep-1", "as": .string(account), "schema": JSON(registry.version),
      "minSchema": JSON(registry.minVersion), "registry": .string(registry.name), "holdsRecords": .object(holds),
    ]
  }

  @Test func aStoresDirectoryAndDoorsAreNamedByItsRegistry() throws {
    let stores = URL(filePath: "/phone/Library/Application Support/WindmillStores", directoryHint: .isDirectory)
    let server = try #require(URL(string: "https://windmill.test"))
    let roadmap = try StoreName("roadmap")

    #expect(roadmap.directory(in: stores).path == "/phone/Library/Application Support/WindmillStores/roadmap")
    #expect(roadmap.doorBase(server).absoluteString == "https://windmill.test/roadmap")
    #expect("\(roadmap)" == "roadmap")

    let refusal = #expect(throws: StoreNameError.self) { try StoreName("../roadmap") }
    #expect(refusal?.description
      == "\"../roadmap\" names no store: it starts with a lowercase letter, then has only lowercase letters, digits and dashes")
  }

  @Test func theThreeProductsRunSideBySideOverFilesOfTheirOwn() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: "StoreNameTests-\(UUID().uuidString)", directoryHint: .isDirectory)
    defer { try? FileManager.default.removeItem(at: root) }
    let registries = [Roadmap.registry, Gym.registry, Journal.registry]
    let transports = registries.map { _ in ScriptedTransport() }
    let tokens = InMemoryTokenStore()

    let engines = try zip(registries, transports).map { registry, transport in
      let storage = try ProtectedStorage(directory: StoreName(registry.name).directory(in: root))
      return try SyncEngine(
        config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false),
        store: try Store(path: storage.databasePath, registry: registry), transport: transport, tokens: tokens,
        forkGuard: storage.forkGuard, clock: SimClock(wallMs: 1_700_000_000_000).engineClock, random: SeededRandomSource(seed: 1),
        connectivity: SwitchedConnectivity())
    }
    for (registry, transport) in zip(registries, transports) {
      transport.willAnswerHello(200, Self.signedIn(as: "A", registry: registry))
    }
    let replicas = try SyncReplicas(engines)
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(signIn.isComplete)
    #expect(try engines.map { try $0.signedInAccount() } == ["A", "A", "A"])
    #expect(tokens.token(for: "A") == SessionToken("token-1"))
    #expect(transports.map(\.calls) == Array(repeating: [.hello(token: SessionToken("token-1"))], count: 3))
    #expect(try ["roadmap", "gym", "journal"].map { try replicas.serving($0).registry.name } == ["roadmap", "gym", "journal"])

    let files = try FileManager.default.subpathsOfDirectory(atPath: root.path).filter { !$0.hasSuffix("-wal") && !$0.hasSuffix("-shm") }
    #expect(files.sorted() == [
      "gym", "gym/fork-guard", "gym/sync.sqlite", "journal", "journal/fork-guard", "journal/sync.sqlite", "roadmap",
      "roadmap/fork-guard", "roadmap/sync.sqlite",
    ])
  }
}
