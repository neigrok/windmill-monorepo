import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization

// The replica lifecycle as the app drives it (§7.10, §7.11, design §5.4): engine start with the fork guard, sign-in by
// the lineage rule with its signed-out decisions, sign-out with the bounded flush and Keep or Discard, the replicas left
// dormant, and re-authentication. Each state change is one store transaction; the session token and the fork guard's
// copy change beside them, in an order a death between the two survives.

// MARK: - Engine start

extension EngineCore {
  // Before the first frame (§7.3, §7.11, design §5.1): the store first launched; every held entry released, with no Undo
  // shown, and every act no unsettled request reads; a fresh actor; the fork guard checked against its backup-excluded
  // copy, a copy that differs or is missing re-identifying every replica, and the copy written once the store has
  // committed, so a death between the two costs one more re-identify at the next start and loses nothing. Inverse requests
  // still waiting are reported, by count and the oldest one's age. Then every token no sign-in needs is deleted, and a
  // bound replica left with no token is paused.
  func launch(forkGuard: any ForkGuardStore) throws {
    _ = try write { store, _ in try store.firstLaunch(identities: identities) }
    let copy = forkGuard.load()
    let started = try write { store, instance in
      try store.start(backup: copy.map(BackupCopy.held) ?? .missing, instance: &instance, identities: identities)
    }
    if let kept = started.forkGuard, kept != copy { try forkGuard.save(kept) }
    followSeat()
    if let oldest = started.oldestInverseRequestedAt {
      telemetry.event("sync_inverse", properties: [
        "outcome": "pending", "waiting": String(started.unsettledInverses), "age_ms": String(max(0, clock.wall.nowMs() - oldest)),
      ])
    }
    let seat = try seat()
    let needed = [seat?.state == .bound ? seat?.account : nil, started.pendingSignIn].compactMap { $0 }
    for account in tokens.accounts() where !needed.contains(where: { $0.utf8.elementsEqual(account.utf8) }) {
      try? tokens.delete(for: account)
    }
    if let seat, seat.state == .bound, let account = seat.account, tokens.token(for: account) == nil {
      try pauseAuth(seat.replica, sentUnder: nil)
    }
  }
}

extension SyncEngine {
  // MARK: Sign-in (§7.10)

  // Signs in as `account` with its session token, by the lineage rule: every held entry is released first, and a hello
  // as the account says in which products it holds records. The session holds the signed-out decisions due, or is
  // complete when none is, work made signed out having joined the account without asking. Until it completes the
  // sign-in stays pending, nothing is sent, and it resumes at the next engine start. A hello that stops the store (§2.4
  // Product rails) ends this sign-in there: it is given up as a Cancel gives it up, so no pending record outlives a
  // sign-in the person was told failed, and the stop is thrown. A sign-in pending for another account is replaced, and
  // that account's token deleted. Signing in as the account already signed in re-authenticates it; as another, it throws
  // `signedIn`, and that account signs out first. All of it is decided from one read of what the replica holds; a pending
  // sign-in that binds before the sign-in begins, which the store refuses, is decided again from what it holds then; when
  // that is another account, the sign-in throws `signedIn` naming it, and the token it saved goes. One bound no longer by
  // then throws the refusal, and the token goes too, unless a sign-in as the account is pending by then.
  public func signIn(account: String, token: SessionToken) async throws -> SignInSession {
    try await signIn(account: account, token: token, boundBefore: [])
  }

  // As one of the app's replicas (`SyncReplicas`): the pending sign-in keeps `boundBefore`, those a Cancel leaves bound.
  func signIn(account: String, token: SessionToken, boundBefore: [String]) async throws -> SignInSession {
    try Task.checkCancellation()
    let held = try heldAccount()
    switch held {
    case .bound(let current):
      guard current.utf8.elementsEqual(account.utf8) else { throw EngineError.signedIn(account: current) }
      try reauthenticate(token: token)
      return SignInSession(engine: self, account: account, holdsRecords: [:], decisions: nil)
    case .signingIn, nil:
      break
    }

    try core.tokens.save(token, for: account)
    do {
      try core.write { store, _ in try store.beginSignIn(account: account, boundBefore: boundBefore) }
    } catch let refusal as TransitionError {
      let now = try heldAccount()
      guard case .bound = now else {
        if now?.account.utf8.elementsEqual(account.utf8) != true { try? core.tokens.delete(for: account) }
        throw refusal
      }
      do {
        return try await signIn(account: account, token: token, boundBefore: boundBefore)
      } catch EngineError.signedIn(let current) {
        try? core.tokens.delete(for: account)
        throw EngineError.signedIn(account: current)
      }
    }
    if let replaced = held?.account, !replaced.utf8.elementsEqual(account.utf8) { try? core.tokens.delete(for: replaced) }

    do {
      return try await continueSignIn(as: account)
    } catch EngineError.compositionStopped(let stop) {
      try cancelSignIn(account: account)
      throw EngineError.compositionStopped(stop)
    }
  }

