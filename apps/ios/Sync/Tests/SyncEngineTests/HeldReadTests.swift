import Foundation
import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncStore
import SyncTesting
import Testing

// Account decisions with a bind landing beside a held read (`ReadPoint`). A held read keeps a thread of the test
// process's pool, which has one per core, so these run one at a time: side by side they can hold every thread.
@Suite(.serialized) struct HeldReadTests {
  // The finish reads what is bound once the pending sign-ins are given up. Rails, signing in as the account beside the
  // seat when the sign-out began, bound by its own engine start while the finish's read of its sign-in is held, makes the
  // sign-out ask again before any replica finishes, and the next sign-out reaches both. Read bound before giving up,
  // rails read as unbound and then as not pending: the seat signed out, and rails stayed bound apart from it.
  @Test(.timeLimit(.minutes(1))) func aBindBesideTheFinishsGivingUpMakesTheSignOutAskAgain() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let seat = try Rig(account: "A", freshHelloFallback: false)
    let rails = try Rig(registry: Rig.shelf, crashPoints: reads.crashPoints, path: directory.appending(path: "rails.sqlite").path,
                        freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-1")) }
    let replicas = try SyncReplicas([seat.engine, rails.engine])
    let signOut = try await replicas.signOut()

    let gate = Gate()
    rails.transport.willAnswerHello(200, ReplicasTests.signedIn(as: "A", registry: Rig.shelf), after: gate)
    let starting = Task { await rails.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let finishing = Task { try await signOut.finish(.keep) }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()

    await #expect(throws: EngineError.signOutMissed(composition: "shelf")) { try await finishing.value }
    #expect(try [seat.engine.signedInAccount(), rails.engine.signedInAccount()] == ["A", "A"])

    let again = try await replicas.signOut()
    try await again.finish(.keep)

    #expect(try [seat.engine.signedInAccount(), rails.engine.signedInAccount()] == [nil, nil])
    #expect([seat.tokens.accounts(), rails.tokens.accounts()] == [[], []])
  }

  // A re-key reaching a replica that holds no account by then, its sign-in given up while the list's read of it was held,
  // takes nothing: that replica already keeps the seat's rule, so the person's sign-out begins, and no token is left for
  // an account rails no longer holds.
  @Test(.timeLimit(.minutes(1))) func aSignInGivenUpBesideTheReKeysReadLeavesTheSignOutToBegin() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let shared = try Rig(account: "A", token: SessionToken("token-A2"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), crashPoints: reads.crashPoints,
                        path: directory.appending(path: "rails.sqlite").path, freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-A1")) }
    let replicas = try SyncReplicas([shared.engine, rails.engine])
    try shared.engine.reauthenticate(token: SessionToken("token-A3"))

    reads.holdNext()
    let signingOut = Task { try await replicas.signOut() }
    await reads.held()
    try rails.engine.cancelSignIn(account: "A")
    reads.release()
    let signOut = try await signingOut.value

    #expect(signOut.parts.map(\.engine.registry.name) == ["shelf"])
    #expect(try [rails.engine.signedInAccount(), rails.engine.pendingSignIn()] == [nil, nil])
    #expect(rails.tokens.accounts() == [])
  }

  // The seat's own account is one read too: the seat's pending sign-in binding while the list's read of it is held reads
  // as the seat signing in as A, so rails' sign-in pending as A under the seat's token stays. Read as two, the seat reads
  // as holding none, and rails' sign-in is given up as another account's.
  @Test(.timeLimit(.minutes(1))) func aSeatBindingBesideTheListsReadOfItLeavesRailsSignInPending() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let shared = try Rig(registry: Rig.shelf, crashPoints: reads.crashPoints, path: directory.appending(path: "shared.sqlite").path,
                         freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    shared.transport.willAnswerHello(502)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await shared.engine.signIn(account: "A", token: SessionToken("token-A1")) }
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-A1")) }
    let replicas = try SyncReplicas([shared.engine, rails.engine])

    let gate = Gate()
    shared.transport.willAnswerHello(200, ReplicasTests.signedIn(as: "A", registry: shared.engine.registry), after: gate)
    let starting = Task { await shared.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let aligning = Task { try await replicas.alignWithSeat() }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()
    try await aligning.value

    #expect(try shared.engine.signedInAccount() == "A")
    #expect(try rails.engine.pendingSignIn() == "A")
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A1"))
  }

  // The re-key decides from one read of what a replica holds: a pending sign-in's bind landing while that read is held
  // finds rails signing in by the list's read and bound by the take's, so rails ends bound under the seat's token. Read as
  // two, bound and then pending, the bind falls between them, rails reads as holding none and keeps the token the seat
  // replaced.
  @Test(.timeLimit(.minutes(1))) func aBindLandingBesideTheReKeysReadStillLeavesRailsUnderTheSeatsToken() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let shared = try Rig(account: "A", token: SessionToken("token-A1"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), crashPoints: reads.crashPoints,
                        path: directory.appending(path: "rails.sqlite").path, freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-A1")) }
    let replicas = try SyncReplicas([shared.engine, rails.engine])

    let gate = Gate()
    rails.transport.willAnswerHello(200, ReplicasTests.signedIn(as: "A", registry: rails.engine.registry), after: gate)
    let starting = Task { await rails.engine.start() }
    await gate.arrival()
    try shared.engine.reauthenticate(token: SessionToken("token-A2"))

    reads.holdNext()
    let aligning = Task { try await replicas.alignWithSeat() }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()
    try await aligning.value

    #expect(try rails.engine.signedInAccount() == "A")
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A2"))
  }

  // A Cancel of a sign-in that threw part way reads the replicas bound to the account once their pending sign-ins are
  // given up: rails, bound by its own engine start while the Cancel's read of its sign-in is held, is signed out beside
  // the seat's sign-in given up, the store's refusal to give up a sign-in that bound being no failure. Read bound first,
  // rails read as unbound and then as not pending, and stayed bound apart from the seat.
  @Test(.timeLimit(.minutes(1))) func aCancelOfASignInThatThrewPartWaySignsOutAReplicaBoundBesideIt() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    let probe = try Rig(crashPoints: reads.crashPoints, path: directory.appending(path: "probe.sqlite").path, freshHelloFallback: false)
    shelf.transport.willAnswerHello(502)
    probe.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await shelf.engine.signIn(account: "A", token: SessionToken("token-1")) }
    await #expect(throws: EngineError.unreachable) { try await probe.engine.signIn(account: "A", token: SessionToken("token-1")) }
    let replicas = try SyncReplicas([shelf.engine, probe.engine])

