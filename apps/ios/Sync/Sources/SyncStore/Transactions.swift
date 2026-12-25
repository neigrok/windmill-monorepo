import GRDB
import SyncAPI
import SyncCore
import SyncReplica

struct ActRefusal: Error {
  let segment: Int
  let code: RefusalCode
  let detail: JSON?
}

// §7.1 a composed act's staging: each part's segment commits into the act's own transaction, inside a savepoint the act
// rolls back once it has prepared, so a later part reads through every segment staged before it and nothing staged outlives
// prepare. The request's segments then commit afresh.
public final class ActStaging {
  let commit: (Gesture, ScopeRef, Int) throws -> (outcome: CommitOutcome, written: Bool)
  var offset = 0
  var hasStaged = false

  init(commit: @escaping (Gesture, ScopeRef, Int) throws -> (outcome: CommitOutcome, written: Bool)) {
    self.commit = commit
  }

  // The gesture as one more segment of the staged act: nil, or the refusal its commit meets, which writes nothing.
  public func stage(_ gesture: Gesture, in scope: ScopeRef) throws -> StagedRefusal? {
    var staged = gesture
    staged.gestureId = "staged"
    let (outcome, written) = try commit(staged, scope, offset)
    switch outcome {
    case .refused(let code, let detail, _):
      return StagedRefusal(code: code, detail: detail)
    case .committed(let receipt):
      offset += receipt.localIds.count
      hasStaged = hasStaged || written
      return nil
    }
  }
}

// The design's §3.5 table: one Action per transaction, each an ordered load → plan → batch inside one `write`; a commit
// that mints ids its load did not cover loads them all and plans again. The runtime calls these; a crash between any two of
// them loses nothing.

extension Store {
  // MARK: Writing (§7.1, §7.3)

  // §8.2 first launch: a store holding no device row gets an anon replica, active. The active replica's id.
  public func firstLaunch(identities: IdentitySource) throws -> Written<String> {
    try write(.firstLaunch) { tx in
      if let device = try tx.deviceMeta() { return Planned(device.active, ReplicaBatch()) }
      let device = try planners.lifecycle.firstLaunch(identities: identities)
      return Planned(device.active, device.batch)
    }
  }

  // §7.1 read-and-commit: step 1, then `decide` through this transaction, then steps 2–11 over the rows the decided
  // gesture reads and the entries that touch them (`planOverReads`), and a gesture id it mints is drawn again while the device
  // carries it. A nil gesture writes nothing and ticks no clock.
  public func commit<T>(in scope: ScopeRef, instance: Instance, identities: IdentitySource,
                        _ decide: (StoreTransaction) throws -> (Gesture?, T)) throws -> Written<(outcome: CommitOutcome?, value: T)> {
    try write(.commit) { tx in
      let active = try tx.activeReplica()
      guard let meta = try tx.meta(of: active) else { throw StoreError.noReplica(active) }
      try planners.commits.checkWritable(meta)
      let (gesture, value) = try decide(tx)
      guard let gesture else { return Planned((nil, value), ReplicaBatch()) }
      let gestureIdTaken = try gesture.gestureId.map(tx.carries(gestureId:)) ?? false
      let identities = UniqueGestureIDs(identities, carries: tx.carries(gestureId:))
      let (outcome, batch) = try planOverReads(gesture, in: scope, of: active, tx: tx) { (replica: inout LoadedReplica, draws: [Draw]) in
        try planners.commits.commit(gesture, in: scope, to: &replica, as: instance, identities: identities, gestureIdTaken: gestureIdTaken,
                                    draws: draws)
      }
      return Planned((outcome, value), batch)
    }
  }

  public func commit(_ gesture: Gesture, in scope: ScopeRef, instance: Instance, identities: IdentitySource) throws -> Written<CommitOutcome> {
    let written = try commit(in: scope, instance: instance, identities: identities) { _ in (gesture, ()) }
    return Written(value: written.value.outcome!, events: written.events, change: written.change)
  }

