import SyncAPI
import SyncCore
import SyncReplica
import Synchronization

// One account change over every store of the phone (§7.10): the question, the order of the binds, the Cancel and the
// sign-out, and the two sessions that wait for the person.

extension SyncReplicas {
  // MARK: Sign-in (§7.10)

  // Signs in as `account` with its session token, which is saved, and the sign-in recorded as pending, before any service is
  // asked, so one cut short goes on at the next start. Then the stores are asked (`ask`): the session holds the one
  // question for the signed-out work of all of them, or is complete when none is due. A sign-in pending as another account
  // is given up first. As the account already signed in it re-authenticates every store bound to it, and a store that never
  // joined it joins with `resumeSignIn()`; as another it throws `signedIn`, and that account signs out first. A service
  // that serves another product, or names none, ends this sign-in as a Cancel does; any other failure leaves it pending.
  public func signIn(account: String, token: SessionToken) async throws -> JoinedSignIn {
    let reauthenticated = try await inTurn { [self] in
      try await finishSignOut()
      let held = try primary.heldAccount()
      if case .bound(let current) = held, !Self.same(current, account) { throw EngineError.signedIn(account: current) }
      if case .signingIn(let pending) = held, !Self.same(pending, account) { try await giveUp(pending) }

      try tokens.save(token, for: account)
      for engine in engines where try engine.signedInAccount() != nil { try engine.reauthenticate() }
      if case .bound = held { return true }

      try primary.beginSignIn(as: account)
      return false
    }
    guard !reauthenticated else { return JoinedSignIn(as: account, over: self) }

    do {
      return try await ask(account)
    } catch EngineError.registryStopped(let stop) {
      try await cancelSignIn(account: account)
      throw EngineError.registryStopped(stop)
    }
  }

  // The pending sign-in, asked again with every decision still due; nil when every store holds the seat's account, or the
  // seat holds none. A store that never joined the account the seat is bound to joins it the same way, once the account
  // needs no re-authentication.
  public func resumeSignIn() async throws -> JoinedSignIn? {
    let account = try await inTurn { [self] () -> String? in
      try await finishSignOut()
      guard let held = try primary.heldAccount(), try !unbound().isEmpty else { return nil }
      guard case .bound(let account) = held else { return held.account }

      return try primary.core.seat()?.authPaused == true ? nil : account
    }
    guard let account else { return nil }

    return try await ask(account)
  }

  // The sign-in as `account` given up: its record and its credential go, then every store it had bound signs out with Keep,
  // so one cut short is a sign-out cut short, and never goes on as a sign-in. Every store still signed out keeps its work
  // as it was. False when none is pending: it completed, or was given up first, and a store that Cancel could not take out
  // leaves now.
  @discardableResult
  public func cancelSignIn(account: String) async throws -> Bool {
    try await inTurn { [self] in
      guard case .signingIn(let pending)? = try primary.heldAccount(), Self.same(pending, account) else {
        try await finishSignOut()
        return false
      }

      try await giveUp(account)
      return true
    }
  }

  func giveUp(_ account: String) async throws {
    try primary.cancelSignIn(account: account)
    forgetCredential(of: account)
    try await finishSignOut()
  }

  // A store asked for a sign-in as an account, and what its service's hello answered: the products in which the account
  // holds records, or why there is no saying.
  struct Asked: Sendable {
    let engine: SyncEngine
    let holdsRecords: Result<[String: Bool], any Error>

    // Made whole after the `do` and its `catch`. Where a child task returned a pair from inside each, `(index, result)`,
    // Swift 6.4 (Xcode 27.1) under -O lost the index of every answer that came, and each Release sign-in trapped.
    init(_ engine: SyncEngine, as account: String) async {
      self.engine = engine
      do { holdsRecords = .success(try await engine.holdsRecords(of: account)) } catch { holdsRecords = .failure(error) }
    }
  }

  // A store the sign-in joins to the account, with the products its hello said the account holds records of.
  struct Joining: Sendable {
    let engine: SyncEngine
    let holdsRecords: [String: Bool]
  }

