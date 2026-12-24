import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncStore
import SyncTesting
import Synchronization
import Testing

// The one handling of every hello. §2.4 One registry a product on one store: the wait for a hello that names its registry,
// the stop a hello naming another sets, its retry on the prober's ladder and at a reconnect or a return to the foreground,
// its single filing, and the hello that clears it. Then a foreground that leaves the unreachable ladder as it was, a store
// failure that is no server out of reach, and the 401 pause under the token the hello went with.
struct HelloTests {
  static func hello(registry: String?, as account: String? = "A", minSchema: Int = Rig.probe.minVersion) -> JSON {
    var body: JSON.Object = ["serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": account.map(JSON.string) ?? .null,
                             "schema": JSON(Rig.probe.version), "minSchema": JSON(minSchema)]
    body["registry"] = registry.map(JSON.string)
    return .object(body)
  }

  private static let card = Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1")

  // The failures the engine's bounded telemetry has handed its sink by now.
  private static func filed(_ recorder: TelemetryTests.Recorder, by rig: Rig) async -> [TelemetryTests.Recorded] {
    if let bounded = rig.engine.core.telemetry as? BoundedTelemetry {
      await withCheckedContinuation { continuation in bounded.worker.async { continuation.resume() } }
    }
    return recorder.failures
  }