  public func commitAct<T>(instance: Instance, identities: IdentitySource,
                           prepare: (StoreTransaction, ActStaging) throws -> (ActRequest?, T),
                           segment: (T, Int, ScopeRef, StoreTransaction) throws -> Gesture) throws -> Written<(outcome: ActCommitOutcome?, value: T)> {
    var value: T?
    do {
      return try transaction(.commit) { db in
        let tx = StoreTransaction(db: db, registry: registry, restampWrite: restampWrite)
        return try tx.failingOnUnloadedReads {
          let active = try tx.activeReplica()
          guard let meta = try tx.meta(of: active) else { throw StoreError.noReplica(active) }
          try planners.commits.checkWritable(meta)
          let identities = UniqueGestureIDs(identities, carries: tx.carries(gestureId:))
          let firstOrder = try loaded(active, in: tx, entries: EntrySelection(), journal: .unread).nextCommitOrder
          var preparation: (request: ActRequest?, value: T)?
          try tx.inSavepoint {
            let staging = ActStaging { (gesture: Gesture, scope: ScopeRef, offset: Int) throws -> (outcome: CommitOutcome, written: Bool) in
              let (outcome, batch) = try self.commitSegment(gesture, in: scope, of: active, tx: tx, instance: instance, identities: identities,
                                                            offset: offset, firstOrder: firstOrder, capture: nil, views: nil)
              guard case .committed = outcome, !batch.writes.isEmpty else { return (outcome, false) }
              try BatchWriter(tx).apply(batch)
              return (outcome, true)
            }
            preparation = try prepare(tx, staging)
            return staging.hasStaged ? .rollback : .commit
          }
          guard case let (request, prepared)? = preparation else { preconditionFailure("an act prepares before it commits") }
          value = prepared
          guard let request, !request.scopes.isEmpty else { return Written(value: (nil, prepared), events: [], change: StoreChange()) }
          if let id = request.gestureId, try tx.carries(gestureId: id) { throw CommitFailure.malformed("the act gesture id is taken") }
          let undoReads = UndoPlan.reads(of: request.undo, scopes: request.scopes)
          let undoRows = try planners.commits.deviceRows(of: request.undo, scopes: request.scopes)
          let undoPlan = try planners.commits.undoPlan(
            request.undo, scopes: request.scopes,
            in: try loaded(active, in: tx, reads: undoReads, entries: EntrySelection(), deviceRows: undoRows, journal: .unread))
          let gestureId = try request.gestureId ?? identities.gestureID()
          var receipts: [ActSegmentReceipt] = []
          var retired: [String] = [], superseded: [String] = []
          var localCount = 0
          var events: [EngineEvent] = []
          var change = StoreChange()
          var wrote = false
          var wroteRows: [String: String] = [:]
          let views = ActViews()
          for (index, scope) in request.scopes.enumerated() {
            var gesture = try segment(prepared, index, scope, tx)
            guard gesture.gestureId == nil || gesture.gestureId == gestureId, !gesture.hold || request.hold else {
              throw CommitFailure.malformed("a segment must use its act's identity and hold")
            }
            gesture.gestureId = gestureId
            gesture.hold = request.hold
            let capture = undoPlan?.opts(index) == true ? try planners.commits.capture(for: gesture, in: scope) : nil
            let (outcome, batch) = try commitSegment(gesture, in: scope, of: active, tx: tx, instance: instance, identities: identities,
                                                     offset: localCount, firstOrder: firstOrder, capture: capture, views: views)
            switch outcome {
            case .refused(let code, let detail, _): throw ActRefusal(segment: index, code: code, detail: detail)
            case .committed(let receipt):
              let changed = !receipt.localIds.isEmpty || !receipt.retired.isEmpty || !receipt.superseded.isEmpty || !gesture.local.isEmpty
              receipts.append(ActSegmentReceipt(scope: scope, stamp: changed ? receipt.stamp : nil, localIds: receipt.localIds, ids: receipt.ids))
              if changed {
                try BatchWriter(tx).apply(batch)
                events += batch.events
                change.merge(batch.change)
                wrote = true
              }
              if let product = registry.product(of: scope) { for row in gesture.local { wroteRows[row.key] = product } }
              localCount += receipt.localIds.count
              for id in receipt.retired where !retired.contains(id) { retired.append(id) }
              for id in receipt.superseded where !superseded.contains(id) { superseded.append(id) }
            }
          }
          if wrote, undoPlan != nil {
            var replica = try loaded(active, in: tx, reads: undoReads, entries: EntrySelection(), deviceRows: undoRows)
            try planners.commits.record(act: gestureId, plan: undoPlan, receipts: receipts, wroteRows: wroteRows, in: &replica)
            try BatchWriter(tx).apply(replica.batch)
            change.merge(replica.batch.change)
          }
          let receipt = ActReceipt(gestureId: gestureId, segments: receipts, retired: retired, superseded: superseded,
            releaseAt: request.hold && localCount > 0 ? instance.deviceNow + limits.holdMs : nil)
          return Written(value: (wrote ? .committed(receipt) : nil, prepared), events: events, change: change)
        }
      }
    } catch let refusal as ActRefusal {
      return Written(value: (.refused(segment: refusal.segment, code: refusal.code, detail: refusal.detail), value!), events: [], change: StoreChange())
    }
  }

