import SyncAPI
import SyncCore

// The replica lifecycle: re-identify and the fork guard (§7.11), the epoch change (§7.5 step 1), engine start (§7.3), a
// hello's answer (§9.2), sign-in by the lineage rule, sign-out and discard (§7.10), and subscriptions (§7.9).

// The fork guard's backup-excluded copy at engine start: web keeps none; a native store's copy may be missing.
public enum BackupCopy: Sendable, Hashable {
  case notKept
  case missing
  case held(String)
}

// What engine start leaves: the instance's actor, whether the fork guard re-identified every replica, the guard the
// store now keeps (its backup-excluded copy is written from it once the start has committed), and a pending sign-in.
public struct EngineStart: Sendable, Hashable {
  public let actor: Stamp.Actor
  public let reidentified: Bool
  public let forkGuard: String?
  public let pendingSignIn: String?
  // The active replica's inverse requests still waiting or travelling, and the device time the oldest was asked at.
  public let unsettledInverses: Int
  public let oldestInverseRequestedAt: Int64?
}

// §2.4 One registry a product: why a replica stops on a 200 hello. It takes a hello only from a server that names its own
// registry; a hello of any other status stops nothing.
public enum HelloStop: Sendable, Hashable, CustomStringConvertible {
  case registryMissing(expected: String)
  case registryMismatch(expected: String, served: String)

  public init?(_ hello: Answer<HelloResponse>, registry: Registry) {
    guard case .ok(let body) = hello else { return nil }

    guard let served = body.registry else {
      self = .registryMissing(expected: registry.name)
      return
    }

    guard served.utf8.elementsEqual(registry.name.utf8) else {
      self = .registryMismatch(expected: registry.name, served: served)
      return
    }

    return nil
  }

  // The registry the server named; none when it named none.
  public var served: String? {
    switch self {
    case .registryMissing: nil
    case .registryMismatch(_, let served): served
    }
  }

  // The reason §2.4 reports the stop under.
  public var reason: String {
    switch self {
    case .registryMissing: "registry-missing"
    case .registryMismatch: "registry-mismatch"
    }
  }

  public var description: String {
    switch self {
    case .registryMissing(let expected): "the server named no registry, and this store syncs \(expected)"
    case .registryMismatch(let expected, let served): "the server serves \(served), and this store syncs \(expected)"
    }
  }
}

// §9.2 what a hello's answer made of the replica it answered. A stop applied nothing of it (§2.4 One registry a product).
// An answer handled as a 401 (§9.1) took its offset sample, and pauses the replica: its caller pauses it, as it pauses one
// a push or a pull answered so, where it can tell the credential the hello went under is still the account's. Any other
// was heard, its sample taken.
public enum HelloOutcome: Sendable, Hashable {
  case stopped(HelloStop)
  case unauthenticated
  case heard
}

public enum LineageAnswer: String, Sendable, Hashable {
  case add, discard
}

// The signed-out work of one product a sign-in asks about: anonCount, the distinct records its entries touch by type; how
// many device rows hold work of its own (`pending`); and `counted`, which an answer pins: the entries' local ids in commit
// order, then each of those rows by its key and its value's digest.
public struct SignedOutDecision: Sendable, Hashable {
  public let product: String
  public let counts: [String: Int]
  public let pending: Int
  public let counted: [String]

  public init(product: String, counts: [String: Int], pending: Int = 0, counted: [String]) {
    self.product = product
    self.counts = counts
    self.pending = pending
    self.counted = counted
  }

  // Whether an answer that pinned `counted` covers this decision: the same work, in the same order.
  public func isCovered(by counted: [String]) -> Bool { sameCounted(counted, self.counted) }
}

// §7.10 Add: a device row holding work of its own that the account's replica holds another value of, and that its product
// merges by no rule. The sign-in fails, and both stay where they are.
public struct DeviceWorkConflict: Error, Hashable, CustomStringConvertible {
  public let product: String

  public var description: String { "\(product) holds unsaved work on both sides of the sign-in, and merges neither into the other" }
}

// A sign-in after its hello: complete, or waiting for an answer to each decision due.
public struct SignIn: Sendable, Hashable {
  public let complete: Bool
  public let due: [SignedOutDecision]

  public init(complete: Bool, due: [SignedOutDecision]) {
    self.complete = complete
    self.due = due
  }
}

public enum SignOutChoice: String, Sendable, Hashable {
  case keep, discard
}

