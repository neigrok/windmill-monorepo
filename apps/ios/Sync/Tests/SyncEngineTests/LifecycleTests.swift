import Foundation
import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncModelServer
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Synchronization
import Testing

// The replica lifecycle through the engine's own calls (design §11 M8): engine start and the fork guard, every row of
// §8.2, the corpus's lineage vectors, the sign-in session and its decisions, the sign-out session with its bounded flush
// and the sender's hold, dormant replicas, two devices meeting at a sign-in, and a kill at every step of each.

struct LifecycleTests {
  // MARK: Engine start (§7.3, §7.11)

  @Test func aRelaunchReleasesEveryHoldWithNoUndo() throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], hold: true, gestureId: "g1"))
    let relaunched = try rig.relaunch()
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try relaunched.cancelHeld("g1") == false)
  }

  // A first launch mints the guard and re-identifies nothing; a copy that differs re-identifies every replica, and the
  // instance's new actor stamps what it commits next.
  @Test func theForkGuardIsKeptAtFirstStartAndACopyThatDiffersReidentifies() throws {
    let rig = try Rig(account: "A")
    let replica = try rig.meta().replica
    let kept = try rig.store.read { try $0.deviceMeta()?.meta.forkGuard }
    #expect(kept != nil)
    #expect(rig.forkGuard.load() == kept)
    let first = try rig.commit(Gesture(changes: [Rig.card("card0001", "One")])).stamp.actor
    _ = try rig.relaunch()
    #expect(try rig.meta().replica == replica)
    rig.forkGuard.save("fg_of-the-device-this-was-cloned-from")
    let relaunched = try rig.relaunch()
    #expect(try rig.meta().replica != replica)
    #expect(rig.forkGuard.load() == (try rig.store.read { try $0.deviceMeta()?.meta.forkGuard }))
    #expect(rig.forkGuard.load() != kept)
    guard case .committed(let receipt) = try relaunched.commit(Rig.scope, Gesture(changes: [Rig.card("card0002", "Two")])) else {
      throw RigError("the commit was refused")
    }
    #expect(receipt.stamp.actor != first)
  }

  @Test func aBoundReplicaWithNoTokenStartsPaused() throws {
    let rig = try Rig(account: "A", token: nil)
    #expect(try rig.meta().authPaused)
  }

  @Test(arguments: [nil, "A"] as [String?])
  func anOfflineStartAndForegroundReadAndCommitWithoutAHello(_ account: String?) async throws {
    let rig = try Rig(account: account)
    rig.connectivity.set(online: false)
    await rig.engine.start()
    try rig.engine.leave()
    rig.engine.foreground()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    #expect(try rig.engine.read(Rig.scope) { try $0.drawn("card").map(\.id) } == ["card0001"])
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try rig.meta().account == account)
    #expect(try !rig.meta().authPaused)
    #expect(rig.transport.calls.isEmpty)
  }

  @Test func aKnownOfflineSignInKeepsLocalWorkWithoutStartingAHello() async throws {
    let rig = try Rig()
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    await #expect(throws: EngineError.unreachable) {
      try await rig.replicas.signIn(account: "A", token: SessionToken("private-session"))
    }
    await rig.engine.start()
    #expect(try rig.meta().account == nil)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
    #expect(rig.transport.calls.isEmpty)
  }

  @Test(.timeLimit(.minutes(1))) func cancellingAStalledSignInKeepsItsLocalWorkAndCannotBindALateAnswer() async throws {
    let rig = try Rig(), gate = Gate()
    defer { gate.open() }
    rig.transport.willAnswerHello(200, Self.hello(holds: [:], as: "A"), after: gate)
    let signingIn = Task { try await rig.replicas.signIn(account: "A", token: SessionToken("private-session")) }
    await gate.arrival()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    signingIn.cancel()
    await #expect(throws: CancellationError.self) { try await signingIn.value }
    gate.open()
    #expect(try rig.meta().account == nil)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
  }

  @Test(.timeLimit(.minutes(1)), arguments: [false, true])
  func cancellingSignInDuringABindingCannotChangeTheReplica(_ adopting: Bool) async throws {
    let seats = SeatChanges(), gate = Gate(), rig = try Rig(bindings: [seats])
    defer { gate.open() }
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    let replica = try rig.engine.activeReplica()
    let session = adopting ? try await rig.signIn("A", holds: ["probe": true]) : nil
    seats.gate.withLock { $0 = gate }
    let changing = Task {
      if let session { try await session.complete(["probe": .add]) }
      else { _ = try await rig.signIn("A", holds: ["probe": false]) }
    }
    await gate.arrival()
    changing.cancel()
    gate.open()
    await #expect(throws: CancellationError.self) { try await changing.value }
    #expect(try rig.meta().account == nil)
    #expect(try rig.engine.activeReplica() == replica)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
    #expect(seats.finished == seats.count)
    seats.gate.withLock { $0 = nil }
    if let session { try await session.complete(["probe": .add]) }
    else { #expect(try await rig.signIn("A", holds: ["probe": false]).isComplete) }
    #expect(try rig.meta().account == "A")
    #expect(seats.finished == seats.count)
  }

  @Test func aSignInCancelledBeforeItStartsRetainsNoCredentialOrPendingAccount() async throws {
    let rig = try Rig(), gate = Gate()
    let signingIn = Task {
      await gate.pass()
      return try await rig.replicas.signIn(account: "A", token: SessionToken("private-session"))
    }
    await gate.arrival()
    signingIn.cancel()
    gate.open()
    await #expect(throws: CancellationError.self) { try await signingIn.value }
    #expect(try rig.meta().account == nil)
    #expect(rig.tokens.accounts().isEmpty)
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(rig.transport.calls.isEmpty)
  }

  // A launch keeps a token only for the account signed in or signing in.
  @Test func aLaunchDeletesTheTokensNoSignInNeeds() throws {
    let rig = try Rig(account: "A")
    rig.tokens.save(SessionToken("token-left"), for: "Z")
    _ = try SyncReplicas([rig.relaunch()])
    #expect(rig.tokens.accounts() == ["A"])
  }

  // A sign-in as B replaces A's pending sign-in, and with it A's token: A is neither bound nor pending any more.
  @Test func aReplacedPendingSignInLeavesNoCredential() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    #expect(try await !rig.signIn("A", holds: ["probe": true]).isComplete)
    #expect(rig.tokens.accounts() == ["A"])
    #expect(try await rig.signIn("B", holds: ["probe": false]).isComplete)
    #expect(try rig.standing() == ["bound(B) active entries: 1 new id"])
    #expect(rig.tokens.accounts() == ["B"])
  }

  // A finished sign-out whose token deletion never reached the token store (the process died after its transaction)
  // leaves the token behind; the next launch deletes it, and keeps the token of a sign-in still pending.
  @Test func aLaunchRetriesADeletionAFinishedSignOutDidNotReach() async throws {
    let rig = try Rig(account: "A")
    rig.connectivity.set(online: false)
    try await rig.replicas.signOut().finish(.keep)
    #expect(rig.tokens.accounts() == [])
    rig.tokens.save(SessionToken("token-1"), for: "A")
    rig.tokens.save(SessionToken("token-b"), for: "B")
    _ = try rig.store.beginSignIn(account: "B")
    _ = try SyncReplicas([rig.relaunch()])
    #expect(rig.tokens.accounts() == ["B"])
  }

  // MARK: §8.2, row by row

  @Test(arguments: ReplicaRow.all)
  func aReplicaMovesAsItsRowSays(_ row: ReplicaRow) async throws {
    let replicas = try await row.run()
    #expect(replicas == row.to, "\(row.from) | \(row.event)")
  }

  // MARK: The corpus's lineage vectors through the engine

  // lineage/signin.json and lineage/signout.json by the engine's own calls. A sign-in step asks over a hello answering
  // its `holdsRecords` (and the step's device clock as `serverTime`, so the offset sample moves no stamp), and completes
  // with its decisions when it names any, answering the question it pins: the last session's when that session counted
  // what the step's `counted` names, else the question as it stands. A sign-out step asks, offline so its flush sends
  // nothing, and finishes with its choice, on the last session when that session counted what the step pins, else on one that
  // did, as an older question would. A question
  // the engine asks again (`signInChanged`, `signOutChanged`) is answered as the engine's next session asks it. A commit
  // step commits through the engine, and a discard step discards the dormant replica it names. The engine's hello takes
  // an offset sample, which the corpus's step does not, so each replica's offset fields are compared apart; the rest of
  // the store is compared whole. A finish says no more than that it finished, so its counts are left to the planners'
  // and the store's runs of these vectors. A cancel step is the store's own. The anonCount vector reads a planner the
  // engine only answers through a sign-in, so it runs on the planners and the store alone.
  @Test(arguments: try Self.lineageVectors())
  func aLineageVectorThroughTheEngine(_ vector: CorpusVector) async throws {
    let forkGuard = "fg_00000000000000000000000000000000"
    let given = try LoadedDevice(json: vector.input.member("device"), registry: Rig.probe)
    let store = try Store.inMemory(
      holding: LoadedDevice(meta: DeviceMeta(forkGuard: forkGuard, pendingSignIn: given.meta.pendingSignIn), active: given.active,
                            replicas: given.replicas), registry: Rig.probe)
    let signedIn = given.replicas.filter { $0.meta.state == .bound }.compactMap(\.meta.account)
    let transport = ScriptedTransport()
    let clock = SimClock(wallMs: 0)
    let ended = EventLog()
    let connectivity = SwitchedConnectivity(online: false)
    let tokens = InMemoryTokenStore(Dictionary(uniqueKeysWithValues: signedIn.map { ($0, SessionToken("token-\($0)")) }))
    let engine = try SyncEngine(
      config: EngineConfig(appVersion: "1", surface: .ios, drivesLoops: false), bindings: [], store: store, transport: transport,
      tokens: tokens,
      forkGuard: InMemoryForkGuardStore(forkGuard), clock: clock.engineClock, random: SeededRandomSource(seed: 1),
      identities: try QueuedIdentities(["ids": vector.input["ids"] ?? [], "actors": [.string(ClientSteps.actor)]]),
      connectivity: connectivity, tap: { ended.append($0) })
    let replicas = try SyncReplicas([engine])

    var signIn: JoinedSignIn?
    var signOut: JoinedSignOut?
    var returns: [JSON] = []
    for step in try vector.input.member("steps").asArray() {
      clock.advance(ms: (try step["deviceNow"]?.asInteger() ?? clock.nowMs()) - clock.nowMs())
      switch try step.member("op").asString() {
      case "commit":
        let outcome = try engine.commit(try ScopeRef(json: step.member("scope"))) { _ in (try ClientSteps.gesture(step), ()) }.outcome
        returns.append(outcome.map(ClientSteps.json) ?? .null)
      case "signIn":
        let account = try step.member("account").asString()
        let holds = try JSON.map(step["holdsRecords"]) { try $0.asBool() }
        let ask = { () async throws -> JoinedSignIn in
          connectivity.set(online: true)
          defer { connectivity.set(online: false) }
          transport.willAnswerHello(200, Self.hello(holds: holds, as: account, serverTime: clock.nowMs()))
          let pending = try store.read { try $0.deviceMeta()?.meta.pendingSignIn }
          return try await pending == account ? replicas.resumeSignIn()! : replicas.signIn(account: account, token: SessionToken("t"))
        }
        let answers = try JSON.map(step["decisions"]) { LineageAnswer(rawValue: try $0.asString())! }
        let pins = try JSON.map(step["counted"]) { try $0.asArray().map { try $0.asString() } }
        let pinnedByLast = !pins.isEmpty && signIn.map { last in last.decisions.allSatisfy { pins[$0.product] ?? $0.counted == $0.counted } } == true
        var session = try await pinnedByLast ? signIn! : ask()
        if !answers.isEmpty {
          do {
            try await session.complete(answers)
          } catch EngineError.signInChanged {
            session = try await ask()
          }
        }
        signIn = session
        returns.append(ClientSteps.json(SignIn(complete: session.isComplete, due: session.decisions)))
      case "signOut":
        let pinned = try step["counted"].map { try $0.asArray().map { try $0.asString() } }
        var session = try await pinned != nil && signOut?.parts[0].counted == pinned ? signOut! : replicas.signOut()
        if let pinned, session.parts[0].counted != pinned {
          let older = SignOut(complete: false, ready: 0, sent: 0, counted: pinned)
          session = JoinedSignOut(account: session.account, parts: [SignOutSession(engine: engine, account: session.account, hold: session.parts[0].hold,
                                                                                   counted: older)], replicas: replicas)
        }
        signOut = session
        let asked = { (session: JoinedSignOut) in
          SignOut(complete: false, ready: session.ready, sent: session.sent, pending: session.pending, refused: session.refused,
                  counted: session.parts[0].counted)
        }
        guard let choice = try step["choice"].map({ SignOutChoice(rawValue: try $0.asString())! }) else {
          returns.append(ClientSteps.json(asked(session)))
          continue
        }
        do {
          try await session.finish(choice)
          returns.append(["complete": true])
        } catch EngineError.signOutChanged {
          session = try await replicas.signOut()
          signOut = session
          returns.append(ClientSteps.json(asked(session)))
        }
      case "cancelSignIn":
        let account = try step.member("account").asString()
        do {
          try engine.cancelSignIn(account: account)
          returns.append(["credential": .string(account)])
        } catch is TransitionError {
          returns.append(["throws": true])
        }
      case "discardUnsent":
        let replica = try step.member("replica").asString()
        #expect(try engine.discardDormant(account: #require(try store.read { try $0.replica(replica)?.meta.account })))
        returns.append(.null)
      case "dismiss":
        returns.append(.bool(try engine.dismissNotice(step.member("id").asString())))
      case "notices":
        let unread = try store.read { try $0.device() }.activeReplica.unreadNotices.count
        returns.append(["notices": .array(try engine.currentNotices(step.member("product").asString()).map(\.storedJSON)), "unread": JSON(Int64(unread))])
      case let op:
        throw RigError("the engine runner does not drive \(op)")
      }
    }
    let expect = vector.expect
    let expected = try expect.member("returns").asArray().map { returned -> JSON in
      returned["complete"] == true && returned["unsent"] != nil ? ["complete": true] : returned
    }
    #expect(returns == expected, "\(vector)")
    let held = try Self.withoutOffsets(store.read { try $0.device(rows: true).json }, forkGuard: forkGuard)
    #expect(held == (try Self.withoutOffsets(expect.member("device"), forkGuard: forkGuard)), "\(vector)")
    #expect(JSON.array(ended.events.filter(\.isEnded).map(\.json)) == (try expect.member("ended")), "\(vector)")
    let announced = ended.events.filter { if case .activeReplicaChanged = $0 { true } else { false } }
    #expect(JSON.array(announced.map(\.json)) == (expect["events"] ?? []), "\(vector)")
  }

  static func lineageVectors() throws -> [CorpusVector] {
    try Corpus.files().filter { ["lineage/signin.json", "lineage/signout.json"].contains($0.path) }.flatMap(Corpus.vectors(in:))
      .filter { vector in try vector.input.member("steps").asArray().allSatisfy { $0["op"] != "anonCount" } }
  }

  // A device as the corpus writes it, with the fork guard it was given and every replica's offset fields left out.
  static func withoutOffsets(_ device: JSON, forkGuard: String) throws -> JSON {
    var object = try device.asObject()
    var meta = try object["meta"]?.asObject() ?? [:]
    if meta["forkGuard"] == .string(forkGuard) { meta["forkGuard"] = nil }
    object["meta"] = meta.members.isEmpty ? nil : .object(meta)
    object["replicas"] = .array(try object.member("replicas").asArray().map { replica in
      var replica = try replica.asObject()
      var meta = try replica.member("meta").asObject()
      meta["serverOffsetMs"] = nil
      meta["offsetSamples"] = nil
      meta["clockReading"] = nil
      replica["meta"] = .object(meta)
      return .object(replica)
    })
    return .object(object)
  }

  // MARK: Sign-in (§7.10)

  // A signed-out decision is due while the account holds records and work made signed out waits: nothing is sent and no
  // replica changes until it is answered. A sign-in the process leaves there stays pending, and the next launch resumes it
  // with a new hello; when the account holds no records by then, the work joins it without asking.
  @Test func anUnansweredSignInWaitsSendsNothingAndResumesAtTheNextStart() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let session = try await rig.signIn("A", holds: ["probe": true])
    #expect(session.decisions == [SignedOutDecision(product: "probe", counts: ["card": 1], counted: ["g1/0"])])
    #expect(!session.isComplete)
    #expect(await rig.engine.sender.step() == .idle)
    #expect(try rig.standing() == ["anon active entries: 1 new id"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")

    let relaunched = try SyncReplicas([rig.relaunch()])
    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": true], as: "A"))
    await relaunched.start()
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": false], as: "A"))
    let resumed = try #require(try await relaunched.resumeSignIn())
    #expect(resumed.isComplete)
    #expect(resumed.decisions == [])
    #expect(try rig.standing() == ["bound(A) active entries: 1 new id"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(try await relaunched.resumeSignIn() == nil)
    #expect(rig.transport.calls.filter { if case .hello = $0 { true } else { false } }.count == 3)
  }

  // A pending sign-in the person gives up leaves nothing behind: no pending account, no token, nothing to resume, and the
  // work made signed out stays on the anon replica.
  @Test func aCancelledPendingSignInLeavesNothingToResume() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let session = try await rig.signIn("A", holds: ["probe": true])
    #expect(!session.isComplete && rig.tokens.accounts() == ["A"])
    try await rig.replicas.cancelSignIn(account: "A")
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == nil)
    #expect(rig.tokens.accounts().isEmpty)
    #expect(try rig.standing() == ["anon active entries: 1 new id"])
    await #expect(throws: EngineError.signInEnded) { try await session.complete(["probe": .add]) }
    let relaunched = try SyncReplicas([rig.relaunch()])
    await relaunched.start()
    #expect(try await relaunched.resumeSignIn() == nil)
    #expect(try rig.standing() == ["anon active entries: 1 new id"])
    #expect(try await relaunched.cancelSignIn(account: "A") == false)
  }

  // An answer to a sign-in that a resume completed after the question was asked, its hello finding no records to ask about,
  // completes it: the replica is bound to the account by that same sign-in, so nothing ended.
  @Test func anAnswerToASignInAResumeCompletedSinceIsComplete() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let session = try await rig.signIn("A", holds: ["probe": true])

    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": false], as: "A"))
    #expect(try await rig.replicas.resumeSignIn()?.isComplete == true)
    try await session.complete(["probe": .add])

    #expect(session.isComplete)
    #expect(try rig.standing() == ["bound(A) active entries: 1 new id"])
  }

  // A Discard answered to the same sign-in is not one that completion applied: it added the work, so the answer throws
  // `signInEnded` rather than saying the work was discarded, and the entry stays in the account.
  @Test func aDiscardToASignInAResumeCompletedSinceThrowsSignInEnded() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let session = try await rig.signIn("A", holds: ["probe": true])

    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": false], as: "A"))
    #expect(try await rig.replicas.resumeSignIn()?.isComplete == true)

    await #expect(throws: EngineError.signInEnded) { try await session.complete(["probe": .discard]) }
    #expect(!session.isComplete)
    #expect(try rig.standing() == ["bound(A) active entries: 1 new id"])
  }

  // §7.12: a write planned under one seat lands in no other. A sign-in that binds the anon replica in place, one into a new
  // replica and a finished sign-out each throw `ReplicaChanged` before the body runs, and nothing is written; a commit
  // planned again under the seat now standing lands.
  @Test func aWritePlannedBeforeASeatChangeThrowsReplicaChangedAndWritesNothing() async throws {
    let rebound = try Rig()
    try rebound.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let anon = rebound.engine.activeBinding()
    #expect(try await rebound.signIn("A", holds: ["probe": false]).isComplete)
    #expect(try rebound.standing() == ["bound(A) active entries: 1 new id"])
    try Self.expectRefused(rebound, planned: anon)
    #expect(throws: ReplicaChanged()) {
      try rebound.engine.commitAct(planned: anon, { _ in
        Issue.record("the act prepared under a seat that no longer stands")
        return (ActRequest(scopes: [Rig.scope]), ())
      }, segment: { _, _, _ in Gesture(changes: [Rig.card("card0003", "Late")]) })
    }
    #expect(try rebound.outbox() == ["g1/0 ready"])

    let fresh = try Rig()
    let empty = fresh.engine.activeBinding()
    #expect(try await fresh.signIn("A", holds: ["probe": false]).isComplete)
    try Self.expectRefused(fresh, planned: empty)
    #expect(try fresh.outbox() == [])

    let signedOut = try Rig(account: "A")
    signedOut.connectivity.set(online: false)
    let bound = signedOut.engine.activeBinding()
    try await signedOut.replicas.signOut().finish(.keep)
    try Self.expectRefused(signedOut, planned: bound)
    #expect(try signedOut.outbox() == [])
  }

  // A sign-out that discards A's replica, then a sign-in as A again: the new replica takes the row the discarded one held,
  // and still a write planned under the first seat is refused (§7.12).
  @Test func aWritePlannedBeforeADiscardIsRefusedAfterSigningInAgain() async throws {
    let rig = try Rig()
    #expect(try await rig.signIn("A", holds: ["probe": false]).isComplete)
    let planned = rig.engine.activeBinding()
    let first = try rig.meta().replica
    rig.connectivity.set(online: false)
    try await rig.replicas.signOut().finish(.discard)
    rig.connectivity.set(online: true)
    #expect(try await rig.signIn("A", holds: ["probe": false]).isComplete)
    #expect(try rig.meta().replica != first)
    try Self.expectRefused(rig, planned: planned)
  }

  // A re-identify changes the active replica's id, not its seat: a write planned before a push answered replica-forked
  // lands (§7.12). A binding is good only to the engine instance that answered it.
  @Test func aWritePlannedBeforeAReidentifyLandsInTheSameInstanceOnly() async throws {
    let rig = try Rig(account: "A")
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1"))
    let replica = try rig.meta().replica
    let planned = rig.engine.activeBinding()
    rig.transport.willAnswerPush(409, Rig.failure("replica-forked"))
    #expect(await rig.engine.sender.step() == .again)
    #expect(try rig.meta().replica != replica)
    #expect(rig.engine.activeBinding() == planned)
    let (outcome, _) = try rig.engine.commit(Rig.scope, planned: planned) { _ in (Gesture(changes: [Rig.card("card0002", "Kept")], gestureId: "g2"), ()) }
    guard case .committed? = outcome else { throw RigError("the planned commit did not land") }
    #expect(try rig.outbox() == ["g1/0 ready", "g2/0 ready"])
    let relaunched = try rig.relaunch()
    #expect(relaunched.activeBinding() != planned)
  }

  // The commit planned under `planned` throws `ReplicaChanged` without running its body and leaves the active replica as
  // it was; planned again under the seat standing now, it lands.
  static func expectRefused(_ rig: Rig, planned: ActiveBinding) throws {
    let before = try rig.active()
    #expect(throws: ReplicaChanged()) {
      try rig.engine.commit(Rig.scope, planned: planned) { _ in
        Issue.record("the body ran under a seat that no longer stands")
        return (Gesture(changes: [Rig.card("card0002", "Late")]), ())
      }
    }
    #expect(try rig.active().meta == before.meta)
    #expect(try rig.active().outbox == before.outbox)
    let standing = rig.engine.activeBinding()
    #expect(standing != planned)
    let (outcome, _) = try rig.engine.commit(Rig.scope, planned: standing) { _ in (nil as Gesture?, ()) }
    #expect(outcome == nil)
  }

  // Answers count for the work the person was shown: a decision left unanswered throws, and work made signed out while
  // the question was up changes it, so the answer changes nothing and the question is asked again. The count alone does
  // not say so: an edit of the card shown leaves it as it was.
  @Test func anAnswerCountsOnlyForTheWorkThePersonWasShown() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Shown")], gestureId: "g1"))
    let session = try await rig.signIn("A", holds: ["probe": true])
    await #expect(throws: EngineError.decisionMissing(product: "probe")) { try await session.complete([:]) }
    try rig.commit(Gesture(changes: [.update("card", "card0001", ["title": "Edited, never shown"])], gestureId: "g2"))
    await #expect(throws: EngineError.signInChanged) { try await session.complete(["probe": .discard]) }
    try rig.commit(Gesture(changes: [Rig.card("card0002", "Also new")], gestureId: "g3"))
    await #expect(throws: EngineError.signInChanged) { try await session.complete(["probe": .discard]) }
    #expect(try rig.standing() == ["anon active entries: 3 new id"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")

    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": true], as: "A"))
    let asked = try #require(try await rig.replicas.resumeSignIn())
    #expect(asked.decisions == [SignedOutDecision(product: "probe", counts: ["card": 2], counted: ["g1/0", "g2/0", "g3/0"])])
    try await asked.complete(["probe": .discard])
    #expect(asked.isComplete)
    try await asked.complete(["probe": .add])
    #expect(try rig.standing() == ["anon entries: 0 new id", "bound(A) active entries: 0 new id"])
  }

  // A sign-in replaced by another ends: the first one's answers change nothing.
  @Test func aSignInAnotherReplacedEnds() async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")]))
    let first = try await rig.signIn("A", holds: ["probe": true])
    let second = try await rig.signIn("B", holds: ["probe": true])
    await #expect(throws: EngineError.signInEnded) { try await first.complete(["probe": .add]) }
    try await second.complete(["probe": .add])
    #expect(try rig.standing() == ["bound(B) active entries: 1 new id"])
  }

  // §7.10: sign-in runs only after a hello served as the account, stating in which products it holds records. One served
  // as anonymous carries no `holdsRecords`, which would read as "holds nothing" and add the signed-out work silently; one
  // served as another account says nothing of this one; one served as the account with no `holdsRecords` states nothing;
  // a 401 did not take the token. Each refuses the sign-in as unauthenticated, adds nothing and binds nothing, so the app
  // signs in again rather than waiting for a server it has reached.
  @Test(arguments: [
    (200, LifecycleTests.hello(holds: nil, as: nil)), (200, LifecycleTests.hello(holds: ["probe": false], as: "B")),
    (200, LifecycleTests.hello(holds: nil, as: "A")), (401, Rig.failure("unauthenticated", as: nil)),
  ])
  func aHelloNotStatingTheAccountsRecordsRefusesTheSignIn(_ status: Int, _ body: JSON) async throws {
    let rig = try Rig()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    rig.transport.willAnswerHello(status, body)
    await #expect(throws: EngineError.unauthenticated) { try await rig.replicas.signIn(account: "A", token: SessionToken("token-A")) }
    #expect(try rig.standing() == ["anon active entries: 1 new id"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")
  }

  // §9.1, §9.2: engine start's hello of a bound replica, served as anyone but its account, is handled as a 401: the replica
  // pauses, and nothing is pulled until the account re-authenticates.
  @Test(arguments: [nil, "B"] as [String?])
  func theStartHelloServedAsAnotherPausesTheBoundReplica(_ served: String?) async throws {
    let rig = try Rig(account: "A")
    rig.transport.willAnswerHello(200, LifecycleTests.hello(holds: served == nil ? nil : ["probe": false], as: served))
    await rig.engine.start()
    #expect(try rig.meta().authPaused)
    #expect(await rig.engine.puller.step() == .paused)
    #expect(rig.transport.pulls.isEmpty)
  }

  // §7.10 account change: another account signs in only once the one signed in has signed out. The same account signing
  // in again is re-authentication, with no hello and no question.
  @Test func anotherAccountSignsInOnlyAfterTheFirstSignsOut() async throws {
    let rig = try Rig(account: "A")
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
    rig.transport.willAnswerPush(401, Rig.failure("unauthenticated"))
    #expect(await rig.engine.sender.step() == .paused)
    await #expect(throws: EngineError.signedIn(account: "A")) { try await rig.signIn("B", holds: ["probe": false]) }

    let again = try await rig.replicas.signIn(account: "A", token: SessionToken("token-2"))
    #expect(again.isComplete)
    #expect(try rig.meta().authPaused == false)
    #expect(rig.tokens.token(for: "A") == SessionToken("token-2"))

    rig.connectivity.set(online: false)
    try await rig.replicas.signOut().finish(.keep)
    rig.connectivity.set(online: true)
    let other = try await rig.signIn("B", holds: ["probe": false])
    #expect(other.isComplete)
    #expect(try rig.standing().map { $0.replacingOccurrences(of: " new id", with: "") } == [
      "anon entries: 0", "bound(B) active entries: 0", "dormant(A) entries: 1",
    ])
    #expect(rig.transport.calls.filter { if case .hello = $0 { true } else { false } }.count == 2)
  }

  // §7.9, §7.10: signed out, the person creates a board, opens its tree and titles it. The tree waits for its board's
  // create, which a signed-out replica never sends, so nothing is pulled and nothing is known of it. The sign-in binds the
  // anon replica to the owner, whose push sends the board and the title; then the open tree is pulled, draws the title,
  // and takes the next write.
  @Test func aTreeOpenedSignedOutWaitsForItsBoardUntilTheSignIn() async throws {
    let phone = SteppedEngine(registry: Rig.probe, startMs: Rig.startMs, account: nil, rules: ProbeServerRules())
    let tree = ScopeRef.tree("b_0000000a")
    let engine = phone.engine
    _ = try engine.commit(Rig.scope, Gesture(changes: [.create("board", id: .given("b_0000000a"))], atomic: true))
    #expect(try engine.subscribe(tree) == .subscribed)
    _ = try engine.commit(tree, Gesture(changes: [.write("meta", "meta", ["title": "Plan"])]))
    phone.sync()
    let signedOut = try phone.store.read { tx in try tx.replica(tx.activeReplica())! }
    #expect(signedOut.known == [:])
    #expect(signedOut.cursors[tree] == nil)

    #expect(try await phone.replicas.signIn(account: "A", token: phone.server.token(for: "A")).isComplete)
    phone.sync()
    #expect(try phone.store.read { tx in try tx.replica(tx.activeReplica())!.cursors[tree]?.booted } == true)
    #expect(try phone.drawn(tree, "meta").map { $0.values["title"] } == ["Plan"])
    guard case .committed = try engine.commit(tree, Gesture(changes: [.write("meta", "meta", ["title": "Plan B"])])) else {
      throw RigError("the owner's next write into the open tree was refused")
    }
    phone.sync()
    #expect(phone.server.rows(tree, of: "A").map { $0.lattice.fields["title"]?.value } == ["Plan B"])
    #expect(try phone.store.read { tx in try tx.replica(tx.activeReplica())!.outbox } == [])
  }

  // §7.9, §6.7: signed out, the person opens the tree of a board their other device has not sent yet; the anonymous
  // pull answers not-found. The sign-in rebinds the anon replica with that record, and the board's alive row, pulled as
  // the owner, clears it: the open tree is pulled again, draws the title the other device sent, and takes the next write.
  @Test func aSignInForgetsTheTreesNotFoundToTheSignedOutPerson() async throws {
    let clock = SimClock(wallMs: Rig.startMs)
    let network = SyncEngineTests.network(clock)
    let other = try SyncEngineTests.device(on: network, clock: clock, seed: 2)
    let phone = try Phone(on: network, clock: clock, account: nil)
    let tree = ScopeRef.tree("b_0000000a")
    #expect(try phone.engine.subscribe(tree) == .subscribed)
    await LifecycleTests.settle([phone.engine])
    #expect(try phone.active().known == [tree: .notFound])

    _ = try other.engine.commit(Rig.scope, Gesture(changes: [.create("board", id: .given("b_0000000a"))], atomic: true))
    _ = try other.engine.commit(tree, Gesture(changes: [.write("meta", "meta", ["title": "Plan"])]))
    await LifecycleTests.settle([other.engine])
    try await phone.signIn(.add)
    await LifecycleTests.settle([phone.engine])
    #expect(try phone.active().known == [:])
    #expect(try phone.engine.read(tree) { try $0.drawn("meta") }.map { $0.values["title"] } == ["Plan"])
    guard case .committed = try phone.engine.commit(tree, Gesture(changes: [.write("meta", "meta", ["title": "Plan B"])])) else {
      throw RigError("the owner's next write into the open tree was refused")
    }
    await LifecycleTests.settle([phone.engine])
    #expect(network.server.rows(tree, of: "A").map { $0.lattice.fields["title"]?.value } == ["Plan B"])
    #expect(try phone.active().outbox == [])
  }

  // MARK: Sign-out (§7.10)

  // A sent page and a device row its product counts as pending work: Keep holds both for the account's next sign-in here,
  // and Discard deletes both.
  @Test(arguments: [SignOutChoice.keep, .discard])
  func aSentWriteAndPendingDeviceWorkStayOnlyWhenSignOutKeepsWork(_ choice: SignOutChoice) async throws {
    let scope = Journal.scope
    let take: JSON = ["day": "2026-10-01", "bytesBefore": 0, "pageDigest": "9dd9da01856b9b41", "sessions": []]
    let rig = try Rig(account: "A", registry: Journal.registry, deviceHooks: DeviceHooks(pendingWork: { _, rows in
      rows.members.map(\.key).filter { $0 == "talkTake" }
    }))
    let words = TextEdit(text: "First words.")
    _ = try rig.engine.commit(scope, Gesture(changes: [.write("page", RecordID("2026-10-01"), [:], texts: ["body": words])], gestureId: "g1"))
    _ = try #require(rig.store.number(at: rig.clock.nowMs()).value)
    _ = try rig.engine.commit(scope, Gesture(changes: [], local: [DeviceWrite(key: "talkTake", value: take)]))
    rig.connectivity.set(online: false)

    let session = try await rig.replicas.signOut()
    #expect((session.ready, session.sent, session.pending, session.unsent) == (0, 1, 1, 2))
    try await session.finish(choice)

    #expect(try rig.engine.read(scope) { try $0.device("talkTake") } == nil)
    await rig.engine.settle()
    #expect(await MainActor.run { rig.engine.status.keptWork } == (choice == .keep))
    guard choice == .keep else {
      #expect(try rig.engine.dormantReplicas().isEmpty)
      return
    }

    #expect(try rig.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 0, sent: 1, pending: 1)])
    rig.connectivity.set(online: true)
    #expect(try await rig.signIn("A", holds: ["journal": true]).isComplete)
    await rig.engine.settle()
    #expect(await MainActor.run { rig.engine.status.keptWork } == false)
    #expect(try rig.engine.read(scope) { try $0.device("talkTake") } == take)
    let request = try #require(rig.store.number(at: rig.clock.nowMs()).value)
    #expect(request.intents.first?.deltas.map(\.key) == [RecordKey("page", RecordID("2026-10-01"))])
  }

  // A refused save has left the outbox, and its words stand in its notice alone. The question counts it until the person
  // dismisses it, so a Discard deletes none it did not count, and Keep leaves it for the account.
  @Test(arguments: [SignOutChoice.keep, .discard])
  func aRefusedSaveIsUnsentWorkUntilThePersonDismissesIt(_ choice: SignOutChoice) async throws {
    let rig = try Rig(account: "A")
    for (n, title) in [(Int64(1), "First"), (2, "Second")] {
      try rig.commit(Gesture(changes: [Rig.card("card000\(n)", title)], gestureId: "g\(n)"))
      rig.transport.willAnswerPush(200, Rig.ok(lastN: n, [Rig.refused(n, "too-large")]))
      #expect(await rig.engine.sender.step() == .again)
    }
    rig.connectivity.set(online: false)

    let asked = try await rig.replicas.signOut()
    #expect((asked.ready, asked.sent, asked.pending, asked.refused, asked.unsent) == (0, 0, 0, 2, 2))
    #expect(try rig.engine.dismissNotice("notice:g1/0"))
    await #expect(throws: EngineError.signOutChanged(ready: 0, sent: 0, refused: 1)) { try await asked.finish(.discard) }

    let askedAgain = try await rig.replicas.signOut()
    #expect(askedAgain.unsent == 1)
    try await askedAgain.finish(choice)

    #expect(try rig.engine.dormantReplicas() == (choice == .keep ? [DormantReplica(account: "A", ready: 0, sent: 0, refused: 1)] : []))
    await rig.engine.settle()
    #expect(await MainActor.run { rig.engine.status.keptWork } == (choice == .keep))
  }

  @Test func discardPinsTheValueOfPendingWorkBeyondTheOutbox() async throws {
    let rig = try Rig(account: "A", deviceHooks: DeviceHooks(pendingWork: { product, rows in product == "probe" ? rows.members.map(\.key) : [] }))
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [], local: [DeviceWrite(key: "rack", value: ["latest": "first"])]))
    let session = try await rig.replicas.signOut()
    #expect((session.ready, session.sent, session.pending, session.unsent) == (0, 0, 1, 1))
    try rig.commit(Gesture(changes: [], local: [DeviceWrite(key: "rack", value: ["latest": "edited after asking"])]))
    await #expect(throws: EngineError.signOutChanged(ready: 0, sent: 0, pending: 1)) { try await session.finish(.discard) }
    #expect(try rig.engine.read(Rig.scope) { try $0.device("rack") } == ["latest": "edited after asking"])
    let current = try await rig.replicas.signOut()
    try await current.finish(.discard)
    #expect(try rig.engine.dormantReplicas().isEmpty)
  }

  // The device rows a product ends with the account's sign-out stand while it is asked and once it is cancelled; Keep takes
  // them, and leaves the person's own work for the account's next sign-in.
  @Test func theRowsASignOutEndsGoOnlyAsItFinishesAndTheKeptWorkStays() async throws {
    let scope = ScopeRef.product("roadmap"), kept = "replaced:p000000000000001", work = "stepDrafts:t_0000000000000001"
    let rig = try Rig(account: "A", registry: Roadmap.registry, deviceHooks: DeviceHooks(
      pendingWork: { _, rows in rows.members.map(\.key).filter { $0.hasPrefix("stepDrafts:") } },
      endsWithSignOut: { _, rows in rows.members.map(\.key).filter { $0.hasPrefix("replaced:") } }))
    rig.connectivity.set(online: false)
    _ = try rig.engine.commit(scope, Gesture(changes: [], local: [DeviceWrite(key: kept, value: ["steps": []]), DeviceWrite(key: work, value: ["drafts": []])]))
    let held = { () throws -> [Bool] in try rig.engine.read(scope) { read in try [kept, work].map { try read.device($0) != nil } } }

    try await rig.replicas.signOut().cancel()
    #expect(try held() == [true, true])

    try await rig.replicas.signOut().finish(.keep)
    #expect(try held() == [false, false])
    rig.connectivity.set(online: true)
    #expect(try await rig.signIn("A", holds: ["roadmap": false]).isComplete)
    #expect(try held() == [false, true])
  }

  // A product that names no row, as none does unless it says so, signs out with every device row it holds.
  @Test func aSignOutKeepsEveryDeviceRowOfAProductThatNamesNone() async throws {
    let scope = ScopeRef.product("roadmap"), rows = ["replaced:p000000000000001", "stepDrafts:t_0000000000000001"]
    let rig = try Rig(account: "A", registry: Roadmap.registry)
    rig.connectivity.set(online: false)
    _ = try rig.engine.commit(scope, Gesture(changes: [], local: rows.map { DeviceWrite(key: $0, value: ["steps": []]) }))

    try await rig.replicas.signOut().finish(.keep)
    rig.connectivity.set(online: true)
    #expect(try await rig.signIn("A", holds: ["roadmap": false]).isComplete)
    #expect(try rig.engine.read(scope) { read in try rows.map { try read.device($0) } } == [["steps": []], ["steps": []]])
  }

  // The flush runs for at most SIGNOUT_FLUSH_MS; then the sender holds the replica, so nothing more is numbered and the
  // count stays true. The push still in flight is abandoned: its answer, when it comes, is recorded. Keep leaves the
  // unsent dormant, and the account's token leaves the device.
  @Test(.timeLimit(.minutes(1))) func signOutFlushesForItsWindowThenHoldsTheReplica() async throws {
    let rig = try Rig(account: "A")
    let before = try rig.replicaIDs()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1"))
    let gate = Gate()
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]), after: gate)
    async let signingOut = rig.replicas.signOut()
    await gate.arrival()
    await rig.clock.asleep(until: Constants.signoutFlushMs)
    try rig.commit(Gesture(changes: [Rig.card("card0002", "Two")], gestureId: "g2"))
    rig.clock.advance(ms: Constants.signoutFlushMs)
    let session = try await signingOut
    #expect((session.ready, session.sent) == (1, 1))

    gate.open()
    #expect(await rig.engine.sender.step() == .idle)
    #expect(rig.transport.pushes.count == 1)
    #expect(try rig.outbox() == ["g1/0 acked 1", "g2/0 ready"])

    try await session.finish(.keep)
    #expect(try rig.standing(since: before) == ["anon active entries: 0", "dormant(A) entries: 1"])
    #expect(try rig.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])
    #expect(rig.tokens.token(for: "A") == nil)
    #expect(try rig.engine.discardDormant(account: "Z") == false)
  }

  // Cancel keeps the account signed in, and the sender sends again. An acked entry stays until the pull that brings its
  // row, so its record stays in view.
  @Test func aCancelledSignOutSendsAgain() async throws {
    let rig = try Rig(account: "A")
    try rig.commit(Gesture(changes: [Rig.card("card0000", "Zero")], gestureId: "g0"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1"))
    let session = try await rig.replicas.signOut()
    #expect((session.ready, session.sent) == (0, 1))
    #expect(await rig.engine.sender.step() == .idle)
    await session.cancel()
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 2, [Rig.admitted(2, seq: 2)]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(try rig.outbox() == ["g0/0 acked 1", "g1/0 acked 2"])
    #expect(try rig.engine.read(Rig.scope) { try $0.drawn("card") }.map(\.values) == [["title": "Zero"], ["title": "One"]])
    #expect(try rig.standing() == ["anon entries: 0 new id", "bound(A) active entries: 2 new id"])
    #expect(rig.tokens.token(for: "A") != nil)
  }

  // A Discard covers exactly the entries the confirmation counted, and is asked again when they differ at the answer:
  // here the push in flight lands, so the entry counted is no longer unsent, and nothing is signed out. Keep covers every
  // entry, counted or not, so work committed while the confirmation is up goes dormant with it.
  @Test(.timeLimit(.minutes(1))) func aDiscardIsAskedAgainWhenTheEntriesItCountedChanged() async throws {
    let rig = try Rig(account: "A")
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1"))
    let gate = Gate()
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]), after: gate)
    async let signingOut = rig.replicas.signOut()
    await gate.arrival()
    await rig.clock.asleep(until: Constants.signoutFlushMs)
    rig.clock.advance(ms: Constants.signoutFlushMs)
    let session = try await signingOut
    #expect((session.ready, session.sent, session.parts[0].counted) == (0, 1, ["g1/0"]))
    gate.open()
    #expect(await rig.engine.sender.step() == .idle)

    await #expect(throws: EngineError.signOutChanged(ready: 0, sent: 0)) { try await session.finish(.discard) }
    #expect(try rig.outbox() == ["g1/0 acked 1"])
    #expect(try rig.standing() == ["anon entries: 0 new id", "bound(A) active entries: 1 new id"])
    #expect(rig.tokens.token(for: "A") != nil)
    try rig.commit(Gesture(changes: [Rig.card("card0002", "Two")], gestureId: "g2"))
    try await session.finish(.keep)
    #expect(try rig.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])
  }

  // A sign-out is answered once: a finished one ends, and so does one another sign-out replaced, whose cancel then
  // leaves the newer one's hold alone. None of them acts on the account once it has signed in again.
  @Test func aSignOutIsAnsweredOnce() async throws {
    let rig = try Rig(account: "A")
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1"))
    let replaced = try await rig.replicas.signOut()
    let current = try await rig.replicas.signOut()
    await replaced.cancel()
    #expect(await rig.engine.sender.isHolding(current.parts[0].hold))
    await #expect(throws: EngineError.signOutEnded) { try await replaced.finish(.discard) }
    try await current.finish(.keep)
    await #expect(throws: EngineError.signOutEnded) { try await current.finish(.discard) }

    rig.connectivity.set(online: true)
    #expect(try await rig.signIn("A", holds: ["probe": true]).isComplete)
    await #expect(throws: EngineError.signOutEnded) { try await current.finish(.discard) }
    await current.cancel()
    #expect(try rig.standing() == ["anon entries: 0 new id", "bound(A) active entries: 1 new id"])
    #expect(try rig.outbox() == ["g1/0 ready"])
  }

  // Each lifecycle step that can change the replica the products write to asks the bindings first (Coach D-10): here the
  // question, a sign-in resumed, its answer, and a sign-out's start and its end.
  @Test func everySeatChangeIsAnnouncedToTheProducts() async throws {
    let seats = SeatChanges()
    let rig = try Rig(bindings: [seats])
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")]))
    let session = try await rig.signIn("A", holds: ["probe": true])
    #expect(seats.count == 1)
    #expect(seats.finished == 1)
    #expect(!session.isComplete)
    rig.transport.willAnswerHello(200, Self.hello(holds: ["probe": true], as: "A"))
    let resumed = try #require(try await rig.replicas.resumeSignIn())
    #expect(seats.count == 2)
    #expect(seats.finished == 2)
    try await resumed.complete(["probe": .add])
    #expect(seats.count == 3)
    #expect(seats.finished == 3)
    rig.connectivity.set(online: false)
    let signingOut = try await rig.replicas.signOut()
    #expect(seats.count == 4)
    #expect(seats.finished == 4)
    try await signingOut.finish(.keep)
    #expect(seats.count == 5)
    #expect(seats.finished == 5)
    #expect(try rig.standing() == ["anon active entries: 0 new id", "dormant(A) entries: 1 new id"])
  }

  @Test(arguments: [false, true], [false, true])
  func failedSignInBalancesEveryStartedBindingAndCanBeRetried(_ adopting: Bool, _ commitFailure: Bool) async throws {
    let order = Mutex<[String]>([]), failingCommit = Mutex(false)
    let first = SeatChanges { event in order.withLock { $0.append("first \(event)") } }
    let second = SeatChanges { event in order.withLock { $0.append("second \(event)") } }
    let rig = try Rig(bindings: [first, second], crashPoints: CrashPoints { point in
      if point == .beforeCommit(.signInComplete), failingCommit.withLock({ $0 }) { throw RigError("sign-in commit failed") }
    })
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    let replica = try rig.engine.activeReplica()
    let session = adopting ? try await rig.signIn("A", holds: ["probe": true]) : nil
    order.withLock { $0 = [] }
    second.failing.withLock { $0 = !commitFailure }
    failingCommit.withLock { $0 = commitFailure }
    await #expect(throws: RigError.self) {
      if let session { try await session.complete(["probe": .add]) }
      else { _ = try await rig.signIn("A", holds: ["probe": false]) }
    }
    #expect(order.withLock { $0 } == ["first prepare", "second prepare", "second finish", "first finish"])
    #expect(first.finished == first.count)
    #expect(second.finished == second.count)
    #expect(try rig.engine.activeReplica() == replica)
    #expect(try rig.meta().account == nil)
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(try rig.store.read { try $0.deviceMeta()?.meta.pendingSignIn } == "A")

    second.failing.withLock { $0 = false }
    failingCommit.withLock { $0 = false }
    if let session { try await session.complete(["probe": .add]) }
    else { #expect(try await rig.signIn("A", holds: ["probe": false]).isComplete) }
    #expect(try rig.meta().account == "A")
    #expect(try rig.engine.read(Rig.scope) { try $0.drawn("card").map(\.id) } == ["card0001"])
    #expect(first.finished == first.count)
    #expect(second.finished == second.count)
  }

  @Test(arguments: [false, true])
  func failedSignOutPreparationBalancesTheBindingAndReleasesTheSender(_ commitFailure: Bool) async throws {
    let seats = SeatChanges(), failingCommit = Mutex(false)
    let rig = try Rig(account: "A", bindings: [seats], crashPoints: CrashPoints { point in
      if point == .beforeCommit(.signOutCount), failingCommit.withLock({ $0 }) { throw RigError("sign-out count failed") }
    })
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    let replica = try rig.engine.activeReplica()
    seats.failing.withLock { $0 = !commitFailure }
    failingCommit.withLock { $0 = commitFailure }
    await #expect(throws: RigError.self) { try await rig.replicas.signOut() }
    #expect(seats.count == 1)
    #expect(seats.finished == 1)
    #expect(try rig.engine.activeReplica() == replica)
    #expect(try rig.meta().account == "A")
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(rig.tokens.token(for: "A") != nil)
    #expect(await !rig.engine.sender.isHolding(1))

    seats.failing.withLock { $0 = false }
    failingCommit.withLock { $0 = false }
    let session = try await rig.replicas.signOut()
    #expect(session.ready == 1)
    #expect(await rig.engine.sender.isHolding(session.parts[0].hold))
    await session.cancel()
    #expect(await !rig.engine.sender.isHolding(session.parts[0].hold))
    #expect(try rig.meta().account == "A")
    #expect(seats.count == 2)
    #expect(seats.finished == 2)
  }

  @Test(.timeLimit(.minutes(1)), arguments: [SignOutChoice.keep, .discard], ["prepare", "commit", "cancel"])
  func aFailedSignOutFinishCanRetryTheSameChoice(_ choice: SignOutChoice, _ failure: String) async throws {
    let seats = SeatChanges(), gate = Gate(), failingCommit = Mutex(false)
    defer { gate.open() }
    let rig = try Rig(account: "A", bindings: [seats], crashPoints: CrashPoints { point in
      if point == .beforeCommit(.signOutFinish), failingCommit.withLock({ $0 }) { throw RigError("sign-out commit failed") }
    })
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    let replica = try rig.engine.activeReplica()
    let session = try await rig.replicas.signOut()
    seats.failing.withLock { $0 = failure == "prepare" }
    failingCommit.withLock { $0 = failure == "commit" }
    if failure == "cancel" {
      seats.gate.withLock { $0 = gate }
      let finishing = Task { try await session.finish(choice) }
      await gate.arrival()
      finishing.cancel()
      gate.open()
      await #expect(throws: CancellationError.self) { try await finishing.value }
    } else {
      await #expect(throws: RigError.self) { try await session.finish(choice) }
    }
    #expect(seats.count == 2)
    #expect(seats.finished == 2)
    #expect(try rig.engine.activeReplica() == replica)
    #expect(try rig.meta().account == "A")
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(rig.tokens.token(for: "A") != nil)
    #expect(await rig.engine.sender.isHolding(session.parts[0].hold))

    seats.gate.withLock { $0 = nil }
    seats.failing.withLock { $0 = false }
    failingCommit.withLock { $0 = false }
    try await session.finish(choice)
    #expect(try rig.meta().account == nil)
    #expect(rig.tokens.token(for: "A") == nil)
    #expect(await !rig.engine.sender.isHolding(session.parts[0].hold))
    #expect(try rig.engine.dormantReplicas() == (choice == .keep ? [DormantReplica(account: "A", ready: 1, sent: 0)] : []))
    #expect(seats.count == 3)
    #expect(seats.finished == 3)
  }

  // MARK: The active replica (§7.12)

  // `activeReplica()` answers the id the engine acts on, and each change of it is announced once, after its transaction,
  // naming the id it replaced: a sign-in into a new replica, a conflict's re-identify, an epoch change, a sign-out, and a
  // sign-in that binds the dormant replica again. A first launch announces nothing.
  @Test func everyChangeOfTheActiveReplicaIsAnnouncedOnceNamingTheIdItReplaced() async throws {
    let rig = try Rig()
    let anon = try rig.engine.activeReplica()
    #expect(rig.announced == [])
    _ = try await rig.signIn("A", holds: ["probe": false])
    let bound = try rig.engine.activeReplica()
    try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
    rig.transport.willAnswerPush(409, Rig.failure("gap"))
    #expect(await rig.engine.sender.step() == .again)
    let reidentified = try rig.engine.activeReplica()
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(seq: 0)]))
    #expect(await rig.engine.puller.step() == .pulled([PageReport(scope: Rig.scope, outcome: .applied)]))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)], epoch: "ep-2"))
    #expect(await rig.engine.sender.step() == .again)
    let changedEpoch = try rig.engine.activeReplica()
    rig.connectivity.set(online: false)
    try await rig.replicas.signOut().finish(.keep)
    #expect(try rig.engine.activeReplica() == anon)
    rig.connectivity.set(online: true)
    _ = try await rig.signIn("A", holds: ["probe": true])
    #expect(try rig.engine.activeReplica() == changedEpoch)
    #expect(Set([anon, bound, reidentified, changedEpoch]).count == 4)
    #expect(rig.announced == [
      "\(anon) -> \(bound)", "\(bound) -> \(reidentified)", "\(reidentified) -> \(changedEpoch)", "\(changedEpoch) -> \(anon)",
      "\(anon) -> \(changedEpoch)",
    ])
  }

  // A sign-in that binds the anon replica in place keeps its id and announces nothing, though it is a new seat: the next
  // round ends every doubt and pulls every scope. A re-identify of a replica that is not active announces nothing either:
  // here the dormant replica whose push, in flight at its sign-out, is answered replica-forked.
  @Test(.timeLimit(.minutes(1))) func aChangeThatLeavesTheActiveIdAsItWasAnnouncesNothing() async throws {
    let rig = try Rig()
    let tree = ScopeRef.tree("b_00000001")
    try rig.commit(Gesture(changes: [.create("board", id: .given("b_00000001"))]))
    try rig.engine.subscribe(tree)
    await rig.engine.puller.enqueue(.notFound(tree, servedAs: nil), for: try rig.engine.activeReplica())
    #expect(await rig.engine.puller.step() == .frame(tree, .ignored))
    #expect(rig.engine.doubts.inDoubt(tree))
    let anon = try rig.engine.activeReplica()
    _ = try await rig.signIn("A", holds: ["probe": false])
    #expect(try rig.engine.activeReplica() == anon)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(seq: 0)]))
    #expect(await rig.engine.puller.step() == .pulled([PageReport(scope: Rig.scope, outcome: .applied)]))
    #expect(!rig.engine.doubts.inDoubt(tree))
    #expect(rig.announced == [])

    let gate = Gate()
    rig.transport.willAnswerPush(409, Rig.failure("replica-forked"), after: gate)
    async let signingOut = rig.replicas.signOut()
    await gate.arrival()
    await rig.clock.asleep(until: Constants.signoutFlushMs)
    rig.clock.advance(ms: Constants.signoutFlushMs)
    try await signingOut.finish(.keep)
    let signedOut = try rig.engine.activeReplica()
    gate.open()
    #expect(await rig.engine.sender.step() == .idle)
    #expect(try !rig.replicaIDs().contains(anon))
    #expect(rig.announced == ["\(anon) -> \(signedOut)"])
  }

  // Accounts are the same only byte for byte (§9.1).
  @Test func lookAlikeAccountsAreTwoAccounts() {
    #expect(DormantReplica(account: "caf\u{E9}", ready: 1, sent: 0) != DormantReplica(account: "cafe\u{301}", ready: 1, sent: 0))
    #expect(Set([DormantReplica(account: "caf\u{E9}", ready: 1, sent: 0), DormantReplica(account: "cafe\u{301}", ready: 1, sent: 0)]).count == 2)
    #expect(EngineError.signedIn(account: "caf\u{E9}") != EngineError.signedIn(account: "cafe\u{301}"))
    #expect(EngineError.decisionMissing(product: "caf\u{E9}") != EngineError.decisionMissing(product: "cafe\u{301}"))
  }

  // MARK: Two devices meet at a sign-in

  // A phone works signed out and signs in to an account whose other device already holds records: the decision is
  // surfaced and nothing is sent until it is answered. Add lands the phone's work on the other device; Discard leaves the
  // other device and the server as they were.
  @Test(arguments: [LineageAnswer.add, .discard])
  func workMadeSignedOutMeetsAnAccountThatHoldsRecords(_ answer: LineageAnswer) async throws {
    let clock = SimClock(wallMs: Rig.startMs)
    let network = SyncEngineTests.network(clock)
    let other = try SyncEngineTests.device(on: network, clock: clock, seed: 2)
    _ = try other.engine.commit(Rig.scope, Gesture(changes: [Rig.card("card000b", "From other")]))
    await Self.settle([other.engine])
    let phone = try SyncEngine(
      config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false), store: Store.inMemory(registry: Rig.probe),
      transport: network, tokens: InMemoryTokenStore(), forkGuard: InMemoryForkGuardStore(), clock: clock.engineClock,
      random: SeededRandomSource(seed: 1), connectivity: SwitchedConnectivity())
    phone.releaseStore()
    _ = try phone.commit(Rig.scope, Gesture(changes: [Rig.card("card000p", "From phone")], gestureId: "g1"))
    let before = (other: try Self.withoutOffsets(other.store.read { try $0.device(rows: true).json }, forkGuard: ""),
                  server: Self.rows(of: "A", on: network))

    let session = try await SyncReplicas([phone]).signIn(account: "A", token: network.server.token(for: "A"))
    #expect(session.decisions == [SignedOutDecision(product: "probe", counts: ["card": 1], counted: ["g1/0"])])
    await Self.settle([phone, other.engine])
    #expect(Self.rows(of: "A", on: network) == before.server)
    try await session.complete(["probe": answer])
    await Self.settle([phone, other.engine])

    let server = Self.rows(of: "A", on: network)
    let titles = server.map { $0.lattice.fields["title"]?.value }
    #expect(titles == (answer == .add ? ["From other", "From phone"] : ["From other"]))
    for engine in [phone, other.engine] {
      #expect(try engine.read(Rig.scope) { try $0.stored("card") }.map(\.values) == titles.map { ["title": $0!] })
    }
    if answer == .discard {
      #expect(server == before.server)
      #expect(try Self.withoutOffsets(other.store.read { try $0.device(rows: true).json }, forkGuard: "") == before.other)
    }
  }

  // MARK: A kill at every step

  // Each scenario is run once to learn its crash points and the store after each commit; then once per point, killed
  // there: the store reopens holding exactly what committed, and the app's resumption reaches the unkilled ending.
  @Test(arguments: KillScenario.allCases)
  func aKillAtAnyStepReopensToWhatCommittedAndResumes(_ scenario: KillScenario) async throws {
    let world = try await World(scenario)
    world.phone.killer.begin(killingAt: nil, store: world.phone.store)
    try await scenario.act(world)
    let recorded = world.phone.killer.recorded
    world.phone.killer.end()
    #expect(recorded.points.count >= 4, "\(scenario)")
    #expect(recorded.states.count == recorded.points.count / 2 + 1, "\(scenario): every commit is its own transaction")
    try await scenario.resume(world)
    try scenario.check(world)

    for point in recorded.points.indices {
      let world = try await World(scenario)
      world.phone.killer.begin(killingAt: point, store: world.phone.store)
      do {
        try await scenario.act(world)
      } catch {}
      #expect(world.phone.killer.isDead, "\(scenario): killed at \(recorded.points[point])")
      #expect(try world.phone.dump() == recorded.states[(point + 1) / 2], "\(scenario): killed at \(recorded.points[point])")
      world.phone.killer.end()
      try await scenario.resume(world)
      try scenario.check(world)
    }
  }

  // MARK: Helpers

  // A hello of the service of `registry`, served as `served`, nil for anonymous, and holding records as `holds` says.
  static func hello(holds: [String: Bool]?, as served: String?, serverTime: Int64 = Rig.startMs, registry: String = "probe") -> JSON {
    var body: JSON.Object = [
      "serverTime": JSON(serverTime), "epoch": "ep-1", "as": served.map(JSON.string) ?? .null, "schema": 2, "minSchema": 2,
      "registry": .string(registry),
    ]
    body["holdsRecords"] = holds.map { .object(JSON.Object(uniqueKeysWithValues: $0.map { ($0.key, .bool($0.value)) })) }
    return .object(body)
  }

  // Each engine's sender, then its puller for every scope, until neither has anything left to do; twice round, so each
  // device sees what the others sent.
  static func settle(_ engines: [SyncEngine]) async {
    for _ in 0..<2 {
      for engine in engines {
        while await engine.prober.step() == .again {}
        while await engine.sender.step() == .again {}
        engine.puller.wants.all()
        pulling: while true {
          switch await engine.puller.step() {
          case .pulled, .again, .frame: continue
          default: break pulling
          }
        }
      }
    }
  }

  // The server's rows of `account`'s probe scope, in record order.
  static func rows(of account: String, on network: SimNetwork) -> [Row] {
    (network.server.state.rows[ScopeKey(.product(account: account, name: "probe"))] ?? [:]).values.sorted { $0.key < $1.key }
  }
}

