import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncStore
import SyncTesting
import Synchronization
import Testing

// The one handling of every hello. §2.4 Product rails on an engine over the probe composed at version 17, which names its
// composition in hello: the wait for a hello that names it, the stop a hello naming another sets, its retry on the prober's
// ladder and at a reconnect or a return to the foreground, its single filing, and the hello that clears it. Below 17, a
// foreground that leaves the unreachable ladder as it was, a store failure that is no server out of reach, and the 401
// pause under the token the hello went with.
struct HelloTests {
  static func hello(composition: String?, as account: String? = "A", minSchema: Int = 17) -> JSON {
    var body: JSON.Object = ["serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": account.map(JSON.string) ?? .null, "schema": 17,
                             "minSchema": JSON(minSchema)]
    body["composition"] = composition.map(JSON.string)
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

  @MainActor @Test func aHelloNamingAnotherCompositionStopsTheWholeStoreAndTakesNothingOfIt() async throws {
    let telemetry = TelemetryTests.Recorder()
    let rig = try Rig(account: "A", registry: Rig.probe.composed(atVersionOf: ["version": 17]), telemetry: telemetry, freshHelloFallback: false)
    try rig.commit(Self.card)
    let before = try rig.meta()

    rig.transport.willAnswerHello(200, Self.hello(composition: "roadmap", as: "B"))
    await rig.engine.start()
    await rig.engine.settle()

    #expect(rig.engine.status.compositionStop == .compositionMismatch(expected: "probe", served: "roadmap"))
    #expect(await rig.engine.sender.step() == .idle)
    #expect(await rig.engine.puller.step() == .idle)
    #expect(await rig.engine.live.step() == .idle)
    #expect(rig.transport.calls == [.hello(token: SessionToken("token-1"))])
    #expect(try rig.meta() == before)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(await Self.filed(telemetry, by: rig) == [
      TelemetryTests.Recorded(name: "sync_composition", kind: "composition-mismatch", properties: ["served": "roadmap"], durationMs: nil),
    ])
  }

  // The stop is asked again on the prober's ladder, filed once however many hellos keep it, and the ladder starts afresh at
  // a reconnect; the hello that names the composition clears it, and what waited is sent.
  @MainActor @Test func aStopIsAskedAgainOnTheLadderFiledOnceAndClearedByAHelloThatNamesTheComposition() async throws {
    let telemetry = TelemetryTests.Recorder()
    let rig = try Rig(account: "A", registry: Rig.probe.composed(atVersionOf: ["version": 17]), telemetry: telemetry, freshHelloFallback: false)
    try rig.commit(Self.card)
    rig.random.queue(raw: .max, count: 4)
    rig.transport.willAnswerHello(200, Self.hello(composition: nil))
    await rig.engine.start()

    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))
    rig.clock.advance(ms: 1_000)
    rig.transport.willAnswerHello(200, Self.hello(composition: "roadmap"))
    #expect(await rig.engine.prober.step() == .again)
    #expect(await rig.engine.prober.step() == .wait(ms: 2_000))
    await rig.engine.settle()
    #expect(rig.engine.status.compositionStop == .compositionMismatch(expected: "probe", served: "roadmap"))

    rig.connectivity.set(online: false)
    rig.connectivity.set(online: true)
    rig.transport.willAnswerHello(200, Self.hello(composition: "probe"))
    #expect(await rig.engine.prober.step() == .again)
    #expect(await rig.engine.prober.step() == .idle)
    await rig.engine.settle()
    #expect(rig.engine.status.compositionStop == nil)

    rig.transport.willAnswerHello(200, Self.hello(composition: "probe"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(try rig.outbox() == ["g1/0 acked 1"])
    #expect(await Self.filed(telemetry, by: rig) == [TelemetryTests.Recorded(name: "sync_composition", kind: "composition-missing", properties: [:], durationMs: nil)])
  }

  // From an engine start a store at 17 waits for a hello that names its composition: one of any other status keeps the
  // wait, and no stop shows; a return to the foreground asks again at once, and its answer ends the wait.
  @MainActor @Test func aStoreAtSeventeenSendsNothingButHelloUntilOneNamesItsComposition() async throws {
    let rig = try Rig(account: "A", registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    try rig.commit(Self.card)
    rig.random.queue(raw: .max, count: 1)
    rig.transport.willAnswerHello(502)
    await rig.engine.start()
    await rig.engine.settle()

    #expect(rig.engine.status.compositionStop == nil)
    #expect(await rig.engine.sender.step() == .idle)
    #expect(await rig.engine.puller.step() == .idle)
    #expect(await rig.engine.prober.step() == .wait(ms: 1_000))

    try rig.engine.leave()
    rig.engine.foreground()
    rig.transport.willAnswerHello(200, Self.hello(composition: "probe"))
    #expect(await rig.engine.prober.step() == .again)
    rig.transport.willAnswerHello(200, Self.hello(composition: "probe"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(rig.transport.calls.count == 4)
    #expect(try rig.outbox() == ["g1/0 acked 1"])
  }

  // A `200` that names the composition clears a stop even when its `minSchema` requires an upgrade, which then holds the
  // store as an upgrade does.
  @MainActor @Test func aHelloNamingTheCompositionClearsTheStopEvenAsItRequiresAnUpgrade() async throws {
    let rig = try Rig(account: "A", registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rig.transport.willAnswerHello(200, Self.hello(composition: nil))
    await rig.engine.start()
    #expect(rig.engine.compositionStop == .compositionMissing(expected: "probe"))

    rig.transport.willAnswerHello(200, Self.hello(composition: "probe", minSchema: 18))
    let answer = try await rig.engine.hello(token: SessionToken("token-1"))

    guard case .upgrade = answer else {
      Issue.record("a hello whose minSchema is above the registry's answered \(answer)")
      return
    }
    #expect(rig.engine.compositionStop == nil)
    #expect(rig.engine.core.upgradeRequired)
  }

  // Below 17 nothing holds the store, so a return to the foreground leaves an unreachable server's ladder as it stood: the
  // next hello waits its turn.
  @Test func aForegroundLeavesTheLadderOfAnUnreachableServerToAStoreNotHeld() async throws {
    let rig = try Rig()
    #expect(!rig.engine.registry.helloNamesComposition)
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
    }, freshHelloFallback: false)
    let holds = JSON.Object(uniqueKeysWithValues: Rig.probe.products.map { ($0.name, JSON.bool(false)) })
    rig.transport.willAnswerHello(200, .object(["serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": "A", "schema": JSON(Rig.probe.version),
                                                "minSchema": JSON(Rig.probe.minVersion), "holdsRecords": .object(holds)]))
    failing.withLock { $0 = true }

    let failure = await #expect(throws: RigError.self) { try await rig.engine.signIn(account: "A", token: SessionToken("token-1")) }

    #expect(failure?.description == "disk full")
    #expect(try rig.engine.pendingSignIn() == "A")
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
