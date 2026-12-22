import Foundation
import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncStore
import SyncTesting
import Testing

// §2.4 Product rails on one phone: two replicas, the probe's and the shelf's, each an engine over its own store, and what
// an account change that reaches them both leaves when one of them is stopped, fails, binds late or is cancelled; and how a
// replica a stop left behind catches up.
struct ReplicasTests {
  private static let card = Gesture(changes: [Rig.card("card0001", "One")], gestureId: "g1")

  // A hello served as `account`, holding records in every product or in none, that names the registry's composition from
  // the version that names one.
  static func signedIn(as account: String, registry: Registry, holds: Bool = false) -> JSON {
    let holdsRecords = JSON.Object(uniqueKeysWithValues: registry.products.map { ($0.name, JSON.bool(holds)) })
    var body: JSON.Object = ["serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": .string(account), "schema": JSON(registry.version),
                             "minSchema": JSON(registry.minVersion), "holdsRecords": .object(holdsRecords)]
    if registry.helloNamesComposition { body["composition"] = .string(registry.name) }
    return .object(body)
  }

  // Two products that act through one runner are served by one replica, and say which serve them when they are not.
  @Test func aProductIsServedByOneReplicaAlone() throws {
    let first = try Rig()
    let second = try Rig()
    let shelf = try Rig(registry: Rig.shelf)

    #expect(throws: ReplicasError.servedTwice(product: "probe", first: "probe", second: "probe")) {
      try SyncReplicas([first.engine, second.engine])
    }
    #expect(throws: ReplicasError.unserved(product: "gym")) { try SyncReplicas(first.engine).serving("gym") }
    let apart = #expect(throws: ReplicasError.self) { try SyncReplicas([first.engine, shelf.engine]).serving("probe", with: "shelf") }
    #expect(apart?.description == "probe syncs through probe and shelf through shelf, but the two share one replica")
  }

  // A replica beside the seat a hello holds stopped is left out of the sign-in before its products hear of a seat change,
  // its token is saved or its store is written; the seat signs in.
  @Test func aStoppedReplicaIsLeftOutOfTheSignInBeforeAnythingOfItChanges() async throws {
    let seatChanges = SeatChanges()
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), bindings: [seatChanges], freshHelloFallback: false)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: nil))
    await rails.engine.start()

    let shared = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shared.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let replicas = try SyncReplicas([shared.engine, rails.engine])

    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(signIn.isComplete)
    #expect(try shared.engine.signedInAccount() == "A")
    #expect(try rails.engine.signedInAccount() == nil)
    #expect(try rails.engine.pendingSignIn() == nil)
    #expect(rails.tokens.accounts() == [])
    #expect(seatChanges.count == 0)
    #expect(rails.transport.calls == [.hello(token: nil)])
  }

  // The seat leads the sign-in: a seat a hello holds stopped throws its stop before any replica changes, so none binds
  // apart from it and no catch-up has a sign-in to undo. The replica beside it says no hello and keeps no token.
  @Test func aStoppedSeatThrowsItsStopBeforeAnyReplicaBinds() async throws {
    let seat = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    seat.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: nil))
    await seat.engine.start()

    let other = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    other.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let replicas = try SyncReplicas([seat.engine, other.engine])

    await #expect(throws: EngineError.compositionStopped(.compositionMismatch(expected: "probe", served: "roadmap"))) {
      try await replicas.signIn(account: "A", token: SessionToken("token-1"))
    }

    #expect(try [seat.engine.signedInAccount(), other.engine.signedInAccount()] == [nil, nil])
    #expect(try [seat.engine.pendingSignIn(), other.engine.pendingSignIn()] == [nil, nil])
    #expect([seat.tokens.accounts(), other.tokens.accounts()] == [[], []])
    #expect(other.transport.calls == [])
    #expect(try await replicas.catchUp() == nil)
    #expect(try other.engine.dormantReplicas() == [])
  }

  // A stop the seat's own sign-in hello finds is the sign-in's: the seat gives its sign-in up and throws the stop, and
  // the replica beside it, which comes after, is never reached.
  @Test func aStopTheSeatsOwnSignInHelloFindsIsThrownBeforeTheReplicaBesideIt() async throws {
    let seat = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    seat.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))

    let other = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    other.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let replicas = try SyncReplicas([seat.engine, other.engine])

    await #expect(throws: EngineError.compositionStopped(.compositionMismatch(expected: "probe", served: "roadmap"))) {
      try await replicas.signIn(account: "A", token: SessionToken("token-1"))
    }

    #expect(try [seat.engine.pendingSignIn(), other.engine.signedInAccount()] == [nil, nil])
    #expect(seat.tokens.accounts() == [])
    #expect(other.transport.calls == [])
  }

  // A seat a hello holds stopped but bound to the account takes a sign-in again as it, a refreshed session: the stop is
  // not the sign-in's, so nothing throws, and every replica bound to the account takes the new token.
  @Test func aStoppedSeatBoundToTheAccountTakesItsNewTokenWithEveryReplica() async throws {
    let seat = try Rig(account: "A", token: SessionToken("token-1"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                       freshHelloFallback: false)
    seat.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    await seat.engine.start()
    #expect(seat.engine.compositionStop != nil)

    let other = try Rig(account: "A", token: SessionToken("token-1"), registry: Rig.shelf, freshHelloFallback: false)
    let replicas = try SyncReplicas([seat.engine, other.engine])

    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-2"))

    #expect(signIn.isComplete)
    #expect([seat.tokens.token(for: "A"), other.tokens.token(for: "A")] == [SessionToken("token-2"), SessionToken("token-2")])
  }

  // A Cancel undoes what the sign-in did: the replica it bound at once signs out again with Keep, and the one still asking
  // gives its sign-in up. Once no replica holds the sign-in, a Cancel changes nothing.
  @Test func aCancelSignsOutTheReplicaThisSignInBound() async throws {
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))

    let probe = try Rig(freshHelloFallback: false)
    try probe.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    probe.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true))

    let replicas = try SyncReplicas([shelf.engine, probe.engine])
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))
    #expect(!signIn.isComplete)
    #expect(try shelf.engine.signedInAccount() == "A")

    #expect(try await replicas.cancel(signIn))

    #expect(try [shelf.engine.signedInAccount(), probe.engine.signedInAccount()] == [nil, nil])
    #expect(try [shelf.engine.pendingSignIn(), probe.engine.pendingSignIn()] == [nil, nil])
    #expect([shelf.tokens.accounts(), probe.tokens.accounts()] == [[], []])
    #expect(try await replicas.cancel(signIn) == false)
  }

  // A Cancel never signs out a replica bound another way: one bound to the account before the sign-in reached it keeps its
  // seat and its token, while the replica still asking gives its sign-in up.
  @Test func aCancelLeavesBoundAReplicaBoundBeforeTheSignIn() async throws {
    let bound = try Rig(account: "A", registry: Rig.shelf)

    let probe = try Rig(freshHelloFallback: false)
    try probe.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    probe.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true))

    let replicas = try SyncReplicas([bound.engine, probe.engine])
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(try await replicas.cancel(signIn))

    #expect(try probe.engine.pendingSignIn() == nil)
    #expect(probe.tokens.accounts() == [])
    #expect(try bound.engine.signedInAccount() == "A")
    #expect(bound.tokens.token(for: "A") == SessionToken("token-1"))
  }

  // A sign-in that threw part way leaves the app no `JoinedSignIn`: its Cancel signs out the replica it bound all the same.
  @Test func aCancelOfASignInThatThrewPartWaySignsOutWhatItBound() async throws {
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let probe = try Rig(freshHelloFallback: false)
    probe.transport.willAnswerHello(502)
    let replicas = try SyncReplicas([shelf.engine, probe.engine])
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-1")) }

    #expect(try await replicas.cancelSignIn(account: "A"))

    #expect(try [shelf.engine.signedInAccount(), probe.engine.pendingSignIn()] == [nil, nil])
    #expect([shelf.tokens.accounts(), probe.tokens.accounts()] == [[], []])
  }

  // What must stand after a Cancel, for each way the seat and rails can stand before a sign-in as A, in the launch the
  // sign-in began in and in the next one. A pending sign-in says what was bound before it began, `beside seat` or nothing,
  // and under which token it was begun. The sign-in ends part way: rails' server is out of reach, or the seat's where
  // rails is bound already.
  @Test func aCancelLeavesEveryReplicaAsItStoodBeforeTheSignIn() async throws {
    enum Before {
      case bound, absent
      case pending(boundBefore: [String], token: String)

      func rig(_ registry: Registry) throws -> Rig {
        switch self {
        case .bound: return try Rig(account: "A", registry: registry, freshHelloFallback: false)
        case .absent: return try Rig(registry: registry, freshHelloFallback: false)
        case .pending(let boundBefore, let token):
          let rig = try Rig(registry: registry, freshHelloFallback: false)
          _ = try rig.store.beginSignIn(account: "A", boundBefore: boundBefore)
          rig.tokens.save(SessionToken(token), for: "A")
          return rig
        }
      }
    }
    let first = Before.pending(boundBefore: [], token: "token-1")
    let cases: [(name: String, seat: Before, rails: Before, seatAnswers: Bool)] = [
      ("bound, bound", .bound, .bound, true),
      ("bound, pending beside the seat", .bound, .pending(boundBefore: ["shelf"], token: "token-1"), true),
      ("bound, pending from the sign-in that bound the seat", .bound, first, true),
      ("bound, pending from before the seat signed in again", .bound, .pending(boundBefore: [], token: "token-0"), true),
      ("bound, absent", .bound, .absent, true),
      ("pending, bound", first, .bound, false),
      ("pending, pending", first, first, true),
      ("pending, absent", first, .absent, true),
      ("absent, bound", .absent, .bound, true),
      ("absent, pending", .absent, first, true),
      ("absent, absent", .absent, .absent, true),
    ]

    var stands: [String] = []
    for restarts in [false, true] {
      for before in cases {
        let seat = try before.seat.rig(Rig.shelf)
        let rails = try before.rails.rig(Rig.probe)
        var replicas = try SyncReplicas([seat.engine, rails.engine])
        if before.seatAnswers {
          seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
        } else {
          seat.transport.willAnswerHello(502)
        }
        rails.transport.willAnswerHello(502)
        _ = try? await replicas.signIn(account: "A", token: SessionToken("token-2"))

        if restarts { replicas = try SyncReplicas([seat.relaunch(), rails.relaunch()]) }
        let cancelled = try await replicas.cancelSignIn(account: "A")

        let held = try replicas.engines.map { try $0.heldAccount().map { "\($0)" } ?? "none" }
        let tokens = [seat, rails].map { $0.tokens.token(for: "A")?.value ?? "none" }
        stands.append("\(before.name): \(cancelled ? "cancelled" : "nothing pending") · \(held.joined(separator: " ")) · \(tokens.joined(separator: " "))")
      }
    }

    let out = "cancelled · none none · none none"
    let seatStays = #"cancelled · bound("A") none · token-2 none"#
    let expected = [
      #"bound, bound: nothing pending · bound("A") bound("A") · token-2 token-2"#,
      "bound, pending beside the seat: \(seatStays)",
      "bound, pending from the sign-in that bound the seat: \(out)",
      "bound, pending from before the seat signed in again: \(seatStays)",
      "bound, absent: \(seatStays)",
      "pending, bound: \(out)",
      "pending, pending: \(out)",
      "pending, absent: \(out)",
      "absent, bound: \(out)",
      "absent, pending: \(out)",
      "absent, absent: \(out)",
    ]
    #expect(stands == expected + expected)
  }

  // A catch-up's question asked again by a resume, as a recount asks it, in the launch it began in and in the next one: the
  // Cancel gives up rails' sign-in alone, for its store still says the seat was bound before it.
  @Test func aCancelOfAResumedCatchUpLeavesTheSeatBound() async throws {
    let seat = try Rig(account: "A", registry: Rig.shelf)
    let rails = try Rig(freshHelloFallback: false)
    try rails.commit(Self.card)
    let asks = Self.signedIn(as: "A", registry: Rig.probe, holds: true)

    for restarts in [false, true] {
      var replicas = try SyncReplicas([seat.engine, rails.engine])
      rails.transport.willAnswerHello(200, asks)
      let caughtUp = try #require(try await replicas.catchUp())
      #expect(!caughtUp.isComplete)

      if restarts { replicas = try SyncReplicas([seat.relaunch(), rails.relaunch()]) }
      rails.transport.willAnswerHello(200, asks)
      let resumed = try #require(try await replicas.resumeSignIn())
      #expect(!resumed.isComplete)

      #expect(try await replicas.cancel(resumed))
      #expect(try [seat.engine.signedInAccount(), rails.engine.pendingSignIn()] == ["A", nil])
      #expect([seat.tokens.accounts(), rails.tokens.accounts()] == [["A"], []])
    }
  }

  // A true first sign-in: the seat bound, rails asks, and the app closes. The next launch asks again by its catch-up, which
  // goes on with that sign-in, or by a resume, and the Cancel signs the seat out with it.
  @Test func aCancelOfAFirstSignInAskedAgainAtTheNextLaunchSignsBothOut() async throws {
    let catchesUp = { (replicas: SyncReplicas) in try await replicas.catchUp() }
    let resumes = { (replicas: SyncReplicas) in try await replicas.resumeSignIn() }
    for asksAgain in [catchesUp, resumes] {
      let seat = try Rig(registry: Rig.shelf, freshHelloFallback: false)
      let rails = try Rig(freshHelloFallback: false)
      try rails.commit(Self.card)
      seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
      rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true))
      let signIn = try await SyncReplicas([seat.engine, rails.engine]).signIn(account: "A", token: SessionToken("token-1"))
      #expect(!signIn.isComplete)

      let relaunched = try SyncReplicas([seat.relaunch(), rails.relaunch()])
      rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true))
      let asked = try #require(try await asksAgain(relaunched))
      #expect(!asked.isComplete)

      #expect(try await relaunched.cancel(asked))
      #expect(try relaunched.engines.map { try $0.heldAccount()?.account } == [nil, nil])
      #expect([seat.tokens.accounts(), rails.tokens.accounts()] == [[], []])
    }
  }

  // A third replica catches up beside two bound long before: its Cancel, in this launch or the next, leaves both. The same
  // question in a first sign-in, one of three replicas bound by it and one failing, signs out what that sign-in bound.
  @Test func aCancelOfAThirdReplicasSignInLeavesTheTwoBoundBeforeIt() async throws {
    let attic = try Registry(json: JSON(parsing: Array(String(decoding: Rig.shelf.json.jcs, as: UTF8.self).replacing("shelf", with: "attic").utf8)))
    for restarts in [false, true] {
      let seat = try Rig(account: "A", registry: Rig.shelf)
      let rails = try Rig(account: "A")
      let third = try Rig(registry: attic, freshHelloFallback: false)
      third.transport.willAnswerHello(502)
      var replicas = try SyncReplicas([seat.engine, rails.engine, third.engine])
      await #expect(throws: EngineError.unreachable) { try await replicas.catchUp() }

      if restarts { replicas = try SyncReplicas([seat.relaunch(), rails.relaunch(), third.relaunch()]) }
      #expect(try await replicas.cancelSignIn(account: "A"))
      #expect(try replicas.engines.map { try $0.heldAccount()?.account } == ["A", "A", nil])
    }

    let seat = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(freshHelloFallback: false)
    let third = try Rig(registry: attic, freshHelloFallback: false)
    seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) {
      try await SyncReplicas([seat.engine, rails.engine, third.engine]).signIn(account: "A", token: SessionToken("token-1"))
    }

    let relaunched = try SyncReplicas([seat.relaunch(), rails.relaunch(), third.relaunch()])
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe))
    third.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await relaunched.catchUp() }
    #expect(try relaunched.engines.map { try $0.signedInAccount() } == ["A", "A", nil])

    #expect(try await relaunched.cancelSignIn(account: "A"))
    #expect(try relaunched.engines.map { try $0.heldAccount()?.account } == [nil, nil, nil])
  }

  // A sign-in again that leaves out a replica a stop holds, its first sign-in still pending there, does not go on with that
  // one: a third replica it signs in begins beside the seat, bound by then, so its Cancel leaves the seat bound.
  @Test func aSignInAgainBesideAStoppedPendingSignInBeginsAnew() async throws {
    let attic = try Registry(json: JSON(parsing: Array(String(decoding: Rig.shelf.json.jcs, as: UTF8.self).replacing("shelf", with: "attic").utf8)))
    let seat = try Rig(account: "A", registry: Rig.shelf)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    _ = try rails.store.beginSignIn(account: "A")
    rails.tokens.save(SessionToken("token-1"), for: "A")
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    await rails.engine.start()

    let third = try Rig(registry: attic, freshHelloFallback: false)
    third.transport.willAnswerHello(502)
    let replicas = try SyncReplicas([seat.engine, rails.engine, third.engine])
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-2")) }

    #expect(try await replicas.cancelSignIn(account: "A"))
    #expect(try replicas.engines.map { try $0.heldAccount()?.account } == ["A", nil, nil])
  }

  // A seat still signing in tells nothing of what was bound before: rails, pending under an older token, takes the seat's
  // and keeps what its store says, so the Cancel signs out the third replica too, bound by its own engine start since.
  @Test func aSignInReKeyedBesideASeatSigningInKeepsWhatItsStoreSays() async throws {
    let attic = try Registry(json: JSON(parsing: Array(String(decoding: Rig.shelf.json.jcs, as: UTF8.self).replacing("shelf", with: "attic").utf8)))
    let seat = try Rig(registry: Rig.shelf)
    _ = try seat.store.beginSignIn(account: "A")
    seat.tokens.save(SessionToken("token-2"), for: "A")
    let rails = try Rig()
    _ = try rails.store.beginSignIn(account: "A")
    rails.tokens.save(SessionToken("token-1"), for: "A")
    let third = try Rig(account: "A", token: SessionToken("token-2"), registry: attic)

    let replicas = try SyncReplicas([seat.engine, rails.engine, third.engine])
    #expect(rails.tokens.token(for: "A") == SessionToken("token-2"))

    #expect(try await replicas.cancelSignIn(account: "A"))
    #expect(try replicas.engines.map { try $0.heldAccount()?.account } == [nil, nil, nil])
  }

  // A stop the sign-in's own hello finds (the store at 17 still waits for its first named hello) gives that replica's
  // sign-in up, its copy of the token with it, while the other signs in; the prober asks the stopped store again. Nothing
  // of that sign-in stays to be read as under way: once the stop clears, a sign-in again whose replica asks a decision is
  // a new one, and its Cancel leaves bound the replica the first bound.
  @Test func aStopFoundByAReplicasOwnSignInHelloGivesThatSignInUp() async throws {
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))

    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.random.queue(raw: .max, count: 8)
    try rails.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    rails.transport.willAnswerHello(502)
    await rails.engine.start()
    #expect(rails.engine.compositionStop == nil)

    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    let replicas = try SyncReplicas([shelf.engine, rails.engine])
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-1"))

    #expect(signIn.isComplete)
    #expect(try shelf.engine.signedInAccount() == "A")
    #expect(try rails.engine.pendingSignIn() == nil)
    #expect(rails.tokens.accounts() == [])
    #expect(rails.engine.compositionStop == .compositionMismatch(expected: "probe", served: "roadmap"))
    #expect(await rails.engine.prober.step() == .wait(ms: 1_000))
    #expect(try await replicas.resumeSignIn() == nil)

    rails.clock.advance(ms: 1_000)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "probe", as: nil))
    #expect(await rails.engine.prober.step() == .again)
    #expect(rails.engine.compositionStop == nil)

    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry, holds: true))
    let again = try await replicas.signIn(account: "A", token: SessionToken("token-2"))
    #expect(!again.isComplete)

    #expect(try await replicas.cancel(again))

    #expect(try [shelf.engine.signedInAccount(), rails.engine.pendingSignIn()] == ["A", nil])
    #expect([shelf.tokens.token(for: "A"), rails.tokens.token(for: "A")] == [SessionToken("token-2"), nil])
  }

  // A sign-in left pending by a server out of reach is the app's to restore: a stop the engine start's hello finds keeps
  // it pending under its token, and the resume the app asks for then throws the stop, as a server out of reach does,
  // rather than answering a sign-in that reached nothing.
  @Test func aStopFoundAtEngineStartKeepsThePendingSignInForTheResumeToThrow() async throws {
    let primary = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    primary.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await primary.engine.signIn(account: "A", token: SessionToken("token-1")) }

    primary.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    await primary.engine.start()

    #expect(primary.engine.compositionStop == .compositionMismatch(expected: "probe", served: "roadmap"))
    #expect(try primary.engine.pendingSignIn() == "A")
    #expect(primary.tokens.token(for: "A") == SessionToken("token-1"))

    let replicas = try SyncReplicas([primary.engine])
    await #expect(throws: EngineError.compositionStopped(.compositionMismatch(expected: "probe", served: "roadmap"))) {
      try await replicas.resumeSignIn()
    }
    #expect(try primary.engine.pendingSignIn() == "A")
  }

  // A resume whose every pending replica's hello finds a stop reached nothing: it throws the stop, and the sign-in stays
  // pending under its token, never read as complete.
  @Test func aResumeWhoseHelloFindsAStopThrowsItAndKeepsTheSignInPending() async throws {
    let primary = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    primary.random.queue(raw: .max, count: 4)
    primary.transport.willAnswerHello(502)
    await primary.engine.start()
    await #expect(throws: EngineError.unreachable) { try await primary.engine.signIn(account: "A", token: SessionToken("token-1")) }

    primary.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    let replicas = try SyncReplicas([primary.engine])

    await #expect(throws: EngineError.compositionStopped(.compositionMismatch(expected: "probe", served: "roadmap"))) {
      try await replicas.resumeSignIn()
    }
    #expect(try primary.engine.pendingSignIn() == "A")
    #expect(primary.tokens.token(for: "A") == SessionToken("token-1"))
  }

  // A resume that reaches one replica's pending sign-in throws no stop for another a stop holds: the one reached is the
  // part, and the stopped one keeps its sign-in pending, still under way, for once its stop clears.
  @Test func aResumeReachingOneReplicaThrowsNoStopForTheOneAStopHolds() async throws {
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    shelf.transport.willAnswerHello(502)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await shelf.engine.signIn(account: "A", token: SessionToken("token-1")) }
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-1")) }
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    await rails.engine.start()
    let replicas = try SyncReplicas([shelf.engine, rails.engine])

    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let resumed = try #require(try await replicas.resumeSignIn())

    #expect(resumed.isComplete)
    #expect(resumed.parts.map(\.engine.registry.name) == ["shelf"])
    #expect(try [shelf.engine.signedInAccount(), rails.engine.pendingSignIn()] == ["A", "A"])
  }

  // A resume decides each replica's part from one read of what it holds. Rails, signing in beside a seat whose sign-in
  // asks a decision, bound by its own engine start while the seat's hello is out, reads as bound: it is a part, and the
  // person's Cancel signs it out with the seat. Read as two, bound before the seat's hello and pending after it, rails
  // read as neither, and the Cancel left it bound apart from the seat.
  @Test(.timeLimit(.minutes(1))) func aReplicaItsOwnStartBindsDuringTheSeatsResumeIsSignedOutByTheCancel() async throws {
    let seat = try Rig(freshHelloFallback: false)
    try seat.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let rails = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    seat.transport.willAnswerHello(502)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await seat.engine.signIn(account: "A", token: SessionToken("token-1")) }
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-1")) }
    let replicas = try SyncReplicas([seat.engine, rails.engine])

    let railsHello = Gate()
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf), after: railsHello)
    let starting = Task { await rails.engine.start() }
    await railsHello.arrival()

    let seatHello = Gate()
    seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true), after: seatHello)
    let resuming = Task { try await replicas.resumeSignIn() }
    await seatHello.arrival()
    railsHello.open()
    await starting.value
    seatHello.open()
    let resumed = try #require(try await resuming.value)

    #expect(resumed.parts.map(\.engine.registry.name) == ["probe", "shelf"])
    #expect(try await replicas.cancel(resumed))
    #expect(try [seat.engine.signedInAccount(), rails.engine.signedInAccount()] == [nil, nil])
  }

  // A Cancel signs out every replica bound to the account once the pending sign-ins are given up, but for those bound
  // before the sign-in. Rails, a part still asking its decision when the resume returned, bound since by its own engine
  // start, is signed out beside the seat's sign-in given up. Read from the parts complete when the sign-in was made,
  // rails was skipped and stayed bound apart from the seat.
  @Test @MainActor func aCancelSignsOutAPartItsOwnStartBoundAfterItAsked() async throws {
    let seat = try Rig(freshHelloFallback: false)
    try seat.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    let rails = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    try rails.commit(Gesture(changes: [.create("item", id: .given("i_aaaa"), ["listId": "l_one", "name": "apples"])]), in: Shelves.scope)
    seat.transport.willAnswerHello(502)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await seat.engine.signIn(account: "A", token: SessionToken("token-1")) }
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-1")) }
    let replicas = try SyncReplicas([seat.engine, rails.engine])

    seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe, holds: true))
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf, holds: true))
    let resumed = try #require(try await replicas.resumeSignIn())
    #expect(resumed.parts.map(\.isComplete) == [false, false])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    await rails.engine.start()

    #expect(try await replicas.cancel(resumed))
    #expect(try [seat.engine.pendingSignIn(), rails.engine.signedInAccount()] == [nil, nil])
    #expect([seat.tokens.accounts(), rails.tokens.accounts()] == [[], []])
  }

  // The other side of that read: rails reads as signing in, its resume's hello is heard, and its own engine start binds
  // it while the resume waits to write (held at the seat change its product prepares for). That sign-in completed beside
  // the resume, so it is rails' part, complete, not a sign-in that ended.
  @Test(.timeLimit(.minutes(1))) func aSignInItsOwnStartCompletesBeforeTheResumeWritesIsAPartComplete() async throws {
    let seat = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    let seatChanges = SeatChanges()
    let rails = try Rig(bindings: [seatChanges], freshHelloFallback: false)
    seat.transport.willAnswerHello(502)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await seat.engine.signIn(account: "A", token: SessionToken("token-1")) }
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-1")) }
    let replicas = try SyncReplicas([seat.engine, rails.engine])

    let startHello = Gate()
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe), after: startHello)
    let starting = Task { await rails.engine.start() }
    await startHello.arrival()

    seat.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.probe))
    let resumeWrite = Gate()
    seatChanges.gate.withLock { $0 = resumeWrite }
    let resuming = Task { try await replicas.resumeSignIn() }
    await resumeWrite.arrival()
    seatChanges.gate.withLock { $0 = nil }
    startHello.open()
    await starting.value
    resumeWrite.open()
    let resumed = try #require(try await resuming.value)

    #expect(resumed.isComplete)
    #expect(resumed.parts.map(\.engine.registry.name) == ["shelf", "probe"])
    #expect(try [seat.engine.signedInAccount(), rails.engine.signedInAccount()] == ["A", "A"])
  }

  // A sign-in again hands its token to every replica bound to the account, one a hello holds stopped among them, without a
  // hello from that one: the bound replicas never hold tokens apart, and none is left behind.
  @Test func aSignInAgainGivesItsTokenToABoundReplicaAStopHolds() async throws {
    let shelf = try Rig(account: "A", registry: Rig.shelf)
    let rails = try Rig(account: "A", registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    await rails.engine.start()
    #expect(rails.engine.compositionStop == .compositionMismatch(expected: "probe", served: "roadmap"))

    let replicas = try SyncReplicas([shelf.engine, rails.engine])
    let signIn = try await replicas.signIn(account: "A", token: SessionToken("token-2"))

    #expect(signIn.isComplete)
    #expect([shelf.tokens.token(for: "A"), rails.tokens.token(for: "A")] == [SessionToken("token-2"), SessionToken("token-2")])
    #expect(rails.transport.calls == [.hello(token: SessionToken("token-1"))])
    #expect(try replicas.leftBehind().map(\.registry.name) == [])
  }

  // A replica stopped at the sign-in, left out before anything of it changed, catches up once the prober's hello clears
  // its stop: the engine announces the clearing, and the catch-up signs it in as the account the other is bound to,
  // under the token that one holds.
  @Test func aReplicaLeftBehindWhileStoppedCatchesUpOnceItsStopClears() async throws {
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.random.queue(raw: .max, count: 4)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: nil))
    await rails.engine.start()

    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    let replicas = try SyncReplicas([shelf.engine, rails.engine])
    #expect(try await replicas.signIn(account: "A", token: SessionToken("token-1")).isComplete)
    #expect(try replicas.leftBehind().map(\.registry.name) == [])
    #expect(try await replicas.catchUp() == nil)

    let events = replicas.events()
    #expect(await rails.engine.prober.step() == .wait(ms: 1_000))
    rails.clock.advance(ms: 1_000)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "probe", as: nil))
    #expect(await rails.engine.prober.step() == .again)
    let announced = await withTaskGroup(of: EngineEvent?.self) { group in
      group.addTask { await events.first { _ in true } }
      group.addTask {
        try? await Task.sleep(for: .seconds(5))
        return nil
      }
      let first = await group.next() ?? nil
      group.cancelAll()
      return first
    }
    #expect(announced == .compositionCleared)
    #expect(try replicas.leftBehind().map(\.registry.name) == ["probe"])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    let caughtUp = try await replicas.catchUp()

    #expect(caughtUp?.isComplete == true)
    #expect(try [shelf.engine.signedInAccount(), rails.engine.signedInAccount()] == ["A", "A"])
    #expect(rails.tokens.token(for: "A") == SessionToken("token-1"))
    #expect(try replicas.leftBehind().map(\.registry.name) == [])
    #expect(try await replicas.catchUp() == nil)
  }

  // A rails store removed while its Keychain kept the account's token starts signed out, as the launch deletes a token no
  // seat needs, and catches up under the token the shared replica holds: each replica finds its own cleared store, so
  // the phone reads no `/v1/me` replica id to find it.
  @Test func aRailsStoreClearedUnderAKeptTokenStartsSignedOutAndCatchesUp() async throws {
    let shared = try Rig(account: "A", token: SessionToken("token-1"), registry: Rig.shelf)

    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.tokens.save(SessionToken("token-0"), for: "A")
    let relaunched = try rails.relaunch()
    #expect(rails.tokens.accounts() == [])
    #expect(try relaunched.signedInAccount() == nil)

    let replicas = try SyncReplicas([shared.engine, relaunched])
    #expect(try replicas.leftBehind().map(\.registry.name) == ["probe"])
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: relaunched.registry))
    let caughtUp = try await replicas.catchUp()

    #expect(caughtUp?.isComplete == true)
    #expect(try relaunched.signedInAccount() == "A")
    #expect(rails.tokens.accounts() == ["A"])
    #expect(rails.tokens.token(for: "A") == SessionToken("token-1"))
    #expect(rails.transport.calls == [.hello(token: SessionToken("token-1"))])
  }

  // The seat leads from the moment the list opens. A build that syncs roadmap on the shared composition again leaves the
  // rails store unopened while the person switches from A to B; the next build that opens it finds it bound to A, with
  // A's unsent edit. Opening the list sets it aside with Keep before anything reads it, so the edit waits for A; the
  // catch-up signs it in to B under the seat's token, and nothing ever signs the phone back in as A.
  @Test func aRailsStoreBoundToTheFormerAccountIsSetAsideAsTheListOpens() async throws {
    let shared = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.shelf)
    let rails = try Rig(account: "A", token: SessionToken("token-A"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)
    try rails.commit(Gesture(changes: [Rig.card("card0001", "A's roadmap")], gestureId: "g1"))

    let replicas = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.signedInAccount() == nil)
    #expect(try rails.engine.read(Rig.scope) { try $0.drawn("card").map(\.id) } == [])
    #expect(try rails.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])
    #expect(rails.tokens.accounts() == [])
    #expect(rails.transport.calls == [])
    #expect(try replicas.leftBehind().map(\.registry.name) == ["probe"])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "B", registry: rails.engine.registry))
    let caughtUp = try await replicas.catchUp()

    #expect(caughtUp?.account == "B")
    #expect(try [shared.engine.signedInAccount(), rails.engine.signedInAccount()] == ["B", "B"])
    #expect(rails.transport.calls == [.hello(token: SessionToken("token-B"))])
    #expect(rails.tokens.accounts() == ["B"])
    #expect(try rails.outbox() == [])
    #expect(try rails.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])

    #expect(try await replicas.signIn(account: "B", token: SessionToken("token-B2")).isComplete)

    let signOut = try await replicas.signOut()
    #expect(signOut.account == "B")
    try await signOut.finish(.keep)
    #expect(try [shared.engine.signedInAccount(), rails.engine.signedInAccount()] == [nil, nil])
    #expect(try replicas.leftBehind().isEmpty)
    #expect(try await replicas.catchUp() == nil)
    #expect(shared.transport.calls.allSatisfy { $0 != .hello(token: SessionToken("token-A")) })
    #expect(try rails.engine.dormantReplicas().map(\.account).sorted() == ["A", "B"])
  }

  // A seat signed out holds no account, so a rails store the list opens bound to one is set aside too, and the catch-up
  // signs nobody in.
  @Test func aRailsStoreBoundWhileTheSeatIsSignedOutIsSetAsideAsTheListOpens() async throws {
    let shared = try Rig(registry: Rig.shelf)
    let rails = try Rig(account: "A", token: SessionToken("token-A"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)
    try rails.commit(Gesture(changes: [Rig.card("card0001", "A's roadmap")], gestureId: "g1"))

    let replicas = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.signedInAccount() == nil)
    #expect(try rails.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])
    #expect(try replicas.leftBehind().isEmpty)
    #expect(try await replicas.catchUp() == nil)
    #expect(shared.transport.calls == [] && rails.transport.calls == [])
  }

  // A replica that comes to hold another account while the list runs (bound on its own here, as one a stop kept out of
  // the seat's sign-in could be) is set aside with Keep before the next account change: the sign-out signs the seat's
  // account out of the seat and leaves the other account dormant, not bound.
  @Test func aReplicaBoundOffTheSeatWhileTheListRunsIsSetAsideBeforeTheNextChange() async throws {
    let shared = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.shelf)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    let replicas = try SyncReplicas([shared.engine, rails.engine])
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    #expect(try await rails.engine.signIn(account: "A", token: SessionToken("token-A")).isComplete)

    let signOut = try await replicas.signOut()

    #expect(signOut.account == "B")
    try await signOut.finish(.keep)
    #expect(try [shared.engine.signedInAccount(), rails.engine.signedInAccount()] == [nil, nil])
    #expect(try rails.engine.dormantReplicas().map(\.account) == ["A"])
    #expect(rails.tokens.accounts() == [])
  }

  // The seat leads the session credential too (roadmap-service.md §10). The way back leaves a rails store bound to the
  // seat's own account under a token the seat no longer holds: the account signed in again on the shared store alone.
  // Opening the list hands it the seat's token, so its first hello goes under it; it is not behind, and a catch-up
  // changes nothing.
  @Test func aRailsStoreOnTheSeatsAccountTakesTheSeatsTokenAsTheListOpens() async throws {
    let shared = try Rig(account: "A", token: SessionToken("token-A2"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(account: "A", token: SessionToken("token-A1"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)

    let replicas = try SyncReplicas([shared.engine, rails.engine])

    #expect(rails.tokens.token(for: "A") == SessionToken("token-A2"))
    #expect(try replicas.leftBehind().isEmpty)
    #expect(try await replicas.catchUp() == nil)
    #expect(rails.transport.calls == [])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    await rails.engine.start()
    #expect(rails.transport.calls == [.hello(token: SessionToken("token-A2"))])
    #expect(try !rails.meta().authPaused)
  }

  // A seat signing in holds the account it signs in as and the token it signs in under: a rails store bound to that
  // account under another token takes the seat's as the list opens, while the seat's sign-in still waits on its hello.
  @Test func aSeatSigningInHandsOnTheTokenItSignsInUnder() async throws {
    let shared = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shared.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await shared.engine.signIn(account: "A", token: SessionToken("token-A2")) }
    let rails = try Rig(account: "A", token: SessionToken("token-A1"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)

    _ = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.signedInAccount() == "A")
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A2"))
  }

  // A rails sign-in pending as the seat's own account under a token the seat no longer holds: the way back with roadmap's
  // hello failing during A's sign-in at `own`, then A signed in again on the shared store alone. Opening the list hands the
  // pending sign-in the seat's token, so engine start resumes it under that token and binds there, on the seat.
  @Test func aRailsSignInPendingAsTheSeatsAccountTakesTheSeatsTokenAndBindsUnderIt() async throws {
    let shared = try Rig(account: "A", token: SessionToken("token-A2"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-A1")) }

    let replicas = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.pendingSignIn() == "A")
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A2"))

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    await rails.engine.start()

    #expect(rails.transport.calls.last == .hello(token: SessionToken("token-A2")))
    #expect(try rails.engine.signedInAccount() == "A")
    #expect(try replicas.leftBehind().isEmpty)
    #expect([shared.tokens.token(for: "A"), rails.tokens.token(for: "A")] == [SessionToken("token-A2"), SessionToken("token-A2")])
  }

  // A resume follows the seat first. A rails sign-in pending as the seat's account, held stopped through a sign-in again
  // that left it out, still holds the token that sign-in replaced; once its stop clears, it resumes under the seat's.
  @Test func aResumedRailsSignInHellosUnderTheSeatsTokenNotTheOneASignInAgainReplaced() async throws {
    let shared = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    let replicas = try SyncReplicas([shared.engine, rails.engine])

    shared.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: shared.engine.registry))
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-A1")) }
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap-elsewhere", as: "A"))
    await rails.engine.start()
    _ = try await replicas.signIn(account: "A", token: SessionToken("token-A2"))
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A1"))

    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "probe", as: nil))
    _ = try await rails.engine.hello(token: nil)
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    let resumed = try await replicas.resumeSignIn()

    #expect(resumed != nil)
    #expect(rails.transport.calls.last == .hello(token: SessionToken("token-A2")))
    #expect(try rails.engine.signedInAccount() == "A")
    #expect([shared.tokens.token(for: "A"), rails.tokens.token(for: "A")] == [SessionToken("token-A2"), SessionToken("token-A2")])
  }

  // A rails store on the seat's account whose Keychain lost the token starts paused, as a launch with no token pauses a
  // bound replica. Opening the list hands it the seat's token and lifts the pause, so it syncs under the seat's session.
  @Test func aRailsStoreOnTheSeatsAccountWithNoTokenTakesTheSeatsAndIsNoLongerPaused() async throws {
    let shared = try Rig(account: "A", token: SessionToken("token-A"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(account: "A", token: nil, registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    #expect(try rails.meta().authPaused)

    _ = try SyncReplicas([shared.engine, rails.engine])

    #expect(rails.tokens.token(for: "A") == SessionToken("token-A"))
    #expect(try !rails.meta().authPaused)

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    await rails.engine.start()
    #expect(rails.transport.calls == [.hello(token: SessionToken("token-A"))])
  }

  // While the list runs, a replica on the seat's account that a 401 paused under another token than the seat's (signed
  // in on its own here) takes the seat's token before the next account change, and its pause lifts. Its account needs no
  // change, so it is not left behind.
  @Test func aReplicaOnTheSeatsAccountUnderAnotherTokenTakesTheSeatsBeforeTheNextChange() async throws {
    let shared = try Rig(account: "A", token: SessionToken("token-A2"), registry: Rig.shelf)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    let replicas = try SyncReplicas([shared.engine, rails.engine])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    #expect(try await rails.engine.signIn(account: "A", token: SessionToken("token-A1")).isComplete)
    rails.transport.willAnswerHello(401, ["error": "unauthorized"])
    _ = try? await rails.engine.hello(token: SessionToken("token-A1"))
    #expect(try rails.meta().authPaused)
    #expect(try replicas.leftBehind().isEmpty)

    #expect(try await replicas.catchUp() == nil)

    #expect(rails.tokens.token(for: "A") == SessionToken("token-A2"))
    #expect(try !rails.meta().authPaused)
  }

  // A sign-in pending on the rails store alone as another account than the seat's is given up as the list opens, its
  // token with it. The way back leaves one: the rails hello failed during A's sign-in at `own`, then the seat switched to
  // B. The engine start resumes nothing, so a hello served as A binds nothing.
  @Test func aRailsSignInPendingAsAnotherAccountIsGivenUpAsTheListOpensAndNeverBinds() async throws {
    let shared = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.shelf, freshHelloFallback: false)
    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await rails.engine.signIn(account: "A", token: SessionToken("token-A")) }
    #expect(try rails.engine.pendingSignIn() == "A")

    _ = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.pendingSignIn() == nil)
    #expect(rails.tokens.accounts() == [])

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    await rails.engine.start()
    #expect(try [shared.engine.signedInAccount(), rails.engine.signedInAccount()] == ["B", nil])
  }

  // A seat signing in holds the account it signs in as: a rails store already bound to it (the seat's sign-in still waits
  // on its own hello or the person's answer, the rails store's completed) is on the seat, and stays bound as the list
  // opens.
  @Test func aRailsStoreBoundToTheAccountTheSeatSignsInAsStays() async throws {
    let shared = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shared.transport.willAnswerHello(502)
    await #expect(throws: EngineError.unreachable) { try await shared.engine.signIn(account: "B", token: SessionToken("token-B")) }
    let rails = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)

    _ = try SyncReplicas([shared.engine, rails.engine])

    #expect(try rails.engine.signedInAccount() == "B")
    #expect(rails.tokens.token(for: "B") == SessionToken("token-B"))
  }

  // Setting a replica aside at its store holds only before engine start, since only a sign-out tells a started engine's
  // products and waits for its push. A list opened over a started replica bound off the seat refuses, naming it, with
  // nothing of it changed.
  @Test func aListOpenedOverAStartedReplicaBoundOffTheSeatIsRefused() async throws {
    let seatChanges = SeatChanges()
    let shared = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.shelf)
    let rails = try Rig(account: "A", token: SessionToken("token-A"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        bindings: [seatChanges], freshHelloFallback: false)
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry))
    await rails.engine.start()
    try rails.commit(Gesture(changes: [Rig.card("card0001", "A's roadmap")], gestureId: "g1"))

    let refused = #expect(throws: ReplicasError.self) { try SyncReplicas([shared.engine, rails.engine]) }

    #expect(refused == .setAsideAfterStart(composition: "probe"))
    #expect(refused?.description
      == "probe holds an account the seat does not and has started, so it cannot be set aside at its store; open the replica list before engine start")
    #expect(try rails.engine.signedInAccount() == "A")
    #expect(try rails.outbox() == ["g1/0 ready"])
    #expect(rails.tokens.token(for: "A") == SessionToken("token-A"))
    #expect(seatChanges.count == 0)
  }

  // Engine start has run from its first line: a list opened beside a start whose hello is still in flight is refused, and
  // the start goes on to bind as before.
  @Test(.timeLimit(.minutes(1))) func aListOpenedBesideAStartInFlightIsRefused() async throws {
    let shared = try Rig(account: "B", token: SessionToken("token-B"), registry: Rig.shelf)
    let rails = try Rig(account: "A", token: SessionToken("token-A"), registry: Rig.probe.composed(atVersionOf: ["version": 17]),
                        freshHelloFallback: false)
    let gate = Gate()
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry), after: gate)
    let starting = Task { await rails.engine.start() }
    await gate.arrival()

    #expect(throws: ReplicasError.setAsideAfterStart(composition: "probe")) { try SyncReplicas([shared.engine, rails.engine]) }

    gate.open()
    await starting.value
    #expect(try rails.engine.signedInAccount() == "A")
  }

  // A sign-in still pending when a hello stops its replica (one asked at the engine start, not by the sign-in) goes on at
  // the catch-up under the token the bound replicas hold by then, never the one it was begun under, which a sign-in again
  // has since replaced. That sign-in again completed on the seat without this replica, so a Cancel of the catch-up leaves
  // the seat bound.
  @Test func aCatchUpGoesOnWithAPendingSignInUnderTheTokenHeldNow() async throws {
    let shelf = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    shelf.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))

    let rails = try Rig(registry: Rig.probe.composed(atVersionOf: ["version": 17]), freshHelloFallback: false)
    rails.random.queue(raw: .max, count: 8)
    try rails.commit(Gesture(changes: [Rig.card("card0001", "Offline")], gestureId: "g1"))
    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry, holds: true))

    let replicas = try SyncReplicas([shelf.engine, rails.engine])
    #expect(try await !replicas.signIn(account: "A", token: SessionToken("token-1")).isComplete)

    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "roadmap", as: "A"))
    _ = try await rails.engine.hello(token: SessionToken("token-1"))
    #expect(try await replicas.signIn(account: "A", token: SessionToken("token-2")).isComplete)
    #expect(try rails.engine.pendingSignIn() == "A")

    #expect(await rails.engine.prober.step() == .wait(ms: 1_000))
    rails.clock.advance(ms: 1_000)
    rails.transport.willAnswerHello(200, HelloTests.hello(composition: "probe", as: nil))
    #expect(await rails.engine.prober.step() == .again)

    rails.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: rails.engine.registry, holds: true))
    let caughtUp = try await replicas.catchUp()

    #expect(caughtUp?.isComplete == false)
    #expect(rails.tokens.token(for: "A") == SessionToken("token-2"))
    #expect(rails.transport.calls.last == .hello(token: SessionToken("token-2")))

    #expect(try await replicas.cancelSignIn(account: "A"))
    #expect(try [shelf.engine.signedInAccount(), rails.engine.pendingSignIn()] == ["A", nil])
  }

  // A sign-out that cannot begin on one replica begins on none: the one that began is let go, and sends again.
  @Test func aSignOutThatCannotBeginOnOneReplicaBeginsOnNone() async throws {
    let first = try Rig(account: "A")
    let seatChanges = SeatChanges()
    let second = try Rig(account: "A", registry: Rig.shelf, bindings: [seatChanges])
    seatChanges.failing.withLock { $0 = true }
    let replicas = try SyncReplicas([first.engine, second.engine])

    await #expect(throws: RigError.self) { try await replicas.signOut() }

    try first.commit(Self.card)
    first.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await first.engine.sender.step() == .again)
    #expect(try first.outbox() == ["g1/0 acked 1"])
    #expect(try [first.engine.signedInAccount(), second.engine.signedInAccount()] == ["A", "A"])
  }

  // The finish reaches the replicas the sign-out began on, and gives up a sign-in as the account that never bound.
  @Test func aSignOutFinishesWhereItBeganAndGivesUpASignInThatNeverBound() async throws {
    let bound = try Rig(account: "A")
    let pending = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    pending.transport.willAnswerHello(502)
    let replicas = try SyncReplicas([bound.engine, pending.engine])
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-1")) }

    let signOut = try await replicas.signOut()
    try await signOut.finish(.keep)

    #expect(try bound.engine.signedInAccount() == nil)
    #expect(try pending.engine.pendingSignIn() == nil)
    #expect([bound.tokens.accounts(), pending.tokens.accounts()] == [[], []])
  }

  // A replica that binds to the account after the sign-out began is not one it reaches: its finish changes nothing and
  // asks again. A new sign-out, the old one never cancelled, as account deletion retries it, reaches both and ends the
  // old one.
  @Test func aReplicaSignedInSinceTheSignOutBeganMakesItAskAgain() async throws {
    let bound = try Rig(account: "A")
    let pending = try Rig(registry: Rig.shelf, freshHelloFallback: false)
    pending.transport.willAnswerHello(502)
    let replicas = try SyncReplicas([bound.engine, pending.engine])
    await #expect(throws: EngineError.unreachable) { try await replicas.signIn(account: "A", token: SessionToken("token-1")) }
    let signOut = try await replicas.signOut()

    pending.transport.willAnswerHello(200, Self.signedIn(as: "A", registry: Rig.shelf))
    #expect(try await replicas.resumeSignIn()?.isComplete == true)
    await #expect(throws: EngineError.signOutMissed(composition: "shelf")) { try await signOut.finish(.discard) }
    #expect(try [bound.engine.signedInAccount(), pending.engine.signedInAccount()] == ["A", "A"])

    let again = try await replicas.signOut()
    try await again.finish(.discard)

    #expect(try [bound.engine.signedInAccount(), pending.engine.signedInAccount()] == [nil, nil])
    #expect([bound.tokens.accounts(), pending.tokens.accounts()] == [[], []])
    await #expect(throws: EngineError.signOutEnded) { try await signOut.finish(.discard) }
  }

  // A Discard reads every replica again before any finishes: work the first took after the question makes the sign-out
  // ask again, and the other, whose work stood, has not finished first.
  @Test func aDiscardThatMustAskAgainFinishesNoReplicaFirst() async throws {
    let probe = try Rig(account: "A")
    let shelf = try Rig(account: "A", registry: Rig.shelf)
    let replicas = try SyncReplicas([probe.engine, shelf.engine])
    let signOut = try await replicas.signOut()

    try probe.commit(Gesture(changes: [Rig.card("card0001", "Late")], gestureId: "g1"))

    await #expect(throws: EngineError.signOutChanged(ready: 1, sent: 0, pending: 0)) { try await signOut.finish(.discard) }
    #expect(try [probe.engine.signedInAccount(), shelf.engine.signedInAccount()] == ["A", "A"])
  }
}