  // The one question. Every store signed out says the hello as `account`, side by side, outside the turn, so a Cancel
  // waits for no service. One holding signed-out work needs a hello that names its registry and serves the account; one
  // holding none joins whatever its service's reach, as if the account held records, so work that comes meanwhile is asked
  // about. With nothing due the stores bind at once.
  func ask(_ account: String) async throws -> JoinedSignIn {
    let stores = try unbound()
    let working = try stores.filter { try !$0.signedOutWork().isEmpty }
    let asked = await withTaskGroup(of: Asked.self) { group in
      for store in stores { group.addTask { await Asked(store, as: account) } }
      return await group.reduce(into: []) { $0.append($1) }
    }
    try Task.checkCancellation()
    try checkHeld(account)

    var answered: [Joining] = []
    for store in stores {
      guard let hello = asked.first(where: { $0.engine === store }) else { throw EngineError.signInMissed(registry: store.registry.name) }
      do {
        answered.append(Joining(engine: store, holdsRecords: try hello.holdsRecords.get()))
      } catch let error as EngineError where error.isServiceOutOfReach && !working.contains(where: { $0 === store }) {
        answered.append(Joining(engine: store, holdsRecords: store.everyProduct))
      }
    }

    return try await inTurn { [self, answered] in
      try checkHeld(account)

      let joining = try answered.filter { try $0.engine.signedInAccount() == nil }
      return try await changingSeats(of: joining.map(\.engine)) { [self] in
        while true {
          let decisions = try joining.flatMap { try $0.engine.signedOutWork($0.holdsRecords) }
          let joins = try joining.flatMap { try $0.engine.signedOutWork() }.filter { work in
            !decisions.contains { $0.product.utf8.elementsEqual(work.product.utf8) }
          }
          let signIn = JoinedSignIn(as: account, joining: joining, decisions: decisions, joins: joins, over: self)
          guard decisions.isEmpty else { return signIn }

          do {
            try bind(signIn, answers: [])
            return signIn
          } catch EngineError.signInChanged {
            continue
          }
        }
      }
    }
  }

  // The person's answers to `signIn`'s question. Every store's work is read again first, and work the answers did not
  // count ends it with nothing bound. A store another run of the sign-in bound meanwhile joined whole, so a Discard it
  // never applied ends it too.
  func complete(_ signIn: JoinedSignIn, _ answers: [CountedAnswer]) async throws {
    try await inTurn { [self] in
      guard !signIn.isComplete else { return }
      try checkHeld(signIn.account)

      let joinedBeside = try signIn.left.filter { try $0.engine.signedInAccount() != nil }
      let joinedProducts = joinedBeside.flatMap(\.engine.servedProducts)
      let isDiscardUndone = answers.contains { $0.answer == .discard && joinedProducts.contains($0.decision.product) }
      guard !isDiscardUndone else { throw EngineError.signInEnded }
      for joined in joinedBeside { signIn.bound(joined.engine) }

      try await changingSeats(of: signIn.left.map(\.engine)) { [self] in
        if signIn.isAsking {
          let due = try signIn.left.flatMap { try $0.engine.signedOutWork($0.holdsRecords) }
          guard signIn.counts(due) else { throw EngineError.signInChanged }
        }
        try bind(signIn, answers: answers)
      }
    }
  }

  // The stores left to bind, one after another on the device alone, the seat last. The first may still find work the
  // answers did not count, and then nothing is bound; from there on nothing is asked, and a store whose work changed since
  // joins whole, what was answered Discard with it.
  func bind(_ signIn: JoinedSignIn, answers: [CountedAnswer]) throws {
    let beside = signIn.left.filter { $0.engine !== primary }
    let seat = signIn.left.filter { $0.engine === primary }
    for store in beside + seat {
      let bound = try store.engine.bind(as: signIn.account, holdsRecords: store.holdsRecords, answers: answers,
                                        asks: signIn.isAsking)
      guard bound else { throw EngineError.signInChanged }
      signIn.bound(store.engine)
    }
  }

  // What the last hello of each store served as `account` tallied of its product's headline records.
  public func holdings(of account: String) -> [String: HelloResponse.Holding] {
    engines.reduce(into: [:]) { holdings, engine in holdings.merge(engine.holdings(of: account)) { first, _ in first } }
  }

  // MARK: Sign-out (§7.10)

