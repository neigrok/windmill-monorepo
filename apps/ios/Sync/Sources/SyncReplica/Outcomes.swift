import SyncAPI
import SyncCore

// §7.4 the sender's local side: numbering ready entries into a push, and a push answer as its ordered steps, each one
// local transaction. §7.7 what a result does: acks and write maps, an opted command's receipt with its accepted versions
// (E-7), refusals with their fold and notice, and automatic recovery with the restamp rule.

// The device clocks' readings around one request, for its offset sample (§10.4).
public struct Timing: Sendable, Hashable {
  public let send: ClockReading
  public let recv: ClockReading

  public init(send: ClockReading, recv: ClockReading) {
    self.send = send
    self.recv = recv
  }

  // Readings of clocks that never jumped: monotonic ms equal to wall ms, one boot.
  public static func steady(send: Int64, recv: Int64) -> Timing {
    Timing(send: ClockReading(wall: send, mono: send, boot: "boot-1"), recv: ClockReading(wall: recv, mono: recv, boot: "boot-1"))
  }
}

// One local transaction of a push answer, in the order `PushSteps` gives them.
public enum PushStep: Sendable, Hashable {
  // §10.4, before any stamp of the answer is observed. A 200's sample first checks the answer's scoped receipts whole
  // (§7.4): a malformed one fails the answer, which then changes nothing, its sample included.
  case sample(serverTime: Int64, checking: PushResponse? = nil)
  case pauseAuth
  case reidentify(epoch: String)
  // A 400 or 413 on several intents: resend the first `limit` entries by n; a 400 also reports itself.
  case halve(limit: Int, malformed: Bool)
  // A 400 or 413 on one intent: rewind to its n, and refuse it `invalid` or `too-large`.
  case refuseLocally(n: Int64, malformed: Bool)
  case results(ResultBatch)
  case epoch(String)

  // Refusals and write maps may fold an orphan into its origin's stored notice, so their Action loads the notices.
  public var readsNotices: Bool {
    switch self {
    case .results(let batch): batch.epochResults.contains { if case .ok(_, nil) = $0.verdict { false } else { true } }
    case .refuseLocally: true
    case .sample, .pauseAuth, .reidentify, .halve, .epoch: false
    }
  }

  // §7.7 joined predictions: each scope a batch's write maps join to another governing record's, with the scope its
  // minted record governed, whose queued records the step reads there so a projection it finds covered rebases.
  public func joinedScopes(_ registry: Registry) -> [(minted: ScopeRef, joined: ScopeRef)] {
    guard case .results(let batch) = self else { return [] }
    return batch.results.flatMap { result -> [(minted: ScopeRef, joined: ScopeRef)] in
      guard case .ok(_, let write) = result.verdict else { return [] }
      return (write ?? []).flatMap { entry -> [(minted: ScopeRef, joined: ScopeRef)] in
        guard let from = entry.from, from != entry.key.id else { return [] }
        let minted = registry.governedScopes(of: RecordKey(entry.key.type, from))
        return zip(minted, registry.governedScopes(of: entry.key)).map { (minted: $0.0, joined: $0.1) }
      }
    }
  }

  // What of the outbox a step reads in a replica holding `meta`: a sample checking receipts the entries its oks answer; a
  // batch of `ok`s, each with a receipt or no write map, whose write maps join no id, their own entries and the entries
  // naming a record their receipts or write maps name, which the versions may move (§7.7), a write map that reads the
  // queue past them asking for the rest (`LoadShort`); a step of the meta alone, or an epoch that is the replica's already
  // or its first, none; and any other every entry, which a refusal's fold, a join, a re-identify or an epoch change may
  // rewrite.
  public func entries(of meta: ReplicaMeta) -> EntrySelection {
    switch self {
    case .sample(_, let checking):
      let oks = checking?.results.filter { if case .ok = $0.verdict { true } else { false } } ?? []
      return EntrySelection(numbered: Set(oks.map(\.n)))
    case .pauseAuth, .halve:
      return EntrySelection()
    case .results(let batch):
      guard batch.replica.utf8.elementsEqual(meta.replica.utf8) else { return EntrySelection() }
      if let epoch = meta.serverEpoch, !epoch.utf8.elementsEqual(batch.epoch.utf8) { return .every }
      var records: Set<RecordAddress> = []
      for result in batch.results {
        guard case .ok(_, let write) = result.verdict else { return .every }
        guard result.detail?["windmillKit"] != nil else {
          if write == nil { continue } else { return .every }
        }
        guard let named = ScopedDetail.records(in: result.detail), let origin = named.first?.scope,
              write?.allSatisfy({ $0.from == nil }) ?? true else { return .every }
        records.formUnion(named)
        records.formUnion((write ?? []).map { RecordAddress(scope: origin, key: $0.key) })
      }
      return EntrySelection(numbered: Set(batch.results.map(\.n)), records: records)
    case .epoch(let epoch):
      guard let held = meta.serverEpoch, !held.utf8.elementsEqual(epoch.utf8) else { return EntrySelection() }
      return .every
    case .reidentify, .refuseLocally:
      return .every
    }
  }

  // What of the journal a step reads: a sample, or a batch that reads part of the outbox, what the answer names of it
  // (`JournalSelection.answering`), the acts of the entries it answers; any other step all of it.
  public func journal(of meta: ReplicaMeta) -> JournalSelection {
    let entries = entries(of: meta)
    guard !entries.all else { return .whole }
    switch self {
    case .sample, .results: return .answering(entries.records)
    case .pauseAuth, .halve, .epoch, .reidentify, .refuseLocally: return .whole
    }
  }
}

// §7.4 the next results of an answer in ascending n, pinned to the request's replica; an epoch reset drops the remaining batches.
// The last batch, which may hold none, moves ackThrough.
public struct ResultBatch: Sendable, Hashable {
  public let replica: String
  public let results: [PushResult]
  public let lastN: Int64
  public let epoch: String
  public let isLast: Bool
  // Every remaining result of the answer, for an atomic epoch recovery before ordinary result slicing.
  public let epochResults: [PushResult]
  // The n a `retry` continues at: the server may hold results past the answer, an opted one among them, whose stored
  // receipt only a resend fetches.
  public let continuesAt: Int64?

  public init(replica: String, results: [PushResult], lastN: Int64, epoch: String, isLast: Bool, epochResults: [PushResult]? = nil,
              continuesAt: Int64? = nil) {
    self.replica = replica
    self.results = results
    self.lastN = lastN
    self.epoch = epoch
    self.isLast = isLast
    self.epochResults = epochResults ?? results
    self.continuesAt = continuesAt
  }

  // What the last batch acknowledges: lastN, but never past the intent a `retry` continues at, so the server keeps every
  // result it has yet to return.
  public var ackThrough: Int64 { continuesAt.map { min(lastN, $0 - 1) } ?? lastN }
}

// §7.4 a push answer's transactions in order: the sample, then a 401's pause, a 200's epoch recovery or result batches, or a failure's own move.
public struct PushSteps: Sendable {
  enum Part: Sendable {
    case step(PushStep)
    // A 200's results not yet taken, ascending by n.
    case results(ArraySlice<PushResult>, replica: String, lastN: Int64, epoch: String, continuesAt: Int64?)
  }

  var parts: [Part]

  // The next transaction: a batch takes, in ascending n, as many results as `sizes` gives now, one at least; the last moves ackThrough.
  public mutating func next(sizes: WriterSlices) -> PushStep? {
    guard let part = parts.first else { return nil }
    switch part {
    case .step(let step):
      parts.removeFirst()
      return step
    case .results(let results, let replica, let lastN, let epoch, let continuesAt):
      let batch = results.prefix(sizes.size(.results))
      let rest = results.dropFirst(batch.count)
      if rest.isEmpty {
        parts.removeFirst()
      } else {
        parts[0] = .results(rest, replica: replica, lastN: lastN, epoch: epoch, continuesAt: continuesAt)
      }
      return .results(ResultBatch(replica: replica, results: Array(batch), lastN: lastN, epoch: epoch, isLast: rest.isEmpty,
                                  epochResults: Array(results), continuesAt: continuesAt))
    }
  }
}

// §7.7 write map step 1's product hook: a device row of `product` at `key`, with the id of `type` a join mapped `from`
// replaced by `to`.
public typealias DeviceValueRewrite = @Sendable (_ product: String, _ key: String, _ value: JSON, _ type: String,
                                                 _ from: RecordID, _ to: RecordID) -> JSON

// §7.7 write map step 1's product hook for a row keyed by the id: the key the row of `product` at `key` is kept under,
// `key` to keep it, another to move it, nil to drop it.
public typealias DeviceKeyRename = @Sendable (_ product: String, _ key: String, _ type: String, _ from: RecordID, _ to: RecordID) -> String?

public struct PushPlanner: Sendable {
  public let registry: Registry
  public let limits: Limits
  let lifecycle: ReplicaLifecycle
  let inverses: Inverses
  let rewriteDeviceValue: DeviceValueRewrite
  let renameDeviceKey: DeviceKeyRename
  let commandResultWrites: CommandResultDeviceWrites

  // A product without device rows naming ids keeps every value, and one without rows keyed by them every key.
  public static let keepDeviceValue: DeviceValueRewrite = { _, _, value, _, _, _ in value }
  public static let keepDeviceKey: DeviceKeyRename = { _, key, _, _, _ in key }

  public init(registry: Registry, limits: Limits = Limits(), rewriteDeviceValue: @escaping DeviceValueRewrite = keepDeviceValue,
              renameDeviceKey: @escaping DeviceKeyRename = keepDeviceKey,
              commandResultWrites: @escaping CommandResultDeviceWrites = { _, _, _, _ in [] }) {
    self.registry = registry
    self.limits = limits
    lifecycle = ReplicaLifecycle(registry: registry)
    inverses = Inverses(registry: registry)
    self.rewriteDeviceValue = rewriteDeviceValue
    self.renameDeviceKey = renameDeviceKey
    self.commandResultWrites = commandResultWrites
  }

  // MARK: Numbering