// A product that counts the seat changes the engine announces.
final class SeatChanges: ProductBinding {
  let product = "probe"
  let calls = Mutex(0)
  let completions = Mutex(0)
  let gate = Mutex<Gate?>(nil)
  let failing = Mutex(false)
  let trace: @Sendable (String) -> Void

  init(trace: @escaping @Sendable (String) -> Void = { _ in }) { self.trace = trace }

  func seatWillChange() async throws {
    calls.withLock { $0 += 1 }
    trace("prepare")
    await gate.withLock { $0 }?.pass()
    if failing.withLock({ $0 }) { throw RigError("seat preparation failed") }
  }

  func seatChangeFinished() async {
    completions.withLock { $0 += 1 }
    trace("finish")
  }

  var count: Int { calls.withLock { $0 } }
  var finished: Int { completions.withLock { $0 } }
}

extension Rig {
  // A sign-in as `account` over a hello saying in which products it holds records.
  func signIn(_ account: String, holds: [String: Bool]) async throws -> JoinedSignIn {
    transport.willAnswerHello(200, LifecycleTests.hello(holds: holds, as: account, registry: store.registry.name))
    return try await replicas.signIn(account: account, token: SessionToken("token-\(account)"))
  }

  // Every replica of the device, one line each: its state and account, its entries, and whether it is the active one,
  // is paused, or has an id outside `before`.
  func standing(since before: Set<String> = []) throws -> [String] {
    let device = try store.read { try $0.device() }
    return device.replicas.map { replica in
      let meta = replica.meta
      var line = meta.account.map { "\(meta.state.rawValue)(\($0))" } ?? meta.state.rawValue
      if replica.id == device.active { line += " active" }
      line += " entries: \(replica.outbox.count)"
      if meta.authPaused { line += " paused" }
      if !before.contains(replica.id) { line += " new id" }
      return line
    }.sorted()
  }