  // Signs the seat's account out of every store bound to it, all or none: their sign-outs begin side by side, so their
  // flushes wait together, and one that cannot begin cancels those that began, and throws. Throws `notSignedIn` when the
  // seat is not bound.
  public func signOut() async throws -> JoinedSignOut {
    try await inTurn { [self] in
      try await finishSignOut()
      guard let account = try primary.signedInAccount() else { throw EngineError.notSignedIn }

      let bound = try engines.filter { try $0.signedInAccount() != nil }
      let outcomes = await withTaskGroup(of: Result<SignOutSession, any Error>.self) { group in
        for engine in bound {
          group.addTask {
            do { return .success(try await engine.signOut()) } catch { return .failure(error) }
          }
        }
        return await group.reduce(into: []) { $0.append($1) }
      }

      let begun = outcomes.compactMap { try? $0.get() }
      let parts = bound.compactMap { engine in begun.first { $0.engine === engine } }
      for outcome in outcomes {
        guard case .failure(let error) = outcome else { continue }
        for part in parts { await part.cancel() }
        throw error
      }
      return JoinedSignOut(account: account, parts: parts, replicas: self)
    }
  }

  // The finish on the stores the sign-out began on, the seat the first of them. Each is read again first, and one whose
  // work changed, or one bound since and never asked, ends it with nothing changed. Then the seat leaves, which ends the
  // account on this phone, and its credential goes. A store after it that cannot leave as answered, its work changed since
  // that read or its write failed, leaves with Keep: what no confirmation counted is not discarded.
  func finish(_ signOut: JoinedSignOut, _ choice: SignOutChoice) async throws {
    try await inTurn { [self] in
      try await changingSeats(of: signOut.parts.map(\.engine)) { [self] in
        for part in signOut.parts { try await part.check(choice) }
        let missed = try engines.first { engine in
          try engine.signedInAccount() != nil && !signOut.parts.contains { $0.engine === engine }
        }
        if let missed { throw EngineError.signOutMissed(registry: missed.registry.name) }

        try await signOut.parts[0].finish(choice)
        forgetCredential(of: signOut.account)
        for part in signOut.parts.dropFirst() { try? await part.finish(choice) }
      }
      try await finishSignOut()
    }
  }

  // What follows the seat once it has left, and what every account change begins with while the engines run: each store
  // still bound to an account the seat does not hold leaves it with Keep. Each is tried, and then the first failure thrown.
  func finishSignOut() async throws {
    let held = try primary.heldAccount()?.account
    var failure: (any Error)?
    for engine in engines.dropFirst() {
      do {
        guard let bound = try engine.signedInAccount(), !Self.same(bound, held) else { continue }
        try await engine.leaveAccount()
      } catch {
        failure = failure ?? error
      }
    }
    if let failure { throw failure }
  }

  // §7.10 "Discard unsent" on every store: true when any held entries of `account`.
  @discardableResult
  public func discardDormant(account: String) throws -> Bool {
    let discarded = try engines.map { try $0.discardDormant(account: account) }
    return discarded.contains(true)
  }

  // MARK: One change at a time

  func inTurn<Value: Sendable>(_ change: @Sendable () async throws -> Value) async throws -> Value {
    guard await turns.take() else { throw CancellationError() }
    defer { turns.pass() }
    try Task.checkCancellation()
    return try await change()
  }

  // `change` once the products of every engine given have ended what cannot outlive its seat (`SyncEngine.changingSeat`).
  func changingSeats<Value: Sendable>(of engines: [SyncEngine], _ change: @Sendable () async throws -> Value) async throws -> Value {
    guard let engine = engines.first else { return try await change() }
    return try await engine.changingSeat { [self] in try await changingSeats(of: Array(engines.dropFirst()), change) }
  }

  // A sign-in as `account` still stands: the seat holds it, pending or bound.
  func checkHeld(_ account: String) throws {
    guard Self.same(account, try primary.heldAccount()?.account) else { throw EngineError.signInEnded }
  }

  func unbound() throws -> [SyncEngine] {
    try engines.filter { try $0.signedInAccount() == nil }
  }
}

// A sign-in as `account` over every store it joins, waiting for the person's answer to each signed-out decision due in any
// of them, or complete once each is bound. The decisions are values: how they are asked is product canon.
public final class JoinedSignIn: Sendable {
  public let account: String
  // One for each product in which the account holds records and work made signed out waits: add it to the account or
  // discard it, with no default and no "later". Each answer covers the work its decision counted.
  public let decisions: [SignedOutDecision]
  // The signed-out work no decision covers, one for each product holding any: it joins the account whatever the person
  // answers, so the question names it.
  public let joins: [SignedOutDecision]
  let replicas: SyncReplicas
  let progress: Mutex<Progress>