  // One gesture as the act's segment at `offset` (`planOverReads`), reading through the views the act's segments carry
  // and leaving its own there; staging carries none, since it rolls back.
  func commitSegment(_ gesture: Gesture, in scope: ScopeRef, of active: String, tx: StoreTransaction, instance: Instance,
                     identities: IdentitySource, offset: Int, firstOrder: Int64, capture: String?,
                     views: ActViews?) throws -> (outcome: CommitOutcome, batch: ReplicaBatch) {
    try planOverReads(gesture, in: scope, of: active, tx: tx, carried: views?.types(in: scope) ?? []) { (replica: inout LoadedReplica, draws: [Draw]) in
      try planners.commits.commit(gesture, in: scope, to: &replica, as: instance, identities: identities, gestureIdTaken: false, draws: draws,
                                  actOffset: offset, actFirstOrder: firstOrder, capture: capture, views: views)
    }
  }

  // A commit's plan over the rows its gesture reads and the entries that touch them, and of the journal only what settles
  // an ended entry's slot; a plan that found it needed more (`UnreadRows`: the records of ids it drew, a capped type it may
  // grow, every entry a silent fold may reach) is planned again over the same draws with those read too. Each plan reads
  // more than the one before, or the planner asked again for what it read, which traps; a plan that read what its load left
  // out is not planned again. A type an act's views carry whole in the scope (`carried`) is not read. Its outcome, and the
  // batch it would write.
  func planOverReads(_ gesture: Gesture, in scope: ScopeRef, of active: String, tx: StoreTransaction, carried: Set<String> = [],
                     _ commit: (inout LoadedReplica, [Draw]) throws -> CommitOutcome) throws -> (outcome: CommitOutcome, batch: ReplicaBatch) {
    var reads = planners.commits.reads(of: gesture, in: scope)
    reads[scope]?.types.subtract(carried)
    reads[scope]?.counts.subtract(carried)
    var entries = planners.commits.entryReads(of: gesture)
    var draws: [Draw] = []
    while true {
      var replica = try loaded(active, in: tx, reads: reads, entries: entries, journal: .whereUnsettled)
      do {
        let outcome = try commit(&replica, draws)
        return (outcome, replica.batch)
      } catch let unread as UnreadRows {
        try tx.checkLoads()
        let read = reads[scope, default: RowSelection()]
        var next = read.union(RowSelection(keys: Set(unread.keys), types: Set(unread.types)))
        next.counts.subtract(next.types)
        precondition(next != read || unread.everyEntry && !entries.all,
                     "a commit's plan asked again for what it read: keys \(unread.keys), types \(unread.types), every entry \(unread.everyEntry)")
        reads[scope] = next
        if unread.everyEntry { entries = .every }
        draws = unread.draws
      }
    }
  }

  // MARK: Undo of an act (§7.3, K-3)

  // requestInverse(sourceActId, inverseSlots?): a held cancellation, or the inverse slots reserved, projected and, where
  // the act's sources are authoritative, materialized, in one transaction.
  public func requestInverse(_ sourceActId: String, replacing slots: [ActUndo.Segment]? = nil, instance: Instance,
                             identities: IdentitySource) throws -> Written<InverseResult> {
    try write(.inverse) { tx in
      let active = try tx.activeReplica()
      let identities = UniqueGestureIDs(identities, carries: tx.carries(gestureId:))
      let journaled = try loaded(active, in: tx)
      let reads = planners.inverses.reads(of: sourceActId, in: journaled)
      let deviceRows = planners.inverses.deviceRows(of: sourceActId, replacing: slots, in: journaled)
      var replica = try loaded(active, in: tx, reads: reads, deviceRows: deviceRows)
      let result = try planners.inverses.request(sourceActId, replacing: slots, in: &replica, as: instance, identities: identities)
      return Planned(result, replica.batch)
    }
  }

  // readInverseResult(requestId).
  public func readInverseResult(_ requestId: String) throws -> InverseResult {
    try read { tx in
      let replica = try loaded(try tx.activeReplica(), in: tx, entries: EntrySelection())
      return planners.inverses.read(requestId, in: replica)
    }
  }

  // releaseReversibleAct(actId): false when the active replica's journal holds no such act.
  public func releaseReversibleAct(_ actId: String) throws -> Written<Bool> {
    try write(.inverse) { tx in
      var replica = try loaded(try tx.activeReplica(), in: tx, entries: EntrySelection())
      let released = planners.inverses.release(actId, in: &replica)
      return Planned(released, replica.batch)
    }
  }

