import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization

// One store's lifecycle (§7.10, §7.11, design §5.4): engine start with the fork guard, sign-in by the lineage rule with its
// signed-out decisions, sign-out with the bounded flush and Keep or Discard, the replicas left dormant, and
// re-authentication. Each state change is one store transaction. `SyncReplicas` runs them over every store of the phone,
// and keeps the credential.

// MARK: - Engine start

extension EngineCore {
  // Before the first frame (§7.3, §7.11, design §5.1): the store first launched; every held entry released, with no Undo
  // shown, and every act no unsettled request reads; a fresh actor; the fork guard checked against its backup-excluded
  // copy, a copy that differs or is missing re-identifying every replica, and the copy written once the store has
  // committed, so a death between the two costs one more re-identify at the next start and loses nothing. Inverse requests
  // still waiting are reported, by count and the oldest one's age. A bound replica left with no token is paused.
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
    if let seat = try seat(), seat.state == .bound, let account = seat.account, tokens.token(for: account) == nil {
      try pauseAuth(seat.replica, sentUnder: nil)
    }
  }
}

extension SyncEngine {
  // MARK: Sign-in (§7.10), as `SyncReplicas` runs it over every store

  func beginSignIn(as account: String) throws {
    try core.write { store, _ in try store.beginSignIn(account: account) }
  }

  func cancelSignIn(account: String) throws {
    _ = try core.write { store, _ in try store.cancelSignIn(account: account) }
  }

  // The signed-out work a sign-in asks about, in the products the account holds records of; held entries are released.
  func signedOutWork(_ holdsRecords: [String: Bool]) throws -> [SignedOutDecision] {
    try core.write { store, _ in try store.signInWork(holdsRecords: holdsRecords) }
  }

  func signedOutWork() throws -> [SignedOutDecision] {
    try signedOutWork(everyProduct)
  }

  var everyProduct: [String: Bool] {
    Dictionary(uniqueKeysWithValues: servedProducts.map { ($0, true) })
  }

