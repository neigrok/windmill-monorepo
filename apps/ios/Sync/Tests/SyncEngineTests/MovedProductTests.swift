import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncStore
import SyncTesting
import Testing

// engine.md §2.4 Moving a product, on the shared replica once a product moved to rails of its own: the shared composition
// keeps composing the product (the probe and the shelf here, as windmill composes gym, journal and roadmap), the replica
// serves the rest, and what it held of the moved product stays readable. The phone moves when its build does: the same
// store, opened first serving every product (`shared`), then serving the probe alone (`own`). A withholding server's
// answers are scripted, as the model server cannot withhold a product.
struct MovedProductTests {
  static let shared = try! Registry(name: "shared", composing: [Rig.probe, Self.shelf(atVersionOf: Rig.probe)])
  static let list = Gesture(changes: [.create("list", id: .given("l_abcd"), [:])], gestureId: "g-list")
  static let card = Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g-card")

  static func shelf(atVersionOf registry: Registry) throws -> Registry {
    var document = try Rig.shelf.json.asObject()
    document["version"] = JSON(registry.version)
    document["minVersion"] = JSON(registry.minVersion)
    return try Registry(json: .object(document))
  }

  // The store `rig` holds, opened again by a build whose replica serves `carried`.
  static func reopened(_ rig: Rig, serving carried: Set<String>, telemetry: any Telemetry = NoopTelemetry()) throws -> SyncEngine {
    try Rig.engine(over: rig.store, clock: rig.clock, random: rig.random, transport: rig.transport, tokens: rig.tokens,
                   forkGuard: rig.forkGuard, connectivity: rig.connectivity, slicing: rig.slicing, carried: carried, drivesLoops: false,
                   bindings: [], events: rig.events, telemetry: telemetry)
  }

  // none: the replica that served both subscribes the probe alone once it serves the probe alone, and its first reconcile
  // lets the shelf's scope go; beside the shelf's rails each product is served once, by the replica that serves it.
  @Test func aReplicaServingTheRestSubscribesTheRestBesideTheMovedProductsRails() throws {
    let rig = try Rig(account: "A", registry: Self.shared)
    #expect(rig.engine.servedProducts == ["probe", "shelf"])
    #expect(try rig.engine.core.reconcileSubscriptions().sorted { $0.description < $1.description } == [Rig.scope, .product("shelf")])

    let own = try Self.reopened(rig, serving: ["probe"])
    #expect(own.servedProducts == ["probe"])
    #expect(try own.core.reconcileSubscriptions() == [Rig.scope])
    #expect(own.registry.products.map(\.name) == ["probe", "shelf"])

    let rails = try Rig(registry: Rig.shelf.composed(atVersionOf: ["version": 17]))
    let replicas = try SyncReplicas([own, rails.engine])
    #expect(try replicas.serving("probe") === own)
    #expect(try replicas.serving("shelf") === rails.engine)
    #expect(throws: ReplicasError.servedTwice(product: "shelf", first: "shared", second: "shelf")) {
      try SyncReplicas([rig.engine, rails.engine])
    }
  }

  // A sign-in is judged by the products the replica serves: a hello saying the account holds records in both asks only
  // about the probe's signed-out work, and the holdings it tallies are the probe's. The shelf's work left from `shared`
  // joins the account as the lineage rule joins work of a product the account holds nothing of.
  @Test func aSignInAsksOnlyAboutTheProductsTheReplicaServes() async throws {
    let rig = try Rig(registry: Self.shared, freshHelloFallback: false)
    rig.random.queue(raw: .max, count: 8)
    try rig.commit(Self.card)
    try rig.commit(Self.list, in: .product("shelf"))

    let own = try Self.reopened(rig, serving: ["probe"])
    rig.transport.willAnswerHello(200, [
      "serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": "A", "schema": JSON(Self.shared.version),
      "minSchema": JSON(Self.shared.minVersion), "holdsRecords": ["probe": true, "shelf": true],
      "holdings": ["probe": ["count": 3, "lastWrittenAt": 900], "shelf": ["count": 5, "lastWrittenAt": 800]],
    ])
    let replicas = SyncReplicas(own)
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(signIn.decisions.map(\.product) == ["probe"])
    #expect(replicas.holdings(of: "A") == ["probe": HelloResponse.Holding(count: 3, lastWrittenAt: 900)])
  }

  // pending: a shelf write queued while the replica served both is still sent once it serves the probe alone; the server
  // that withholds the shelf refuses it, and the refusal is a notice the replica reads, as it reads it after a relaunch,
  // with no failure to read the store filed.
  @Test func aMovedProductsQueuedWriteIsRefusedIntoANoticeThatStillReads() async throws {
    let rig = try Rig(account: "A", registry: Self.shared)
    rig.random.queue(raw: .max, count: 4)
    try rig.commit(Self.list, in: .product("shelf"))

    let recorder = TelemetryTests.Recorder()
    let own = try Self.reopened(rig, serving: ["probe"], telemetry: recorder)
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.refused(1, "not-found")]))
    #expect(await own.sender.step() == .again)
    #expect(rig.transport.pushes.map { $0.intents.map(\.scope) } == [[.product("shelf")]])

    #expect(try own.currentNotices("shelf").map(\.code) == [.notFound])
    let relaunched = try Self.reopened(rig, serving: ["probe"], telemetry: recorder)
    #expect(try relaunched.currentNotices("shelf").map(\.code) == [.notFound])
    #expect(rig.store.unreadAtOpen == 0)
    #expect(recorder.failures == [])
  }

  // kept: a shelf notice the replica kept while it served both still reads once it serves the probe alone, after every
  // relaunch, with no failure to read the store filed.
  @MainActor @Test func aMovedProductsKeptNoticeStillReads() async throws {
    let rig = try Rig(account: "A", registry: Self.shared)
    rig.random.queue(raw: .max, count: 4)
    try rig.commit(Self.list, in: .product("shelf"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.refused(1, "invalid")]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(try rig.engine.currentNotices("shelf").map(\.code) == [.invalid])

    let recorder = TelemetryTests.Recorder()
    let own = try Self.reopened(rig, serving: ["probe"], telemetry: recorder)
    let view = own.notices("shelf")
    await own.settle()

    #expect(try own.currentNotices("shelf").map(\.code) == [.invalid])
    #expect(view.notices.map(\.code) == [.invalid])
    #expect(recorder.failures == [])
  }
}
