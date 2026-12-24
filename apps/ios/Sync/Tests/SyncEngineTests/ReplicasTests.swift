import Dispatch
import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Synchronization
import Testing

// §7.10 over the phone's three stores: the one question of a sign-in and the order its answer binds in, what a service out
// of reach or a death between two stores leaves, a Cancel at each point, and a sign-out from every store or none.
struct ReplicasTests {
  typealias Work = PhoneStores.Work

  private static let signedOut = ["roadmap - 0", "gym - 0", "journal - 0"]

  // MARK: The list

  @Test func aProductIsServedByOneStoreAlone() throws {
    let first = try Rig()
    let second = try Rig()

    #expect(throws: ReplicasError.empty) { try SyncReplicas([]) }
    #expect(throws: ReplicasError.servedTwice(product: "probe")) { try SyncReplicas([first.engine, second.engine]) }
    #expect(throws: ReplicasError.unserved(product: "gym")) { try first.replicas.serving("gym") }
    #expect(try first.replicas.serving("probe") === first.engine)
  }

  // MARK: Sign-in

  // Two products hold records in the account and have signed-out work; the third has work and holds none, so it joins with
  // no word about it. Nothing binds until the answer, and then each store does as its product was answered.
  @Test func oneQuestionStandsForTheWorkOfEveryStoreAndNoStoreBindsBeforeItsAnswer() async throws {
    let phone = try PhoneStores()
    for work in [Work.roadmap(1), Work.gym(1), Work.gym(2), Work.journal(1)] { try phone.write(work) }
    phone.serve(["roadmap": .holding(true), "gym": .holding(true)])

    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))
    #expect(signIn.decisions.map(\.product) == ["roadmap", "gym"])
    #expect(signIn.decisions.map(\.counts) == [["folder": 1], ["weighin": 2]])
    #expect(try phone.standing() == ["roadmap A? 1", "gym - 2", "journal - 1"])
    await #expect(throws: EngineError.decisionMissing(product: "gym")) { try await signIn.complete(["roadmap": .add]) }

    try await signIn.complete(["roadmap": .add, "gym": .discard])
    #expect(signIn.isComplete)
    #expect(try phone.standing() == ["roadmap A 1", "gym A 0", "journal A 1"])
    #expect(phone.hellos == [1, 1, 1])
    #expect(phone.tokens.accounts() == ["A"])
  }

  // The stores join in the background of a service that is out of reach, or answers for another product, where they hold
  // nothing a question could be about.
  @Test(arguments: [PhoneStores.Service.down, .misnamed])
  func aStoreWithNoSignedOutWorkJoinsWhateverItsServiceDoes(_ service: PhoneStores.Service) async throws {
    let phone = try PhoneStores()
    try phone.write(Work.journal(1))
    phone.serve(["roadmap": service, "gym": service])

    #expect(try await phone.replicas.signIn(account: "A", token: SessionToken("A1")).isComplete)
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 1"])
  }

  // Work that comes to such a store while the question is up is asked about: whether the account holds records there is
  // not known.
  @Test func workThatComesToAStoreWhoseServiceNeverAnsweredIsAskedAbout() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.roadmap(1))
    phone.serve(["roadmap": .holding(true), "gym": .down])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))

    try phone.write(Work.gym(1))
    await #expect(throws: EngineError.signInChanged) { try await signIn.complete(["roadmap": .add]) }
    #expect(try phone.standing() == ["roadmap A? 1", "gym - 1", "journal - 0"])

    await #expect(throws: EngineError.unreachable) { try await phone.replicas.resumeSignIn() }
    phone.serve(["gym": .holding(true)])
    let asked = try #require(try await phone.replicas.resumeSignIn())
    #expect(asked.decisions.map(\.product) == ["roadmap", "gym"])
    try await asked.complete(["roadmap": .add, "gym": .add])
    #expect(try phone.standing() == ["roadmap A 1", "gym A 1", "journal A 0"])
  }

  // Where a store has work, its service has to say what the account holds there. One out of reach leaves the sign-in
  // pending, to go on later; one that answers for another product ends it.
  @Test func aStoreWithWorkNeedsItsServicesHelloAndHoldsEveryStoreBack() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.gym(1))

    phone.serve(["gym": .down])
    await #expect(throws: EngineError.unreachable) { try await phone.replicas.signIn(account: "A", token: SessionToken("A1")) }
    #expect(try phone.standing() == ["roadmap A? 0", "gym - 1", "journal - 0"])
    #expect(phone.tokens.accounts() == ["A"])

    let stop = HelloStop.registryMismatch(expected: "gym", served: "probe")
    phone.serve(["gym": .misnamed])
    await #expect(throws: EngineError.registryStopped(stop)) { try await phone.replicas.resumeSignIn() }
    #expect(try phone.standing() == ["roadmap A? 0", "gym - 1", "journal - 0"])

    await #expect(throws: EngineError.registryStopped(stop)) {
      try await phone.replicas.signIn(account: "A", token: SessionToken("A2"))
    }
    #expect(try phone.standing() == ["roadmap - 0", "gym - 1", "journal - 0"])
    #expect(phone.tokens.accounts() == [])
  }

  // The answer covers what the question counted, in every store: more of it in the last to bind stops the first too, and
  // is asked about.
  @Test func workMadeWhileTheQuestionIsUpIsAskedAboutAgainWithNothingBound() async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["gym": .holding(true), "journal": .holding(true)])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))

    try phone.write(Work.journal(2))
    await #expect(throws: EngineError.signInChanged) { try await signIn.complete(["gym": .discard, "journal": .discard]) }
    #expect(try phone.standing() == ["roadmap A? 0", "gym - 1", "journal - 2"])

    let asked = try #require(try await phone.replicas.resumeSignIn())
    #expect(asked.decisions.map(\.counts) == [["weighin": 1], ["page": 2]])
    try await asked.complete(["gym": .discard, "journal": .discard])
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 0"])
  }

  // The question names the work it does not ask about, which joins the account whatever is answered: a product's the
  // account holds nothing of.
  @Test func workNoAnswerCoversIsNamedBesideTheQuestion() async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1), Work.journal(2)] { try phone.write(work) }
    phone.serve(["gym": .holding(true), "journal": .holding(false)])

    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))
    #expect(signIn.decisions.map(\.counts) == [["weighin": 1]])
    #expect(signIn.joins.map(\.counts) == [["page": 2]])

    try await signIn.complete(["gym": .discard])
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 2"])
  }

  // From the first bind on nothing is asked: a page written after gym joined goes into the account with everything
  // journal holds, what was answered Discard with it.
  @Test func workMadeBetweenTwoBindsJoinsTheAccountWhole() async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["gym": .holding(true), "journal": .holding(true)])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))

    let replicas = phone.replicas
    phone.points.hook.withLock { hook in
      hook = { store, point in
        guard store == "gym", point == .afterCommit(.signInComplete) else { return }
        try PhoneStores.write(Work.journal(2), over: replicas)
      }
    }
    try await signIn.complete(["gym": .add, "journal": .discard])

    #expect(try phone.standing() == ["roadmap A 0", "gym A 1", "journal A 2"])
  }

  // The stores beside the seat bind first and the seat last, so a run that fails between two of them leaves the sign-in
  // pending on the seat, and the same answer goes on from the store that failed, after a relaunch too.
  @Test(arguments: [false, true]) func aRunCutShortBetweenTwoStoresGoesOnFromTheOneThatFailed(relaunches: Bool) async throws {
    let phone = try PhoneStores()
    for work in [Work.roadmap(1), Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["roadmap": .holding(true), "gym": .holding(true), "journal": .holding(true)])
    let answers: [String: LineageAnswer] = ["roadmap": .add, "gym": .discard, "journal": .add]
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))

    phone.points.hook.withLock { hook in
      hook = { store, point in
        if store == "journal", point == .beforeCommit(.signInComplete) { throw RigError("journal's store failed") }
      }
    }
    await #expect(throws: RigError.self) { try await signIn.complete(answers) }
    #expect(try phone.standing() == ["roadmap A? 1", "gym A 0", "journal - 1"])

    phone.points.hook.withLock { $0 = nil }
    guard relaunches else {
      try await signIn.complete(answers)
      #expect(signIn.isComplete)
      #expect(try phone.standing() == ["roadmap A 1", "gym A 0", "journal A 1"])
      return
    }

    try phone.relaunch()
    #expect(try phone.standing() == ["roadmap A? 1", "gym A 0", "journal - 1"])
    let resumed = try #require(try await phone.replicas.resumeSignIn())
    #expect(resumed.decisions.map(\.product) == ["roadmap", "journal"])
    try await resumed.complete(["roadmap": .add, "journal": .add])
    #expect(try phone.standing() == ["roadmap A 1", "gym A 0", "journal A 1"])
    #expect(try await phone.replicas.resumeSignIn() == nil)
  }

  // An answer reaches the work its own question named and nothing else: a Discard for a product it did not ask about is no
  // answer, so what comes there between two binds joins the account.
  @Test func anAnswerForAProductTheQuestionDidNotNameDiscardsNothing() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.gym(1))
    phone.serve(["gym": .holding(true), "journal": .holding(true)])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))
    #expect(signIn.decisions.map(\.product) == ["gym"])

    let replicas = phone.replicas
    phone.points.hook.withLock { hook in
      hook = { store, point in
        guard store == "gym", point == .afterCommit(.signInComplete) else { return }
        try PhoneStores.write(Work.journal(1), over: replicas)
      }
    }
    try await signIn.complete(["gym": .add, "journal": .discard])

    #expect(try phone.standing() == ["roadmap A 0", "gym A 1", "journal A 1"])
  }

  // MARK: Cancel

  @Test func aCancelLeavesEveryStoreAsItWas() async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["gym": .holding(true)])
    let before = try phone.rigs.map { try $0.engine.activeReplica() }
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))

    #expect(try await phone.replicas.cancelSignIn(account: "B") == false)
    #expect(try await phone.replicas.cancelSignIn(account: "A"))

    #expect(try phone.standing() == ["roadmap - 0", "gym - 1", "journal - 1"])
    #expect(try phone.rigs.map { try $0.engine.activeReplica() } == before)
    #expect(phone.tokens.accounts() == [])
    #expect(try await phone.replicas.cancelSignIn(account: "A") == false)
    await #expect(throws: EngineError.signInEnded) { try await signIn.complete(["gym": .add]) }
    #expect(try await phone.replicas.resumeSignIn() == nil)
  }

  // A Cancel waits for no service, and the hello that answers after it binds nothing.
  @Test(.timeLimit(.minutes(1))) func aCancelWhileAServiceIsAskedEndsTheSignInAtOnce() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.gym(1))
    let answer = Gate()
    phone.journal.transport.willAnswerHello(200, PhoneStores.hello(Journal.registry, named: "journal", as: "A", holds: false), after: answer)
    let replicas = phone.replicas
    let signingIn = Task { try await replicas.signIn(account: "A", token: SessionToken("A1")) }
    await answer.arrival()

    #expect(try await phone.replicas.cancelSignIn(account: "A"))
    answer.open()

    await #expect(throws: EngineError.signInEnded) { try await signingIn.value }
    #expect(try phone.standing() == ["roadmap - 0", "gym - 1", "journal - 0"])
    #expect(phone.tokens.accounts() == [])
  }

  // The caller's own cancellation is no service out of reach: a store with no work does not join by it.
  @Test(.timeLimit(.minutes(1))) func aSignInWhoseTaskIsCancelledBindsNothingAndStaysPending() async throws {
    let phone = try PhoneStores()
    let answer = Gate()
    phone.journal.transport.willAnswerHello(200, PhoneStores.hello(Journal.registry, named: "journal", as: "A", holds: false), after: answer)
    let replicas = phone.replicas
    let signingIn = Task { try await replicas.signIn(account: "A", token: SessionToken("A1")) }
    await answer.arrival()

    signingIn.cancel()
    answer.open()

    await #expect(throws: CancellationError.self) { try await signingIn.value }
    #expect(try phone.standing() == ["roadmap A? 0", "gym - 0", "journal - 0"])
  }

  // A process that died after gym joined: its work is the account's by then, so a Cancel leaves it here for that account,
  // as a sign-out with Keep does, and every other store as it was.
  @Test func aCancelOfASignInCutShortKeepsWhatAlreadyJoinedForTheAccount() async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["gym": .holding(true), "journal": .holding(true)])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))
    phone.points.hook.withLock { hook in
      hook = { store, point in
        if store == "journal", point == .beforeCommit(.signInComplete) { throw RigError("the process died") }
      }
    }
    await #expect(throws: RigError.self) { try await signIn.complete(["gym": .add, "journal": .add]) }
    try phone.relaunch()

    #expect(try await phone.replicas.cancelSignIn(account: "A"))
    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 1", "journal - 1"])
    #expect(phone.tokens.accounts() == [])

    phone.serve(["gym": .holding(false), "journal": .holding(false)])
    #expect(try await phone.replicas.signIn(account: "B", token: SessionToken("B1")).isComplete)
    #expect(try phone.standing() == ["roadmap B 0", "gym B 0 kept A 1", "journal B 1"])
  }

  // The same Cancel cut short itself, by gym's store or by a death: the seat has let the sign-in go, so it never goes on,
  // and gym leaves the account by a second Cancel, or as the phone starts again.
  @Test(arguments: [false, true]) func aCancelCutShortNeverGoesOnAsASignIn(relaunches: Bool) async throws {
    let phone = try PhoneStores()
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    phone.serve(["gym": .holding(true), "journal": .holding(false)])
    let signIn = try await phone.replicas.signIn(account: "A", token: SessionToken("A1"))
    phone.points.hook.withLock { hook in
      hook = { store, point in
        if store == "journal", point == .beforeCommit(.signInComplete) { throw RigError("the process died") }
        if store == "gym", point == .beforeCommit(.signOutFinish) { throw RigError("the process died again") }
      }
    }
    await #expect(throws: RigError.self) { try await signIn.complete(["gym": .add]) }
    await #expect(throws: RigError.self) { try await phone.replicas.cancelSignIn(account: "A") }
    #expect(try phone.standing() == ["roadmap - 0", "gym A 1", "journal - 1"])
    #expect(phone.tokens.accounts() == [])

    if relaunches {
      try phone.relaunch()
    } else {
      phone.points.hook.withLock { $0 = nil }
      #expect(try await phone.replicas.cancelSignIn(account: "A") == false)
    }
    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 1", "journal - 1"])
    #expect(try await phone.replicas.resumeSignIn() == nil)
    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 1", "journal - 1"])
  }

  // A product that never ends what it runs fails a change of account once its time is up, and the next one has its turn.
  @Test(.timeLimit(.minutes(1))) func aProductThatNeverGetsReadyHoldsUpNoLaterChange() async throws {
    let seats = SeatChanges(), stuck = Gate()
    defer { stuck.open() }
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"], bindings: ["gym": [seats]])
    let signOut = try await phone.replicas.signOut()
    seats.gate.withLock { $0 = stuck }

    let finishing = Task { try await signOut.finish(.keep) }
    await stuck.arrival()
    await phone.gym.clock.asleep(until: SyncEngine.seatWillChangeMs)
    phone.gym.clock.advance(ms: SyncEngine.seatWillChangeMs)
    await #expect(throws: EngineError.productNotReady(product: "probe")) { try await finishing.value }
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 0"])
    #expect(seats.finished == seats.count)

    seats.gate.withLock { $0 = nil }
    try await signOut.finish(.keep)
    #expect(try phone.standing() == Self.signedOut)
  }

  // MARK: Another account, and the same one again

  @Test func aSignInAsAnotherAccountGivesUpTheOnePending() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.gym(1))
    phone.serve(["gym": .down])
    await #expect(throws: EngineError.unreachable) { try await phone.replicas.signIn(account: "A", token: SessionToken("A1")) }

    phone.serve(["gym": .holding(false)])
    #expect(try await phone.replicas.signIn(account: "B", token: SessionToken("B1")).isComplete)
    #expect(try phone.standing() == ["roadmap B 0", "gym B 1", "journal B 0"])
    #expect(phone.tokens.accounts() == ["B"])

    await #expect(throws: EngineError.signedIn(account: "B")) {
      try await phone.replicas.signIn(account: "A", token: SessionToken("A2"))
    }
    #expect(phone.tokens.accounts() == ["B"])
  }

  // The one that began first hears its services after the other bound: it binds nothing.
  @Test(.timeLimit(.minutes(1))) func aSignInReplacedWhileItsServicesAreAskedEnds() async throws {
    let phone = try PhoneStores()
    try phone.write(Work.gym(1))
    let answer = Gate()
    phone.gym.transport.willAnswerHello(200, PhoneStores.hello(Gym.registry, named: "gym", as: "A", holds: false), after: answer)
    let replicas = phone.replicas
    let first = Task { try await replicas.signIn(account: "A", token: SessionToken("A1")) }
    await answer.arrival()

    #expect(try await phone.replicas.signIn(account: "B", token: SessionToken("B1")).isComplete)
    answer.open()

    await #expect(throws: EngineError.signInEnded) { try await first.value }
    #expect(try phone.standing() == ["roadmap B 0", "gym B 1", "journal B 0"])
    #expect(phone.tokens.accounts() == ["B"])
  }

  // A sign-in as the account already here renews its session on every store bound to it and says no hello; a store that
  // never joined joins by the resume after it.
  @Test func aSignInAgainRenewsEveryStoreAndAResumeJoinsTheOneThatNeverDid() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A"])
    for rig in [phone.roadmap, phone.gym] { try rig.engine.core.pauseAuth(rig.engine.activeReplica(), sentUnder: SessionToken("A1")) }
    #expect(try await phone.replicas.resumeSignIn() == nil)

    #expect(try await phone.replicas.signIn(account: "A", token: SessionToken("A2")).isComplete)
    #expect(try [phone.roadmap, phone.gym].map { try $0.meta().authPaused } == [false, false])
    #expect(phone.tokens.token(for: "A") == SessionToken("A2"))
    #expect(phone.hellos == [0, 0, 0])
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal - 0"])

    #expect(try #require(try await phone.replicas.resumeSignIn()).isComplete)
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 0"])
  }

  // A store its service held stopped tells the app when it may be asked again.
  @Test(.timeLimit(.minutes(1))) func aStoreWhoseStopClearsJoinsByTheNextResume() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A"])
    try phone.write(Work.journal(1))
    phone.serve(["journal": .misnamed])
    await phone.replicas.start()
    #expect(phone.journal.engine.registryStop == .registryMismatch(expected: "journal", served: "probe"))
    await #expect(throws: EngineError.registryStopped(.registryMismatch(expected: "journal", served: "probe"))) {
      try await phone.replicas.resumeSignIn()
    }

    phone.serve(["journal": .holding(false)])
    #expect(try #require(try await phone.replicas.resumeSignIn()).isComplete)
    #expect(phone.journal.engine.registryStop == nil)
    #expect(phone.journal.events.events.contains { if case .registryCleared = $0 { true } else { false } })
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 1"])
  }

  // MARK: What an account change cut short leaves

  // The seat leaves first, so a store beside it bound to an account it does not hold was on its way out: the list sets it
  // aside with Keep as it opens, before a product reads it, and the credential goes.
  @Test(arguments: [nil, "B"]) func aStoreBoundOffTheSeatIsSetAsideAsTheListOpens(_ seat: String?) throws {
    let phone = try PhoneStores(bound: ["gym": "A", "journal": "A"])
    #expect(phone.tokens.accounts() == [])
    #expect(try phone.standing() == Self.signedOut)

    let gym = try Rig(account: "A", registry: Gym.registry)
    try gym.commit(Work.gym(1).1, in: Gym.scope)
    let tokens = InMemoryTokenStore(["A": SessionToken("A1"), "B": SessionToken("B1")])
    let roadmap = try Rig(account: seat, registry: Roadmap.registry, tokens: tokens)
    tokens.save(SessionToken("A1"), for: "A")
    _ = try SyncReplicas([roadmap.engine, gym.engine])

    #expect(try gym.engine.dormantReplicas() == [DormantReplica(account: "A", ready: 1, sent: 0)])
    #expect(try gym.engine.signedInAccount() == nil)
    #expect(tokens.accounts() == (seat.map { [$0] } ?? []))
  }

  // Once engines run a push may be in flight and products may hold the account, so the list has to open before them.
  @Test func aListOpenedOverAStartedStoreBoundOffTheSeatIsRefused() async throws {
    let roadmap = try Rig(registry: Roadmap.registry)
    let gym = try Rig(account: "A", registry: Gym.registry)
    await gym.engine.start()

    #expect(throws: ReplicasError.setAsideAfterStart(registry: "gym")) { try SyncReplicas([roadmap.engine, gym.engine]) }
    #expect(try gym.engine.signedInAccount() == "A")
  }

  // MARK: Sign-out

  @Test func aSignOutLeavesEveryStoreAndKeepsWhatEachHadUnsent() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    for work in [Work.gym(1), Work.gym(2), Work.journal(1)] { try phone.write(work) }

    let signOut = try await phone.replicas.signOut()
    #expect((signOut.ready, signOut.sent, signOut.unsent) == (3, 0, 3))
    #expect(try signOut.unsentActs() == 3)
    try await signOut.finish(.keep)

    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 2", "journal - 0 kept A 1"])
    #expect(phone.tokens.accounts() == [])
    #expect(try phone.replicas.discardDormant(account: "A"))
    #expect(try phone.standing() == Self.signedOut)
  }

  // One store that cannot begin its sign-out begins none: the others go on sending.
  @Test func aSignOutThatCannotBeginOnOneStoreBeginsOnNone() async throws {
    let refusing = SeatChanges()
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"], bindings: ["gym": [refusing]])
    refusing.failing.withLock { $0 = true }

    await #expect(throws: RigError.self) { try await phone.replicas.signOut() }
    for engine in phone.replicas.engines { #expect(await !engine.sender.isHolding(1)) }
    #expect(try phone.standing() == ["roadmap A 0", "gym A 0", "journal A 0"])
    #expect(phone.tokens.accounts() == ["A"])
  }

  // A Discard whose work changed in one store finishes none, and so does a finish that would leave behind a store the
  // sign-out never asked.
  @Test func aFinishThatMustAskAgainChangesNoStore() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    try phone.write(Work.roadmap(1))
    let signOut = try await phone.replicas.signOut()

    try phone.write(Work.gym(1))
    await #expect(throws: EngineError.signOutChanged(ready: 1, sent: 0)) { try await signOut.finish(.discard) }
    #expect(try phone.standing() == ["roadmap A 1", "gym A 1", "journal - 0"])

    for rig in phone.rigs { rig.connectivity.set(online: true) }
    #expect(try #require(try await phone.replicas.resumeSignIn()).isComplete)
    await #expect(throws: EngineError.signOutMissed(registry: "journal")) { try await signOut.finish(.keep) }
    #expect(try phone.standing() == ["roadmap A 1", "gym A 1", "journal A 0"])
    #expect(phone.tokens.accounts() == ["A"])
  }

  // Work made in a store after the seat left was in no count, so the Discard keeps that store's work for the account.
  @Test func workMadeWhileASignOutFinishesIsKept() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    for work in [Work.roadmap(1), Work.gym(1), Work.journal(1)] { try phone.write(work) }
    let signOut = try await phone.replicas.signOut()

    let replicas = phone.replicas
    phone.points.hook.withLock { hook in
      hook = { store, point in
        guard store == "roadmap", point == .afterCommit(.signOutFinish) else { return }
        try PhoneStores.write(Work.gym(2), over: replicas)
      }
    }
    try await signOut.finish(.discard)

    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 2", "journal - 0"])
  }

  // A store whose write fails once after the seat left still leaves with the rest, and with Keep: what a Discard could not
  // delete as it was counted waits for the account.
  @Test func aStoreThatFailsOnceStillLeavesWithTheSignOut() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    let signOut = try await phone.replicas.signOut()

    let failures = Mutex(0)
    phone.points.hook.withLock { hook in
      hook = { store, point in
        guard store == "gym", point == .beforeCommit(.signOutFinish) else { return }
        let isFirst = failures.withLock { failures in
          failures += 1
          return failures == 1
        }
        if isFirst { throw RigError("gym's store failed") }
      }
    }
    try await signOut.finish(.discard)

    #expect(try phone.standing() == ["roadmap - 0", "gym - 0 kept A 1", "journal - 0"])
  }

  // A Cancel that comes while a finish runs waits its turn and changes nothing: every store leaves as the finish says.
  @Test(.timeLimit(.minutes(1))) func aCancelWhileASignOutFinishesChangesNothingOfIt() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    let signOut = try await phone.replicas.signOut()

    let replicas = phone.replicas
    let cancelling = Mutex<Task<Void, Never>?>(nil)
    phone.points.hook.withLock { hook in
      hook = { store, point in
        guard store == "roadmap", point == .afterCommit(.signOutFinish) else { return }
        cancelling.withLock { $0 = Task { await signOut.cancel() } }
        let queued = DispatchSemaphore(value: 0)
        Task {
          await replicas.turns.queued(1)
          queued.signal()
        }
        guard queued.wait(timeout: .now() + 5) == .success else { throw RigError("the Cancel did not wait its turn") }
      }
    }
    try await signOut.finish(.discard)
    await cancelling.withLock { $0 }?.value

    #expect(try phone.standing() == Self.signedOut)
  }

  // A store that fails each time after the seat left does not hold the rest back, and leaves with Keep before the next
  // account change: nothing of the former account reaches the next one.
  @Test func aSignOutCutShortIsFinishedBeforeTheNextSignIn() async throws {
    let phone = try PhoneStores(bound: ["roadmap": "A", "gym": "A", "journal": "A"])
    for rig in phone.rigs { rig.connectivity.set(online: false) }
    for work in [Work.gym(1), Work.journal(1)] { try phone.write(work) }
    let signOut = try await phone.replicas.signOut()
    phone.points.hook.withLock { hook in
      hook = { store, point in
        if store == "gym", point == .beforeCommit(.signOutFinish) { throw RigError("gym's store failed") }
      }
    }
    await #expect(throws: RigError.self) { try await signOut.finish(.keep) }
    #expect(try phone.standing() == ["roadmap - 0", "gym A 1", "journal - 0 kept A 1"])
    #expect(phone.tokens.accounts() == [])

    phone.points.hook.withLock { $0 = nil }
    for rig in phone.rigs { rig.connectivity.set(online: true) }
    #expect(try await phone.replicas.signIn(account: "B", token: SessionToken("B1")).isComplete)
    #expect(try phone.standing() == ["roadmap B 0", "gym B 0 kept A 1", "journal B 0 kept A 1"])
  }
}