  func replicaIDs() throws -> Set<String> {
    Set(try store.read { try $0.replicaIDs() })
  }
}

// MARK: - §8.2 as a table

// One row of §8.2: its from, event and to as the spec writes them, and a run through the engine whose replicas, one line
// each (`Rig.standing`), are the row's `to`. "new id" marks a replica whose id the event minted.
struct ReplicaRow: Sendable, CustomTestStringConvertible {
  let from: String
  let event: String
  let to: [String]
  let run: @Sendable () async throws -> [String]

  var testDescription: String { "\(from) | \(event)" }

  // A device bound to `account` that signed out keeping one unsent entry, the anon replica now active.
  static func dormant(_ account: String) async throws -> Rig {
    let rig = try Rig(account: account)
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card000\(account.lowercased())", "Kept")]))
    try await rig.replicas.signOut().finish(.keep)
    rig.connectivity.set(online: true)
    return rig
  }

  // A bound replica of A whose push the server answers with `error` at 409.
  static func conflict(_ error: String) -> ReplicaRow {
    ReplicaRow(from: "any", event: error, to: ["anon entries: 0", "bound(A) active entries: 1 new id"]) {
      let rig = try Rig(account: "A")
      try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
      let before = try rig.replicaIDs()
      rig.transport.willAnswerPush(409, Rig.failure(error))
      _ = await rig.engine.sender.step()
      return try rig.standing(since: before)
    }
  }