  // Numbers ready entries in commit order up to PUSH_MAX_INTENTS and while the request body stays within
  // PUSH_MAX_BYTES (the first entry of a request always goes), passing over held-back entries, stopping after the first
  // command entry or at a held-back one, and never while a command entry is sent. An entry that no longer fits a request
  // alone grew after commit (a restamp adds digits, a write map lengthens an id): it is refused too-large at
  // `deviceNow` instead, and each later entry is read again, as its fold may have ended or changed it, and what is held
  // back is found again, as an orphan's refusal frees what waited on it. `limit`, after a several-intent 400 or 413,
  // sends at most that many sent entries and numbers none beyond them. Every entry it sends again or numbers is first
  // conformed to the registry (§7.4) and stored so: a sent one changed takes its new digest, and one left with nothing
  // ends as a silent fold ends it, a sent one first giving its n back, with every later sent entry, as a one-intent 400
  // does. The request, or nil when there is nothing to send. It reads what numbering selects (`EntrySelection.numbering`),
  // and throws `LoadShort` where it needs the rest: a walk past the ready entries loaded, an inverse slot's barrier, or an
  // outgrown entry's refusal, which folds its dependents.
  public func number(_ replica: inout LoadedReplica, limit: Int? = nil, at deviceNow: Int64) throws -> PushRequest? {
    guard replica.meta.state == .bound, !replica.meta.authPaused, let account = replica.meta.account else { return nil }
    let maxIntents = min(limits.pushMaxIntents, limit ?? .max)
    let sent = { (replica: LoadedReplica) in replica.numberingEntries.filter { $0.state == .sent }.sorted { $0.n! < $1.n! } }
    let request = { (replica: LoadedReplica, intents: [Intent]) in
      PushRequest(replica: replica.meta.replica, account: account, ackThrough: replica.meta.ackThrough, intents: intents)
    }
    for candidate in sent(replica) {
      guard let entry = replica.entry(candidate.localId), entry.state == .sent, let n = entry.n else { continue }
      var declared = entry
      declared.intent = registry.conformed(entry.intent)
      guard declared.intent != entry.intent else { continue }
      if declared.isEmpty(in: registry) {
        replica.update { $0.nextN = n }
        for later in sent(replica) where later.n! >= n { try replica.move(later.localId, .rewind) }
        try replica.move(entry.localId, .silentFold)
        continue
      }
      replica.update(entry: entry.localId) { stored in
        stored.intent = declared.intent
        stored.digest = declared.intent.digest
      }
    }
    if !sent(replica).contains(where: { $0.intent.command != nil }) {
      var intents = sent(replica).map(\.intent)
      var back = heldBack(in: replica)
      var walked = true
      for candidate in replica.numberingEntries where candidate.state == .ready {
        guard var entry = replica.entry(candidate.localId), entry.state == .ready else { continue }
        if entry.inverseOf != nil {
          guard replica.holdsEveryEntry else { throw LoadShort() }
          guard try inverses.passesBarrier(entry, in: &replica) else {
            walked = false
            break
          }
          back = heldBack(in: replica)
          guard let materialized = replica.entry(candidate.localId) else { continue }
          entry = materialized
        }
        if back.contains(entry.commitOrder) {
          if entry.intent.command != nil {
            walked = false
            break
          }
          continue
        }
        let declared = registry.conformed(entry.intent)
        if declared != entry.intent {
          entry.intent = declared
          if entry.isEmpty(in: registry) {
            try replica.move(entry.localId, .silentFold)
            continue
          }
          replica.update(entry: entry.localId) { $0.intent = declared }
        }
        var intent = entry.intent
        intent.n = replica.meta.nextN
        if request(replica, [intent]).body.count > limits.pushMaxBytes {
          guard replica.holdsEveryEntry else { throw LoadShort() }
          try refuseQueued(entry, by: .outgrown, code: .tooLarge, in: &replica, at: deviceNow)
          back = heldBack(in: replica)
          continue
        }
        let fits = request(replica, intents + [intent]).body.count <= limits.pushMaxBytes
        if intents.count >= maxIntents || (!intents.isEmpty && !fits) {
          walked = false
          break
        }
        try replica.move(entry.localId, .number) { entry in
          entry.intent = intent
          entry.digest = intent.digest
        }
        replica.update { $0.nextN += 1 }
        intents.append(intent)
        if intent.command != nil {
          walked = false
          break
        }
      }
      if walked && replica.leftReadyUnread { throw LoadShort() }
    }
    let batch = sent(replica).prefix(maxIntents)
    guard !batch.isEmpty else { return nil }
    return request(replica, batch.map(\.intent))
  }

  // §7.4 held back, by commit order: the ready entries that depend (§7.7 step 3) on a held or held-back entry or on an
  // orphan awaiting its result (sent, or returned to ready), that carry the born of a joined prediction (§7.7) until a pull
  // covers its scope, or touch, by a delta, a guard or a prediction in any scope, a record an earlier held-back entry touches.
  func heldBack(in replica: LoadedReplica) -> Set<Int64> {
    var sources = Dependents(registry: registry)
    var touched: Set<ScopedKey> = []
    var back: Set<Int64> = []
    struct Unknown: Hashable { let record: ScopedKey; let born: Stamp }
    let joined = JoinedPredictions(registry: registry)
    let unknown = Set(replica.numberingEntries.flatMap(joined.of).compactMap { item in
      item.delta.lattice.born.map { Unknown(record: ScopedKey(scope: item.scope, key: item.delta.key), born: $0) }
    })
    let carriesUnknown = { (entry: OutboxEntry) in
      entry.effects().contains { effect in
        effect.deltas.contains { delta in
          let record = ScopedKey(scope: effect.scope, key: delta.key)
          return [delta.lattice.born, delta.lattice.life?.stamp].compactMap { $0 }.contains { unknown.contains(Unknown(record: record, born: $0)) }
        }
      }
    }
    for entry in replica.numberingEntries {
      if entry.state == .ready {
        let written: [ScopedKey] = entry.effects().flatMap { (effect: ScopedDeltas) -> [ScopedKey] in
          effect.deltas.map { ScopedKey(scope: effect.scope, key: $0.key) }
        }
        let guarded: [ScopedKey] = entry.intent.guards.map { ScopedKey(scope: entry.scope, key: $0.key) }
        let records: [ScopedKey] = written + guarded
        if sources.part(of: entry).any || carriesUnknown(entry) || records.contains(where: touched.contains) {
          back.insert(entry.commitOrder)
          touched.formUnion(records)
        }
      }
      let awaitsResult = entry.orphanOf != nil && (entry.state == .sent || entry.state == .ready)
      if entry.state == .held || back.contains(entry.commitOrder) || awaitsResult { sources.absorb(entry) }
    }
    return back
  }

  // MARK: A push answer, step by step

  // `request`'s answer as its transactions; one handled as a 401 is a 401, an `account-mismatch`, or a 200 or 409 served as another (§9.1).
  public func steps(for answer: Answer<PushResponse>, to request: PushRequest) -> PushSteps {
    let sample = answer.serverTime.map { [PushSteps.Part.step(.sample(serverTime: $0))] } ?? []
    guard !answer.isUnauthenticated(for: request.account) else { return PushSteps(parts: sample + [.step(.pauseAuth)]) }
    switch answer {
    case .ok(let response):
      let results = PushSteps.Part.results(response.results[...], replica: request.replica, lastN: response.lastN, epoch: response.epoch,
                                           continuesAt: response.retry?.n)
      return PushSteps(parts: [.step(.sample(serverTime: response.serverTime, checking: response)), results])
    case .failed(let failure):
      switch failure.status {
      case 409:
        guard failure.isRecoveryConflict, let epoch = failure.epoch else { return PushSteps(parts: []) }
        return PushSteps(parts: sample + [.step(.reidentify(epoch: epoch))])
      case 400, 413:
        let malformed = failure.status == 400
        if request.intents.count > 1 {
          return PushSteps(parts: sample + [.step(.halve(limit: (request.intents.count + 1) / 2, malformed: malformed))])
        }
        guard let n = request.intents.first?.n else { return PushSteps(parts: sample) }
        return PushSteps(parts: sample + [.step(.refuseLocally(n: n, malformed: malformed))])
      default: return PushSteps(parts: sample)
      }
    }
  }

  // One step, one local transaction. A 409 or an epoch change re-identifies, and the instance takes a new actor.
  public func apply(_ step: PushStep, to replica: inout LoadedReplica, instance: inout Instance, timing: Timing,
                    identities: IdentitySource) throws {
    switch step {
    case .sample(let serverTime, let checking):
      if let checking, try !everyReceiptReads(in: checking, of: replica) { replica.record(.pushMalformed) }
      replica.update { $0.sample(serverTime: serverTime, send: timing.send, recv: timing.recv) }
    case .pauseAuth:
      replica.update { $0.authPaused = true }
    case .reidentify(let epoch):
      let id = replica.id
      try lifecycle.checkEpoch(epoch, in: &replica, instance: &instance, identities: identities)
      if replica.id.utf8.elementsEqual(id.utf8) { try lifecycle.reidentify(&replica, instance: &instance, identities: identities) }
    case .halve(_, let malformed):
      if malformed { replica.record(.pushMalformed) }
    case .refuseLocally(let n, let malformed):
      if malformed { replica.record(.pushMalformed) }
      guard let entry = replica.outbox.first(where: { $0.state == .sent && $0.n == n }) else { return }
      replica.update { $0.nextN = n }
      for later in replica.outbox where later.state == .sent && later.n! > n { try replica.move(later.localId, .rewind) }
      try writeCommandRefusal(entry, code: malformed ? .invalid : .tooLarge, in: &replica)
      try refuse(entry.localId, code: malformed ? .invalid : .tooLarge, detail: nil, lastN: n - 1, in: &replica, instance: instance)
    case .results(let batch):
      guard batch.replica.utf8.elementsEqual(replica.id.utf8) else { return }
      if let epoch = replica.meta.serverEpoch, !epoch.utf8.elementsEqual(batch.epoch.utf8) {
        if !replica.outbox.contains(where: { $0.state == .acked && $0.resultEpoch?.utf8.elementsEqual(batch.epoch.utf8) != true }) {
          for result in batch.epochResults {
            if case .ok = result.verdict { try apply(result, lastN: batch.lastN, epoch: batch.epoch, to: &replica, instance: instance) }
          }
        }
        try lifecycle.changeEpoch(to: batch.epoch, in: &replica, instance: &instance, identities: identities)
        return
      }
      // A replica with no epoch takes the answer's with its first result, or with ackThrough (§7.4).
      let records = batch.results.contains { replica.sentEntry(numbered: $0.n) != nil }
      if replica.meta.serverEpoch == nil && (records || batch.isLast) { replica.update { $0.serverEpoch = batch.epoch } }
      for result in batch.results { try apply(result, lastN: batch.lastN, epoch: batch.epoch, to: &replica, instance: instance) }
      if batch.isLast { replica.update { $0.ackThrough = batch.ackThrough } }
    case .epoch(let epoch):
      try lifecycle.checkEpoch(epoch, in: &replica, instance: &instance, identities: identities)
    }
  }