  // True iff every entry of the gesture was held, and so removed. Its act's journal is read first, which names the device
  // rows that go back.
  public func undo(_ gestureId: String) throws -> Written<Bool> {
    try write(.undo) { tx in
      let active = try tx.activeReplica()
      let journaled = try loaded(active, in: tx, entries: EntrySelection())
      var replica = try loaded(active, in: tx, deviceRows: planners.hold.deviceRows(undoing: gestureId, in: journaled))
      let undone = try planners.hold.undo(gestureId, in: &replica)
      return Planned(undone, replica.batch)
    }
  }

  // One held entry released, read by its local id alone.
  public func release(_ localId: String) throws -> Written<Bool> {
    try onActive(.release, entries: EntrySelection(localIds: [localId]), journal: .unread) { replica in
      try planners.hold.release(localId, in: &replica)
    }
  }

  // The release timer: every held entry whose `releaseAt` has come, found through the state index.
  public func releaseDue(at deviceNow: Int64) throws -> Written<Void> {
    try onActive(.release, entries: EntrySelection(heldGestures: true), journal: .unread) { replica in
      try planners.hold.releaseDue(at: deviceNow, in: &replica)
    }
  }

  // Leaving the app, and sign-out's first step: every held entry released, found through the state index, so no other
  // entry is decoded whatever the outbox holds. True iff there was one.
  public func releaseAll(_ tx: TxName = .release) throws -> Written<Bool> {
    try onActive(tx, entries: EntrySelection(heldGestures: true), journal: .unread) { replica in try planners.hold.releaseAll(in: &replica) }
  }

  // §7.3 and §7.11 at engine start: holds released, a new actor, and the fork guard checked. It reads of each outbox the
  // held gestures, and all of it only where the fork guard re-identifies, so a start costs the same whatever is queued.
  public func start(backup: BackupCopy, instance: inout Instance, identities: IdentitySource) throws -> Written<EngineStart> {
    try write(.engineStart) { tx in
      guard let meta = try tx.deviceMeta()?.meta else { throw StoreError.noDevice }
      var device = try tx.device(entries: planners.lifecycle.entries(startingFrom: meta, backup: backup))
      let started = try planners.lifecycle.start(&device, backup: backup, instance: &instance, identities: identities)
      return Planned(started, device.batch)
    }
  }

  // D-17: a dismissed notice is hidden, never deleted, since an orphan's refusal may still fold into it; true iff the
  // active replica holds it. A notice it does not hold is left alone: false, nothing written and nothing thrown.
  public func dismissNotice(_ id: String) throws -> Written<Bool> {
    try write(.dismissNotice) { tx in
      var replica = try loaded(try tx.activeReplica(), in: tx, notices: true)
      let held = replica.dismiss(notice: id)
      return Planned(held, replica.batch)
    }
  }

  // MARK: Sending (§7.4)

  // Numbering: the request to send, or nil. An entry refused as it is numbered may be an orphan, whose refusal folds
  // into its origin's stored notice, so the notices are loaded.
  // It reads what numbering selects, the sent, held and orphan entries and the ready ones a request can take, and the acts
  // of those entries; a numbering that finds that short (`LoadShort`) plans again over every entry, the whole journal and
  // every device row, which a command's refusal may read.
  // An entry it reads whose stored row does not decode is corrupt.
  public func number(limit: Int? = nil, at deviceNow: Int64, replica expected: String? = nil, account: String? = nil, epoch: String? = nil) throws -> Written<PushRequest?> {
    try write(.number) { tx in
      let id = try tx.activeReplica()
      let plan = { (entries: EntrySelection, deviceRows: DeviceRowSelection, journal: JournalSelection) throws -> Planned<PushRequest?> in
        var replica: LoadedReplica
        do {
          replica = try self.loaded(id, in: tx, entries: entries, notices: true, deviceRows: deviceRows, journal: journal)
        } catch is JSONError {
          throw StoreError.corrupt("an outbox entry numbering reads")
        } catch is StampError {
          throw StoreError.corrupt("an outbox entry numbering reads")
        }
        if let expected, replica.id != expected || replica.meta.account != account || replica.meta.serverEpoch != epoch || replica.meta.state != .bound || replica.meta.authPaused {
          return Planned(nil, replica.batch)
        }
        return Planned(try self.planners.pushes.number(&replica, limit: limit, at: deviceNow), replica.batch)
      }
      do {
        return try plan(EntrySelection(numbering: limits.pushMaxIntents + Self.numberingSlack), DeviceRowSelection(), .answering([]))
      } catch is LoadShort {
        return try plan(.every, .every, .whole)
      }
    }
  }