// A sign-out's question, or its finish: ready and sent entries, pending product device work, and refused saves whose notice
// the person has not dismissed, since their words stand nowhere else. `counted` pins entry local ids in commit order, then
// device-row keys and value digests, then the notices' ids, sorted. Acked entries are not unsent.
public struct SignOut: Sendable, Hashable {
  public let complete: Bool
  public let ready: Int
  public let sent: Int
  public let pending: Int
  public let refused: Int
  public let counted: [String]

  public init(complete: Bool, ready: Int, sent: Int, pending: Int = 0, refused: Int = 0, counted: [String]) {
    self.complete = complete
    self.ready = ready
    self.sent = sent
    self.pending = pending
    self.refused = refused
    self.counted = counted
  }

  public var unsent: Int { ready + sent + pending + refused }

  // The question finished: what it counted is what the answer covered.
  var finished: SignOut {
    SignOut(complete: true, ready: ready, sent: sent, pending: pending, refused: refused, counted: counted)
  }
}

// The answer to one account's sign-out: finished; the active replica is no longer bound to the account; or a Discard
// whose counted entries differ from the unsent entries now, so nothing is signed out and the question is asked again.
public enum SignOutFinish: Sendable, Hashable {
  case finished(SignOut)
  case notSignedIn
  case changed(SignOut)
}

// Pinned work identifiers are the ones counted now, byte for byte.
func sameCounted(_ pinned: [String], _ counted: [String]) -> Bool {
  pinned.map { Array($0.utf8) } == counted.map { Array($0.utf8) }
}

// A subscribe (§7.9): the scope is pulled and followed, or the replica knows it gone, and nothing is pulled.
public enum SubscribeOutcome: String, Sendable, Hashable {
  case subscribed, gone
}

// §7.9 what a replica subscribes beside what its records govern: its surface's products and the scopes held open.
public struct Subscriptions: Sendable, Hashable {
  public let products: [String]
  public let opened: [ScopeRef]

  public init(products: [String], opened: [ScopeRef]) {
    self.products = products
    self.opened = opened
  }
}

// What a transaction checks a scope against: the replica's own subscription set, or one given whole, as a corpus step does.
public enum SubscriptionSet: Sendable, Hashable {
  case own(Subscriptions)
  // A set given whole, with the scopes the products hold open beside it.
  case given([ScopeRef], opened: [ScopeRef] = [])

  // The scopes the products hold open, whichever set a reconcile is given.
  public var opened: [ScopeRef] {
    switch self {
    case .own(let subscriptions): subscriptions.opened
    case .given(_, let opened): opened
    }
  }
}

public struct ReplicaLifecycle: Sendable {
  public let registry: Registry
  let hold: Hold
  let hooks: DeviceHooks

  public init(registry: Registry, hooks: DeviceHooks = .none) {
    self.registry = registry
    hold = Hold(registry: registry)
    self.hooks = hooks
  }

  // MARK: Re-identify and epochs

  // §7.11 a new replica id, `nextN := 1`, `ackThrough := 0`, and every sent entry back to ready. The instance's new
  // actor is its caller's to take.
  public func reidentify(_ replica: inout LoadedReplica, identities: IdentitySource) throws {
    _ = try Machines.replica.transition(from: replica.meta.node, .reidentify, to: replica.meta.node)
    replica.apply(.rename(to: try identities.replicaID()))
    replica.update { meta in
      meta.nextN = 1
      meta.ackThrough = 0
    }
    for entry in replica.outbox where entry.state == .sent { try replica.move(entry.localId, .reidentify) }
  }

  // A 409 or an explicit re-identify: the instance takes a new actor too (D-2).
  public func reidentify(_ replica: inout LoadedReplica, instance: inout Instance, identities: IdentitySource) throws {
    try reidentify(&replica, identities: identities)
    instance.actor = try identities.actor()
  }

  // §7.5 step 1: a null serverEpoch takes the response's; another one is an epoch change.
  public func checkEpoch(_ epoch: String, in replica: inout LoadedReplica, instance: inout Instance, identities: IdentitySource) throws {
    guard let current = replica.meta.serverEpoch else {
      replica.update { $0.serverEpoch = epoch }
      return
    }
    if !current.utf8.elementsEqual(epoch.utf8) { try changeEpoch(to: epoch, in: &replica, instance: &instance, identities: identities) }
  }