  // The pending sign-in, with a new hello and every decision still due; nil when no sign-in is pending. A hello that stops
  // the store throws the stop and leaves the sign-in pending, still under way, to resume once the stop clears.
  public func resumeSignIn() async throws -> SignInSession? {
    guard let account = try pendingSignIn() else { return nil }
    return try await continueSignIn(as: account)
  }

  // The pending sign-in given up: the device stays signed out, its account's token goes, and nothing resumes at the
  // next engine start. Nothing to give up is nothing to do.
  public func cancelSignIn() throws {
    guard let account = try pendingSignIn() else { return }
    try cancelSignIn(account: account)
  }

  // The sign-in as `account` given up (§7.10): its pending record goes, another account's stays, and `account`'s token
  // goes either way. Throws once a sign-in completed, which leaves nothing to cancel. The prober, which stood aside while
  // it was pending, is woken to ask a server still unreachable.
  public func cancelSignIn(account: String) throws {
    let credential = try core.write { store, _ in try store.cancelSignIn(account: account) }
    try? core.tokens.delete(for: credential)
    core.wakes.prober.kick()
  }

  // The hello as `account`, then the lineage rule before any answer: complete when no decision is due, and complete too
  // when the replica is bound to the account by then, the same sign-in completed beside this one (engine start's, or a
  // resume's); `signInEnded` when it was given up or replaced instead.
  func continueSignIn(as account: String) async throws -> SignInSession {
    let holdsRecords = try await holdsRecords(of: account)
    try Task.checkCancellation()
    let signIn = try await changingSeat { [self] in
      try core.write { store, _ in
        try store.continueSignIn(account: account, holdsRecords: holdsRecords, answers: [:], counted: [:], identities: core.identities)
      }
    }
    guard let signIn else {
      guard case .bound(let bound) = try heldAccount(), bound.utf8.elementsEqual(account.utf8) else { throw EngineError.signInEnded }
      return SignInSession(engine: self, account: account, holdsRecords: holdsRecords, decisions: nil)
    }
    if signIn.complete { core.wakes.kickAll() }
    return SignInSession(engine: self, account: account, holdsRecords: holdsRecords, decisions: signIn.complete ? nil : signIn.due)
  }

  // Before each transaction that may change the replica the products write to (Coach D-10).
  func changingSeat<Value: Sendable>(_ change: @Sendable () async throws -> Value) async throws -> Value {
    core.seatTransitions.withLock { $0 += 1 }
    defer { core.seatTransitions.withLock { $0 -= 1 } }
    var started: [any ProductBinding] = []
    do {
      for binding in core.bindings {
        try Task.checkCancellation()
        started.append(binding)
        try await binding.seatWillChange()
      }
      try Task.checkCancellation()
      let value = try await change()
      for binding in started.reversed() { await binding.seatChangeFinished() }
      return value
    } catch {
      for binding in started.reversed() { await binding.seatChangeFinished() }
      throw error
    }
  }

  // §9.2 a hello as `account`: the products this replica serves in which it holds records. Sign-in runs only after a
  // hello served as the account (§7.10): one served as anonymous carries no `holdsRecords`, which would read as "holds
  // nothing" and add the signed-out work silently, and one served as another account says nothing of this one. Either
  // refuses the sign-in as a 401 does. A product the composition composes but another replica serves (§2.4 Product
  // rails) is judged there, never here. A hello that stops the store throws the stop, and a store that cannot take the
  // hello throws its failure.
  func holdsRecords(of account: String) async throws -> [String: Bool] {
    guard let token = core.tokens.token(for: account) else { throw EngineError.unauthenticated }
    switch try await hello(token: token) {
    case .named(let hello):
      guard !core.upgradeRequired else { throw EngineError.upgradeRequired }
      guard hello.isServed(to: account), let holdsRecords = hello.holdsRecords else { throw EngineError.unauthenticated }
      let served = Set(servedProducts)
      return holdsRecords.filter { served.contains($0.key) }
    case .stopped(let stop): throw EngineError.compositionStopped(stop)
    case .upgrade: throw EngineError.upgradeRequired
    case .unnamed(.answered(.failed(let failure))) where failure.status == 401: throw EngineError.unauthenticated
    case .unnamed: throw EngineError.unreachable
    }
  }

