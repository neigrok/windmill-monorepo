import SyncAPI
import SyncCore
import SyncReplica

// §2.4 Product rails on one phone: a store for each composition it syncs, each with its own engine, and the order every
// account change and the app's lifecycle reach them in. Each engine signs in and out as §7.10 says; what this adds is
// which replicas a change reaches, what a change that fails part way leaves, and how a replica a stop left behind joins.

// The app's replicas, one engine each, in the order the app gave them: the first is the seat, the one the shell reads its
// account and status from and the only source of the account every other follows. No product is served by two, while a
// composition may still compose a product another replica serves.
public final class SyncReplicas: Sendable {
  public let primary: SyncEngine
  public let engines: [SyncEngine]

  // The seat leads from the moment the list opens: before any product reads a store, every replica beside the seat lets
  // go at the store of what the seat does not hold. A pending sign-in is given up, a binding to another account set aside
  // with Keep (`SyncEngine.setAside`, refused once engine start has run), and the seat's account held, bound or signing
  // in, under another token takes the seat's (`SyncEngine.takeToken`), which also lifts the pause a launch with no token
  // set. So nothing ever reads a store under a former account, or syncs under a token the seat no longer holds.
  public init(_ engines: [SyncEngine]) throws {
    guard let primary = engines.first else { throw ReplicasError.empty }

    var servedBy: [String: String] = [:]
    for engine in engines {
      for product in engine.servedProducts {
        if let first = servedBy[product] {
          throw ReplicasError.servedTwice(product: product, first: first, second: engine.registry.name)
        }
        servedBy[product] = engine.registry.name
      }
    }

    self.primary = primary
    self.engines = engines

    for replica in try offSeat() {
      switch replica {
      case .signingIn(let engine, let account): try engine.cancelSignIn(account: account)
      case .bound(let engine): try engine.setAside()
      case .token(let engine, let token, let boundBefore): try engine.takeToken(token, boundBefore: boundBefore)
      }
    }
  }

  // A phone that syncs one composition.
  public init(_ engine: SyncEngine) {
    primary = engine
    engines = [engine]
  }

  public func serving(_ product: String) throws(ReplicasError) -> SyncEngine {
    guard let engine = engines.first(where: { $0.servedProducts.contains { $0.utf8.elementsEqual(product.utf8) } }) else {
      throw .unserved(product: product)
    }
    return engine
  }

  // The replica that serves both `product` and `other`, as two products that act through one runner need.
  public func serving(_ product: String, with other: String) throws(ReplicasError) -> SyncEngine {
    let engine = try serving(product)
    let otherEngine = try serving(other)
    guard engine === otherEngine else {
      throw .servedApart(product: product, by: engine.registry.name, other: other, otherBy: otherEngine.registry.name)
    }
    return engine
  }

  // MARK: The app's lifecycle

  // Engine start's network half on every replica, side by side.
  public func start() async {
    await withTaskGroup(of: Void.self) { group in
      for engine in engines { group.addTask { await engine.start() } }
    }
  }

  // Leaving the app on every replica. A store that cannot release now leaves its holds for engine start; the rest leave
  // all the same.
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

  // Every replica's events, as each publishes them.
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

  // MARK: The seat leads (roadmap-service.md §10)

  // What a replica beside the seat holds that the seat does not: every replica holds the seat's account under the seat's
  // session credential, or none. Each replica's account, and the seat's, is one read (`SyncEngine.heldAccount()`).
  enum OffSeat {
    // A sign-in pending as another account than the seat's.
    case signingIn(SyncEngine, as: String)
    // Bound to another account than the seat's, or bound while the seat holds none.
    case bound(SyncEngine)
    // Holding the seat's account, bound or signing in, under another session token than the seat's, or under none. Beside
    // a bound seat, that token is of a sign-in again a sign-in pending here took no part in, so every replica bound to the
    // account by now was bound before what is left of the pending one; nil beside a seat signing in, which tells nothing.
    case token(SyncEngine, seats: SessionToken, boundBefore: [String]?)
  }