  static let all: [ReplicaRow] = [
    ReplicaRow(from: "—", event: "first launch", to: ["anon active entries: 0 new id"]) {
      try Rig().standing()
    },
    ReplicaRow(from: "—", event: "sign-in as A, no dormant(A) and no rebound anon",
               to: ["anon entries: 0", "bound(A) active entries: 0 new id"]) {
      let rig = try Rig()
      let before = try rig.replicaIDs()
      _ = try await rig.signIn("A", holds: ["probe": true])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "dormant(A)", event: "sign-in as A", to: ["anon entries: 0", "bound(A) active entries: 1"]) {
      let rig = try await dormant("A")
      let before = try rig.replicaIDs()
      _ = try await rig.signIn("A", holds: ["probe": true])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "dormant(B)", event: "sign-in as A",
               to: ["anon entries: 0", "bound(A) active entries: 0 new id", "dormant(B) entries: 1"]) {
      let rig = try await dormant("B")
      let before = try rig.replicaIDs()
      _ = try await rig.signIn("A", holds: ["probe": false])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "anon, entries left after discards", event: "sign-in as A, no dormant(A)",
               to: ["bound(A) active entries: 1"]) {
      let rig = try Rig()
      try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")]))
      let before = try rig.replicaIDs()
      _ = try await rig.signIn("A", holds: ["probe": false])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "anon, entries left after discards", event: "sign-in as A with a dormant(A)",
               to: ["bound(A) active entries: 2"]) {
      let rig = try await dormant("A")
      try rig.commit(Gesture(changes: [Rig.card("card0002", "Offline")]))
      let before = try rig.replicaIDs()
      try await rig.signIn("A", holds: ["probe": true]).complete(["probe": .add])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "anon, no entries left", event: "sign-in", to: ["anon entries: 0", "bound(A) active entries: 0 new id"]) {
      let rig = try Rig()
      try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")]))
      let before = try rig.replicaIDs()
      try await rig.signIn("A", holds: ["probe": true]).complete(["probe": .discard])
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "anon", event: "sign-in as A with a decision still due", to: ["anon active entries: 1"]) {
      let rig = try Rig()
      try rig.commit(Gesture(changes: [Rig.card("card0001", "Offline")]))
      let before = try rig.replicaIDs()
      _ = try await rig.signIn("A", holds: ["probe": true])
      #expect(await rig.engine.sender.step() == .idle)
      #expect(rig.transport.pushes.isEmpty)
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "bound(A)", event: "sign-out, empty outbox, its confirm", to: ["anon active entries: 0", "dormant(A) entries: 0"]) {
      let rig = try Rig(account: "A")
      let before = try rig.replicaIDs()
      let session = try await rig.replicas.signOut()
      #expect(session.unsent == 0)
      try await session.finish(.keep)
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "bound(A)", event: "sign-out, Keep", to: ["anon active entries: 0", "dormant(A) entries: 1"]) {
      let rig = try Rig(account: "A")
      rig.connectivity.set(online: false)
      try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
      let before = try rig.replicaIDs()
      try await rig.replicas.signOut().finish(.keep)
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "bound(A)", event: "sign-out, Discard", to: ["anon active entries: 0"]) {
      let rig = try Rig(account: "A")
      rig.connectivity.set(online: false)
      try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
      let before = try rig.replicaIDs()
      try await rig.replicas.signOut().finish(.discard)
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "bound(A)", event: "401 / re-authentication as A",
               to: ["anon entries: 0", "bound(A) active entries: 1 paused", "anon entries: 0", "bound(A) active entries: 1"]) {
      let rig = try Rig(account: "A")
      try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
      let before = try rig.replicaIDs()
      rig.transport.willAnswerPush(401, Rig.failure("unauthenticated"))
      _ = await rig.engine.sender.step()
      let paused = try rig.standing(since: before)
      try rig.reauthenticate(SessionToken("token-2"))
      return try paused + rig.standing(since: before)
    },
    ReplicaRow(from: "dormant", event: "explicit discard", to: ["anon active entries: 0"]) {
      let rig = try await dormant("A")
      let before = try rig.replicaIDs()
      try rig.engine.discardDormant(account: "A")
      return try rig.standing(since: before)
    },
    ReplicaRow(from: "any", event: "fork guard",
               to: ["anon entries: 0 new id", "bound(A) active entries: 0 new id", "dormant(B) entries: 1 new id"]) {
      let rig = try await dormant("B")
      _ = try await rig.signIn("A", holds: ["probe": false])
      let before = try rig.replicaIDs()
      rig.forkGuard.save("fg_of-the-device-this-was-cloned-from")
      _ = try rig.relaunch()
      return try rig.standing(since: before)
    },
    conflict("replica-forked"),
    conflict("replica-foreign"),
    conflict("gap"),
    ReplicaRow(from: "any", event: "epoch change", to: ["anon entries: 0", "bound(A) active entries: 2 new id"]) {
      let rig = try Rig(account: "A")
      try rig.commit(Gesture(changes: [Rig.card("card0001", "One")]))
      rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
      _ = await rig.engine.sender.step()
      try rig.commit(Gesture(changes: [Rig.card("card0002", "Two")]))
      let before = try rig.replicaIDs()
      rig.transport.willAnswerPush(200, Rig.ok(lastN: 2, [Rig.admitted(2, seq: 2)], epoch: "ep-2"))
      _ = await rig.engine.sender.step()
      return try rig.standing(since: before)
    },
  ]
}