  // The ready entries numbering reads past PUSH_MAX_INTENTS, for those it passes over (held back, or ended as it
  // conforms them) before a request fills.
  static let numberingSlack = 16

  // One step of a push answer, for the replica the request was numbered in; a replica gone since drops it. The
  // replica's id after the step, which a re-identify changes. It reads what the step names; a plan that finds that
  // short (`LoadShort`) plans again over every entry, every device row and the whole journal.
  public func apply(_ step: PushStep, replica id: String, instance: inout Instance, timing: Timing,
                    identities: IdentitySource) throws -> Written<String?> {
    try write(step.transaction) { tx in
      guard let meta = try tx.meta(of: id) else { return Planned(nil, ReplicaBatch()) }
      let reads = try tx.joinedReads(of: id, step.joinedScopes(self.planners.pushes.registry))
      let plan = { (entries: EntrySelection, deviceRows: DeviceRowSelection, journal: JournalSelection,
                    instance: inout Instance) throws -> Planned<String?> in
        guard var replica = try tx.replica(id, reads: reads, entries: entries, notices: step.readsNotices, deviceRows: deviceRows, journal: journal) else {
          return Planned(nil, ReplicaBatch())
        }
        try self.planners.pushes.apply(step, to: &replica, instance: &instance, timing: timing, identities: identities)
        return Planned(replica.id, replica.batch)
      }
      var planning = instance
      do {
        let planned = try plan(step.entries(of: meta), DeviceRowSelection(), step.journal(of: meta), &planning)
        instance = planning
        return planned
      } catch is LoadShort {
        return try plan(.every, .every, .whole, &instance)
      }
    }
  }

  // A hello's answer to the active replica, which reads its meta alone, as the lifecycle receives it (§9.2): a stop writes
  // nothing (§2.4 One registry a product), and an answer handled as a 401 is answered so, for the engine to pause the
  // replica once it has checked the token the hello went under.
  public func hear(_ hello: Answer<HelloResponse>, timing: Timing) throws -> Written<HelloOutcome> {
    try onActive(.offset, entries: EntrySelection(), journal: .unread) { replica in
      planners.lifecycle.receive(hello, in: &replica, timing: timing)
    }
  }

  // MARK: Pulling (§7.5, §7.9)

  // What the scopes asked make of `replica`'s next request; nil when the replica is no longer active. It reads the
  // governing records of the scopes asked with the entries that touch them, and for scopes pulled apart the acked
  // entries, so a plan costs the same whatever is queued.
  public func pullPlan(_ scopes: [ScopeRef], replica id: String, joined: JoinedPull = .together) throws -> PullPlan? {
    try read { tx in
      guard try tx.activeReplica().utf8.elementsEqual(id.utf8),
            let replica = try tx.replica(id, reads: planners.pages.reads(planning: scopes), entries: planners.pages.entries(planning: joined),
                                         journal: .unread) else { return nil }
      return planners.pages.plan(scopes, in: replica, joined: joined)
    }
  }

  // One transaction of a pull answer: a sample, a pause or an epoch, or the chunks of one page or of several (`PullSteps`);
  // nil once its replica is not active or not of `account` (§7.12). It reads the subscription set once (§7.9), checks each
  // page against it, and stops after a step whose writes may move it, or that leaves covered entries to settle, whose
  // slices then come before the next page: the steps after that one are left unapplied, for the next transaction. Each
  // applied step answers its outcome, whether entries it covers are left to settle, and what it leaves to pull. A chunk
  // reads the journal only where it may end a scope, so one that ends none costs what its rows and entries do, whatever
  // acts are journaled.
  public func apply(_ steps: [PullStep], replica id: String, account: String?, subscribed: SubscriptionSet, instance: inout Instance,
                    timing: Timing, identities: IdentitySource)
    throws -> Written<(applied: [AppliedStep], replica: String)?> {
    try write(steps[0].transaction) { tx in
      guard try tx.activeReplica().utf8.elementsEqual(id.utf8), let meta = try tx.meta(of: id) else { return Planned(nil, ReplicaBatch()) }
      let pages = steps.contains { if case .page = $0 { true } else { false } }
      var reads = pages ? planners.lifecycle.reads(of: subscribed) : [:]
      var entries = EntrySelection(projectionTargets: pages)
      var journal = JournalSelection.unread
      for step in steps {
        reads.merge(planners.pages.reads(of: step)) { $0.union($1) }
        entries = entries.union(planners.pages.entries(of: step, in: meta))
        if planners.pages.journal(of: step, in: meta) == .whole { journal = .whole }
      }
      guard var replica = try tx.replica(id, reads: reads, entries: entries, journal: journal),
            replica.meta.account.map({ Array($0.utf8) }) == account.map({ Array($0.utf8) })
      else { return Planned(nil, ReplicaBatch()) }
      let set = pages ? Set(try planners.lifecycle.subscriptionSet(of: replica, subscribed)) : []
      let state = replica.meta.state
      var applied: [AppliedStep] = []
      for step in steps {
        let (known, written) = (replica.known, replica.batch.writes.count)
        let result = try planners.pages.apply(step, to: &replica, subscribed: set, instance: &instance, timing: timing, identities: identities)
        guard case .page(let page, _, let chunk) = step else {
          applied.append(AppliedStep(outcome: result.outcome, unsettled: result.unsettled))
          continue
        }
        applied.append(AppliedStep(outcome: result.outcome, unsettled: result.unsettled,
                                   next: planners.pages.next(after: page, chunk: chunk, result.outcome, knownBefore: known, in: replica)))
        if result.unsettled || replica.batch.writes[written...].contains(where: { planners.lifecycle.movesSubscriptionSet($0, readIn: state) }) {
          break
        }
      }
      return Planned((applied, replica.id), replica.batch)
    }
  }