  // Every cursor null and every staging dropped; acked entries of another epoch back to ready, their projections
  // uncovered for replay; then re-identify.
  public func changeEpoch(to epoch: String, in replica: inout LoadedReplica, instance: inout Instance, identities: IdentitySource) throws {
    replica.bindReferences(to: replica.meta.serverEpoch)
    replica.update { $0.serverEpoch = epoch }
    for (scope, record) in replica.cursors.sorted(by: { $0.key < $1.key }) where record.cursor != nil {
      var reset = record
      reset.cursor = nil
      replica.apply(.putCursor(scope, reset))
    }
    for scope in replica.staging.keys.sorted() { replica.apply(.dropStaging(scope)) }
    for entry in replica.outbox where entry.state == .acked && entry.resultEpoch?.utf8.elementsEqual(epoch.utf8) != true {
      if let command = entry.intent.command, entry.writeTargets == nil {
        let proposed = registry.references(of: command, in: entry.scope, role: .creation)
        let named = registry.references(of: command, in: entry.scope)
        replica.update(entry: entry.localId) { stored in
          stored.writeTargets = entry.predict.compactMap { (delta: Delta) -> WriteTarget? in
            let creations: [ResolvedReference] = proposed.filter { $0.key.type == delta.key.type }
            let sources: [ResolvedReference] = creations.isEmpty ? named.filter { $0.key.type == delta.key.type } : creations
            guard sources.count == 1, entry.predict.filter({ $0.key.type == delta.key.type }).count == 1 else { return nil }
            return WriteTarget(key: delta.key, from: sources[0].key.id, born: delta.lattice.born)
          }
        }
      }
      try replica.move(entry.localId, .epoch) { entry in
        entry.predictions = entry.predictions?.map { Projection(scope: $0.scope, deltas: $0.deltas) }
      }
    }
    replica.invalidateAttempts(outside: epoch)
    try reidentify(&replica, instance: &instance, identities: identities)
  }

  // MARK: First launch and engine start

  // §8.2 a store holding no replica: an anon one, active.
  public func firstLaunch(identities: IdentitySource) throws -> LoadedDevice {
    _ = try Machines.replica.transition(from: nil, .firstLaunch, to: .anon)
    return .launching(ReplicaMeta(replica: try identities.replicaID(), state: .anon))
  }

  // §7.3 and §7.11: every held entry released, the journal keeping only what an unsettled request reads, a fresh actor; a
  // native store whose forkGuard differs from its copy, or whose copy is missing, re-identifies every replica under a new
  // forkGuard. A store without one mints its first.
  public func start(_ device: inout LoadedDevice, backup: BackupCopy, instance: inout Instance,
                    identities: IdentitySource) throws -> EngineStart {
    for replica in device.replicas {
      try device.modify(replica.id) { replica in
        try hold.releaseAll(in: &replica)
        replica.releaseJournal()
      }
    }
    instance.actor = try identities.actor()
    let reidentified = forks(device.meta, backup: backup)
    if reidentified {
      for replica in device.replicas { try device.modify(replica.id) { try reidentify(&$0, identities: identities) } }
    }
    if backup != .notKept && (device.meta.forkGuard == nil || reidentified) {
      var meta = device.meta
      meta.forkGuard = try identities.forkGuard()
      device.setMeta(meta, active: device.active)
    }
    let unsettled: [InverseRequest] = device.activeReplica.journal.inverses.filter { $0.state != .settled }
    return EngineStart(
      actor: instance.actor, reidentified: reidentified, forkGuard: device.meta.forkGuard, pendingSignIn: device.meta.pendingSignIn,
      unsettledInverses: unsettled.count, oldestInverseRequestedAt: unsettled.map(\.requestedAt).min())
  }

  // What engine start reads of each replica's outbox: the held gestures it releases, and every entry where the fork guard
  // re-identifies the replicas, which moves each sent entry.
  public func entries(startingFrom meta: DeviceMeta, backup: BackupCopy) -> EntrySelection {
    forks(meta, backup: backup) ? .every : EntrySelection(heldGestures: true)
  }

  // §7.11 a native store's forkGuard differs from its backup-excluded copy, or the copy is missing.
  func forks(_ meta: DeviceMeta, backup: BackupCopy) -> Bool {
    guard backup != .notKept, let forkGuard = meta.forkGuard else { return false }
    return backup != .held(forkGuard)
  }

  // MARK: Sign-in

  // The incomplete sign-in is recorded, to resume at the next engine start. One pending for another account is replaced.
  public func beginSignIn(_ device: inout LoadedDevice, account: String) throws {
    try requireSignedOut(device)
    device.setMeta(DeviceMeta(forkGuard: device.meta.forkGuard, pendingSignIn: account), active: device.active)
  }

  // What a sign-in asks of the signed-out work, one decision for each product of `holdsRecords`: every held entry is
  // released first, since Undo does not survive a sign-in, and nothing else changes.
  public func signInWork(_ device: inout LoadedDevice, holdsRecords: [String: Bool]) throws -> [SignedOutDecision] {
    guard let anon = device.anon else { return [] }
    try device.modify(anon.id) { try hold.releaseAll(in: &$0) }
    return due(in: device, holdsRecords: holdsRecords)
  }