// A phone whose store outlives its engines, as its files would, beside its keychain and the fork guard's copy.
final class Phone {
  let killer = Killer()
  let store: Store
  let network: SimNetwork
  let clock: SimClock
  let tokens = InMemoryTokenStore()
  let connectivity = SwitchedConnectivity()
  var forkGuard = InMemoryForkGuardStore()
  var launches: UInt64 = 0
  var replicas: SyncReplicas
  var engine: SyncEngine { replicas.primary }

  // `account`: a replica bound to it before the first launch.
  init(on network: SimNetwork, clock: SimClock, account: String?) throws {
    self.network = network
    self.clock = clock
    store = try Store.inMemory(registry: Rig.probe, crashPoints: killer.crashPoints)
    if let account {
      let identities = Identities(random: SeededRandomSource(seed: 11))
      _ = try store.firstLaunch(identities: identities)
      _ = try store.signIn(account: account, holdsRecords: [:], decisions: [:], counted: [:], identities: identities)
      tokens.save(network.server.token(for: account), for: account)
    }
    replicas = try SyncReplicas([
      Phone.engine(store: store, network: network, clock: clock, tokens: tokens, forkGuard: forkGuard, connectivity: connectivity, seed: 1),
    ])
  }

  static func engine(store: Store, network: SimNetwork, clock: SimClock, tokens: InMemoryTokenStore, forkGuard: InMemoryForkGuardStore,
                     connectivity: SwitchedConnectivity, seed: UInt64) throws -> SyncEngine {
    let engine = try SyncEngine(
      config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false), store: store, transport: network, tokens: tokens,
      forkGuard: forkGuard, clock: clock.engineClock, random: SeededRandomSource(seed: seed), connectivity: connectivity)
    engine.releaseStore()
    return engine
  }

  // Another process over the same files.
  func relaunch() throws {
    launches += 1
    replicas = try SyncReplicas([
      Phone.engine(store: store, network: network, clock: clock, tokens: tokens, forkGuard: forkGuard, connectivity: connectivity,
                   seed: 1 + 100 * launches),
    ])
  }

  func dump() throws -> JSON {
    try store.read { try $0.device(rows: true).json }
  }

  func active() throws -> LoadedReplica {
    try store.read { try $0.device(rows: true).activeReplica }
  }

  func signIn(_ answer: LineageAnswer) async throws {
    let session = try await replicas.signIn(account: "A", token: network.server.token(for: "A"))
    if !session.isComplete { try await session.complete(["probe": answer]) }
  }
}

