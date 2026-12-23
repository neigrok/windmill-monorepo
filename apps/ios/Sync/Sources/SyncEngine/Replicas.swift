import SyncAPI
import SyncCore
import SyncReplica
import Synchronization

// §7.10 on one phone: a store for each product, each with its own engine, and one account change over all of them. Each
// store changes as §7.10 says, in a transaction of its own; what this adds is one credential, one question, one order,
// and what an account change cut short between two stores leaves.
//
// The seat, the first store, tells how far an account change got: it binds last at a sign-in and leaves first at a
// sign-out, and it alone records a sign-in still pending. So a store beside it is bound to the account the seat holds,
// bound or signing in, or a sign-out was cut short, which is finished with Keep.
public final class SyncReplicas: Sendable {
  public let primary: SyncEngine
  public let engines: [SyncEngine]
  // One account change at a time: a Cancel, an answer and a resume never interleave.
  let turns = Turns()

  // What was cut short is finished before any product reads a store: a store beside the seat bound to an account the seat
  // does not hold is set aside with Keep (`SyncEngine.setAside`), and every credential but the held account's goes. The
  // engines share one `TokenStore`, which only this list writes.
  public init(_ engines: [SyncEngine]) throws {
    guard let primary = engines.first else { throw ReplicasError.empty }

    var served: Set<String> = []
    for product in engines.flatMap(\.servedProducts) {
      guard served.insert(product).inserted else { throw ReplicasError.servedTwice(product: product) }
    }

    self.primary = primary
    self.engines = engines

    let held = try primary.heldAccount()?.account
    for engine in engines.dropFirst() {
      guard let bound = try engine.signedInAccount(), !Self.same(bound, held) else { continue }
      try engine.setAside()
    }
    for account in tokens.accounts() where !Self.same(account, held) { try? tokens.delete(for: account) }
  }

  public func serving(_ product: String) throws(ReplicasError) -> SyncEngine {
    guard let engine = engines.first(where: { $0.servedProducts.contains { $0.utf8.elementsEqual(product.utf8) } }) else {
      throw .unserved(product: product)
    }
    return engine
  }

  // The phone's one store of session credentials (§7.10 Credentials).
  public var tokens: any TokenStore { primary.tokens }

  // MARK: The app's lifecycle

  // Engine start's network half on every store, side by side. A sign-in cut short goes on with `resumeSignIn()`.
  public func start() async {
    await withTaskGroup(of: Void.self) { group in
      for engine in engines { group.addTask { await engine.start() } }
    }
  }

  // Leaving the app on every store. A store that cannot release now leaves its holds for engine start; the rest leave all
  // the same.
  public func leave() {
    for engine in engines { try? engine.leave() }
  }

  public func flushOnLeave() async {
    await withTaskGroup(of: Void.self) { group in
      for engine in engines { group.addTask { await engine.flushOnLeave() } }
    }
  }

  public func foreground() {
    for engine in engines { engine.foreground() }
  }

  // Every store's events, as each publishes them.
  public func events() -> AsyncStream<EngineEvent> {
    let (stream, continuation) = AsyncStream<EngineEvent>.makeStream()
    let feeds = engines.map { $0.events() }
    let forwarding = Task {
      await withTaskGroup(of: Void.self) { group in
        for feed in feeds { group.addTask { for await event in feed { continuation.yield(event) } } }
      }
      continuation.finish()
    }
    continuation.onTermination = { _ in forwarding.cancel() }
    return stream
  }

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

  // The sign-in as `account` given up: every store beside the seat it bound signs out with Keep, then its record and its
  // credential go, so one cut short is given up again. Every store still signed out keeps its work as it was. False, with
  // nothing changed, when none is pending: it completed, or was given up first.
  @discardableResult
  public func cancelSignIn(account: String) async throws -> Bool {
    try await inTurn { [self] in
      guard case .signingIn(let pending)? = try primary.heldAccount(), Self.same(pending, account) else { return false }

      try await giveUp(account)
      return true
    }
  }