  // The rule the list keeps, replica by replica beside the seat. A seat signing in holds the account it signs in as, and
  // the token it signs in under; a seat with no token for its account has none to hand on. How a store comes to hold
  // what the seat does not: a build that syncs fewer compositions (roadmap on the shared one again) changed the account,
  // or signed it in again under a new token, while it left this store unopened.
  func offSeat() throws -> [OffSeat] {
    let seat = Standing(engine: primary, held: try primary.heldAccount())
    let account = seat.held?.account
    let token = account.flatMap { primary.tokens.token(for: $0) }
    let beside = try engines.dropFirst().map { Standing(engine: $0, held: try $0.heldAccount()) }
    let bound = account.map { account in ([seat] + beside).filter { $0.isBound(to: account) }.map(\.engine.registry.name) } ?? []

    return beside.compactMap { replica in
      let engine = replica.engine
      guard let held = replica.held else { return nil }
      guard Self.same(held.account, account) else {
        switch held {
        case .signingIn(let pending): return .signingIn(engine, as: pending.account)
        case .bound: return .bound(engine)
        }
      }
      guard let token, engine.tokens.token(for: held.account) != token else { return nil }

      return .token(engine, seats: token, boundBefore: seat.isBound(to: held.account) ? bound : nil)
    }
  }

  // The rule again while the replicas run, before every account change: a pending sign-in is given up, a binding to
  // another account signed out with Keep, so its unsent work stays on this device for that account (§7.10, §8.2) and its
  // token goes, and the seat's account held, bound or signing in, under another token takes the seat's, which also clears
  // a pause a 401 set (§8.2). The list opened with every replica on the seat; a replica signed in on its own since leaves
  // one off it.
  func alignWithSeat() async throws {
    for replica in try offSeat() {
      switch replica {
      case .signingIn(let engine, let account):
        try engine.cancelSignIn(account: account)
      case .bound(let engine):
        let signOut = try await engine.signOut()
        try await signOut.finish(.keep)
      case .token(let engine, let token, let boundBefore):
        try engine.takeToken(token, boundBefore: boundBefore)
      }
    }
  }

  // A replica and the account it holds, from one read of it.
  struct Standing {
    let engine: SyncEngine
    let held: HeldAccount?

    func isBound(to account: String) -> Bool {
      guard case .bound(let bound)? = held else { return false }
      return SyncReplicas.same(bound, account)
    }

    // The sign-in as `account` pending here.
    func signingIn(as account: String) -> PendingSignIn? {
      guard case .signingIn(let pending)? = held, pending.names(account) else { return nil }
      return pending
    }
  }

  // Whether `other` names `account`: the one way the replicas compare accounts.
  static func same(_ account: String, _ other: String?) -> Bool {
    other?.utf8.elementsEqual(account.utf8) == true
  }

  // MARK: Sign-in (§7.10)