  // MARK: Results

  // A result applies only to the entry still sent with its n; any other entry moved on since the request. An `ok` whose
  // seq its scope's stored cursor already covers (its own page or frame came first) resolves its own entry, and no other
  // (§7.5 step 2); an opted entry's ok applies its write map and then its receipt, which may cover some projections at once.
  // An ok whose receipt or inverse outcomes do not read still acknowledges its entry, with no receipt.
  func apply(_ result: PushResult, lastN: Int64, epoch: String, to replica: inout LoadedReplica, instance: Instance) throws {
    guard let entry = replica.sentEntry(numbered: result.n) else { return }
    try writeCommandResult(entry, result: result, epoch: epoch, in: &replica)
    switch result.verdict {
    case .refused(let code):
      try refuse(entry.localId, code: code, detail: result.detail, lastN: lastN, in: &replica, instance: instance)
      if replica.entry(entry.localId) == nil { replica.retain(Attempt(epoch: epoch, n: result.n, ok: false), of: entry.localId) }
      try inverses.settle(entry, by: result, epoch: epoch, in: &replica)
    case .ok(let seq, let write):
      guard let read = read(result, of: entry, in: replica) else {
        return try acknowledgeUnreadable(entry, n: result.n, seq: seq, write: write, epoch: epoch, in: &replica, instance: instance)
      }
      let effects = read.effects
      try replica.move(entry.localId, .ok) { entry in
        entry.resultSeq = seq
        entry.resultEpoch = epoch
      }
      replica.update { $0.admit(entry.intent.deltas.flatMap(\.lattice.stamps)) }
      if let effects {
        if let write { try applyScopedWriteMap(write, of: entry.localId, in: &replica, instance: instance) }
        applyReceipt(effects, write: write ?? [], of: entry.localId, in: &replica, instance: instance)
      } else if let write {
        try applyWriteMap(write, of: entry.localId, in: &replica, instance: instance)
      }
      replica.retain(Attempt(epoch: epoch, n: result.n, ok: true, acceptedEffects: replica.entry(entry.localId)?.acceptedEffects), of: entry.localId)
      if let acked = replica.entry(entry.localId) {
        replica.stepPreimages(over: acked)
        inverses.resolveReferences(of: acked, epoch: epoch, in: &replica)
      }
      try inverses.settle(entry, by: result, epoch: epoch, in: &replica)
      let held = JoinedPredictions(registry: registry).rebaseCovered(entry.localId, in: &replica)
      try replica.settle(entry.localId, holding: held)
    }
  }

  // The server holds the write whose receipt does not read: its entry is acknowledged with no receipt, so every projection
  // ends at once and the pull brings the rows, but a joined one, which the next pull of its scope covers and rebases (§7.7);
  // its source's history proves nothing, and an inverse slot settles skipped `invalid`.
  func acknowledgeUnreadable(_ entry: OutboxEntry, n: Int64, seq: Int64, write: [WriteMapEntry]?, epoch: String,
                             in replica: inout LoadedReplica, instance: Instance) throws {
    try replica.move(entry.localId, .ok) { entry in
      entry.resultSeq = seq
      entry.resultEpoch = epoch
    }
    replica.update { $0.admit(entry.intent.deltas.flatMap(\.lattice.stamps)) }
    if let write {
      if entry.predictions == nil { try applyWriteMap(write, of: entry.localId, in: &replica, instance: instance) }
      else { try applyScopedWriteMap(write, of: entry.localId, in: &replica, instance: instance) }
    }
    let joined = JoinedPredictions(registry: registry).scopes(of: replica.entry(entry.localId) ?? entry)
    replica.update(entry: entry.localId) { entry in
      entry.predictions = entry.predictions?.map { (projection: Projection) -> Projection in
        var ended = projection
        if joined.contains(projection.scope) { ended.resultSeq = 0 } else { ended.covered = true }
        return ended
      }
    }
    replica.retain(Attempt(epoch: epoch, n: n, ok: true), of: entry.localId)
    try replica.settle(entry.localId)
    let invalid = try PushResult(json: ["n": JSON(n), "s": "refused", "code": RefusalCode.invalid.json])
    try inverses.settle(entry, by: invalid, epoch: epoch, in: &replica)
  }

  func writeCommandResult(_ entry: OutboxEntry, result: PushResult, epoch: String, in replica: inout LoadedReplica) throws {
    if let command = entry.intent.command, let product = registry.product(of: entry.scope) {
      for write in commandResultWrites(command, result, epoch, replica.deviceRows[product] ?? [:]) {
        guard registry.product(product)?.device.contains(where: { $0.keyPattern.matches(write.key) }) == true else {
          throw CommitFailure.malformed("a command result wrote an undeclared device row")
        }
        if let value = write.value { replica.apply(.putDeviceRow(product: product, key: write.key, value)) }
        else { replica.apply(.deleteDeviceRow(product: product, key: write.key)) }
      }
    }
  }

  func writeCommandRefusal(_ entry: OutboxEntry, code: RefusalCode, in replica: inout LoadedReplica) throws {
    guard entry.intent.command != nil else { return }
    let result = try PushResult(json: ["n": JSON(entry.n ?? 0), "s": "refused", "code": code.json])
    try writeCommandResult(entry, result: result, epoch: replica.meta.serverEpoch ?? "", in: &replica)
  }

  // §7.7: an orphan's refusal ends it into its origin's notice; clock-skew and base-unknown recover automatically; any
  // other refusal removes the entry, folds its dependents and writes its notice.
  func refuse(_ localId: String, code: RefusalCode, detail: JSON?, lastN: Int64, in replica: inout LoadedReplica,
              instance: Instance) throws {
    guard let entry = replica.entry(localId) else { return }
    if let origin = entry.orphanOf {
      return try refuseOrphan(entry, of: origin, by: .refuse, code: code, detail: detail, in: &replica, at: instance.deviceNow)
    }
    if code == .clockSkew { return try recoverSkew(localId, lastN: lastN, in: &replica, instance: instance) }
    if code == .baseUnknown { return try recoverBase(localId, in: &replica) }
    try remove(entry, by: .refuse, code: code, detail: detail, in: &replica, at: instance.deviceNow)
  }

  // §7.7 for a held or ready entry the device refuses itself by `event`, as the server's refusal under `code` would end it:
  // an orphan into its origin's notice, any other entry with a notice of its own. A ready entry too large for a request
  // alone ends so outgrown before it is numbered (§7.4); a later entry deleting what a join merged ends target-merged.
  func refuseQueued(_ entry: OutboxEntry, by event: IntentEvent, code: RefusalCode, in replica: inout LoadedReplica,
                    at deviceNow: Int64) throws {
    try writeCommandRefusal(entry, code: code, in: &replica)
    if let origin = entry.orphanOf {
      return try refuseOrphan(entry, of: origin, by: event, code: code, detail: nil, in: &replica, at: deviceNow)
    }
    try remove(entry, by: event, code: code, detail: nil, in: &replica, at: deviceNow)
  }

  // §7.7 steps 2–4: the entry ends by `event`, its dependents fold, and its notice holds its content and theirs.
  func remove(_ entry: OutboxEntry, by event: IntentEvent, code: RefusalCode, detail: JSON?, in replica: inout LoadedReplica,
              at deviceNow: Int64) throws {
    try replica.move(entry.localId, event)
    var content = entry.content
    content.dependents = try foldDependents(of: entry, into: entry.localId, in: &replica)
    replica.apply(.putNotice(Notice(
      id: "notice:\(entry.localId)", product: product(of: entry.scope), scope: entry.scope, code: code, detail: detail,
      content: content, at: deviceNow)))
    replica.settleEnded(code: code.text)
  }

  // An orphan's refusal ends it by `event` with no notice of its own; its held-back dependents fold into its origin's
  // notice, its whole content their source, and show that notice again if it was dismissed. An origin notice that is
  // gone or does not decode shows nothing, the orphan's content included, so the orphan is refused as an entry of its
  // own: its notice, under `code`, holds its content and its dependents, and the origin's stays as stored (§7.6). A gone
  // origin is reported, as no notice is ever deleted; one that does not decode is already counted by the reads.
  func refuseOrphan(_ orphan: OutboxEntry, of origin: String, by event: IntentEvent, code: RefusalCode, detail: JSON?,
                    in replica: inout LoadedReplica, at deviceNow: Int64) throws {
    let id = "notice:\(origin)"
    guard let notice = replica.notices.first(where: { $0.id.utf8.elementsEqual(id.utf8) }) else {
      if !replica.unreadNotices.contains(where: { $0.id?.utf8.elementsEqual(id.utf8) == true }) { replica.record(.orphanOriginGone) }
      replica.update(entry: orphan.localId) { $0.orphanOf = nil }
      return try remove(orphan, by: event, code: code, detail: detail, in: &replica, at: deviceNow)
    }
    try replica.move(orphan.localId, event)
    let dependents = try foldDependents(of: orphan, into: origin, in: &replica)
    replica.settleEnded(code: "refused")
    guard !dependents.isEmpty else { return }
    var content = notice.content
    content.dependents += dependents
    replica.apply(.putNotice(Notice(
      id: id, product: notice.product, scope: notice.scope, code: notice.code, detail: notice.detail, content: content, at: notice.at,
      isDismissed: false)))
  }