  // The sign-in as `account` given up: the device records none pending for it, another account's is left as it was, and
  // nothing resumes at the next engine start. The credential the caller deletes, `account`'s. A completed sign-in leaves
  // nothing to cancel, and refuses.
  public func cancelSignIn(_ device: inout LoadedDevice, account: String) throws -> String {
    guard device.activeReplica.meta.state == .anon else { throw TransitionError(description: "no sign-in is pending") }
    if device.meta.pendingSignIn?.utf8.elementsEqual(account.utf8) == true {
      device.setMeta(DeviceMeta(forkGuard: device.meta.forkGuard), active: device.active)
    }
    return account
  }

  // §7.10 after a hello as `account`: holds are released; a signed-out decision is due for each product in which the
  // account holds records and the anon replica has work. Each answer covers the work its decision counted:
  // `counted[product]` pins it, and a decision whose work differs now (a commit or an undo in between) is due again with
  // the new count; an answer with no pin covers the decision as it stands. Until every due decision is answered nothing
  // else changes; then the discards, the bind, the add and the lineage, in this transaction.
  public func signIn(_ device: inout LoadedDevice, account: String, holdsRecords: [String: Bool],
                     decisions: [String: LineageAnswer], counted: [String: [String]], identities: IdentitySource) throws -> SignIn {
    try requireSignedOut(device)
    let due = try signInWork(&device, holdsRecords: holdsRecords)
    let answered = { (decision: SignedOutDecision) in
      decisions[decision.product] != nil && counted[decision.product].map(decision.isCovered(by:)) ?? true
    }
    guard due.allSatisfy(answered) else { return SignIn(complete: false, due: due) }

    for decision in due where decisions[decision.product] == .discard {
      guard let anon = device.anon else { continue }
      try device.modify(anon.id) { anon in
        for entry in entries(of: decision.product, in: anon) { try anon.move(entry.localId, .discard) }
        anon.discardJournal(of: decision.product, registry: registry)
        anon.apply(.deleteDeviceRows(product: decision.product))
      }
    }

    let target = try bind(account, in: &device, identities: identities)
    if let anon = device.anon, !anon.id.utf8.elementsEqual(target.utf8), holdsWork(anon) {
      device.modify(anon.id) { anon in
        for entry in anon.outbox { anon.apply(.deleteEntry(entry.localId)) }
      }
      try device.modify(target) { target in
        let adopted = Inverses.givingUpUnread(anon.journal, entries: anon.outbox, into: target)
        if adopted.givenUp > 0 { target.record(.adoptionGaveUp(targets: adopted.givenUp)) }
        var nextOrder = target.nextCommitOrder
        for entry in adopted.entries {
          var moved = entry
          moved.commitOrder = nextOrder
          nextOrder += 1
          target.apply(.putEntry(moved))
        }
        for (product, incoming) in anon.deviceRows.all.sorted(by: { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }) {
          try adopt(incoming, of: product, into: &target)
        }
        for stored in anon.storedNotices ?? [] {
          switch stored {
          case .read(let notice): target.apply(.moveNotice(notice))
          case .unread(let notice): target.apply(.moveUnreadNotice(notice))
          }
        }
        target.updateJournal { journal in
          journal.acts += adopted.journal.acts
          journal.inverses += adopted.journal.inverses
          journal.cancellations += adopted.journal.cancellations
        }
      }
      _ = try Machines.replica.transition(from: .anon, .signIn, to: .deleted)
      device.remove(anon.id)
    }
    // An anon replica left beside the bound one holds only the readable trees a person opened signed out, which nothing
    // reconciles while it is inactive: they go, so they do not stay with whoever is at the device next (§7.10).
    if let left = device.anon, !left.id.utf8.elementsEqual(target.utf8) {
      device.modify(left.id) { left in
        let held = Set(left.confirmed.keys).union(left.spent.keys).union(left.cursors.keys).union(left.staging.keys).union(left.known.keys)
        for scope in held.sorted() where scope.tree != nil {
          left.apply(.forgetScope(scope))
          left.apply(.deleteKnown(scope))
        }
      }
    }
    device.modify(target) { target in
      target.updateEntries { $0.lineage = account }
      let stamps: [Stamp] = target.outbox.flatMap { (entry: OutboxEntry) -> [Stamp] in
        let written: [Stamp] = entry.effects().flatMap(\.deltas).flatMap(\.lattice.stamps)
        return [entry.stamp] + written
      }
      target.update { meta in
        meta.observe(stamps)
        meta.authPaused = false
      }
    }
    device.setMeta(DeviceMeta(forkGuard: device.meta.forkGuard), active: target)
    return SignIn(complete: true, due: due)
  }