  // Signs in as `account` on every replica, in order, once each follows the seat. Nothing begins while a replica is signed
  // in as another account. The seat leads here too: a seat a hello holds stopped (§2.4 Product rails) and not bound to the
  // account throws its stop before anything changes, and so does one whose own sign-in hello finds a stop, which, going
  // first, leaves nothing beside it changed; no replica binds apart from the seat. A replica bound to the account takes
  // the new token whether a hello holds it stopped or not, so the bound replicas never hold tokens apart. One beside the
  // seat stopped and not bound is left out before anything of it changes, and one whose own sign-in hello finds a stop
  // gives that sign-in up there: either stays behind for `catchUp()` once the stop clears. A replica whose sign-in throws
  // otherwise ends the run there: those before it stay as they reached, pending or bound, for `resumeSignIn()` or a Cancel.
  // Each replica's part is decided from one read of what it holds (`SyncEngine.heldAccount()`), and each pending sign-in
  // keeps the replicas bound before it began (`boundBefore(signingInAs:among:)`), which a Cancel leaves bound.
  public func signIn(account: String, token: SessionToken) async throws -> JoinedSignIn {
    try await alignWithSeat()
    let standing = try engines.map { Standing(engine: $0, held: try $0.heldAccount()) }
    for case .bound(let current)? in standing.map(\.held) where !Self.same(current, account) {
      throw EngineError.signedIn(account: current)
    }

    let bound = standing.filter { $0.isBound(to: account) }.map(\.engine)
    if let stop = primary.compositionStop, !bound.contains(where: { $0 === primary }) { throw EngineError.compositionStopped(stop) }

    let boundBefore = Self.boundBefore(signingInAs: account, among: standing)
    var parts: [SignInSession] = []
    for engine in engines where engine.compositionStop == nil || bound.contains(where: { $0 === engine }) {
      do {
        let part = try await engine.signIn(account: account, token: token, boundBefore: boundBefore)
        parts.append(part)
      } catch EngineError.compositionStopped where engine !== primary {
        continue
      }
    }

    return JoinedSignIn(account: account, parts: parts)
  }

  // The replicas bound to `account` before the sign-in about to run as it began, each by its composition. One that goes on
  // with a sign-in pending as the account began when that one did, so it keeps what that one's store says, and what is
  // bound beside it since was bound by it; any other begins now, beside what is bound now. A stopped replica's pending
  // sign-in is not one this sign-in goes on with: it leaves that replica out.
  static func boundBefore(signingInAs account: String, among standing: [Standing]) -> [String] {
    let continuing = standing.filter { $0.engine.compositionStop == nil }.compactMap { $0.signingIn(as: account) }
    guard !continuing.isEmpty else { return standing.filter { $0.isBound(to: account) }.map(\.engine.registry.name) }

    return standing.map(\.engine.registry.name).filter { name in continuing.contains { $0.boundBefore.contains(name) } }
  }

  // The pending sign-in, resumed with a new hello on every replica whose pending sign-in names the account the first of
  // them names, one no hello holds stopped before one a hello does; beside it, every replica already bound to that
  // account. Every replica follows the seat first, as at a sign-in, so each resumes under the seat's token, and each
  // replica's part is decided from one read of what it holds, so one its own engine start binds meanwhile is a part
  // either way. A replica a stop holds, found before its hello or at it, keeps its sign-in pending and
  // still under way: when the resume reached no replica whose sign-in is pending, the stop is thrown, as a server out of
  // reach is, and nothing reads the sign-in as complete. Nil when no replica holds a pending sign-in.
  public func resumeSignIn() async throws -> JoinedSignIn? {
    try await alignWithSeat()
    let reached = engines.filter { $0.compositionStop == nil }
    let stopped = engines.filter { $0.compositionStop != nil }
    guard let account = try (reached + stopped).compactMap({ try $0.pendingSignIn() }).first else { return nil }

    var parts: [SignInSession] = []
    var resumed = false
    var stops: [HelloStop] = []
    for engine in engines {
      switch try engine.heldAccount() {
      case .bound(let bound) where Self.same(bound, account):
        parts.append(SignInSession(engine: engine, account: account, holdsRecords: [:], decisions: nil))
      case .signingIn(let pending) where pending.names(account):
        if let stop = engine.compositionStop {
          stops.append(stop)
          continue
        }
        do {
          let part = try await engine.continueSignIn(as: account)
          parts.append(part)
          resumed = true
        } catch EngineError.compositionStopped(let stop) {
          stops.append(stop)
        }
      case .bound, .signingIn, nil:
        continue
      }
    }

    // No pending sign-in was reached: a stop held each, found before its hello or at it.
    if !resumed, let stop = stops.first { throw EngineError.compositionStopped(stop) }
    return JoinedSignIn(account: account, parts: parts)
  }

  // A Cancel of `signIn`, whose questions close, as `cancelSignIn(account:)`.
  public func cancel(_ signIn: JoinedSignIn) async throws -> Bool {
    signIn.cancel()
    return try await cancelSignIn(account: signIn.account)
  }

