import SyncAPI
import SyncCore
import SyncReplica
import SyncStore

// One turn of the views (design §4.5): what they owe, and the one transaction that reads it. The transaction is pinned
// to one moment of the store, and the change log then says what that moment may hold beyond the changes the views took.
// So whatever may differ from what a view shows is read at that moment, whichever commit changed it.
struct ViewTurn: Sendable {
  // A records view, what it shows or its first load read, nil for that load itself, and the changes it owes.
  struct Records: Sendable {
    let key: RecordsView.Key
    let latest: RecordsView.Snapshot?
    let isArriving: Bool
    let owed: StoreChange

    // Whether the view may show something new for what it owes. A first load that arrived is shown only beside a read,
    // which finds what the store holds since.
    func isDue(in core: EngineCore) -> Bool {
      isArriving || core.movesFirstPulls(owed) || key.read(over: latest, owing: owed, firstPullComplete: nil) != nil
    }
  }

  // What the read made of each part of the turn it reached, each failed or not by itself: a records view's next snapshot,
  // nil when it is the latest one already, a product's notices by its bytes, the Undo offers and the status.
  struct Read: Sendable {
    var records: [RecordsView.Key: Result<RecordsView.Snapshot?, any Error>] = [:]
    var notices: [[UInt8]: Result<LoadedNotices, any Error>] = [:]
    var offers: Result<[UndoOffer], any Error>?
    var status: Result<StatusRead, any Error>?
  }

  let change: StoreChange
  let records: [Records]
  let notices: [String]
  let hasOffers: Bool
  let hasStatus: Bool

  // The first loads of some records views.
  init(firstLoads records: [Records]) {
    self.init(change: StoreChange(), records: records, notices: [], hasOffers: false, hasStatus: false)
  }

  init(change: StoreChange, records: [Records], notices: [String], hasOffers: Bool, hasStatus: Bool) {
    self.change = change
    self.records = records
    self.notices = notices
    self.hasOffers = hasOffers
    self.hasStatus = hasStatus
  }

  func isDue(in core: EngineCore) -> Bool {
    records.contains { $0.isDue(in: core) } || !notices.isEmpty && change.reachesNotices || hasOffers && change.reachesOffers
      || hasStatus && change.reachesStatus
  }

  // Off the main actor. A transaction that fails as a whole fails each part that was due.
  @concurrent func read(_ core: EngineCore) async -> Read {
    do {
      return try core.store.read { tx in try read(tx, core) }
    } catch {
      var failed = Read()
      for view in records where view.isDue(in: core) { failed.records[view.key] = .failure(error) }
      if change.reachesNotices { for product in notices { failed.notices[Array(product.utf8)] = .failure(error) } }
      if hasOffers, change.reachesOffers { failed.offers = .failure(error) }
      if hasStatus, change.reachesStatus { failed.status = .failure(error) }
      return failed
    }
  }

  // The first read pins the moment, so the look ahead comes after it.
  func read(_ tx: StoreTransaction, _ core: EngineCore) throws -> Read {
    let active = try tx.activeReplica()
    let ahead = core.changes.lookAhead()
    let deviceNow = core.clock.wall.nowMs()
    lazy var firstPulls = Result {
      try tx.isolatingUnloadedReads { try core.firstPulls($0, of: Set(records.map(\.key.scope)), in: active) }
    }

    var read = Read()
    for view in records {
      do {
        var owed = view.owed
        owed.merge(ahead)
        let firstPullComplete = core.movesFirstPulls(owed) ? try firstPulls.get()[view.key.scope] : nil
        switch view.key.read(over: view.latest, owing: owed, firstPullComplete: firstPullComplete) {
        case nil: continue
        case .whole?:
          let isComplete = try firstPulls.get()[view.key.scope] == true
          let next = try tx.isolatingUnloadedReads { tx in
            let reader = try TransactionReader(tx, core: core, scope: view.key.scope, deviceNow: deviceNow)
            let seat = RecordsView.Seat(replica: reader.replica, isAnonymous: reader.isAnonymous)
            return RecordsView.Snapshot(seat: seat, records: try reader.records(view.key.listing), firstPullComplete: isComplete)
          }
          read.records[view.key] = .success(next == view.latest ? nil : next)
        case .records(let touched, let latest)?:
          let held = try tx.isolatingUnloadedReads { tx in
            try TransactionReader(tx, core: core, scope: view.key.scope, deviceNow: deviceNow).records(touched, in: view.key.listing)
          }
          read.records[view.key] = .success(latest.updating(touched, to: held))
        }
      } catch {
        read.records[view.key] = .failure(error)
      }
    }

    var change = change
    change.merge(ahead)
    if change.reachesNotices {
      for product in notices {
        read.notices[Array(product.utf8)] = Result { try tx.isolatingUnloadedReads { try LoadedNotices($0, of: product) } }
      }
    }
    if hasOffers, change.reachesOffers {
      read.offers = Result { try tx.isolatingUnloadedReads { try UndoOffer.standing($0, deviceNow: deviceNow) } }
    }
    if hasStatus, change.reachesStatus {
      read.status = Result { try tx.isolatingUnloadedReads { try StatusRead($0, core: core) } }
    }
    return read
  }
}