  // The bind, with the answers; then the store sends, boots its scopes and follows live. While it `asks`, work no answer
  // counted binds nothing, and the answer is false; after it, that work joins the account whole, what was answered Discard
  // with it.
  func bind(as account: String, holdsRecords: [String: Bool], answers: [CountedAnswer], asks: Bool) throws -> Bool {
    let decisions = Dictionary(uniqueKeysWithValues: answers.map { ($0.decision.product, $0.answer) })
    let counted = Dictionary(uniqueKeysWithValues: answers.map { ($0.decision.product, $0.decision.counted) })
    let identities = core.identities
    let signIn = try core.write { store, _ in
      try store.signIn(account: account, holdsRecords: holdsRecords, decisions: decisions, counted: counted, identities: identities)
    }
    if !signIn.complete {
      guard !asks else { return false }
      _ = try core.write { store, _ in
        try store.signIn(account: account, holdsRecords: [:], decisions: [:], counted: [:], identities: identities)
      }
    }

    core.wakes.kickAll()
    return true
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
        try await prepare(binding)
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

  // How long an account change waits for one product, as the web's `SEAT_WILL_CHANGE_MS`. The web's change then goes on
  // without the product; the phone's fails, since gym saves its signed-out workout in that step.
  static let seatWillChangeMs: Int64 = 5_000

  // One product readied for the change. A product that has not ended by then fails the change as one that throws does, so
  // none can hold up every account change of the phone, and what it was saving is not passed over.
  func prepare(_ binding: any ProductBinding) async throws {
    let ended = Wake()
    let seen = ended.kicks
    let ending = Task {
      defer { ended.kick() }
      try await binding.seatWillChange()
    }
    await ended.wait(past: seen, atMost: .milliseconds(Self.seatWillChangeMs), clock: core.clock.sleeper)
    guard ended.kicks == seen else { return try await ending.value }

    ending.cancel()
    try Task.checkCancellation()
    core.telemetry.failure("sync_seat_change", kind: "overrun")
    throw EngineError.productNotReady(product: binding.product)
  }

  // §9.2 a hello as `account`: the products this store serves in which it holds records. One served as anonymous carries no
  // `holdsRecords`, which would read as "holds nothing" and add the signed-out work silently, and one served as another
  // account says nothing of this one: either refuses the sign-in as a 401 does. A hello that stops the store throws the
  // stop, and a store that cannot take the hello throws its failure.
  func holdsRecords(of account: String) async throws -> [String: Bool] {
    guard let token = core.tokens.token(for: account) else { throw EngineError.unauthenticated }

    switch try await hello(token: token) {
    case .named(let hello):
      guard hello.isServed(to: account), let holdsRecords = hello.holdsRecords else { throw EngineError.unauthenticated }
      return holdsRecords.filter { everyProduct[$0.key] == true }
    case .stopped(let stop): throw EngineError.registryStopped(stop)
    case .upgrade: throw EngineError.upgradeRequired
    case .unnamed(.answered(.failed(let failure))) where failure.status == 401: throw EngineError.unauthenticated
    case .unnamed: throw EngineError.unreachable
    }
  }

  // §8.2: the account's new token, saved by then, clears the pause a 401 set, and sending, pulling and following live
  // resume. A clearing pulls every subscribed scope and opens the live socket at once, its backoff's `k` reset (§7.5).
  func reauthenticate() throws {
    if try core.write({ store, _ in try store.reauthenticate() }) {
      core.pullWants.all()
      core.liveReopensAtOnce.store(true, ordering: .releasing)
    }
    core.wakes.kickAll()
  }

  // MARK: Sign-out (§7.10)

  // Signs the account out as far as the person's answer: every held entry is released, the sender flushes what is
  // unsent for at most SIGNOUT_FLUSH_MS and then holds the replica. The session counts what is still unsent, ready or
  // sent (a sent entry may already have landed), plus pending product device work and refused saves the person has not
  // dismissed, for the confirmation; the person keeps it, discards it, or cancels and stays signed in. A later sign-out
  // replaces this one.
  func signOut() async throws -> SignOutSession {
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

  // A sign-out with Keep at the store alone, before any product reads it (`SyncReplicas.init`): every unsent entry stays
  // dormant for the account, held entries released first. Refused once engine start has run, when a push may be in flight
  // and products may hold the account, which `leaveAccount()` waits for and tells.
  func setAside() throws {
    guard !loops.withLock(\.startRan) else { throw ReplicasError.setAsideAfterStart(registry: registry.name) }
    try keepUnsent()
  }

  // The same while the engine runs, with nothing sent meanwhile: a sign-in given up, or a sign-out cut short.
  func leaveAccount() async throws {
    guard let account = try signedInAccount() else { return }
    try await changingSeat { [self] in
      let hold = await sender.hold(signingOut: account)
      let left = Result { try keepUnsent() }
      await sender.endHold(hold)
      try left.get()
    }
    core.wakes.kickAll()
  }

  func keepUnsent() throws {
    guard let account = try signedInAccount() else { throw EngineError.notSignedIn }

    _ = try core.write { store, _ in try store.releaseAll(.signOutRelease) }
    let finished = try core.write { [identities = core.identities] store, _ in
      try store.finishSignOut(account: account, choice: .keep, counted: [], identities: identities)
    }
    guard case .finished = finished else { throw EngineError.notSignedIn }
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

  // What accounts left on this device at sign-out with Keep, each with its unsent entries, pending device work and refused
  // saves.
  public func dormantReplicas() throws -> [DormantReplica] {
    try core.storageRead { [core] tx in try DormantWork.all(in: tx, store: core.store) }.map {
      DormantReplica(account: $0.account, ready: $0.tally.ready, sent: $0.tally.sent, pending: $0.pending, refused: $0.refused)
    }
  }

  // §7.10 "Discard unsent": the entries `account` left on this device end discarded. False when it left none.
  @discardableResult
  public func discardDormant(account: String) throws -> Bool {
    try core.write { store, _ in try store.discardDormant(account: account) }
  }
}

// A replica a sign-out with Keep left on the device, and the work it keeps, read with no entry decoded: its outbox as the
// state index counts it, in every state, its products' pending device work, from the device rows that hold it alone, and
// the refused saves the person has not dismissed.
struct DormantWork {
  let account: String
  let tally: OutboxTally
  let pending: Int
  let refused: Int

  var keepsWork: Bool { !tally.isEmpty || pending > 0 || refused > 0 }

  // Every dormant replica's, in the store's order of replicas.
  static func all(in tx: StoreTransaction, store: Store) throws -> [DormantWork] {
    try tx.replicaIDs().compactMap { id in
      guard let meta = try tx.meta(of: id), meta.state == .dormant, let account = meta.account,
            let rows = try tx.replica(id, entries: EntrySelection(), notices: true, deviceRows: store.pendingRows, journal: .unread) else { return nil }
      return DormantWork(account: account, tally: try tx.outboxTally(of: id), pending: store.pendingWork(in: rows).count,
                         refused: rows.standingNotices.count)
    }
  }
}

// A sign-out of `account` (§7.10) waiting for the person's finish or Cancel, even with nothing unsent: its unsent entries
// counted after the flush and held from the sender, so the count the confirmation states stays true. It is answered once.
final class SignOutSession: Sendable {
  enum State {
    case open, finishing, ended
  }

  let account: String
  let ready: Int
  // Sent with no answer yet: each may already be in the account.
  let sent: Int
  let pending: Int
  let refused: Int
  // The work identifiers, device-row value digests and notices the confirmation pins for Discard.
  let counted: [String]
  let hold: Int
  let engine: SyncEngine
  let state = Mutex(State.open)

  init(engine: SyncEngine, account: String, hold: Int, counted: SignOut) {
    self.engine = engine
    self.account = account
    self.hold = hold
    ready = counted.ready
    sent = counted.sent
    pending = counted.pending
    refused = counted.refused
    self.counted = counted.counted
  }

  // Whether a finish with `choice` would finish as the confirmation asked, read from the store with nothing written.
  // Throws as `finish(_:)` would: `signOutChanged` when a Discard's count differs, `notSignedIn` when the account is no
  // longer the replica's, and `signOutEnded` once this sign-out finished, was cancelled or was replaced.
  func check(_ choice: SignOutChoice) async throws {
    guard state.withLock({ $0 == .open }), await engine.sender.isHolding(hold) else { throw EngineError.signOutEnded }

    let core = engine.core
    let preview = try core.storageOperation { try core.store.previewSignOut(account: account, choice: choice, counted: counted) }
    switch preview {
    case .finished: return
    case .notSignedIn: throw EngineError.notSignedIn
    case .changed(let counted): throw EngineError.signOutChanged(counted)
    }
  }

  // The finish, its products' seat change begun (`SyncReplicas.finish`). Keep, the plain confirm when nothing is unsent,
  // leaves every unsent entry on this device, counted or not, with its durable product device rows dormant until the
  // account signs in here again; Discard deletes the replica and work the confirmation counted, and cannot recall an entry
  // the server already received. Either way acked entries resolve, the account's server caches leave the device, and the
  // signed-out replica becomes active. Throws `signOutChanged` when unsent entries, pending device values or refused
  // saves differ from those a Discard counted (nothing changes), and `signOutEnded` once this sign-out finished, was cancelled or was
  // replaced.
  func finish(_ choice: SignOutChoice) async throws {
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
      finished = try core.write { store, _ in
        try store.finishSignOut(account: account, choice: choice, counted: counted, identities: core.identities)
      }
    } catch {
      state.withLock { $0 = .open }
      throw error
    }
    if case .changed(let counted) = finished {
      state.withLock { $0 = .open }
      throw EngineError.signOutChanged(counted)
    }
    state.withLock { $0 = .ended }
    await engine.sender.endHold(hold)
    guard case .finished = finished else { throw EngineError.notSignedIn }
    core.wakes.kickAll()
  }

  // The person stays signed in: the sender goes on sending. Does nothing once the sign-out is answered.
  func cancel() async {
    guard state.withLock({ state in
      guard state == .open else { return false }
      state = .ended
      return true
    }) else { return }
    await engine.sender.endHold(hold)
    engine.core.wakes.sender.kick()
  }
}