  // An outbox entry's scope belongs to a product: a commit enqueues nowhere else.
  func product(of scope: ScopeRef) -> String {
    guard let product = registry.product(of: scope) else { preconditionFailure("\(scope) belongs to no product") }
    return product
  }

  // §7.7 step 3: the dependents of a refused `source` fold into the notice of `origin`, the refused entry itself or the
  // one whose notice an orphan's content rides. A queued dependent part is removed; a sent entry with any dependent part
  // is an orphan, whole in the notice. An orphan is no source here: its own dependents are held back (§7.4) until its
  // result, and fold only when it is refused. Each dependent names the scope its entry was committed in.
  func foldDependents(of source: OutboxEntry, into origin: String, in replica: inout LoadedReplica) throws -> [NoticeContent] {
    var dependents = Dependents(registry: registry)
    dependents.absorb(source)
    var folded: [NoticeContent] = []
    for entry in replica.outbox where entry.commitOrder > source.commitOrder {
      let part = dependents.part(of: entry)
      guard part.any else { continue }
      if entry.state == .sent {
        var content = entry.content
        content.scope = entry.scope
        folded.append(content)
        replica.update(entry: entry.localId) { $0.orphanOf = origin }
        continue
      }
      guard entry.isQueued else { continue }
      dependents.absorb(part, of: entry)
      var removed = NoticeContent()
      if part.commandGone { try writeCommandRefusal(entry, code: .parentDead, in: &replica) }
      replica.update(entry: entry.localId) { removed = Dependents.remove(part, from: &$0) }
      removed.scope = entry.scope
      folded.append(removed)
      if replica.entry(entry.localId)!.isEmpty(in: registry) {
        replica.update(entry: entry.localId) { $0.orphanOf = origin }
        try replica.move(entry.localId, .fold)
      }
    }
    return folded
  }

  // §7.7 step 1 for clock-skew, after the answer's sample: the clock restarts from the pair maximum of (physNow, 0) and
  // admittedHigh; unprocessed sent entries return to ready; the refused entry and every held and ready entry take one
  // fresh tick each of this instance's clock, in its actor whichever instance wrote the entry, in commit order, which
  // becomes their stamp; and every unsourced stamp, judged before the restamp, takes the lesser of itself and the
  // clock's reading as it restarted (step 1.5).
  func recoverSkew(_ localId: String, lastN: Int64, in replica: inout LoadedReplica, instance: Instance) throws {
    let physNow = replica.meta.physNow(deviceNow: instance.deviceNow)
    replica.update { meta in meta.hlc = HLC.pairMaximum(HLC(ms: physNow), HLC(pairOf: meta.admittedHigh)) }
    for entry in replica.outbox where !entry.localId.utf8.elementsEqual(localId.utf8) && entry.state == .sent && entry.n! > lastN {
      try replica.move(entry.localId, .skewReturn)
    }
    replica.update { $0.nextN = lastN + 1 }
    try replica.move(localId, .recover)
    var clock = replica.meta.hlc
    var high = replica.meta.admittedHigh
    let plan = replica.outbox.filter(\.isQueued).map { (localId: $0.localId, own: Restamp.ownRegisters(of: $0)) }
    let unsourced = Restamp.unsourced(in: replica)
    for (entryId, own) in plan {
      let n = clock.tick(physNow: physNow, actor: instance.actor)
      for register in own { Restamp.move(register, of: entryId, to: n, in: &replica) }
      replica.update(entry: entryId) { $0.stamp = n }
      high = max(high, n)
    }
    let reading = replica.meta.hlc.reading(actor: instance.actor)
    for stamp in unsourced { Restamp.lower(stamp, to: reading, in: &replica) }
    replica.update { meta in
      meta.hlc = HLC(pairOf: high)
      meta.hlcHigh = high
    }
  }

  // §7.7 step 1 for base-unknown: every text delta falls back to the text it was edited from, which the entry keeps
  // under the delta's key from its commit through every rewrite.
  func recoverBase(_ localId: String, in replica: inout LoadedReplica) throws {
    replica.update(entry: localId) { entry in
      for index in entry.intent.deltas.indices {
        let key = entry.intent.deltas[index].key
        for name in entry.intent.deltas[index].texts.keys {
          guard let from = entry.baseTexts[TextRef(key, name)] else { preconditionFailure("\(localId) keeps no base text for \(key) \(name)") }
          entry.intent.deltas[index].texts[name]!.base = .text(from)
        }
      }
    }
    try replica.move(localId, .recover)
  }

  // MARK: Receipts (E-7)

  // §7.4 a 200's receipts, checked before anything of it applies: an answer to a sent opted entry is within
  // SCOPED_RESPONSE_MAX_BYTES, or the whole answer throws. Whether every ok of it reads (`readable`).
  func everyReceiptReads(in response: PushResponse, of replica: LoadedReplica) throws -> Bool {
    let answered: [(result: PushResult, entry: OutboxEntry)] = response.results.compactMap { (result: PushResult) in
      guard case .ok = result.verdict, let entry = replica.sentEntry(numbered: result.n) else { return nil }
      return (result, entry)
    }
    if answered.contains(where: { $0.entry.predictions != nil }) && response.json.jcs.count > Constants.scopedResponseMaxBytes {
      throw JSONError.shape("a scoped answer exceeds its bound")
    }
    return answered.allSatisfy { read($0.result, of: $0.entry, in: replica) != nil }
  }

  // An ok as it reads: answering an opted entry, a well-formed receipt naming its origin and every scope it predicted, and
  // an inverse slot's outcomes; answering any other entry, no receipt. Nil where it does not read. The receipt is decoded
  // once, here.
  func read(_ result: PushResult, of entry: OutboxEntry, in replica: LoadedReplica) -> ReadOk? {
    guard entry.predictions != nil else { return result.detail?["windmillKit"] == nil ? ReadOk(effects: nil) : nil }
    do {
      let effects = try receipt(of: result, for: entry)
      try inverses.check(result, of: entry, in: replica)
      return ReadOk(effects: effects)
    } catch {
      return nil
    }
  }

  // An ok that reads, with its entry's receipt when the entry is opted.
  struct ReadOk {
    let effects: [EffectReceipt]?
  }

  // An opted entry's receipt, each predicted scope read through the governor ids the write map resolved.
  func receipt(of result: PushResult, for entry: OutboxEntry) throws(JSONError) -> [EffectReceipt] {
    guard case .ok(let seq, let write) = result.verdict, let predictions = entry.predictions else { return [] }
    let required = predictions.map { remapped($0.scope, by: write ?? [], targets: entry.writeTargets ?? []) }
    return try ScopedDetail.effects(in: result.detail, registry: registry, origin: entry.scope, seq: seq, requiring: required)
  }

  // A tree or overlay reference whose tree a write map's governing record resolved to another id, its own or the one a
  // retained target followed.
  func remapped(_ scope: ScopeRef, by write: [WriteMapEntry], targets: [WriteTarget]) -> ScopeRef {
    guard let governing = registry.governingType, let tree = scope.tree else { return scope }
    let id = RecordID(tree)
    let mapping = write.first { w in
      w.key.type == governing.name
        && (w.from == id || targets.contains { $0.key.type == w.key.type && $0.from == (w.from ?? w.key.id) && $0.key.id == id })
    }
    return mapping.map { scope.retargeted(to: $0.key.id) } ?? scope
  }

  // §7.4 the ACK's receipt-application point, before any projection settles or the entry resolves: the accepted versions
  // kept scope by scope, each projection told the seq that covers it (a target the command left uncreated is covered at
  // once, a scope only the receipt names gets an empty projection), then the versions applied. The origin's write map
  // gives its versions too, for slots the receipt leaves out.
  func applyReceipt(_ effects: [EffectReceipt], write: [WriteMapEntry], of commandId: String, in replica: inout LoadedReplica,
                    instance: Instance) {
    guard let command = replica.entry(commandId) else { return }
    let previous = command.acceptedEffects ?? []
    replica.update(entry: commandId) { entry in
      var projections = entry.predictions ?? []
      for effect in effects {
        if !projections.contains(where: { $0.scope == effect.scope }) { projections.append(Projection(scope: effect.scope)) }
        let index = projections.firstIndex { $0.scope == effect.scope }!
        if let seq = effect.seq { projections[index].resultSeq = seq } else { projections[index].covered = true }
      }
      entry.predictions = Projection.merged(projections, origin: entry.scope)
      entry.acceptedEffects = effects
    }
    var versions = effects.flatMap { effect in effect.rows.map { AcceptedVersion(scope: effect.scope, key: $0.key, slots: $0.slots) } }
    var origin: [RecordKey: Int] = [:]
    for (index, version) in versions.enumerated() where version.scope == command.scope && origin[version.key] == nil { origin[version.key] = index }
    for w in write {
      let lives: [EffectSlot] = w.born.map { (born: Stamp) -> [EffectSlot] in [EffectSlot(.born, .stamp(born)), EffectSlot(.life, .stamp(born))] } ?? []
      let fields: [EffectSlot] = w.fields.sorted { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }
        .map { (field: (key: String, value: Stamp)) -> EffectSlot in EffectSlot(.field(field.key), .stamp(field.value)) }
      let slots: [EffectSlot] = lives + fields
      let index = origin[w.key] ?? {
        versions.append(AcceptedVersion(scope: command.scope, key: w.key, slots: []))
        origin[w.key] = versions.count - 1
        return versions.count - 1
      }()
      versions[index].slots += slots.filter { slot in !versions[index].slots.contains { $0.slot == slot.slot } }
    }
    applyAccepted(versions, previous: previous, of: commandId, in: &replica, instance: instance)
  }

  // One record's accepted slot versions in one scope.
  struct AcceptedVersion {
    let scope: ScopeRef
    let key: RecordKey
    var slots: [EffectSlot]