  func giveUp(_ account: String) async throws {
    for engine in engines.dropFirst() where try engine.signedInAccount() != nil { try await engine.leaveAccount() }
    try primary.cancelSignIn(account: account)
    try? tokens.delete(for: account)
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
    let asked = try unbound()
    let working = try asked.filter { try !$0.signedOutWork().isEmpty }
    let hellos = await withTaskGroup(of: (Int, Result<[String: Bool], any Error>).self) { group in
      for (index, engine) in asked.enumerated() {
        group.addTask {
          do { return (index, .success(try await engine.holdsRecords(of: account))) } catch { return (index, .failure(error)) }
        }
      }
      return await group.reduce(into: [:]) { hellos, hello in hellos[hello.0] = hello.1 }
    }
    try Task.checkCancellation()
    try checkHeld(account)

    var answered: [Joining] = []
    for (index, engine) in asked.enumerated() {
      do {
        let holdsRecords = try hellos[index]!.get()
        answered.append(Joining(engine: engine, holdsRecords: holdsRecords))
      } catch let error as EngineError where error.isServiceOutOfReach && !working.contains(where: { $0 === engine }) {
        answered.append(Joining(engine: engine, holdsRecords: engine.everyProduct))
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
            try bind(signIn, answers: [:])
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
  func complete(_ signIn: JoinedSignIn, _ answers: [String: LineageAnswer]) async throws {
    try await inTurn { [self] in
      guard !signIn.isComplete else { return }
      try checkHeld(signIn.account)

      let joinedBeside = try signIn.left.filter { try $0.engine.signedInAccount() != nil }
      let undone = joinedBeside.flatMap(\.engine.servedProducts).contains { answers[$0] == .discard }
      guard !undone else { throw EngineError.signInEnded }
      for joined in joinedBeside { signIn.bound(joined.engine) }

      try await changingSeats(of: signIn.left.map(\.engine)) { [self] in
        if signIn.binds == 0 {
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
  func bind(_ signIn: JoinedSignIn, answers: [String: LineageAnswer]) throws {
    let beside = signIn.left.filter { $0.engine !== primary }
    let seat = signIn.left.filter { $0.engine === primary }
    for store in beside + seat {
      let bound = try store.engine.bind(as: signIn.account, holdsRecords: store.holdsRecords, answers: answers,
                                        counted: signIn.counted, asks: signIn.binds == 0)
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
  // account on this phone, and its credential goes. A store after it whose work changed since that read keeps it: what no
  // confirmation counted is not discarded.
  func finish(_ signOut: JoinedSignOut, _ choice: SignOutChoice) async throws {
    try await inTurn { [self] in
      try await changingSeats(of: signOut.parts.map(\.engine)) { [self] in
        for part in signOut.parts { try await part.check(choice) }
        let missed = try engines.first { engine in
          try engine.signedInAccount() != nil && !signOut.parts.contains { $0.engine === engine }
        }
        if let missed { throw EngineError.signOutMissed(registry: missed.registry.name) }

        try await signOut.parts[0].finish(choice)
        try? tokens.delete(for: signOut.account)

        var failure: (any Error)?
        for part in signOut.parts where part.engine !== primary {
          do {
            do { try await part.finish(choice) } catch EngineError.signOutChanged { try await part.finish(.keep) }
          } catch {
            failure = failure ?? error
          }
        }
        if let failure { throw failure }
      }
    }
  }

  // A sign-out cut short after the seat left, finished with Keep, before every account change while the engines run.
  func finishSignOut() async throws {
    let held = try primary.heldAccount()?.account
    for engine in engines.dropFirst() {
      guard let bound = try engine.signedInAccount(), !Self.same(bound, held) else { continue }
      try await engine.leaveAccount()
    }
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

  // Whether `other` names `account`: the one way the stores compare accounts (§9.1).
  static func same(_ account: String, _ other: String?) -> Bool {
    other?.utf8.elementsEqual(account.utf8) == true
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
  let joining: Mutex<(left: [SyncReplicas.Joining], binds: Int)>

  init(as account: String, joining: [SyncReplicas.Joining] = [], decisions: [SignedOutDecision] = [], joins: [SignedOutDecision] = [],
       over replicas: SyncReplicas) {
    self.account = account
    self.decisions = decisions
    self.joins = joins
    self.replicas = replicas
    self.joining = Mutex((joining, 0))
  }

  public var isComplete: Bool { left.isEmpty }

  // Every answer, in one run over the stores (`SyncReplicas.bind`); then each store now bound sends, boots its scopes and
  // follows live. Throws `decisionMissing` for a due decision with no answer, `signInChanged` when the work a decision
  // counted changed since the question was asked (nothing changes: ask again from `resumeSignIn()`), and `signInEnded` once
  // the sign-in was given up, or completed beside the question with a Discard unapplied. A store that throws ends the run
  // there with the sign-in still pending; completing it again goes on from that store. Completing a complete sign-in does
  // nothing.
  public func complete(_ answers: [String: LineageAnswer]) async throws {
    if let missing = decisions.first(where: { answers[$0.product] == nil }) { throw EngineError.decisionMissing(product: missing.product) }
    try await replicas.complete(self, answers)
  }

  // The stores not bound yet, and how many are, in the stores' own order.
  var left: [SyncReplicas.Joining] { joining.withLock(\.left) }
  var binds: Int { joining.withLock(\.binds) }

  func bound(_ engine: SyncEngine) {
    joining.withLock { joining in
      joining.left.removeAll { $0.engine === engine }
      joining.binds += 1
    }
  }

  var counted: [String: [String]] {
    Dictionary(uniqueKeysWithValues: decisions.map { ($0.product, $0.counted) })
  }

  // Whether the question counted exactly the work that is due now.
  func counts(_ due: [SignedOutDecision]) -> Bool {
    due.allSatisfy { decision in counted[decision.product].map(decision.isCovered(by:)) ?? false }
  }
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
  public var unsent: Int { ready + sent + pending }

  // The acts the account has not confirmed once, in every store the sign-out asks of.
  public func unsentActs() throws -> Int {
    let counts = try parts.map { part in try part.engine.store.read { try $0.unsentGestures(of: $0.activeReplica()) } }
    return counts.reduce(0, +)
  }

  // Keep, the plain confirm when nothing is unsent, leaves every unsent entry on this phone, counted or not, until the
  // account signs in here again; Discard deletes the work the confirmation counted, and cannot recall an entry a service
  // already received. Throws `signOutChanged` when a Discard's work differs from what was counted, `signOutMissed` when a
  // store it never asked joined the account since, both with nothing changed: ask again from `signOut()`; and
  // `signOutEnded` once it finished, was cancelled or was replaced.
  public func finish(_ choice: SignOutChoice) async throws {
    try await replicas.finish(self, choice)
  }

  // The person stays signed in on every store.
  public func cancel() async {
    for part in parts { await part.cancel() }
  }
}