  // One step of a pull answer in a transaction of its own, as a harness steps a pull: what the step did, nil once its
  // replica is not active or not of `account`.
  public func apply(_ step: PullStep, replica id: String, account: String?, subscribed: SubscriptionSet, instance: inout Instance,
                    timing: Timing, identities: IdentitySource) throws -> Written<AppliedStep?> {
    let written = try apply([step], replica: id, account: account, subscribed: subscribed, instance: &instance, timing: timing,
                            identities: identities)
    return Written(value: written.value?.applied.first, events: written.events, change: written.change)
  }

  // A live frame for `replica`, checked against the set as read and settling `count` covered entries; nil once it is not active (§7.12).
  public func apply(_ frame: LiveFrame, replica id: String, subscribed: SubscriptionSet, settling count: Int,
                    instance: Instance) throws -> Written<(outcome: FrameOutcome, unsettled: Bool, next: [ScopeRef])?> {
    try write(.liveFrame) { tx in
      let reads = planners.pages.reads(of: frame).merging(planners.lifecycle.reads(of: subscribed)) { $0.union($1) }
      var entries = planners.pages.entries(of: frame, settling: count)
      entries.projectionTargets = true
      guard try tx.activeReplica().utf8.elementsEqual(id.utf8),
            var replica = try tx.replica(id, reads: reads, entries: entries, journal: planners.pages.journal(of: frame)) else {
        return Planned(nil, ReplicaBatch())
      }
      let set = Set(try planners.lifecycle.subscriptionSet(of: replica, subscribed))
      let known = replica.known
      let applied = try planners.pages.apply(frame, to: &replica, subscribed: set, settling: count, instance: instance)
      let next = planners.pages.next(after: frame, applied.outcome, knownBefore: known, in: replica)
      return Planned((applied.outcome, applied.unsettled, next), replica.batch)
    }
  }

  // §7.5 step 2 one settling slice of `scope`: how many covered entries it resolved and whether any are left; nil once `replica` is not active.
  // Resolving an entry reads and writes nothing of the journal, so a slice leaves it unread, with the entries it names:
  // a slice costs what its entries do, whatever acts are journaled.
  public func settle(_ scope: ScopeRef, replica id: String, count: Int) throws -> Written<(resolved: Int, left: Bool)?> {
    try write(.settle) { tx in
      guard try tx.activeReplica().utf8.elementsEqual(id.utf8), let cursors = try tx.replica(id, entries: EntrySelection(), journal: .unread) else {
        return Planned(nil, ReplicaBatch())
      }
      let entries = planners.pages.entries(settling: scope, count: count, in: cursors)
      guard !entries.covered.isEmpty, var replica = try tx.replica(id, entries: entries, journal: .unread) else { return Planned((0, false), ReplicaBatch()) }
      let settled = try planners.pages.settle(scope, count: count, in: &replica)
      return Planned(settled, replica.batch)
    }
  }

  // §7.7 the puller's release of a joined scope whose pulls keep failing: true when it released what waited there; false
  // once `replica` is not active.
  public func releaseJoined(_ scope: ScopeRef, replica id: String) throws -> Written<Bool> {
    try write(.settle) { tx in
      guard try tx.activeReplica().utf8.elementsEqual(id.utf8) else { return Planned(false, ReplicaBatch()) }
      var replica = try loaded(id, in: tx)
      let released = try planners.pages.releaseJoined(scope, in: &replica)
      return Planned(released, replica.batch)
    }
  }