    func stamp(of slot: EffectSlot.Slot) -> Stamp? {
      guard case .stamp(let stamp)? = slots.first(where: { $0.slot == slot })?.version else { return nil }
      return stamp
    }
  }

  // §7.7 for scoped entries, by (scope, t, id, slot): every accepted stamp is observed; the command's predictions move to
  // the accepted versions; later queued work that carried a stamp the command wrote, by an ordinary delta, by a prediction
  // or by an earlier receipt of a replay, follows its accepted version; then each later queued entry whose own writes of
  // those registers the receipt names takes one fresh tick of this instance's clock after them. Sent entries, numbered
  // and immutable, keep their stamps, and so does the command's own intent, which views draw at the accepted versions.
  // Each entry takes every move and follow in the order they are made, in one write: the command first, then each later
  // entry in commit order, the follows of the entries before it, then its own moves. A later entry is read and written
  // only at the records the receipt names (`EntryExcerpt`), since no move or follow it takes is of another record.
  func applyAccepted(_ versions: [AcceptedVersion], previous: [EffectReceipt], of commandId: String, in replica: inout LoadedReplica,
                     instance: Instance) {
    guard var command = replica.entry(commandId) else { return }
    let stamps = versions.flatMap { $0.slots.compactMap { if case .stamp(let stamp) = $0.version { stamp } else { nil } } }
    replica.update { meta in
      meta.observe(stamps)
      meta.admit(stamps)
    }
    var accepted: [ScopedKey: AcceptedVersion] = [:]
    for version in versions where accepted[ScopedKey(scope: version.scope, key: version.key)] == nil {
      accepted[ScopedKey(scope: version.scope, key: version.key)] = version
    }
    let later = replica.excerpts(after: command.commitOrder, at: Set(accepted.keys.map { RecordAddress(scope: $0.scope, key: $0.key) }))
    let own = later.map { Restamp.registers(of: $0, acceptedIn: accepted) }
    var earlier: [ScopeRef: [RecordKey: EffectRow]] = [:]
    for effect in previous where earlier[effect.scope] == nil {
      earlier[effect.scope] = Dictionary(effect.rows.map { ($0.key, $0) }) { first, _ in first }
    }
    let ordinary = Dictionary(grouping: command.intent.deltas, by: \.key)
    let predicted = Restamp.predictedParts(of: command)
    var follows = Restamp.Follows()
    for version in versions {
      let carriedBy = earlier[version.scope]?[version.key].map { AcceptedVersion(scope: version.scope, key: version.key, slots: $0.slots) }
      let written = version.scope == command.scope ? ordinary[version.key] ?? [] : []
      for slot in version.slots {
        guard case .stamp(let n) = slot.version else { continue }
        let register: Restamp.Register.Name = if case .field(let name) = slot.slot { .field(name) } else { .life }
        let carried: [Stamp?] = [carriedBy?.stamp(of: slot.slot)] + written.map { (delta: Delta) -> Stamp? in delta.stamp(of: slot.slot) }
        for o in carried.compactMap({ $0 }) {
          follows.append(Restamp.Follow(register: register, key: version.key, scope: version.scope, from: o, to: n, createsRecord: slot.slot == .born))
        }
        for part in predicted[ScopedKey(scope: version.scope, key: version.key)] ?? [] {
          guard slot.slot == .born else {
            if let follow = Restamp.moved(.init(part: part, register: register), in: &command, to: n) { follows.append(follow) }
            continue
          }
          var delta = Restamp.delta(part, of: command)
          guard let old = delta.lattice.born else { continue }
          delta.lattice.born = n
          if let life = delta.lattice.life, life.isAlive, life.stamp == old { delta.lattice.life = Life(.alive, n) }
          Restamp.replace(part, of: &command, with: delta)
          follows.append(Restamp.Follow(register: .life, key: version.key, scope: version.scope, from: old, to: n, createsRecord: true))
        }
      }
    }
    replica.update(entry: commandId) { $0 = command }
    let physNow = replica.meta.physNow(deviceNow: instance.deviceNow)
    var clock = replica.meta.hlc
    for (entry, registers) in zip(later, own) {
      var next = entry
      var moved = follows.apply(to: &next)
      if !registers.isEmpty {
        let n = clock.tick(physNow: physNow, actor: instance.actor)
        for register in registers {
          guard let follow = Restamp.moved(register, in: &next, to: n) else { continue }
          follows.append(follow)
          moved = true
        }
        replica.update { $0.hlcHigh = max($0.hlcHigh, n) }
      }
      if moved { replica.apply(.patchEntry(next)) }
    }
    replica.update { $0.hlc = clock }
  }

  // MARK: The write map

  // One record a write map names, as its command retained it (§7.7 step 0): the stable source the command was called
  // with, the target it last resolved that source to, and the id the queue names the record by now.
  struct MappedRecord {
    let w: WriteMapEntry
    let source: RecordID
    let previous: WriteTarget?

    init(_ w: WriteMapEntry, of command: OutboxEntry) {
      let source: RecordID = w.from ?? w.key.id
      self.w = w
      self.source = source
      previous = command.writeTargets?.first { (target: WriteTarget) -> Bool in target.key.type == w.key.type && target.from == source }
    }

    var named: RecordID { previous?.key.id ?? source }

    // The rename this record makes in the command's `scope`: from the id the queue names it by to the map's id.
    func mapping(in scope: ScopeRef) -> RecordMap.Mapping {
      RecordMap.Mapping(type: w.key.type, from: named, to: w.key.id, scope: scope)
    }
  }

  // §7.7 a legacy command's write map, in the result's transaction. Its target-merged refusals are read first, from the
  // queue as it stood: a queued delete of an id a join merged. Then the map renames every queued entry at once through its
  // compiled leaves (E-8): a join everywhere, a replayed target's move in the later entries, a scope-local id in the
  // command's scope only. Then each mapped record's born and predicted registers follow, its retained target moves, and
  // queued writes of the mapped registers take fresh ticks of this instance's clock after them.
  func applyWriteMap(_ write: [WriteMapEntry], of commandId: String, in replica: inout LoadedReplica, instance: Instance) throws {
    try replica.requireEveryEntry()
    guard let original = replica.entry(commandId) else { return }
    let scope = original.scope
    let retained = original.writeTargets != nil
    if !retained { replica.update(entry: commandId) { $0.writeTargets = [] } }
    let records: [MappedRecord] = write.map { (w: WriteMapEntry) -> MappedRecord in MappedRecord(w, of: original) }
    for record in records where record.previous == nil && retained && record.w.born != nil {
      let w = record.w
      let predicted: [Delta] = original.predict.filter { (delta: Delta) -> Bool in delta.key.type == w.key.type }
      for later in replica.outbox where later.commitOrder > original.commitOrder && later.isQueued {
        guard let entry = replica.entry(later.localId) else { continue }
        let unmapped = entry.intent.deltas.contains { (delta: Delta) -> Bool in
          delta.key.type == w.key.type && delta.removes && delta.key.id != record.source && delta.key.id != w.key.id
            && (predicted.isEmpty || predicted.contains { $0.key.id == delta.key.id })
        }
        if unmapped { try refuseQueued(entry, by: .targetMerged, code: .targetMerged, in: &replica, at: instance.deviceNow) }
      }
    }
    for record in records where record.previous == nil {
      guard let from = record.w.from else { continue }
      let merged = RecordKey(record.w.key.type, from)
      for queued in replica.outbox where queued.isQueued {
        guard let entry = replica.entry(queued.localId), entry.intent.deltas.contains(where: { $0.key == merged && $0.removes }) else { continue }
        try refuseQueued(entry, by: .targetMerged, code: .targetMerged, in: &replica, at: instance.deviceNow)
      }
    }
    let joins: [RecordMap.Mapping] = records.filter { $0.previous == nil && $0.w.from != nil }.map { $0.mapping(in: scope) }
    let replayed: [RecordMap.Mapping] = records.filter { $0.previous != nil }.map { $0.mapping(in: scope) }
    for queued in replica.outbox where queued.isQueued {
      let later = queued.commitOrder > original.commitOrder
      let mappings: [RecordMap.Mapping] = later ? joins + replayed : joins
      guard !mappings.isEmpty else { continue }
      let map = RecordMap(registry: registry, mappings: mappings)
      replica.update(entry: queued.localId) { rewrite(&$0, by: map, replayed: later ? replayed : []) }
    }
    if !joins.isEmpty || !replayed.isEmpty { replica.remapJournal(by: RecordMap(registry: registry, mappings: joins + replayed), registry: registry) }
    let moved: [RecordMap.Mapping] = joins + replayed.filter { $0.from != $0.to }
    let own = RecordMap(registry: registry, mappings: moved)
    replica.update(entry: commandId) { rewrite(&$0, by: own, predictionsOnly: true) }
    for mapping in moved { try rewriteDeviceRows(of: commandId, type: mapping.type, from: mapping.from, to: mapping.to, in: &replica) }
    for record in records {
      let w = record.w
      if let old = record.previous?.born, let born = w.born, old != born {
        for later in replica.outbox where later.commitOrder > original.commitOrder && (later.isQueued || later.state == .sent) {
          replica.update(entry: later.localId) { Restamp.follow(&$0, in: scope, key: w.key, from: old, to: born, born: true) }
        }
      }
      if let command = replica.entry(commandId) {
        for (index, delta) in command.predict.enumerated() where delta.key == w.key {
          for (name, stamp) in w.fields { Restamp.move(.init(part: .predict(index), register: .field(name)), of: commandId, to: stamp, in: &replica) }
          if let born = w.born { Restamp.move(.init(part: .predict(index), register: .life), of: commandId, to: born, in: &replica) }
        }
      }
      retarget(commandId, to: record, in: &replica)
    }

    let mapped = write.flatMap(\.stamps)
    replica.update { meta in
      meta.observe(mapped)
      meta.admit(mapped)
    }
    let physNow = replica.meta.physNow(deviceNow: instance.deviceNow)
    var clock = replica.meta.hlc
    for queued in replica.outbox where queued.isQueued {
      let entry = replica.entry(queued.localId)!
      let named = Restamp.registers(of: entry, in: scope, namedBy: write)
      guard !named.isEmpty else { continue }
      let n = clock.tick(physNow: physNow, actor: instance.actor)
      for register in named { Restamp.move(register, of: entry.localId, to: n, in: &replica) }
      replica.update { $0.hlcHigh = max($0.hlcHigh, n) }
    }
    replica.update { $0.hlc = clock }
  }