  // §8.2: the account's new token clears the pause a 401 set, and sending, pulling and following live resume. A clearing
  // pulls every subscribed scope and opens the live socket at once, its backoff's `k` reset (§7.5).
  public func reauthenticate(token: SessionToken) throws {
    guard let seat = try core.seat(), seat.state == .bound, let account = seat.account else { throw EngineError.notSignedIn }
    try core.tokens.save(token, for: account)
    if try core.write({ store, _ in try store.reauthenticate() }) {
      core.pullWants.all()
      core.liveReopensAtOnce.store(true, ordering: .releasing)
    }
    core.wakes.kickAll()
  }

  // MARK: Sign-out (§7.10)

  // Signs the account out as far as the person's answer: every held entry is released, the sender flushes what is
  // unsent for at most SIGNOUT_FLUSH_MS and then holds the replica. The session counts what is still unsent, ready or
  // sent (a sent entry may already have landed), plus pending product device work, for the confirmation; the person keeps it,
  // discards it, or cancels and stays signed in. A later sign-out replaces this one.
  public func signOut() async throws -> SignOutSession {
    guard let seat = try core.seat(), seat.state == .bound, let account = seat.account else { throw EngineError.notSignedIn }
    return try await changingSeat { [self] in
      if try core.write({ store, _ in try store.releaseAll(.signOutRelease) }) { core.wakes.sender.kick() }
      await flush(atMostMs: Constants.signoutFlushMs)
      let hold = await sender.hold(signingOut: account)
      do {
        guard let counted = try core.write({ store, _ in try store.countUnsent(signingOut: account) }) else {
          throw EngineError.notSignedIn
        }
        return SignOutSession(engine: self, account: account, hold: hold, counted: counted)
      } catch {
        await sender.endHold(hold)
        throw error
      }
    }
  }

  // The seat's session credential for the account this replica holds (`SyncReplicas`), decided from one read of it: a
  // bound replica takes it as `reauthenticate` does, lifting its pause (§8.2), and a pending sign-in resumes under it. A
  // bind landing after the read binds unpaused, under the token saved before or after it. One holding none by then, its
  // sign-in given up since the list read it, already keeps the seat's rule, and takes nothing. A pending sign-in first
  // keeps `boundBefore`, the replicas a Cancel of what is left of it leaves bound; nil leaves its own.
  func takeToken(_ token: SessionToken, boundBefore: [String]?) throws {
    switch try heldAccount() {
    case .bound:
      try reauthenticate(token: token)
    case .signingIn(let pending):
      if let boundBefore { _ = try core.write { store, _ in try store.recordBoundBefore(signingInAs: pending.account, boundBefore) } }
      try core.tokens.save(token, for: pending.account)
    case nil:
      return
    }
  }

  // A sign-out with Keep at the store alone, for a replica its replica list opens bound to an account the seat does not
  // hold (`SyncReplicas.init`), before any product reads. Refused once engine start has run, when a push may be in flight
  // and products may hold the account, which only `signOut()` waits for and tells. Every unsent entry stays dormant for
  // the account, held entries released first, and its token goes, as a sign-out finished with Keep leaves them.
  func setAside() throws {
    guard !loops.withLock(\.startRan) else { throw ReplicasError.setAsideAfterStart(composition: registry.name) }
    guard let seat = try core.seat(), seat.state == .bound, let account = seat.account else { throw EngineError.notSignedIn }

    _ = try core.write { store, _ in try store.releaseAll(.signOutRelease) }
    guard let counted = try core.write({ store, _ in try store.countUnsent(signingOut: account) }) else {
      throw EngineError.notSignedIn
    }
    let finished = try core.write { [core] store, _ in
      try store.finishSignOut(account: account, choice: .keep, counted: counted.counted, identities: core.identities)
    }
    guard case .finished = finished else { throw EngineError.notSignedIn }

    try? core.tokens.delete(for: account)
  }