  // A scope known not found boots again; one known gone stays gone.
  public func subscribe(_ scope: ScopeRef) throws -> Written<SubscribeOutcome> {
    try onActive(.subscriptions) { replica in planners.lifecycle.subscribe(&replica, to: scope) }
  }

  // The active replica's subscription set, read in this transaction (§7.9): a closed tree's not-found goes first, then a
  // scope that left the set is forgotten, and acked entries outside it resolve. Answers the set, in the order the puller
  // pulls it. It reads the entries the set and its ends read, and plans again over every entry where a closed tree's
  // not-found asks whether any writes there.
  public func reconcile(_ subscribed: SubscriptionSet) throws -> Written<[ScopeRef]> {
    try write(.subscriptions) { tx in
      let active = try tx.activeReplica()
      let plan = { (entries: EntrySelection) throws -> Planned<[ScopeRef]> in
        var replica = try self.loaded(active, in: tx, reads: self.planners.lifecycle.reads(of: subscribed), entries: entries)
        try self.planners.lifecycle.forgetClosedTrees(&replica, opened: subscribed.opened)
        let set = try self.planners.lifecycle.subscriptionSet(of: replica, subscribed)
        try self.planners.lifecycle.reconcile(&replica, subscribed: Set(set))
        return Planned(set, replica.batch)
      }
      do {
        return try plan(planners.lifecycle.reconciledEntries)
      } catch is LoadShort {
        return try plan(.every)
      }
    }
  }

  // MARK: The replica lifecycle (§7.10, §7.11)

  public func reidentify(instance: inout Instance, identities: IdentitySource) throws -> Written<Void> {
    try onActive(.reidentify) { replica in try planners.lifecycle.reidentify(&replica, instance: &instance, identities: identities) }
  }

  public func changeEpoch(to epoch: String, instance: inout Instance, identities: IdentitySource) throws -> Written<Void> {
    try onActive(.epochChange) { replica in
      try planners.lifecycle.changeEpoch(to: epoch, in: &replica, instance: &instance, identities: identities)
    }
  }

  // The bound replica's account signed in again: true iff that cleared the pause a 401 set.
  public func reauthenticate() throws -> Written<Bool> {
    try onActive(.authResume) { replica in try planners.lifecycle.reauthenticate(&replica) }
  }

  public func beginSignIn(account: String) throws -> Written<Void> {
    try onDevice(.signInBegin, entries: EntrySelection()) { device in try planners.lifecycle.beginSignIn(&device, account: account) }
  }

  // What a sign-in asks of the signed-out work, one decision for each product of `holdsRecords`; it releases every held entry.
  public func signInWork(holdsRecords: [String: Bool]) throws -> Written<[SignedOutDecision]> {
    try onDevice(.signInAsk, deviceRows: planners.lifecycle.pendingRows) { device in
      try planners.lifecycle.signInWork(&device, holdsRecords: holdsRecords)
    }
  }

  public func cancelSignIn(account: String) throws -> Written<String> {
    try onDevice(.signInCancel, entries: EntrySelection()) { device in try planners.lifecycle.cancelSignIn(&device, account: account) }
  }

  // §7.10 the bind: complete when every due decision is answered, and each pin in `counted` still holds; else incomplete
  // with nothing more changed. Signed-out device rows join the account's, so it reads them all.
  public func signIn(account: String, holdsRecords: [String: Bool], decisions: [String: LineageAnswer],
                     counted: [String: [String]], identities: IdentitySource) throws -> Written<SignIn> {
    try onDevice(.signInComplete, deviceRows: .every) { device in
      try planners.lifecycle.signIn(
        &device, account: account, holdsRecords: holdsRecords, decisions: decisions, counted: counted, identities: identities)
    }
  }

  // The corpus's sign-out step: the question, and with a choice whose pin holds, the finish.
  public func signOut(choice: SignOutChoice?, counted: [String]?, identities: IdentitySource) throws -> Written<SignOut> {
    try onDevice(choice == nil ? .signOutCount : .signOutFinish, deviceRows: planners.lifecycle.signOutRows) { device in
      try planners.lifecycle.signOut(&device, choice: choice, counted: counted, identities: identities)
    }
  }

  // After the bounded flush: the unsent entries counted; nil when the active replica is not bound to `account`.
  public func countUnsent(signingOut account: String) throws -> Written<SignOut?> {
    try onDevice(.signOutCount, deviceRows: planners.lifecycle.pendingRows) { device in
      try planners.lifecycle.countUnsent(&device, signingOut: account)
    }
  }