// One kill scenario's world: a server holding account A, another device of A, and the phone the kills land on.
final class World {
  let clock = SimClock(wallMs: Rig.startMs)
  let network: SimNetwork
  let other: SyncEngineTests.Device
  let phone: Phone
  var original = ""

  init(_ scenario: KillScenario) async throws {
    network = SyncEngineTests.network(clock)
    other = try SyncEngineTests.device(on: network, clock: clock, seed: 2)
    _ = try other.engine.commit(Rig.scope, Gesture(changes: [Rig.card("card000b", "From other")]))
    await LifecycleTests.settle([other.engine])
    phone = try Phone(on: network, clock: clock, account: scenario.signsIn ? nil : "A")
    if scenario.signsIn {
      _ = try phone.engine.commit(Rig.scope, Gesture(changes: [Rig.card("card000p", "From phone")]))
      return
    }
    _ = try phone.engine.commit(Rig.scope, Gesture(changes: [Rig.card("card000s", "Sent before")]))
    await LifecycleTests.settle([phone.engine])
    phone.connectivity.set(online: false)
    _ = try phone.engine.commit(Rig.scope, Gesture(changes: [Rig.card("card000u", "Unsent")]))
    original = try phone.active().id
  }
}

enum KillScenario: String, CaseIterable, CustomTestStringConvertible {
  case signInAdd, signInDiscard, signOutKeep, signOutDiscard, forkGuard