  // §7.10 Add: a product's signed-out device rows join the account's, by the product's own rule where it has one. By the
  // engine's, a key both hold keeps the account's value, unless the signed-out one holds work of its own.
  func adopt(_ incoming: JSON.Object, of product: String, into target: inout LoadedReplica) throws(DeviceWorkConflict) {
    let kept = target.deviceRows.rows(of: product)
    guard let merged = hooks.adoptRows(product, incoming, kept) else {
      let collides = incoming.members.contains { key, value in
        hooks.pendingWork.covers(DeviceRowKey(product, key)) && kept[key].map { $0 != value } ?? false
      }
      guard !collides else { throw DeviceWorkConflict(product: product) }

      for (key, value) in incoming.members where kept[key] == nil { target.apply(.putDeviceRow(product: product, key: key, value)) }
      return
    }

    for (key, value) in merged.members where kept[key] != value { target.apply(.putDeviceRow(product: product, key: key, value)) }
    for key in kept.keys where merged[key] == nil { target.apply(.deleteDeviceRow(product: product, key: key)) }
  }

  // The signed-out replica holds work a sign-in joins to the account: entries, or a device row with work of its own.
  func holdsWork(_ replica: LoadedReplica) -> Bool {
    !replica.outbox.isEmpty || !pendingWork(in: replica).isEmpty
  }

  // Sign-in starts signed out: a bound replica, paused or not, re-authenticates or signs out first (§7.10, §8.2).
  func requireSignedOut(_ device: LoadedDevice) throws {
    guard !device.replicas.contains(where: { $0.meta.state == .bound }) else {
      _ = try Machines.replica.transition(from: .bound, .signIn)
      return
    }
  }

  // §9.2 a hello's answer to the replica: its offset sample (§10.4). A hello that stops the replica applies nothing; one
  // handled as a 401, a hello served as anyone but the replica's account among them (§9.1), is answered so, and its caller
  // pauses the replica.
  public func receive(_ hello: Answer<HelloResponse>, in replica: inout LoadedReplica, timing: Timing) -> HelloOutcome {
    if let stop = HelloStop(hello, registry: registry) { return .stopped(stop) }

    if let serverTime = hello.serverTime { replica.update { $0.sample(serverTime: serverTime, send: timing.send, recv: timing.recv) } }
    guard !hello.isUnauthenticated(for: replica.meta.account) else { return .unauthenticated }

    return .heard
  }

  // §8.2: a bound replica a 401 paused resumes when its account re-authenticates. True iff it was paused.
  public func reauthenticate(_ replica: inout LoadedReplica) throws -> Bool {
    guard replica.meta.state == .bound else { throw TransitionError(description: "only a bound replica re-authenticates") }
    let paused = replica.meta.authPaused
    replica.update { $0.authPaused = false }
    return paused
  }

  // Step 2: a dormant replica of the account is rebound with every cursor null; otherwise the anon replica, when work is
  // left in it, its known scopes as they were. Otherwise a new bound replica. The bound replica's id.
  func bind(_ account: String, in device: inout LoadedDevice, identities: IdentitySource) throws -> String {
    if let dormant = device.dormant(of: account) {
      _ = try Machines.replica.transition(from: .dormant, .signIn, to: .bound)
      device.modify(dormant.id) { replica in
        replica.update { $0.state = .bound }
        for scope in replica.cursors.keys.sorted() { replica.apply(.forgetScope(scope)) }
        for scope in replica.staging.keys.sorted() { replica.apply(.dropStaging(scope)) }
      }
      return dormant.id
    }
    if let anon = device.anon, holdsWork(anon) {
      _ = try Machines.replica.transition(from: .anon, .signIn, to: .bound)
      device.modify(anon.id) { replica in
        replica.update { meta in
          meta.state = .bound
          meta.account = account
        }
      }
      return anon.id
    }
    _ = try Machines.replica.transition(from: nil, .signIn, to: .bound)
    let id = try identities.replicaID()
    device.add(ReplicaMeta(replica: id, state: .bound, account: account))
    return id
  }