extension StoreChange {
  var reachesNotices: Bool { replicas || notices }
  var reachesOffers: Bool { replicas || outbox }
  var reachesStatus: Bool { replicas || outbox || status }
}

// MARK: - What the small views load

// A product's notices in the active replica, and how many of its stored notices do not decode.
struct LoadedNotices: Sendable {
  let notices: [Notice]
  let unread: Int

  init(_ tx: StoreTransaction, of product: String) throws {
    let replica = try tx.replica(tx.activeReplica(), entries: EntrySelection(), notices: true, deviceRows: false, journal: .unread)
    notices = replica?.notices(of: product) ?? []
    unread = replica?.unreadNotices.count ?? 0
  }
}

extension UndoOffer {
  // §7.3: a held gesture is offered for Undo while every entry of it is held and `releaseAt` is still ahead. Only the
  // gestures that hold a held entry are read, every entry of each.
  static func standing(_ tx: StoreTransaction, deviceNow: Int64) throws -> [UndoOffer] {
    let active = try tx.activeReplica()
    let outbox = try tx.replica(active, entries: EntrySelection(heldGestures: true), deviceRows: false, journal: .unread)?.heldGestures ?? []
    var offers: [UndoOffer] = []
    for entry in outbox where !offers.contains(where: { $0.id.utf8.elementsEqual(entry.gestureId.utf8) }) {
      let gesture = outbox.filter { $0.gestureId.utf8.elementsEqual(entry.gestureId.utf8) }
      guard gesture.allSatisfy({ $0.state == .held }), entry.releaseAt > deviceNow else { continue }
      offers.append(UndoOffer(id: entry.gestureId, scope: entry.scope, releaseAt: entry.releaseAt))
    }
    return offers
  }
}

// The status as one read of the store finds it, and apart from it whether a replica a sign-out kept holds work, which
// reads each kept replica and may fail where the rest does not.
struct StatusRead: Sendable {
  let snapshot: SyncStatus.Snapshot
  let keptWork: Result<Bool, any Error>

  // The active replica's counts come from the outbox's state index, and an entry is read only where its scope's last push
  // failed.
  init(_ tx: StoreTransaction, core: EngineCore) throws {
    guard let device = try tx.deviceMeta(), let meta = try tx.meta(of: device.active) else { throw StoreError.noDevice }
    let failed = core.failedPushScopes.withLock { $0[Array(meta.replica.utf8)] ?? [:] }
    var failedPushes: [ScopeRef: Set<RecordKey>] = [:]
    var unansweredPushes: Set<ScopeRef> = []
    let failing = failed.isEmpty ? nil
      : try tx.replica(device.active, entries: EntrySelection(scopes: Set(failed.keys)), deviceRows: false, journal: .unread)
    for scope in failed.keys {
      for entry in failing?.entries(in: scope) ?? [] where entry.state == .ready || entry.state == .sent {
        guard let failure = failed[entry.scope] else { continue }
        for effect in entry.effects() {
          failedPushes[effect.scope, default: []].formUnion(effect.deltas.map(\.key))
          if failure == .unanswered { unansweredPushes.insert(effect.scope) }
        }
      }
    }
    let tally = try tx.outboxTally(of: device.active)
    snapshot = SyncStatus.Snapshot(
      account: meta.state == .bound ? meta.account : nil, authPaused: meta.authPaused,
      upgradeRequired: core.upgradeRequired, registryStop: core.registryStop, online: core.connectivity.isOnline,
      unreachable: core.unreachable.load(ordering: .relaxed), pendingSignIn: device.meta.pendingSignIn,
      ready: tally.ready, sent: tally.sent, failedPushes: failedPushes, unansweredPushes: unansweredPushes)
    keptWork = Result {
      try tx.isolatingUnloadedReads { try DormantWork.all(in: $0, store: core.store) }.contains(where: \.keepsWork)
    }
  }
}