  // One drain of the outbox, joined with the sender's loop, for at most `ms` on the engine's sleeper; a push still in
  // flight when the time is up is cancelled, and not waited for.
  func flush(atMostMs ms: Int64) async {
    let flushed = Wake()
    let seen = flushed.kicks
    let flush = Task { [sender] in
      await sender.flushOnce()
      flushed.kick()
    }
    await flushed.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
    flush.cancel()
  }

  // MARK: Dormant replicas

  // What accounts left on this device at sign-out with Keep, each with its unsent entries and pending device work.
  public func dormantReplicas() throws -> [DormantReplica] {
    try core.storageRead { [core] tx in try DormantWork.all(in: tx, store: core.store) }.map {
      DormantReplica(account: $0.account, ready: $0.tally.ready, sent: $0.tally.sent, pending: $0.pending)
    }
  }

  // §7.10 "Discard unsent": the entries `account` left on this device end discarded. False when it left none.
  @discardableResult
  public func discardDormant(account: String) throws -> Bool {
    try core.write { store, _ in try store.discardDormant(account: account) }
  }
}

// A replica a sign-out with Keep left on the device, and the work it keeps, read with no entry decoded: its outbox as the
// state index counts it, in every state, and its products' pending device work, from its device rows alone.
struct DormantWork {
  let account: String
  let tally: OutboxTally
  let pending: Int

  var keepsWork: Bool { !tally.isEmpty || pending > 0 }

  // Every dormant replica's, in the store's order of replicas.
  static func all(in tx: StoreTransaction, store: Store) throws -> [DormantWork] {
    try tx.replicaIDs().compactMap { id in
      guard let meta = try tx.meta(of: id), meta.state == .dormant, let account = meta.account,
            let rows = try tx.replica(id, entries: EntrySelection(), journal: .unread) else { return nil }
      return DormantWork(account: account, tally: try tx.outboxTally(of: id), pending: store.pendingWork(in: rows).count)
    }
  }
}

// MARK: - Sessions

// A sign-in as `account` (§7.10) waiting for the person's answer to each signed-out decision due, or complete. The
// decisions are values: how they are asked is product canon.
public final class SignInSession: Sendable {
  enum State {
    case open, complete, cancelled
  }

  public let account: String
  // One per product in which the account holds records and work made signed out waits, with that work counted by type:
  // add it to the account or discard it, with no default and no "later". Each answer covers the entries its decision
  // counted.
  public let decisions: [SignedOutDecision]
  let holdsRecords: [String: Bool]
  let engine: SyncEngine
  let state: Mutex<State>

  // Nil decisions: the sign-in is complete.
  init(engine: SyncEngine, account: String, holdsRecords: [String: Bool], decisions: [SignedOutDecision]?) {
    self.engine = engine
    self.account = account
    self.holdsRecords = holdsRecords
    self.decisions = decisions ?? []
    state = Mutex(decisions == nil ? .complete : .open)
  }

  public var isComplete: Bool { state.withLock { $0 == .complete } }

  // Every answer in one transaction: the discards, the bind and the add; then the replica now bound sends, boots its
  // scopes and follows live. Throws `decisionMissing` for a due decision with no answer, `signInChanged` when the entries
  // a decision counted changed since the question was asked (nothing changes: ask again from `resumeSignIn()`), and
  // `signInEnded` once the sign-in was cancelled or another replaced it. Completing a complete sign-in does nothing, and
  // one completed beside the question, the replica bound to the account by then (by engine start, or a resume), is
  // complete, as `continueSignIn(as:)` reads it, when no answer is a Discard: that completion added the work, so a Discard
  // it never applied throws `signInEnded`.
  public func complete(_ answers: [String: LineageAnswer]) async throws {
    switch state.withLock({ $0 }) {
    case .complete: return
    case .cancelled: throw EngineError.signInEnded
    case .open: break
    }
    if let missing = decisions.first(where: { answers[$0.product] == nil }) { throw EngineError.decisionMissing(product: missing.product) }
    try Task.checkCancellation()
    let core = engine.core
    let signIn = try await engine.changingSeat { [self] in
      guard state.withLock({ $0 == .open }) else { throw EngineError.signInEnded }
      return try core.write { store, _ in
        try store.continueSignIn(
          account: account, holdsRecords: holdsRecords, answers: answers,
          counted: Dictionary(uniqueKeysWithValues: decisions.map { ($0.product, $0.counted) }), identities: core.identities)
      }
    }
    guard let signIn else {
      let discards = decisions.contains { answers[$0.product] == .discard }
      guard !discards, case .bound(let bound) = try engine.heldAccount(), bound.utf8.elementsEqual(account.utf8) else {
        throw EngineError.signInEnded
      }
      state.withLock { $0 = .complete }
      return
    }
    guard signIn.complete else { throw EngineError.signInChanged }
    state.withLock { $0 = .complete }
    core.wakes.kickAll()
  }