  // The signed-out decisions due: one for each product, in product order, in which the account holds records and the
  // anon replica has work.
  func due(in device: LoadedDevice, holdsRecords: [String: Bool]) -> [SignedOutDecision] {
    guard let anon = device.anon else { return [] }
    return registry.products.map(\.name).sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }.compactMap { product in
      guard holdsRecords[product] == true else { return nil }

      let entries = entries(of: product, in: anon)
      let pending = pendingWork(of: product, in: anon)
      guard !entries.isEmpty || !pending.isEmpty else { return nil }

      return SignedOutDecision(product: product, counts: anonCount(of: product, in: anon), pending: pending.count,
                               counted: entries.map(\.localId) + pending)
    }
  }

  // An entry's product is its origin scope's; a tree or overlay scope's is its governing type's. One choice owns the whole
  // entry, every projection included.
  func entries(of product: String, in replica: LoadedReplica) -> [OutboxEntry] {
    replica.outbox.filter { registry.product(of: $0.scope)?.utf8.elementsEqual(product.utf8) == true }
  }

  // The count, by type, of the distinct records (scope, type, id) a product's entries create or change, in every scope.
  public func anonCount(of product: String, in replica: LoadedReplica) -> [String: Int] {
    var records: Set<ScopedKey> = []
    var counts: [String: Int] = [:]
    for entry in entries(of: product, in: replica) {
      for effect in entry.effects() {
        for delta in effect.deltas where records.insert(ScopedKey(scope: effect.scope, key: delta.key)).inserted {
          counts[delta.key.type, default: 0] += 1
        }
      }
    }
    return counts
  }

  // MARK: Sign-out and discard

  // §7.10 in one step, as the corpus runs it: the question, and with a choice the finish. A sign-out without a choice
  // never finishes, even with nothing unsent, where Keep is the plain confirm. Keep covers every entry, counted or not; a
  // Discard whose pinned `counted` differs from the unsent entries now is asked again. A Discard with no pin covers the
  // question as it stands.
  public func signOut(_ device: inout LoadedDevice, choice: SignOutChoice?, counted: [String]?,
                      identities: IdentitySource) throws -> SignOut {
    let question = try countUnsent(&device)
    guard let choice, choice == .keep || counted.map({ sameCounted($0, question.counted) }) ?? true else { return question }
    try finishSignOut(&device, keeping: choice == .keep, identities: identities)
    return question.finished
  }

  // Step 2, after the caller's bounded flush, for `account`'s sign-out: nil when the active replica is not bound to it.
  public func countUnsent(_ device: inout LoadedDevice, signingOut account: String) throws -> SignOut? {
    guard isSignedIn(account, device) else { return nil }
    return try countUnsent(&device)
  }

  // Steps 3 and 4 for `account`, whose confirmation counted the unsent entries `counted`: Keep, which covers every
  // entry, counted or not; or Discard, which covers exactly the entries counted, and is asked again when they differ.
  public func finishSignOut(_ device: inout LoadedDevice, account: String, choice: SignOutChoice, counted: [String],
                            identities: IdentitySource) throws -> SignOutFinish {
    let preview = try previewSignOut(&device, account: account, choice: choice, counted: counted)
    guard case .finished = preview else { return preview }

    try finishSignOut(&device, keeping: choice == .keep, identities: identities)
    return preview
  }

  // What a finish of `account`'s sign-out with `choice` would answer, planned up to the finish itself: `changed` with the
  // question as it stands when a Discard's count differs, else `finished` with what it would cover.
  public func previewSignOut(_ device: inout LoadedDevice, account: String, choice: SignOutChoice, counted: [String]) throws -> SignOutFinish {
    guard isSignedIn(account, device) else { return .notSignedIn }

    let question = try countUnsent(&device)
    if choice == .discard && !sameCounted(counted, question.counted) { return .changed(question) }
    return .finished(question.finished)
  }

  // The active replica, which is bound: holds released, and what is ready, sent, pending and refused counted. Acked entries stay
  // until the sign-out finishes, since one cancelled leaves them to resolve by the pull that brings their rows.
  func countUnsent(_ device: inout LoadedDevice) throws -> SignOut {
    try device.modify(device.active) { replica -> SignOut in
      try hold.releaseAll(in: &replica)
      let unsent = replica.outbox.filter { $0.state == .ready || $0.state == .sent }
      let pending = pendingWork(in: replica)
      let refused = replica.standingNotices
      return SignOut(
        complete: false, ready: unsent.filter { $0.state == .ready }.count, sent: unsent.filter { $0.state == .sent }.count,
        pending: pending.count, refused: refused.count, counted: unsent.map(\.localId) + pending + refused)
    }
  }

  // The device rows the questions of a sign-in and a sign-out count, and those a sign-out reads with its finish.
  public var pendingRows: DeviceRowSelection { hooks.pendingWork }
  public var signOutRows: DeviceRowSelection { hooks.pendingWork.union(hooks.endsWithSignOut) }

  // The device rows that hold work of a product's own, each named by its key and its value's digest.
  public func pendingWork(in replica: LoadedReplica) -> [String] {
    named(replica.deviceRows.rows(hooks.pendingWork))
  }

  func pendingWork(of product: String, in replica: LoadedReplica) -> [String] {
    named(replica.deviceRows.rows(hooks.pendingWork).filter { $0.key.product == product })
  }

  func named(_ rows: [(key: DeviceRowKey, value: JSON)]) -> [String] {
    rows.map { "device:\($0.key.product):\($0.key.key):\(SHA256Hex.of($0.value.jcs))" }
  }

  // The finish: acked entries resolve, since the server holds them; then Keep purges the caches and the device rows a product
  // ends with the sign-out and leaves the unsent entries and every other device row dormant, and Discard deletes the replica.
  // The anon replica, created if absent, becomes active.
  func finishSignOut(_ device: inout LoadedDevice, keeping: Bool, identities: IdentitySource) throws {
    let bound = device.active
    try device.modify(bound) { replica in
      for entry in replica.outbox where entry.state == .acked { try replica.move(entry.localId, .resolve) }
    }
    if keeping {
      try device.modify(bound) { replica in
        _ = try Machines.replica.transition(from: replica.meta.node, .signOutKeep, to: .dormant)
        replica.update { $0.state = .dormant }
        replica.apply(.purgeCaches)
        for row in replica.deviceRows.rows(hooks.endsWithSignOut) {
          replica.apply(.deleteDeviceRow(product: row.key.product, key: row.key.key))
        }
      }
    } else {
      try device.modify(bound) { replica in
        _ = try Machines.replica.transition(from: replica.meta.node, .signOutDiscard, to: .deleted)
        for entry in replica.outbox { try replica.move(entry.localId, .discard) }
      }
      device.remove(bound)
    }
    let anon: String
    if let existing = device.anon {
      anon = existing.id
    } else {
      anon = try identities.replicaID()
      device.add(ReplicaMeta(replica: anon, state: .anon))
    }
    device.setMeta(device.meta, active: anon)
  }

  // The active replica is bound to `account`.
  func isSignedIn(_ account: String, _ device: LoadedDevice) -> Bool {
    let meta = device.activeReplica.meta
    return meta.state == .bound && meta.account?.utf8.elementsEqual(account.utf8) == true
  }

  // An explicit discard of a dormant replica: deleted, its entries discarded.
  public func discardUnsent(_ id: String, in device: inout LoadedDevice) throws {
    try device.modify(id) { replica in
      _ = try Machines.replica.transition(from: replica.meta.node, .discard, to: .deleted)
      for entry in replica.outbox { try replica.move(entry.localId, .discard) }
    }
    device.remove(id)
  }

  // The same for `account`'s dormant replica: false when the device holds none.
  public func discardDormant(of account: String, in device: inout LoadedDevice) throws -> Bool {
    guard let dormant = device.dormant(of: account) else { return false }
    try discardUnsent(dormant.id, in: &device)
    return true
  }

  // MARK: Subscriptions (§7.9)

  // §7.9 in pull order: products, governed trees, opened scopes, and the scopes uncovered projections target (signed out:
  // opened trees); none known gone or not found.
  public func subscriptionSet(of replica: LoadedReplica, _ set: SubscriptionSet) throws -> [ScopeRef] {
    let scopes: [ScopeRef] = switch set {
    case .given(let given, _): given
    case .own(let subscriptions) where replica.meta.state != .bound:
      subscriptions.opened.filter { if case .tree = $0.kind { true } else { false } }
    case .own(let subscriptions):
      Array([
        subscriptions.products.map(ScopeRef.product),
        try governedTrees(of: replica, carrying: subscriptions.products),
        subscriptions.opened.flatMap { (scope: ScopeRef) -> [ScopeRef] in
          if case .tree(let id) = scope.kind, replica.known[scope] == nil { return [scope, .overlay(id)] }
          return [scope]
        },
        replica.projectionTargets,
      ].joined())
    }
    var seen: Set<ScopeRef> = []
    return scopes.filter { replica.known[$0] == nil && seen.insert($0).inserted }
  }

  // Whether `write` may move the subscription set a transaction read while the replica was `state`: what the set is read
  // from (the replica's state, a known scope, an entry's uncovered projections, the governing records), or a scope
  // swapped, forgotten or purged whole.
  public func movesSubscriptionSet(_ write: StoreWrite, readIn state: ReplicaMeta.State) -> Bool {
    guard case .replica(_, let write) = write else { return true }
    let governs = { (key: RecordKey) in registry.governingType.map { key.type.utf8.elementsEqual($0.name.utf8) } ?? false }
    switch write {
    case .meta(let meta): return meta.state != state
    case .putRow(_, let row): return governs(row.key)
    case .deleteRow(_, let key): return governs(key)
    case .rename, .putEntry, .patchEntry, .deleteEntry, .swapStaging, .forgetScope, .putKnown, .deleteKnown, .purgeCaches: return true
    default: return false
    }
  }

  // The rows `subscriptionSet` reads: the governing records of the replica's products.
  public func reads(of set: SubscriptionSet) -> [ScopeRef: RowSelection] {
    guard case .own(let subscriptions) = set, let governing = registry.governingType, let product = governing.scope.productName,
          subscriptions.products.contains(where: { $0.utf8.elementsEqual(product.utf8) }) else { return [:] }
    return [.product(product): RowSelection(types: [governing.name])]
  }

  // A tree and overlay per governing record alive in drawn or stored, in id order: a held create or delete keeps its tree.
  func governedTrees(of replica: LoadedReplica, carrying products: [String]) throws -> [ScopeRef] {
    guard let governing = registry.governingType, let product = governing.scope.productName,
          products.contains(where: { $0.utf8.elementsEqual(product.utf8) }) else { return [] }
    var alive: Set<RecordID> = []
    for mode in [ViewMode.drawn, .stored] {
      let view = try ScopeView(replica, .product(product), mode, registry: registry)
      alive.formUnion(view.records(ofType: governing.name).filter { $0.lattice.life?.isAlive == true }.map(\.key.id))
    }
    return alive.sorted().compactMap(\.string).flatMap { [ScopeRef.tree($0), .overlay($0)] }
  }

  // Reopening a bound tree clears its own overlay’s not-found too; a gone tree clears neither (INV-13).
  public func subscribe(_ replica: inout LoadedReplica, to scope: ScopeRef) -> SubscribeOutcome {
    if replica.known[scope] == .gone { return .gone }
    var scopes = [scope]
    if replica.meta.state == .bound, case .tree(let id) = scope.kind { scopes.append(.overlay(id)) }
    for opened in scopes where replica.known[opened] == .notFound {
      replica.apply(.deleteKnown(opened))
    }
    return .subscribed
  }

  // §7.9 before a reconcile: the not-found of every tree no product holds open and no entry writes, either of them in the
  // tree or its overlay, goes. It is all a tree the person may not read leaves, and once the tree is closed nothing needs its id on the
  // device. A gone stays: it refuses a write into the account's own dead tree. Whether an entry writes there reads every
  // entry, so a reconcile that finds a closed tree's not-found over a load of part of the outbox plans again over all of it.
  public func forgetClosedTrees(_ replica: inout LoadedReplica, opened: [ScopeRef]) throws {
    let closed = replica.known.filter { scope, kind in
      guard kind == .notFound, let tree = scope.tree else { return false }
      return ![ScopeRef.tree(tree), .overlay(tree)].contains(where: opened.contains)
    }
    guard !closed.isEmpty else { return }
    try replica.requireEveryEntry()
    let written = Set(replica.outbox.flatMap(\.scopes))
    for scope in closed.keys.sorted() {
      guard let tree = scope.tree, ![ScopeRef.tree(tree), .overlay(tree)].contains(where: written.contains) else { continue }
      replica.apply(.deleteKnown(scope))
    }
  }

  // What a reconcile reads of the outbox beside the entries that touch its rows: the scopes uncovered projections target,
  // which the set joins, and every acked entry, whose effects outside the set end.
  public var reconciledEntries: EntrySelection { EntrySelection(projectionTargets: true, acked: true) }

  // A scope outside `subscribed` is forgotten, and every acked effect outside it ends, pulled or not: a legacy entry
  // resolves, an opted one's projection is covered. A scope the replica knows gone or not found is outside it: it was
  // unsubscribed when its page came (§7.5), and no pull brings its rows until a subscribe clears a not-found. Answers the
  // scopes of the set.
  @discardableResult
  public func reconcile(_ replica: inout LoadedReplica, subscribed: Set<ScopeRef>) throws -> Set<ScopeRef> {
    let followed = subscribed.filter { replica.known[$0] == nil }
    for scope in replica.cursors.keys.sorted() where !followed.contains(scope) {
      replica.apply(.forgetScope(scope))
      try replica.endProjections(in: scope)
    }
    for entry in replica.ackedEntries {
      for scope in entry.scopes where !followed.contains(scope) { try replica.endProjections(in: scope) }
    }
    return followed
  }

  // The scope's first pull is complete, or the replica does not pull it.
  public func firstPullComplete(_ scope: ScopeRef, in replica: LoadedReplica, subscribed: Set<ScopeRef>) -> Bool {
    !subscribed.contains(scope) || replica.cursors[scope]?.booted == true
  }
}