  @MainActor @Test func aHelloNamingAnotherRegistryStopsTheWholeStoreAndTakesNothingOfIt() async throws {
    let telemetry = TelemetryTests.Recorder()
    let rig = try Rig(account: "A", telemetry: telemetry, isNamed: false)
    try rig.commit(Self.card)
    let before = try rig.meta()

    rig.transport.willAnswerHello(200, Self.hello(registry: "roadmap", as: "B"))
    await rig.engine.start()
    await rig.engine.settle()

    #expect(rig.engine.status.registryStop == .registryMismatch(expected: "probe", served: "roadmap"))
    #expect(await rig.engine.sender.step() == .idle)
    #expect(await rig.engine.puller.step() == .idle)
    #expect(await rig.engine.live.step() == .idle)
    #expect(rig.transport.calls == [.hello(token: SessionToken("token-1"))])
    #expect(try rig.meta() == before)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(await Self.filed(telemetry, by: rig) == [
      TelemetryTests.Recorded(name: "sync_registry", kind: "registry-mismatch", properties: ["served": "roadmap"], durationMs: nil),
    ])
  }

  // The stop is asked again on the prober's ladder, filed once however many hellos keep it, and the ladder starts afresh at
  // a reconnect; the hello that names the registry clears it, and what waited is sent.
  @MainActor @Test func aStopIsAskedAgainOnTheLadderFiledOnceAndClearedByAHelloThatNamesTheRegistry() async throws {
    let telemetry = TelemetryTests.Recorder()
    let rig = try Rig(account: "A", telemetry: telemetry, isNamed: false)
    try rig.commit(Self.card)
    rig.random.queue(raw: .max, count: 4)
    rig.transport.willAnswerHello(200, Self.hello(registry: nil))
    await rig.engine.start()

    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))
    rig.clock.advance(ms: 1_000)
    rig.transport.willAnswerHello(200, Self.hello(registry: "roadmap"))
    #expect(await rig.engine.prober.step() == .again)
    #expect(await rig.engine.prober.step() == .wait(ms: 2_000))
    await rig.engine.settle()
    #expect(rig.engine.status.registryStop == .registryMismatch(expected: "probe", served: "roadmap"))

    rig.connectivity.set(online: false)
    rig.connectivity.set(online: true)
    rig.transport.willAnswerHello(200, Self.hello(registry: "probe"))
    #expect(await rig.engine.prober.step() == .again)
    #expect(await rig.engine.prober.step() == .idle)
    await rig.engine.settle()
    #expect(rig.engine.status.registryStop == nil)

    rig.transport.willAnswerHello(200, Self.hello(registry: "probe"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(try rig.outbox() == ["g1/0 acked 1"])
    #expect(await Self.filed(telemetry, by: rig) == [TelemetryTests.Recorded(name: "sync_registry", kind: "registry-missing", properties: [:], durationMs: nil)])
  }

  // From an engine start a store waits for a hello that names its registry: one of any other status keeps the
  // wait, and no stop shows; a return to the foreground asks again at once, and its answer ends the wait.
  @MainActor @Test func aStoreSendsNothingButHelloUntilOneNamesItsRegistry() async throws {
    let rig = try Rig(account: "A", isNamed: false)
    try rig.commit(Self.card)
    rig.random.queue(raw: .max, count: 1)
    rig.transport.willAnswerHello(502)
    await rig.engine.start()
    await rig.engine.settle()

    #expect(rig.engine.status.registryStop == nil)
    #expect(await rig.engine.sender.step() == .idle)
    #expect(await rig.engine.puller.step() == .idle)
    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))

    try rig.engine.leave()
    rig.engine.foreground()
    rig.transport.willAnswerHello(200, Self.hello(registry: "probe"))
    #expect(await rig.engine.prober.step() == .again)
    rig.transport.willAnswerHello(200, Self.hello(registry: "probe"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(rig.transport.calls.count == 4)
    #expect(try rig.outbox() == ["g1/0 acked 1"])
  }

  // A hello refused under the token of the last session names no registry, so the store stays held. The account's new token
  // asks again at once, not at the ladder's turn.
  @Test func aStoreStillHeldAsksAgainAtOnceUnderTheAccountsNewToken() async throws {
    let rig = try Rig(account: "A", isNamed: false)
    rig.random.queue(raw: .max, count: 2)
    rig.transport.willAnswerHello(401)
    await rig.engine.start()
    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))

    rig.tokens.save(SessionToken("token-2"), for: "A")
    try rig.engine.reauthenticate()
    rig.transport.willAnswerHello(200, Self.hello(registry: "probe"))

    #expect(await rig.engine.prober.step() == .again)
    #expect(await rig.engine.prober.step() == .idle)
    #expect(rig.transport.calls == [.hello(token: SessionToken("token-1")), .hello(token: SessionToken("token-2"))])
  }

  // A `200` that names the registry clears a stop even when its `minSchema` requires an upgrade, which then holds the
  // store as an upgrade does.
  @MainActor @Test func aHelloNamingTheRegistryClearsTheStopEvenAsItRequiresAnUpgrade() async throws {
    let rig = try Rig(account: "A", isNamed: false)
    rig.transport.willAnswerHello(200, Self.hello(registry: nil))
    await rig.engine.start()
    #expect(rig.engine.registryStop == .registryMissing(expected: "probe"))

    rig.transport.willAnswerHello(200, Self.hello(registry: "probe", minSchema: Rig.probe.version + 1))
    let answer = try await rig.engine.hello(token: SessionToken("token-1"))

    guard case .upgrade = answer else {
      Issue.record("a hello whose minSchema is above the registry's answered \(answer)")
      return
    }
    #expect(rig.engine.registryStop == nil)
    #expect(rig.engine.core.upgradeRequired)
  }

  // A store whose registry was named is not held, so a return to the foreground leaves an unreachable server's ladder as it
  // stood: the next hello waits its turn.
  @Test func aForegroundLeavesTheLadderOfAnUnreachableServerToAStoreNotHeld() async throws {
    let rig = try Rig()
    rig.random.queue(raw: .max, count: 4)
    rig.transport.willAnswerHello(502)
    _ = try await rig.engine.hello(token: nil)
    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))

    try rig.engine.leave()
    rig.engine.foreground()

    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))
    #expect(rig.transport.calls == [.hello(token: nil)])
  }

  // A hello the store cannot take fails the sign-in with the store's own failure, never as a server out of reach, and
  // leaves it pending.
  @Test func aHelloTheStoreCannotTakeFailsTheSignInWithTheStoresFailure() async throws {
    let failing = Mutex(false)
    let rig = try Rig(crashPoints: CrashPoints { point in
      if point == .beforeCommit(.offset), failing.withLock({ $0 }) { throw RigError("disk full") }
    }, isNamed: false)
    let holds = JSON.Object(uniqueKeysWithValues: Rig.probe.products.map { ($0.name, JSON.bool(false)) })
    rig.transport.willAnswerHello(200, .object(["serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": "A", "schema": JSON(Rig.probe.version),
                                                "minSchema": JSON(Rig.probe.minVersion), "registry": "probe", "holdsRecords": .object(holds)]))
    failing.withLock { $0 = true }

    let failure = await #expect(throws: RigError.self) { try await rig.replicas.signIn(account: "A", token: SessionToken("token-1")) }

    #expect(failure?.description == "disk full")
    #expect(try rig.pendingSignIn() == "A")
  }

  // A 401 hello pauses the account's replica only under the token the account holds now: one sent under a token since
  // replaced pauses nothing.
  @Test func a401HelloPausesOnlyUnderTheAccountsCurrentToken() async throws {
    let rig = try Rig(account: "A")

    rig.transport.willAnswerHello(401, Rig.failure("unauthenticated", as: nil))
    let replaced = try await rig.engine.hello(token: SessionToken("token-0"))
    #expect(try !rig.meta().authPaused)

    rig.transport.willAnswerHello(401, Rig.failure("unauthenticated", as: nil))
    let current = try await rig.engine.hello(token: SessionToken("token-1"))
    #expect(try rig.meta().authPaused)

    guard case .unnamed = replaced, case .unnamed = current else {
      Issue.record("a 401 hello answered \(replaced) and \(current)")
      return
    }
  }
}