  // How far the binds got: the stores left, in the stores' own order, and whether work may still be asked about, which the
  // first bind ends.
  struct Progress {
    var left: [SyncReplicas.Joining]
    var isAsking = true
  }

  init(as account: String, joining: [SyncReplicas.Joining] = [], decisions: [SignedOutDecision] = [], joins: [SignedOutDecision] = [],
       over replicas: SyncReplicas) {
    self.account = account
    self.decisions = decisions
    self.joins = joins
    self.replicas = replicas
    self.progress = Mutex(Progress(left: joining))
  }

  public var isComplete: Bool { left.isEmpty }

  // Every answer, in one run over the stores (`SyncReplicas.bind`); then each store now bound sends, boots its scopes and
  // follows live. Throws `decisionMissing` for a due decision with no answer, `signInChanged` when the work a decision
  // counted changed since the question was asked (nothing changes: ask again from `resumeSignIn()`), and `signInEnded` once
  // the sign-in was given up, or completed beside the question with a Discard unapplied. A store that throws ends the run
  // there with the sign-in still pending; completing it again goes on from that store. Completing a complete sign-in does
  // nothing.
  public func complete(_ answers: [String: LineageAnswer]) async throws {
    let answered = try decisions.map { decision in
      guard let answer = answers[decision.product] else { throw EngineError.decisionMissing(product: decision.product) }
      return CountedAnswer(decision: decision, answer: answer)
    }
    try await replicas.complete(self, answered)
  }

  var left: [SyncReplicas.Joining] { progress.withLock(\.left) }
  var isAsking: Bool { progress.withLock(\.isAsking) }

  func bound(_ engine: SyncEngine) {
    progress.withLock { progress in
      progress.left.removeAll { $0.engine === engine }
      progress.isAsking = false
    }
  }

  // Whether the question counted exactly the work that is due now.
  func counts(_ due: [SignedOutDecision]) -> Bool {
    due.allSatisfy { work in
      decisions.contains { $0.product.utf8.elementsEqual(work.product.utf8) && work.isCovered(by: $0.counted) }
    }
  }
}

// The person's answer to one decision, which reaches only the work that decision counted.
struct CountedAnswer {
  let decision: SignedOutDecision
  let answer: LineageAnswer
}

// A sign-out of `account` from every store bound to it, waiting for the person's finish or Cancel: the unsent work they
// hold together.
public final class JoinedSignOut: Sendable {
  public let account: String
  let parts: [SignOutSession]
  let replicas: SyncReplicas

  init(account: String, parts: [SignOutSession], replicas: SyncReplicas) {
    self.account = account
    self.parts = parts
    self.replicas = replicas
  }

  public var ready: Int { parts.reduce(0) { $0 + $1.ready } }
  public var sent: Int { parts.reduce(0) { $0 + $1.sent } }
  public var pending: Int { parts.reduce(0) { $0 + $1.pending } }
  // Refused saves whose notice the person has not dismissed.
  public var refused: Int { parts.reduce(0) { $0 + $1.refused } }
  public var unsent: Int { ready + sent + pending + refused }

  // The acts the account has not confirmed once, in every store the sign-out asks of.
  public func unsentActs() throws -> Int {
    let counts = try parts.map { part in try part.engine.store.read { try $0.unsentGestures(of: $0.activeReplica()) } }
    return counts.reduce(0, +)
  }

  // Keep, the plain confirm when nothing is unsent, leaves every unsent entry on this phone, counted or not, until the
  // account signs in here again; Discard deletes the work the confirmation counted, and cannot recall an entry a service
  // already received. Throws `signOutChanged` when a Discard's work differs from what was counted, `signOutMissed` when a
  // store it never asked joined the account since, both with nothing changed: ask again from `signOut()`; and
  // `signOutEnded` once it finished, was cancelled or was replaced. Any other failure once the seat has left leaves the
  // phone signed out, and a store still bound leaves at the next account change or as the list opens.
  public func finish(_ choice: SignOutChoice) async throws {
    try await replicas.finish(self, choice)
  }

  // The person stays signed in on every store. A Cancel waits its turn, so one that comes while a finish runs changes
  // nothing of it, and the task that asked cannot call it off: a store left holding its work would send none.
  public func cancel() async {
    await Task { [replicas, parts] in
      try? await replicas.inTurn { for part in parts { await part.cancel() } }
    }.value
  }
}