  // §7.7 an opted command's write map: a later queued delete of a merged identity in the command's scope is refused
  // target-merged, read from the queue as it stood; then the map renames later queued entries and the command's own
  // predictions at once through their compiled leaves, a governing id's scopes with it. Its stamps reach the predictions
  // and later writes through the receipt.
  func applyScopedWriteMap(_ write: [WriteMapEntry], of commandId: String, in replica: inout LoadedReplica, instance: Instance) throws {
    guard let original = replica.entry(commandId) else { return }
    let scope = original.scope
    let retained = original.writeTargets != nil
    if !retained { replica.update(entry: commandId) { $0.writeTargets = [] } }
    let records: [MappedRecord] = write.map { (w: WriteMapEntry) -> MappedRecord in MappedRecord(w, of: original) }
    let readsQueue = records.contains { record in
      let w = record.w
      let reborn = record.previous?.born.map { old in w.born.map { $0 != old } ?? false } ?? false
      return record.previous == nil && (w.from != nil || retained && w.born != nil) || record.named != w.key.id || reborn
    }
    if readsQueue { try replica.requireEveryEntry() }
    for record in records {
      let w = record.w
      let joined = record.previous == nil && w.from != nil
      let unmapped = retained && record.previous == nil && w.born != nil
      guard joined || unmapped else { continue }
      for later in replica.outbox where later.commitOrder > original.commitOrder && later.isQueued {
        guard let entry = replica.entry(later.localId), entry.scope == scope else { continue }
        let deletes = entry.intent.deltas.contains { (delta: Delta) -> Bool in
          guard delta.key.type == w.key.type, delta.removes else { return false }
          if joined && delta.key.id == record.named { return true }
          return unmapped && delta.key.id != record.source && delta.key.id != w.key.id
        }
        if deletes { try refuseQueued(entry, by: .targetMerged, code: .targetMerged, in: &replica, at: instance.deviceNow) }
      }
    }
    let moved: [MappedRecord] = records.filter { $0.named != $0.w.key.id }
    let mappings: [RecordMap.Mapping] = moved.map { $0.mapping(in: scope) }
    let replayed: [RecordMap.Mapping] = moved.filter { $0.previous != nil }.map { $0.mapping(in: scope) }
    if !mappings.isEmpty {
      let map = RecordMap(registry: registry, mappings: mappings)
      for later in replica.outbox where later.commitOrder > original.commitOrder && later.isQueued {
        replica.update(entry: later.localId) { rewrite(&$0, by: map, replayed: replayed) }
      }
      replica.update(entry: commandId) { rewrite(&$0, by: map, predictionsOnly: true) }
      replica.remapJournal(by: map, registry: registry)
      for mapping in mappings { try rewriteDeviceRows(of: commandId, type: mapping.type, from: mapping.from, to: mapping.to, in: &replica) }
    }
    for record in records {
      let w = record.w
      if let old = record.previous?.born, let born = w.born, old != born {
        for later in replica.outbox where later.commitOrder > original.commitOrder && later.isQueued {
          replica.update(entry: later.localId) { Restamp.follow(&$0, in: scope, key: w.key, from: old, to: born, born: true) }
        }
      }
      retarget(commandId, to: record, in: &replica)
    }
  }

  // The command's retained target for the write map's record: its original identity and where it resolved now.
  func retarget(_ commandId: String, to record: MappedRecord, in replica: inout LoadedReplica) {
    let w = record.w
    replica.update(entry: commandId) { command in
      var target = record.previous ?? WriteTarget(key: w.key, from: record.source)
      target.key = w.key
      if let born = w.born { target.born = born }
      if let index = command.writeTargets?.firstIndex(where: { $0.key.type == w.key.type && $0.from == record.source }) {
        command.writeTargets?[index] = target
      } else {
        command.writeTargets?.append(target)
      }
    }
  }

  // §7.7 write map and E-8: one queued entry renamed by one logical map, at once, through its compiled leaves: the deltas
  // of each effects group in its scope, its receipt rows, guards, base texts and arguments, global mappings first and
  // then scoped ones in the scopes the governor mappings leave; then its ScopeRefs follow the governors. `replayed`
  // re-address a retained command (step 0): an argument naming its own source moves to the record that source now
  // resolves to, a proposed creation included. `predictionsOnly` renames a command's own predictions and nothing it sent.
  func rewrite(_ entry: inout OutboxEntry, by map: RecordMap, predictionsOnly: Bool = false, replayed: [RecordMap.Mapping] = []) {
    let scope = entry.scope
    var moves: [RecordKey: RecordID] = [:]
    for mapping in predictionsOnly ? [] : replayed {
      guard registry.type(mapping.type)?.idSpace == .global || mapping.scope.map(map.scope) == map.scope(scope) else { continue }
      for target in entry.writeTargets ?? [] where target.key.type == mapping.type && target.key.id == mapping.from {
        moves[RecordKey(target.key.type, target.from)] = mapping.to
      }
    }
    var named: [ResolvedReference] = []
    if !predictionsOnly, let command = entry.intent.command {
      named = registry.references(of: command, in: scope) + registry.references(of: command, in: scope, role: .creation)
    }
    if !predictionsOnly {
      for index in entry.intent.deltas.indices { registry.remap(&entry.intent.deltas[index], in: scope, by: map) }
    }
    for index in entry.predict.indices { registry.remap(&entry.predict[index], in: scope, by: map) }
    for p in entry.predictions?.indices ?? 0..<0 {
      let target = entry.predictions![p].scope
      for index in entry.predictions![p].deltas.indices { registry.remap(&entry.predictions![p].deltas[index], in: target, by: map) }
    }
    for e in entry.acceptedEffects?.indices ?? 0..<0 {
      let target = entry.acceptedEffects![e].scope
      for index in entry.acceptedEffects![e].rows.indices {
        entry.acceptedEffects![e].rows[index].key = registry.remapped(entry.acceptedEffects![e].rows[index].key, in: target, by: map)
      }
    }
    if !predictionsOnly {
      for index in entry.intent.guards.indices {
        entry.intent.guards[index].key = registry.remapped(entry.intent.guards[index].key, in: scope, by: map)
      }
      entry.baseTexts = Dictionary(entry.baseTexts.map { (TextRef(registry.remapped($0.key.key, in: scope, by: map), $0.key.field), $0.value) }) { own, _ in own }
      if var command = entry.intent.command {
        registry.remap(&command, in: scope, by: map, moves: moves)
        entry.intent.command = command
      }
      for index in entry.writeTargets?.indices ?? 0..<0 {
        let target = entry.writeTargets![index]
        let source = RecordKey(target.key.type, target.from)
        let resolved: RecordID = map.target(of: target.key, in: scope) ?? target.key.id
        entry.writeTargets![index].key = RecordKey(target.key.type, resolved)
        if let moved = moves[source], named.contains(where: { $0.key == source }) {
          entry.writeTargets![index].from = moved
        } else {
          entry.writeTargets![index].from = map.target(of: source, in: scope) ?? target.from
        }
      }
    }
    guard map.movesGovernors else { return }
    if !predictionsOnly {
      entry.scope = map.scope(entry.scope)
      entry.intent.scope = entry.scope
    }
    entry.predictions = entry.predictions.map { projections in
      Projection.merged(projections.map { projection in
        var projection = projection
        projection.scope = map.scope(projection.scope)
        return projection
      }, origin: entry.scope)
    }
    for e in entry.acceptedEffects?.indices ?? 0..<0 { entry.acceptedEffects![e].scope = map.scope(entry.acceptedEffects![e].scope) }
  }

  // A write map's joined id in the product's device rows, and alike in the rows the journal keeps of them, so an Undo still
  // finds the row it takes back (§7.3 Device rows). First each value, through `rewriteDeviceValue`; then each key, through
  // `renameDeviceKey`: a row moves to the key it answers, or goes where it answers none. A row already under a key another
  // row moves to stays, and the moved one goes. A key the product declares no row for is malformed.
  func rewriteDeviceRows(of commandId: String, type: String, from: RecordID, to: RecordID, in replica: inout LoadedReplica) throws {
    guard let scope = replica.entry(commandId)?.scope, let product = registry.product(of: scope) else { return }
    for (key, value) in replica.deviceRows[product]?.members ?? [] {
      let rewritten = rewriteDeviceValue(product, key, value, type, from, to)
      if rewritten != value { replica.apply(.putDeviceRow(product: product, key: key, rewritten)) }
    }
    let renamed = { (key: String) throws -> String? in
      guard let next = renameDeviceKey(product, key, type, from, to) else { return nil }
      guard next == key || registry.product(product)?.device.contains(where: { $0.keyPattern.matches(next) }) == true else {
        throw CommitFailure.malformed("a joined id renamed a device row to an undeclared key")
      }
      return next
    }
    let moves = try (replica.deviceRows[product]?.members ?? []).sorted { $0.key < $1.key }
      .map { key, value in (key: key, next: try renamed(key), value: value) }.filter { $0.next != $0.key }
    for move in moves { replica.apply(.deleteDeviceRow(product: product, key: move.key)) }
    for move in moves {
      guard let next = move.next, replica.deviceRows[product]?[next] == nil else { continue }
      replica.apply(.putDeviceRow(product: product, key: next, move.value))
    }
    let rewritten = { (key: String, value: JSON) -> JSON in value == .null ? value : rewriteDeviceValue(product, key, value, type, from, to) }
    let journaled = { (rows: [JournaledRow]) throws -> [JournaledRow] in
      try rows.compactMap { row in
        guard row.product.isSameID(as: product) else { return row }
        guard let key = try renamed(row.key) else { return nil }
        return JournaledRow(product: row.product, key: key, before: rewritten(row.key, row.before), written: rewritten(row.key, row.written))
      }
    }
    let named = replica.journal.acts.contains { $0.local.contains { $0.product.isSameID(as: product) } }
      || replica.journal.cancellations.contains { $0.local.contains { $0.product.isSameID(as: product) } }
    guard named else { return }
    try replica.updateJournal { journal in
      for index in journal.acts.indices { journal.acts[index].local = try journaled(journal.acts[index].local) }
      for index in journal.cancellations.indices { journal.cancellations[index].local = try journaled(journal.cancellations[index].local) }
    }
  }
}