  var testDescription: String { rawValue }

  var signsIn: Bool { self == .signInAdd || self == .signInDiscard }

  // The steps the kills land on.
  func act(_ world: World) async throws {
    let phone = world.phone
    switch self {
    case .signInAdd, .signInDiscard:
      try await phone.signIn(self == .signInAdd ? .add : .discard)
      _ = await phone.engine.sender.step()
      phone.engine.puller.wants.all()
      _ = await phone.engine.puller.step()
    case .signOutKeep, .signOutDiscard:
      try await phone.replicas.signOut().finish(self == .signOutKeep ? .keep : .discard)
    case .forkGuard:
      phone.forkGuard = InMemoryForkGuardStore()
      try phone.relaunch()
    }
  }

  // What the app does in the process after: the engine starts, a sign-in still pending is answered as before, and one or a
  // sign-out that never began is made again; the phone signed out signs in again as A; then everything syncs.
  func resume(_ world: World) async throws {
    let phone = world.phone
    try phone.relaunch()
    await phone.engine.start()
    switch self {
    case .signInAdd, .signInDiscard:
      if let pending = try await phone.replicas.resumeSignIn() {
        try await pending.complete(["probe": self == .signInAdd ? .add : .discard])
      } else if try phone.active().meta.state == .anon {
        try await phone.signIn(self == .signInAdd ? .add : .discard)
      }
    case .signOutKeep, .signOutDiscard:
      if try phone.active().meta.state == .bound {
        try await phone.replicas.signOut().finish(self == .signOutKeep ? .keep : .discard)
      }
      #expect(phone.tokens.accounts() == [], "\(self): the token leaves with the account")
      #expect(try phone.engine.dormantReplicas().map(\.account) == (self == .signOutKeep ? ["A"] : []), "\(self)")
      phone.connectivity.set(online: true)
      try await phone.signIn(.add)
    case .forkGuard:
      phone.connectivity.set(online: true)
    }
    await LifecycleTests.settle([phone.engine, world.other.engine])
  }