    let gate = Gate()
    probe.transport.willAnswerHello(200, ReplicasTests.signedIn(as: "A", registry: Rig.probe), after: gate)
    let starting = Task { await probe.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let cancelling = Task { try await replicas.cancelSignIn(account: "A") }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()

    #expect(try await cancelling.value)
    #expect(try [shelf.engine.pendingSignIn(), probe.engine.signedInAccount()] == [nil, nil])
    #expect([shelf.tokens.accounts(), probe.tokens.accounts()] == [[], []])
  }

  // The same bind beside the Cancel of a sign-in begun beside a seat bound before it: rails, which this sign-in started, is
  // signed out, and the seat stays, for the read that found rails signing in said the seat was bound before.
  @Test(.timeLimit(.minutes(1))) func aCancelSignsOutAReplicaBoundBesideItAndLeavesTheSeatBoundBefore() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "replicas-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let seat = try Rig(account: "A", registry: Rig.shelf)
    let rails = try Rig(crashPoints: reads.crashPoints, path: directory.appending(path: "rails.sqlite").path, freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    let replicas = try SyncReplicas([seat.engine, rails.engine])
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-2")) }

    let gate = Gate()
    rails.transport.willAnswerHello(200, ReplicasTests.signedIn(as: "A", registry: Rig.probe), after: gate)
    let starting = Task { await rails.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let cancelling = Task { try await replicas.cancelSignIn(account: "A") }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()

    #expect(try await cancelling.value)
    #expect(try [seat.engine.signedInAccount(), rails.engine.signedInAccount()] == ["A", nil])
    #expect([seat.tokens.accounts(), rails.tokens.accounts()] == [["A"], []])
  }

  // A sign-in decides from one read of what the replica holds. A pending sign-in as the same account, bound by engine
  // start while that read is held, makes the store refuse the sign-in as one from bound; it is decided again from what
  // the replica holds then, so it re-authenticates under the new token rather than throwing the store's refusal.
  @Test(.timeLimit(.minutes(1))) func aSignInBesideABindOfItsAccountReauthenticatesUnderItsToken() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "lifecycle-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let rig = try Rig(crashPoints: reads.crashPoints, path: directory.appending(path: "store.sqlite").path, freshHelloFallback: false)
    rig.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rig.engine.signIn(account: "A", token: SessionToken("token-1")) }

    let gate = Gate()
    rig.transport.willAnswerHello(200, LifecycleTests.hello(holds: [:], as: "A"), after: gate)
    let starting = Task { await rig.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let signingIn = Task { try await rig.engine.signIn(account: "A", token: SessionToken("token-2")) }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()
    let signIn = try await signingIn.value

    #expect(signIn.isComplete)
    #expect(try rig.engine.signedInAccount() == "A")
    #expect(rig.tokens.token(for: "A") == SessionToken("token-2"))
  }

  // The same read and refusal for a sign-in as another account: decided again, it throws `signedIn` naming the account
  // engine start bound, and the token it saved for its own goes with it rather than waiting for launch's cleanup.
  @Test(.timeLimit(.minutes(1))) func aSignInAsAnotherAccountBesideABindNamesItAndDeletesItsOwnToken() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "lifecycle-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let reads = ReadPoint()
    let rig = try Rig(crashPoints: reads.crashPoints, path: directory.appending(path: "store.sqlite").path, freshHelloFallback: false)
    rig.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rig.engine.signIn(account: "A", token: SessionToken("token-1")) }

    let gate = Gate()
    rig.transport.willAnswerHello(200, LifecycleTests.hello(holds: [:], as: "A"), after: gate)
    let starting = Task { await rig.engine.start() }
    await gate.arrival()

    reads.holdNext()
    let signingIn = Task { try await rig.engine.signIn(account: "B", token: SessionToken("token-2")) }
    await reads.held()
    gate.open()
    await starting.value
    reads.release()

    await #expect(throws: EngineError.signedIn(account: "A")) { try await signingIn.value }
    #expect(try rig.engine.signedInAccount() == "A")
    #expect(rig.tokens.accounts() == ["A"])
  }
}