  // Leaves the sign-in pending as it stands: nothing more changes, and it resumes at the next engine start.
  public func cancel() {
    state.withLock { if $0 == .open { $0 = .cancelled } }
  }
}

// A sign-out of `account` (§7.10) waiting for the person's finish or Cancel, even with nothing unsent: its unsent entries
// counted after the flush and held from the sender, so the count the confirmation states stays true. It is answered once.
public final class SignOutSession: Sendable {
  enum State {
    case open, finishing, ended
  }

  public let account: String
  public let ready: Int
  // Sent with no answer yet: each may already be in the account.
  public let sent: Int
  public let pending: Int
  // The work identifiers and device-row value digests the confirmation pins for Discard.
  package let counted: [String]
  package let hold: Int
  let engine: SyncEngine
  let state = Mutex(State.open)

  init(engine: SyncEngine, account: String, hold: Int, counted: SignOut) {
    self.engine = engine
    self.account = account
    self.hold = hold
    ready = counted.ready
    sent = counted.sent
    pending = counted.pending
    self.counted = counted.counted
  }

  public var unsent: Int { ready + sent + pending }

  // Whether a finish with `choice` would finish as the confirmation asked, read from the store with nothing written.
  // Throws as `finish(_:)` would: `signOutChanged` when a Discard's count differs, `notSignedIn` when the account is no
  // longer the replica's, and `signOutEnded` once this sign-out finished, was cancelled or was replaced.
  public func check(_ choice: SignOutChoice) async throws {
    guard state.withLock({ $0 == .open }), await engine.sender.isHolding(hold) else { throw EngineError.signOutEnded }

    let core = engine.core
    let preview = try core.storageOperation { try core.store.previewSignOut(account: account, choice: choice, counted: counted) }
    switch preview {
    case .finished: return
    case .notSignedIn: throw EngineError.notSignedIn
    case .changed(let counted): throw EngineError.signOutChanged(ready: counted.ready, sent: counted.sent, pending: counted.pending)
    }
  }

  // The finish. Keep, the plain confirm when nothing is unsent, leaves every unsent entry on this device, counted or not,
  // with its durable product device rows dormant until the account signs in here again; Discard deletes the replica and work the confirmation
  // counted, and cannot recall an entry the server already received. Either way acked entries resolve, the account's
  // server caches leave the device, its token is deleted, and the signed-out replica becomes active. Throws `signOutChanged` when
  // unsent entries or pending device values differ from those a Discard counted (nothing changes: ask again from `signOut()`), and
  // `signOutEnded` once this sign-out finished, was cancelled or was replaced. A token that cannot be deleted now is
  // deleted at the next engine start. Answers what the finish covered: the unsent entries as it counted them.
  @discardableResult
  public func finish(_ choice: SignOutChoice) async throws -> SignOut {
    guard state.withLock({ state in
      guard state == .open else { return false }
      state = .finishing
      return true
    }) else { throw EngineError.signOutEnded }
    guard await engine.sender.isHolding(hold) else {
      state.withLock { $0 = .ended }
      throw EngineError.signOutEnded
    }
    let core = engine.core
    let finished: SignOutFinish
    do {
      finished = try await engine.changingSeat { [self] in
        try core.write { store, _ in
          try store.finishSignOut(account: account, choice: choice, counted: counted, identities: core.identities)
        }
      }
    } catch {
      state.withLock { $0 = .open }
      throw error
    }
    if case .changed(let counted) = finished {
      state.withLock { $0 = .open }
      throw EngineError.signOutChanged(ready: counted.ready, sent: counted.sent, pending: counted.pending)
    }
    state.withLock { $0 = .ended }
    await engine.sender.endHold(hold)
    guard case .finished(let signedOut) = finished else { throw EngineError.notSignedIn }
    try? core.tokens.delete(for: account)
    core.wakes.kickAll()
    return signedOut
  }

  // The person stays signed in: the sender goes on sending. Does nothing once the sign-out is answered.
  public func cancel() async {
    guard state.withLock({ state in
      guard state == .open else { return false }
      state = .ended
      return true
    }) else { return }
    await engine.sender.endHold(hold)
    engine.core.wakes.sender.kick()
  }
}