// MARK: - Joined predictions (§7.7)

// The records an acked command predicted creating in a scope its write map joined to another governing record's (a retained
// target of a governing type whose id moved), which no receipt stamped. The server created none of them, so their predicted
// borns name no incarnation it holds, until a pull of that scope shows which one does: until then the entries carrying one are
// held back (§7.4), and the pull that covers the scope rebases them (§7.5 step 2).
struct JoinedPredictions {
  let registry: Registry

  // The scopes `command`'s write map joined to another governing record's: those its retained targets of a governing type
  // whose id moved govern.
  func scopes(of command: OutboxEntry) -> Set<ScopeRef> {
    Set((command.writeTargets ?? []).filter { $0.from != $0.key.id }.flatMap { registry.governedScopes(of: $0.key) })
  }

  // The scopes that hold an acknowledged command's joined predictions, which the puller pulls each alone.
  func waiting(in replica: LoadedReplica) -> Set<ScopeRef> {
    Set(replica.loadedEntries.flatMap { of($0.entry).map(\.scope) })
  }

  // Each joined prediction of `command`, while its projection is uncovered.
  func of(_ command: OutboxEntry) -> [(scope: ScopeRef, delta: Delta)] {
    guard command.state == .acked, let predictions = command.predictions else { return [] }
    let joined = scopes(of: command)
    return predictions.filter { !$0.covered && joined.contains($0.scope) }.flatMap { projection in
      let rows = command.acceptedEffects?.first { $0.scope == projection.scope }?.rows ?? []
      let stamped = { (delta: Delta) in rows.contains { $0.key == delta.key && $0.slots.contains { $0.slot == .born } } }
      return projection.deltas.filter { $0.creates && !stamped($0) }.map { (projection.scope, $0) }
    }
  }

  // The pull covers `scope`, a joined projection of `command`. Each record the command predicted there takes, in the queued
  // entries after it that carry its predicted born, the identity the scope gives it: the born of its confirmed row, or, dead,
  // of its spent id (which then meets record-dead); with neither, the first such delta becomes the record's create at its
  // entry's stamp, the prediction's values under its own, and the later ones carry that create's born. A load reads the
  // records queued entries write in the scope with those entries (`joinedReads`, `joinedQueuedKeys`), so a record whose
  // row it did not read has no carrier it holds. False, changing nothing, where a carrier's record has no row read: the
  // projection then stays uncovered.
  func rebase(_ command: OutboxEntry, in scope: ScopeRef, replica: inout LoadedReplica) -> Bool {
    let queued = replica.loadedEntries.map(\.entry).filter { $0.commitOrder > command.commitOrder && $0.isQueued }
    let carries = { (entry: OutboxEntry, predicted: Delta) in
      entry.effects().contains { effect in
        effect.scope == scope && effect.deltas.contains { delta in
          delta.key == predicted.key && (delta.lattice.born == predicted.lattice.born || delta.lattice.life?.stamp == predicted.lattice.born)
        }
      }
    }
    let carried = of(command).filter { $0.scope == scope && $0.delta.lattice.born != nil }.map(\.delta)
      .filter { predicted in queued.contains { carries($0, predicted) } }
    let loaded = replica
    guard carried.allSatisfy({ loaded.wholeScopes || loaded.confirmed[scope]?.covers($0.key) == true }) else { return false }
    for predicted in carried {
      let unknown = predicted.lattice.born!
      var born = replica.rows(scope).row(predicted.key)?.lattice.born ?? replica.spentIDs(scope)[predicted.key]?.born
      for carrier in queued where carries(carrier, predicted) {
        replica.update(entry: carrier.localId) { entry in
          let stamp = entry.stamp
          let rebased = { (delta: Delta) -> Delta in
            guard delta.key == predicted.key, delta.lattice.born == unknown || delta.lattice.life?.stamp == unknown else { return delta }
            var moved = delta
            guard let known = born else {
              born = stamp
              moved.lattice.born = stamp
              moved.lattice.life = Life(.alive, stamp)
              moved.lattice.fields = predicted.lattice.fields.mapValues { Register($0.value, stamp) }.merging(delta.lattice.fields) { _, own in own }
              return moved
            }
            if moved.lattice.born == unknown { moved.lattice.born = known }
            if let life = moved.lattice.life, life.stamp == unknown { moved.lattice.life = Life(life.state, known) }
            return moved
          }
          if entry.scope == scope { entry.intent.deltas = entry.intent.deltas.map(rebased) }
          if let predictions = entry.predictions {
            entry.predictions = predictions.map { projection in
              guard projection.scope == scope else { return projection }
              var rebasedProjection = projection
              rebasedProjection.deltas = projection.deltas.map(rebased)
              return rebasedProjection
            }
          }
        }
      }
    }
    return true
  }

  // §7.5 step 2: rebases every joined projection of `localId` the replica's cursors now cover, before its coverage is
  // marked; answers the scopes it could not rebase, which stay uncovered for a later settle to rebase.
  func rebaseCovered(_ localId: String, in replica: inout LoadedReplica) -> Set<ScopeRef> {
    guard let command = replica.entry(localId) else { return [] }
    var held: Set<ScopeRef> = []
    for scope in Set(of(command).map(\.scope)) where replica.known[scope] != .gone {
      guard let projection = command.predictions?.first(where: { $0.scope == scope }),
            replica.covers(command, in: scope, at: projection.resultSeq) else { continue }
      if !rebase(command, in: scope, replica: &replica) { held.insert(scope) }
    }
    return held
  }
}

// MARK: - The restamp rule (§7.7)

// What a restamp reads and moves: a whole entry, or an excerpt of one at the records a receipt names. Each delta and guard
// is found and rewritten by its place, so a move of one touches nothing beside it.
protocol Restamped {
  var scope: ScopeRef { get }
  var stamp: Stamp { get }
  // The places of every delta it holds, in place order.
  var places: [DeltaPlace] { get }
  func delta(at place: DeltaPlace) -> Delta
  func scope(of place: DeltaPlace) -> ScopeRef
  mutating func replace(at place: DeltaPlace, with delta: Delta)
  // The indexes of the intent's guards it holds, in order.
  var guardIndices: [Int] { get }
  func guarded(at index: Int) -> Guard
  mutating func replace(guardAt index: Int, with guarded: Guard)
}

extension OutboxEntry: Restamped {
  var places: [DeltaPlace] {
    intent.deltas.indices.map(DeltaPlace.intent) + predict.indices.map(DeltaPlace.predict)
      + (predictions ?? []).enumerated().flatMap { p, projection in projection.deltas.indices.map { DeltaPlace.projection(p, $0) } }
  }

  func delta(at place: DeltaPlace) -> Delta {
    switch place {
    case .intent(let index): intent.deltas[index]
    case .predict(let index): predict[index]
    case .projection(let p, let index): predictions![p].deltas[index]
    }
  }

  func scope(of place: DeltaPlace) -> ScopeRef {
    if case .projection(let p, _) = place { return predictions![p].scope }
    return scope
  }

  mutating func replace(at place: DeltaPlace, with delta: Delta) {
    switch place {
    case .intent(let index): intent.deltas[index] = delta
    case .predict(let index): predict[index] = delta
    case .projection(let p, let index): predictions![p].deltas[index] = delta
    }
  }

  var guardIndices: [Int] { Array(intent.guards.indices) }
  func guarded(at index: Int) -> Guard { intent.guards[index] }
  mutating func replace(guardAt index: Int, with guarded: Guard) { intent.guards[index] = guarded }
}

extension EntryExcerpt: Restamped {
  var places: [DeltaPlace] { deltas.keys.sorted() }
  func delta(at place: DeltaPlace) -> Delta { deltas[place]! }
  mutating func replace(at place: DeltaPlace, with delta: Delta) { deltas[place] = delta }
  var guardIndices: [Int] { guards.keys.sorted() }
  func guarded(at index: Int) -> Guard { guards[index]! }
  mutating func replace(guardAt index: Int, with guarded: Guard) { guards[index] = guarded }
}