  // The ending every kill must reach: the server holds A's records, each once, and both devices hold exactly them, the
  // phone bound to A with nothing left to send.
  func check(_ world: World) throws {
    let expected: [JSON?] = switch self {
    case .signInAdd: ["From other", "From phone"]
    case .signInDiscard: ["From other"]
    case .signOutKeep, .forkGuard: ["From other", "Sent before", "Unsent"]
    case .signOutDiscard: ["From other", "Sent before"]
    }
    let server = LifecycleTests.rows(of: "A", on: world.network)
    #expect(server.map { $0.lattice.fields["title"]?.value } == expected, "\(self)")
    let phone = try world.phone.active()
    #expect(phone.meta.state == .bound && phone.meta.account == "A", "\(self)")
    #expect(phone.outbox.isEmpty, "\(self)")
    #expect(phone.confirmed[Rig.scope]?.all == server, "\(self)")
    let other = try world.other.store.read { try $0.device(rows: true).activeReplica }
    #expect(other.confirmed[Rig.scope]?.all == server, "\(self)")
    if self == .forkGuard {
      #expect(phone.id != world.original, "\(self)")
      #expect(world.phone.forkGuard.load() == (try world.phone.store.read { try $0.deviceMeta()?.meta.forkGuard }), "\(self)")
    }
  }
}