  // What `finishSignOut` would answer now, planned in a read: nothing of it is written.
  public func previewSignOut(account: String, choice: SignOutChoice, counted: [String]) throws -> SignOutFinish {
    try read { transaction in
      var device = try transaction.device(deviceRows: planners.lifecycle.pendingRows)
      return try planners.lifecycle.previewSignOut(&device, account: account, choice: choice, counted: counted)
    }
  }

  // Keep or Discard of `account`'s unsent entries, the confirmation having counted `counted`.
  public func finishSignOut(account: String, choice: SignOutChoice, counted: [String], identities: IdentitySource) throws -> Written<SignOutFinish> {
    try onDevice(.signOutFinish, deviceRows: planners.lifecycle.signOutRows) { device in
      try planners.lifecycle.finishSignOut(&device, account: account, choice: choice, counted: counted, identities: identities)
    }
  }

  // The corpus's discard of a dormant replica by its id.
  public func discardDormant(_ replica: String) throws -> Written<Void> {
    try onDevice(.discardDormant) { device in try planners.lifecycle.discardUnsent(replica, in: &device) }
  }

  // `account`'s dormant replica discarded; false when the device holds none.
  public func discardDormant(account: String) throws -> Written<Bool> {
    try onDevice(.discardDormant) { device in try planners.lifecycle.discardDormant(of: account, in: &device) }
  }

  // MARK: Reading

  // `replica`'s subscription set (§7.9), in order, and of it the scopes the replica pulls and follows live: none that
  // waits for its governing record's create. Nil when the store holds no such replica.
  public func subscriptions(of replica: String, _ subscribed: SubscriptionSet) throws -> (set: [ScopeRef], pulled: [ScopeRef])? {
    try read { tx in
      guard let loaded = try tx.replica(replica, reads: planners.lifecycle.reads(of: subscribed), journal: .unread) else { return nil }
      let set = try planners.lifecycle.subscriptionSet(of: loaded, subscribed)
      return (set, set.filter { planners.pages.pulls($0, in: loaded) })
    }
  }

  public func anonCount(of product: String, in replica: String) throws -> [String: Int] {
    try read { tx in planners.lifecycle.anonCount(of: product, in: try loaded(replica, in: tx, journal: .unread)) }
  }

  // MARK: The Action shapes

  func loaded(_ id: String, in tx: StoreTransaction, reads: [ScopeRef: RowSelection] = [:], entries: EntrySelection = .every,
              notices: Bool = false, deviceRows: DeviceRowSelection = DeviceRowSelection(),
              journal: JournalSelection = .whole) throws -> LoadedReplica {
    guard let replica = try tx.replica(id, reads: reads, entries: entries, notices: notices, deviceRows: deviceRows, journal: journal) else {
      throw StoreError.noReplica(id)
    }
    return replica
  }

  // A planner over the active replica, which reads no rows and no device rows: every entry and the whole journal, or what `entries` and
  // `journal` name; `notices` loads its notices.
  func onActive<Value>(_ tx: TxName, entries: EntrySelection = .every, notices: Bool = false, journal: JournalSelection = .whole,
                       _ plan: (inout LoadedReplica) throws -> Value) throws -> Written<Value> {
    try write(tx) { transaction in
      var replica = try loaded(try transaction.activeReplica(), in: transaction, entries: entries, notices: notices, journal: journal)
      let value = try plan(&replica)
      return Planned(value, replica.batch)
    }
  }

  // A planner over every replica of the device, which reads no rows: every entry, or what `entries` names of each outbox,
  // and what `deviceRows` names of each one's device rows.
  func onDevice<Value>(_ tx: TxName, entries: EntrySelection = .every, deviceRows: DeviceRowSelection = DeviceRowSelection(),
                       _ plan: (inout LoadedDevice) throws -> Value) throws -> Written<Value> {
    try write(tx) { transaction in
      var device = try transaction.device(entries: entries, deviceRows: deviceRows)
      let value = try plan(&device)
      return Planned(value, device.batch)
    }
  }
}

extension PushStep {
  var transaction: TxName {
    switch self {
    case .sample: .offset
    case .pauseAuth: .authPause
    case .reidentify: .reidentify
    case .halve, .refuseLocally: .localRefusal
    case .results: .results
    case .epoch: .epochChange
    }
  }
}

extension PullStep {
  var transaction: TxName {
    switch self {
    case .sample: .offset
    case .pauseAuth: .authPause
    case .epoch: .epochChange
    case .page: .pullPage
    }
  }
}