  // A Cancel of the sign-in as `account` leaves the device as it was before that sign-in began, whether it asked, threw part
  // way or was resumed, and in whichever launch it began. Every replica still holding it gives it up, the replica's copy
  // of the account's token going, and every replica bound to the account once they are given up signs out again with Keep,
  // keeping the work from before, but for those a pending sign-in says were bound before it; one bound by its own engine
  // start meanwhile, a part that still asked a decision among them, is signed out too. False, with nothing changed, when no
  // replica holds the sign-in any longer: it completed, or was given up first.
  public func cancelSignIn(account: String) async throws -> Bool {
    let abandoned = try abandonSignIns(of: account)
    guard abandoned.held else { return false }

    for engine in abandoned.bound where !abandoned.boundBefore.contains(engine.registry.name) {
      let signOut = try await engine.signOut()
      try await signOut.finish(.keep)
    }
    return true
  }

  // Every replica whose sign-in as `account` is pending gives it up, so no engine start resumes it, and its copy of the
  // account's token goes; one whose sign-in bound since the read, which the store refuses to give up, has none left to
  // give up. Whether any held one, the compositions the ones held say were bound before the sign-in began, and the
  // replicas bound to the account read once every one is given up: what is bound comes from no read older than the giving
  // up, so a bind beside it is among them.
  func abandonSignIns(of account: String) throws -> (held: Bool, boundBefore: Set<String>, bound: [SyncEngine]) {
    let standing = try engines.map { Standing(engine: $0, held: try $0.heldAccount()) }
    let pending = standing.compactMap { $0.signingIn(as: account) }
    for replica in standing where replica.signingIn(as: account) != nil {
      do {
        try replica.engine.cancelSignIn(account: account)
      } catch let refusal as TransitionError {
        guard try Self.same(account, replica.engine.signedInAccount()) else { throw refusal }
      }
    }

    let bound = try engines.filter { try Self.same(account, $0.signedInAccount()) }
    return (held: !pending.isEmpty, boundBefore: Set(pending.flatMap(\.boundBefore)), bound: bound)
  }

  // Every replica follows the seat, then the replicas a sign-in or the seat left behind (§2.4 Product rails) join the
  // seat's account under the session token the seat holds: each signs in, going on with a sign-in it holds pending as the
  // account under that token rather than the one it was begun under, which a sign-in since may have revoked. A Cancel of a
  // sign-in it goes on with undoes that one, and of one it begins leaves every replica bound now. One whose stop is back
  // gives its sign-in up and stays behind. Nil when none joined.
  public func catchUp() async throws -> JoinedSignIn? {
    try await alignWithSeat()
    let standing = try engines.map { Standing(engine: $0, held: try $0.heldAccount()) }
    let behind = try leftBehind()
    guard !behind.isEmpty, let account = try primary.signedInAccount(), let token = primary.tokens.token(for: account) else {
      return nil
    }

    let boundBefore = Self.boundBefore(signingInAs: account, among: standing)
    var parts: [SignInSession] = []
    for engine in behind {
      do {
        let part = try await engine.signIn(account: account, token: token, boundBefore: boundBefore)
        parts.append(part)
      } catch EngineError.compositionStopped {
        continue
      }
    }

    guard !parts.isEmpty else { return nil }
    return JoinedSignIn(account: account, parts: parts)
  }

  // The replicas `catchUp()` would change the account of: every one holding an account the seat does not, and while the
  // seat is bound, every other neither bound to its account nor held stopped by a hello. One holding the seat's account
  // under another token is re-keyed, not signed in, so it is not among them.
  public func leftBehind() throws -> [SyncEngine] {
    let apart = try offSeat().compactMap { replica -> SyncEngine? in
      switch replica {
      case .signingIn(let engine, _), .bound(let engine): engine
      case .token: nil
      }
    }
    let seatBound = try primary.signedInAccount() != nil
    return try engines.dropFirst().filter { engine in
      if apart.contains(where: { $0 === engine }) { return true }

      return try seatBound && engine.signedInAccount() == nil && engine.compositionStop == nil
    }
  }