// One primitive, `move`: a register an entry wrote takes a new stamp, and borns, carried lives and guards that named its
// old stamp follow it in later entries of the same scope: held, ready or sent, or only queued ones when the move is an
// opted command's or comes from a receipt, since numbered intents are immutable.
package enum Restamp {
  struct Register: Hashable {
    typealias Part = DeltaPlace

    enum Name: Hashable {
      case life
      case field(String)
    }

    let part: Part
    let register: Name
  }

  // Every delta an entry or an excerpt of one holds, where it lives and the scope it writes, in place order.
  static func parts(of entry: some Restamped) -> [(part: Register.Part, scope: ScopeRef)] {
    entry.places.map { (part: $0, scope: entry.scope(of: $0)) }
  }

  // A command's predicted deltas, by the record and the scope each writes, in the order `parts(of:)` gives them.
  static func predictedParts(of entry: OutboxEntry) -> [ScopedKey: [Register.Part]] {
    var predicted: [ScopedKey: [Register.Part]] = [:]
    for item in parts(of: entry) {
      if case .intent = item.part { continue }
      predicted[ScopedKey(scope: item.scope, key: delta(item.part, of: entry).key), default: []].append(item.part)
    }
    return predicted
  }

  // The registers an entry's intent itself writes: those stamped at or after its gesture stamp. A life a keyed put
  // carries unchanged from drawn is older, and only follows its source.
  static func ownRegisters(of entry: OutboxEntry) -> [Register] {
    entry.intent.deltas.enumerated().flatMap { index, delta -> [Register] in
      let life = delta.lattice.life.flatMap { $0.stamp >= entry.stamp ? Register(part: .intent(index), register: .life) : nil }
      let fields = delta.lattice.fields.sorted { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }
        .filter { $0.value.stamp >= entry.stamp }.map { Register(part: .intent(index), register: .field($0.key)) }
      return [life].compactMap { $0 } + fields
    }
  }

  // The registers of an entry's deltas in `scope` that a legacy write map names: a field in `f`, or the life of a record
  // with `born`.
  static func registers(of entry: OutboxEntry, in scope: ScopeRef, namedBy write: [WriteMapEntry]) -> [Register] {
    parts(of: entry).filter { $0.scope == scope }.flatMap { part, _ -> [Register] in
      let delta = delta(part, of: entry)
      return write.filter { $0.key == delta.key }.flatMap { w -> [Register] in
        let fields = w.fields.keys.sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }.filter { delta.lattice.fields[$0] != nil }
          .map { Register(part: part, register: .field($0)) }
        let life = w.born != nil && delta.lattice.life != nil ? [Register(part: part, register: .life)] : []
        return fields + life
      }
    }
  }

  // The registers an entry wrote itself, at or after its stamp, whose accepted versions a receipt gives in their scope:
  // each record's first version, by the scope and record it names.
  static func registers(of entry: some Restamped, acceptedIn versions: [ScopedKey: PushPlanner.AcceptedVersion]) -> [Register] {
    parts(of: entry).flatMap { part, scope -> [Register] in
      let delta = delta(part, of: entry)
      guard let version = versions[ScopedKey(scope: scope, key: delta.key)] else { return [] }
      return version.slots.compactMap { slot in
        switch slot.slot {
        case .life:
          guard let life = delta.lattice.life, life.stamp >= entry.stamp else { return nil }
          return Register(part: part, register: .life)
        case .field(let name):
          guard let register = delta.lattice.fields[name], register.stamp >= entry.stamp else { return nil }
          return Register(part: part, register: .field(name))
        case .born, .text:
          return nil
        }
      }
    }
  }

  static func delta(_ part: Register.Part, of entry: some Restamped) -> Delta {
    entry.delta(at: part)
  }

  static func scope(of part: Register.Part, in entry: some Restamped) -> ScopeRef {
    entry.scope(of: part)
  }

  static func replace<Entry: Restamped>(_ part: Register.Part, of entry: inout Entry, with delta: Delta) {
    entry.replace(at: part, with: delta)
  }

  static func move(_ register: Register, of localId: String, to n: Stamp, in replica: inout LoadedReplica, queuedOnly: Bool = false) {
    guard var entry = replica.entry(localId), let follow = moved(register, in: &entry, to: n) else { return }
    replica.update(entry: localId) { $0 = entry }
    let queued = queuedOnly || entry.predictions != nil
    for other in replica.outbox where other.commitOrder > entry.commitOrder && (other.isQueued || !queued && other.state == .sent) {
      replica.update(entry: other.localId) { _ = Follows([follow]).apply(to: &$0) }
    }
  }

  // A register of `entry` takes `n`: the follow it asks of later entries, nil when it holds no such register or holds it at `n`.
  static func moved<Entry: Restamped>(_ register: Register, in entry: inout Entry, to n: Stamp) -> Follow? {
    var delta = delta(register.part, of: entry)
    let o: Stamp
    var createsRecord = false
    switch register.register {
    case .life:
      guard let life = delta.lattice.life, life.stamp != n else { return nil }
      o = life.stamp
      createsRecord = life.isAlive && delta.lattice.born == o
      delta.lattice.life = Life(life.state, n)
      if createsRecord { delta.lattice.born = n }
    case .field(let name):
      guard let current = delta.lattice.fields[name], current.stamp != n else { return nil }
      o = current.stamp
      delta.lattice.fields[name] = SyncCore.Register(current.value, n)
    }
    let scope = scope(of: register.part, in: entry)
    replace(register.part, of: &entry, with: delta)
    return Follow(register: register.register, key: delta.key, scope: scope, from: o, to: n, createsRecord: createsRecord)
  }

  // What follows a record's register from `from` to `to` in a later entry, in `scope`: of a life, the lives that carry it
  // and, when it created the record, the borns; of a field, the guards on it.
  struct Follow {
    let register: Register.Name
    let key: RecordKey
    let scope: ScopeRef
    let from: Stamp
    let to: Stamp
    let createsRecord: Bool
  }

  // The follows a restamp asks, in the order it asks them; each entry takes all of them in one pass, each on the deltas
  // and guards of its own record alone.
  struct Follows {
    private(set) var asked: [Follow] = []
    private var byRecord: [RecordKey: [Int]] = [:]

    init(_ follows: [Follow] = []) {
      for follow in follows { append(follow) }
    }

    mutating func append(_ follow: Follow) {
      guard follow.from != follow.to else { return }
      byRecord[follow.key, default: []].append(asked.count)
      asked.append(follow)
    }

    // Every follow asked so far, in order, on the records `entry` writes or guards. True when one moved a stamp of it.
    func apply<Entry: Restamped>(to entry: inout Entry) -> Bool {
      let places = Dictionary(grouping: entry.places) { entry.delta(at: $0).key }
      let guards = Dictionary(grouping: entry.guardIndices) { entry.guarded(at: $0).key }
      let named = Set(places.keys).union(guards.keys)
      let order = named.flatMap { byRecord[$0] ?? [] }.sorted()
      var moved = false
      for follow in order.map({ asked[$0] }) {
        switch follow.register {
        case .life:
          for place in places[follow.key] ?? [] where entry.scope(of: place) == follow.scope {
            var delta = entry.delta(at: place)
            guard Restamp.follow(&delta, follow) else { continue }
            entry.replace(at: place, with: delta)
            moved = true
          }
        case .field(let name) where entry.scope == follow.scope:
          for index in guards[follow.key] ?? [] {
            var guarded = entry.guarded(at: index)
            guard guarded.field.utf8.elementsEqual(name.utf8) && guarded.stamp == follow.from else { continue }
            guarded.stamp = follow.to
            entry.replace(guardAt: index, with: guarded)
            moved = true
          }
        case .field:
          break
        }
      }
      return moved
    }
  }

  // §7.7 step 1.5 a born, or a life a delta carries unchanged, in a held or ready entry.
  package struct Carried: Hashable {
    enum Part: Hashable {
      case born
      case life
    }

    let localId: String
    let delta: Int
    let part: Part

    // The stamp as `replica` holds it; nil once its entry is gone.
    package func stamp(in replica: LoadedReplica) -> Stamp? {
      guard let entry = replica.entry(localId), entry.intent.deltas.indices.contains(delta) else { return nil }
      let lattice = entry.intent.deltas[delta].lattice
      return part == .born ? lattice.born : lattice.life?.stamp
    }
  }

  // §7.7 step 1.5: the borns and carried lives above admittedHigh, in `judged` entries, that no unacked entry sources by a
  // delta or a prediction of the same scope.
  package static func unsourced(in replica: LoadedReplica, judged: (OutboxEntry) -> Bool = \.isQueued) -> [Carried] {
    let written = Set(replica.outbox.filter { $0.isQueued || $0.state == .sent }.flatMap { entry in
      let own = ownRegisters(of: entry).filter { $0.register == .life }.map { (scope: entry.scope, delta: delta($0.part, of: entry)) }
      let predicted = entry.projected.flatMap { projection in projection.deltas.map { (scope: projection.scope, delta: $0) } }
      return (own + predicted).compactMap { written in
        written.delta.lattice.life.map { WrittenLife(record: ScopedKey(scope: written.scope, key: written.delta.key), stamp: $0.stamp) }
      }
    })
    return replica.outbox.filter(judged).flatMap { entry in
      let unsourced = { (key: RecordKey, stamp: Stamp) in
        stamp > replica.meta.admittedHigh && !written.contains(WrittenLife(record: ScopedKey(scope: entry.scope, key: key), stamp: stamp))
      }
      return entry.intent.deltas.enumerated().flatMap { index, delta -> [Carried] in
        let creates = delta.lattice.life.map { $0.isAlive && $0.stamp == delta.lattice.born } ?? false
        let born = delta.lattice.born.map { !creates && unsourced(delta.key, $0) } ?? false
        let life = delta.lattice.life.map { $0.stamp < entry.stamp && unsourced(delta.key, $0.stamp) } ?? false
        return [born ? Carried.Part.born : nil, life ? .life : nil].compactMap { $0 }
          .map { Carried(localId: entry.localId, delta: index, part: $0) }
      }
    }
  }

  // The life register of a record of a scope, as a delta writes it.
  struct WrittenLife: Hashable {
    let record: ScopedKey
    let stamp: Stamp
  }

  // The carried stamp takes the lesser of itself and `reading`.
  static func lower(_ carried: Carried, to reading: Stamp, in replica: inout LoadedReplica) {
    replica.update(entry: carried.localId) { entry in
      var lattice = entry.intent.deltas[carried.delta].lattice
      switch carried.part {
      case .born: lattice.born = lattice.born.map { min($0, reading) }
      case .life: lattice.life = lattice.life.map { Life($0.state, min($0.stamp, reading)) }
      }
      entry.intent.deltas[carried.delta].lattice = lattice
    }
  }

  // Every delta of `entry` in `scope` on `key` whose born is the moved create's, or that carries the moved life, follows it.
  static func follow(_ entry: inout OutboxEntry, in scope: ScopeRef, key: RecordKey, from o: Stamp, to n: Stamp, born: Bool) {
    _ = Follows([Follow(register: .life, key: key, scope: scope, from: o, to: n, createsRecord: born)]).apply(to: &entry)
  }

  // One delta of the followed record: its born when the move created the record, and a life that carries the moved one.
  // True when the delta's born or life moved.
  @discardableResult
  static func follow(_ delta: inout Delta, _ follow: Follow) -> Bool {
    var moved = false
    if follow.createsRecord && delta.lattice.born == follow.from {
      delta.lattice.born = follow.to
      moved = true
    }
    if let life = delta.lattice.life, life.stamp == follow.from {
      delta.lattice.life = Life(life.state, follow.to)
      moved = true
    }
    return moved
  }
}