  // What the last hello of each replica served as `account` tallied of its products' headline records.
  public func holdings(of account: String) -> [String: HelloResponse.Holding] {
    engines.reduce(into: [:]) { holdings, engine in holdings.merge(engine.holdings(of: account)) { first, _ in first } }
  }

  // MARK: Sign-out (§7.10)

  // Signs the seat's account out of every replica bound to it, once each follows the seat, all or none: their sign-outs
  // begin side by side, so their flushes wait together, and one that cannot begin cancels those that began, and throws.
  // Throws `notSignedIn` when the seat is not bound.
  public func signOut() async throws -> JoinedSignOut {
    try await alignWithSeat()
    guard let account = try primary.signedInAccount() else { throw EngineError.notSignedIn }
    let bound = try engines.filter { try Self.same(account, $0.signedInAccount()) }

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

  // §7.10 "Discard unsent" on every replica: true when any held entries of `account`.
  @discardableResult
  public func discardDormant(account: String) throws -> Bool {
    let discarded = try engines.map { try $0.discardDormant(account: account) }
    return discarded.contains(true)
  }
}

// A sign-in as `account` on every replica it reached, waiting for the person's answer to each signed-out decision due
// in any of them, or complete once every one is.
public final class JoinedSignIn: Sendable {
  public let account: String
  let parts: [SignInSession]

  init(account: String, parts: [SignInSession]) {
    self.account = account
    self.parts = parts
  }

  public var decisions: [SignedOutDecision] { parts.flatMap(\.decisions) }

  public var isComplete: Bool { parts.allSatisfy(\.isComplete) }

  // Every answer, each replica given those of its own decisions, in order; a due decision with no answer throws
  // `decisionMissing` before any replica changes. A replica that throws ends the run there, those before it complete.
  public func complete(_ answers: [String: LineageAnswer]) async throws {
    if let missing = decisions.first(where: { answers[$0.product] == nil }) { throw EngineError.decisionMissing(product: missing.product) }

    for part in parts {
      let own = answers.filter { answer in part.decisions.contains { $0.product.utf8.elementsEqual(answer.key.utf8) } }
      try await part.complete(own)
    }
  }

  // Leaves every replica's sign-in pending as it stands.
  public func cancel() {
    for part in parts { part.cancel() }
  }
}

// A sign-out of `account` from every replica bound to it when it began, waiting for the person's finish or Cancel: the
// unsent work they hold together.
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

  // The acts the account has not confirmed once, in every replica the sign-out asks of.
  public func unsentActs() throws -> Int {
    let counts = try parts.map { part in try part.engine.store.read { try $0.unsentGestures(of: $0.activeReplica()) } }
    return counts.reduce(0, +)
  }

  // The finish on exactly the replicas the sign-out began on, each read again first with nothing written: one whose work
  // changed throws as its own finish would, before any replica changes. Then every replica whose sign-in as the account
  // never bound gives it up, and a replica bound to the account by then that the sign-out never asked, signed in since
  // it began or by its own engine start beside the giving up, throws `signOutMissed` before any part finishes. The parts
  // finish last to first, so the replica the shell reads leaves the account only once every other has; one that throws
  // ends the run there, and a new `signOut()` reaches what is still bound.
  public func finish(_ choice: SignOutChoice) async throws {
    for part in parts { try await part.check(choice) }

    let abandoned = try replicas.abandonSignIns(of: account)
    let unasked = abandoned.bound.filter { engine in !parts.contains { $0.engine === engine } }
    if let missed = unasked.first { throw EngineError.signOutMissed(composition: missed.registry.name) }

    for part in parts.reversed() { try await part.finish(choice) }
  }

  // The person stays signed in on every replica.
  public func cancel() async {
    for part in parts { await part.cancel() }
  }
}
