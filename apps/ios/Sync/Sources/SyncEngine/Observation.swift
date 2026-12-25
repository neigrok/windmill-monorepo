import Observation
import SyncAPI
import SyncCore
import SyncObservation
import SyncReplica
import SyncStore
import Synchronization

// The observation pipeline (design §4.5). What the store's commits changed waits in the `ChangeLog` for one main-actor
// loop, whose every turn takes it all, reads what the live views owe in one transaction off the main actor, and shows it
// all in one stretch of the main actor: after a turn the views show the store at one moment, but for a view whose read
// fails. A records view is loaded whole once it is made, by a lane of first loads beside the loop, and again after a
// change that reaches its whole scope or the replicas themselves; any other change reads only the records of its type the
// change touched. The events of each commit go to every subscriber.

// MARK: - Publishing

final class Publisher: Sendable {
  struct State {
    var nextSubscriber = 0
    var subscribers: [Int: AsyncStream<EngineEvent>.Continuation] = [:]
    var taps: [@Sendable (EngineEvent) -> Void] = []
  }

  let state = Mutex(State())

  // Called inside the writer's turn, after the store published the change, so events keep commit order and a subscriber
  // told of one finds its change published.
  func publish(_ events: [EngineEvent]) {
    state.withLock { state in
      for event in events {
        for subscriber in state.subscribers.values { subscriber.yield(event) }
        for tap in state.taps { tap(event) }
      }
    }
  }

  // Every event from now on, handed over inside the writer's turn: a step-mode harness sees each one before the step
  // that published it returns.
  func tap(_ tap: @escaping @Sendable (EngineEvent) -> Void) {
    state.withLock { $0.taps.append(tap) }
  }

  func events() -> AsyncStream<EngineEvent> {
    let (stream, continuation) = AsyncStream<EngineEvent>.makeStream()
    let id = state.withLock { state in
      state.nextSubscriber += 1
      state.subscribers[state.nextSubscriber] = continuation
      return state.nextSubscriber
    }
    continuation.onTermination = { [weak self] _ in self?.state.withLock { $0.subscribers[id] = nil } }
    return stream
  }

  func finish() {
    let subscribers = state.withLock { state in
      defer { state.subscribers = [:] }
      return Array(state.subscribers.values)
    }
    for subscriber in subscribers { subscriber.finish() }
  }
}

// MARK: - The hub

@MainActor
final class ViewHub {
  struct Weak<View: AnyObject> {
    weak var view: View?
  }

  // A records view's read that failed is tried again after the first of these, and after the next each time it fails
  // again.
  static let retryMs: [Int64] = [100, 200, 400, 800, 1_600, 3_200]
  // How many of the records views asked for last the hub holds, so a UI that asks again without keeping its view (a
  // SwiftUI body) finds it live and loaded.
  static let heldRecent = 8

  let core: EngineCore
  var liveRecords: [RecordsView.Key: Weak<RecordsView>] = [:]
  // The records views asked for last, the most recent last.
  var recent: [RecordsView] = []
  // The lane of first loads, while a view waits for its first load.
  var firstLoads: Task<Void, Never>?
  // The retry of the records views' failed reads, while one is due.
  var retry: Task<Void, Never>?
  // A run of failed records reads is under way: its first failure reported `storage_read`, and no other reports, of any
  // view, until a read of a records view lands.
  var readsFailing = false
  // Keyed by the product's bytes, so products that differ only by canonical equivalence are two views.
  var liveNotices: [[UInt8]: Weak<NoticesView>] = [:]
  // How many stored notices did not decode when that count was last reported.
  var reportedUnread = 0
  var offersView: UndoOffers?
  var statusView: SyncStatus?
  // The last read of the status could not read whether a kept replica holds work.
  var keptWorkUnreadable = false
  var begun: UInt64 = 0
  var applied: UInt64 = 0
  var beginning: [(sequence: UInt64, continuation: CheckedContinuation<Void, Never>)] = []
  var settling: [(through: UInt64, continuation: CheckedContinuation<Void, Never>)] = []

  // Built beside the engine; each view is made on first use.
  nonisolated init(core: EngineCore) {
    self.core = core
  }

  // The one reader of the change log for the views: each turn ends before the next begins, so no view goes back in time.
  func run(_ wakes: AsyncStream<Void>) async {
    for await _ in wakes {
      let (through, change) = core.changes.take()
      begun = through
      let begins = beginning.filter { $0.sequence <= through }
      beginning.removeAll { $0.sequence <= through }
      for waiter in begins { waiter.continuation.resume() }
      await apply(change)
      applied = through
      let settled = settling.filter { $0.through <= through }
      settling.removeAll { $0.through <= through }
      for waiter in settled { waiter.continuation.resume() }
    }
    for waiter in beginning { waiter.continuation.resume() }
    for waiter in settling { waiter.continuation.resume() }
    beginning = []
    settling = []
  }

  // Returns once the hub has begun applying change `sequence`. The hub holds the main actor until its first load, so a
  // caller on the main actor runs again while that load is awaited, or once the change is applied.
  func begins(_ sequence: UInt64) async {
    guard begun < sequence else { return }
    await withCheckedContinuation { beginning.append((sequence, $0)) }
  }

  // Returns once every change up to `sequence` is applied.
  func applied(through sequence: UInt64) async {
    guard applied < sequence else { return }
    await withCheckedContinuation { settling.append((sequence, $0)) }
  }

  // Returns once every change published before the call is applied and no view waits for its first load, but for a view
  // waiting to retry a read that failed.
  func settle() async {
    while true {
      if let firstLoads {
        await firstLoads.value
        continue
      }
      let published = core.changes.published
      guard applied < published else { return }
      await applied(through: published)
    }
  }

  // One turn. Every records view owes `change` until a read of it lands: one not yet loaded owes it to its first load, and
  // one waiting to retry a read to the retry. The others, and the notices, the Undo offers and the status, are read in one
  // transaction if any of them may show something new, and what it read is shown at once. The views are pruned of released
  // ones before the read, so a view made again while it is awaited stays live; and the turn holds the views it reads for,
  // so one asked for again meanwhile is the same, not a newer one the turn would take back in time.
  func apply(_ change: StoreChange) async {
    liveRecords = liveRecords.filter { $0.value.view != nil }
    liveNotices = liveNotices.filter { $0.value.view != nil }
    let views = liveRecords.values.compactMap(\.view)
    for view in views { view.owed.merge(change) }

    let reading = views.filter { $0.latest != nil && !$0.waitsForRetry }
    let notices = liveNotices.values.compactMap(\.view)
    let turn = ViewTurn(change: change, records: reading.map { $0.beginRead() }, notices: notices.map(\.product),
                        hasOffers: offersView != nil, hasStatus: statusView != nil)
    guard turn.isDue(in: core) else { return }

    let read = await turn.read(core)
    land(read, of: turn, in: reading, notices)
  }

  // What one read of the store made of a turn, landed in one stretch of the main actor. Once a read of a records view
  // lands, a run of failed reads is over; the views whose reads failed go last, so the run they are in stays open.
  func land(_ read: ViewTurn.Read, of turn: ViewTurn, in views: [RecordsView], _ notices: [NoticesView]) {
    for (view, asked) in zip(views, turn.records) {
      switch read.records[asked.key] {
      case .success(let next)?:
        view.land(next)
        readsFailing = false
      case .failure?: continue
      case nil: view.land(nil)
      }
    }
    for view in notices {
      if let loaded = landed(read.notices[Array(view.product.utf8)]) { show(loaded, in: view) }
    }
    if let offersView, let offers = landed(read.offers), offers != offersView.offers { offersView.offers = offers }
    if let statusView, let status = landed(read.status) {
      statusView.apply(snapshot(status, keptWorkShown: statusView.keptWork))
    }

    for (view, asked) in zip(views, turn.records) {
      if case .failure(let error)? = read.records[asked.key] { fail(view, owing: asked.owed, error) }
    }
  }

  // What a read of a notices view, the Undo offers or the status landed. One that failed reports it as the engine's storage
  // read, and the view keeps what it shows until the next change.
  func landed<Value>(_ read: Result<Value, any Error>?) -> Value? {
    switch read {
    case .success(let value)?: return value
    case .failure(let error)?:
      core.reportStorage(error, operation: "storage_read")
      return nil
    case nil: return nil
    }
  }

  // The status a read makes, its kept work as the read found it. A kept replica that cannot be read keeps the kept work
  // the status showed, while the rest of the status moves on, and reports once until a read of it lands again.
  func snapshot(_ read: StatusRead, keptWorkShown shown: Bool) -> SyncStatus.Snapshot {
    var snapshot = read.snapshot
    switch read.keptWork {
    case .success(let kept):
      keptWorkUnreadable = false
      snapshot.keptWork = kept
    case .failure(let error):
      if !keptWorkUnreadable { core.telemetry.failure("sync_kept_work", kind: Self.failureKind(error)) }
      keptWorkUnreadable = true
      snapshot.keptWork = shown
    }
    return snapshot
  }

  // The lane of first loads, in a task of its own, so no refresh waits behind a first load and the first loads take one of
  // the store's readers at most: every view waiting is loaded in one transaction, and the views asked for meanwhile in the
  // next. What a view's first load read is shown by the turn it asks for, which reads what the view owes since and shows
  // it beside the others.
  func loadFirst() {
    guard firstLoads == nil, liveRecords.values.contains(where: { $0.view?.awaitsFirstLoad == true }) else { return }
    firstLoads = Task { [weak self] in
      while let hub = self {
        let views = hub.liveRecords.values.compactMap(\.view).filter(\.awaitsFirstLoad)
        guard !views.isEmpty else { break }

        let turn = ViewTurn(firstLoads: views.map { $0.beginRead() })
        let read = await turn.read(hub.core)
        hub.land(read, of: turn, in: views, [])
        hub.core.changes.nudge()
      }
      self?.firstLoads = nil
    }
  }

  // A read for `view` failed: it owes again what the read was to read, and waits for the retry, which is due after the
  // backoff of the reads the view failed in a row unless one is due already. At the retry every waiting view reads again,
  // one not loaded in the lane of first loads. The first failure of a run reports `storage_read` once for every view: a
  // store that fails every read fails each view the app holds, and the reads that fail after it, of this view or another,
  // report nothing more until a read of a records view lands.
  func fail(_ view: RecordsView, owing owed: StoreChange, _ error: any Error) {
    view.fail(owing: owed)
    if !readsFailing { core.telemetry.failure("storage_read", kind: Self.failureKind(error)) }
    readsFailing = true
    guard retry == nil else { return }
    let ms = Self.retryMs[min(view.failures, Self.retryMs.count) - 1]
    retry = Task { [weak self, sleeper = core.clock.sleeper] in
      try? await sleeper.sleep(for: .milliseconds(ms))
      guard let self else { return }
      retry = nil
      for view in liveRecords.values.compactMap(\.view) { view.waitsForRetry = false }
      loadFirst()
      core.changes.nudge()
    }
  }

  var undoOffers: UndoOffers {
    if let offersView { return offersView }
    let deviceNow = core.clock.wall.nowMs()
    let view = UndoOffers(offers: (try? core.storageRead { try UndoOffer.standing($0, deviceNow: deviceNow) }) ?? [])
    offersView = view
    return view
  }

  var status: SyncStatus {
    if let statusView { return statusView }
    let view = SyncStatus((try? core.storageRead { try StatusRead($0, core: core) }).map { snapshot($0, keptWorkShown: false) })
    statusView = view
    return view
  }

  // The live view of `key`, or one made `.loading`, which the lane of first loads loads. The last views asked for stay
  // held.
  func records(_ key: RecordsView.Key) -> RecordsView {
    let view = liveRecords[key]?.view ?? RecordsView(key: key)
    liveRecords[key] = Weak(view: view)
    recent.removeAll { $0 === view }
    recent.append(view)
    if recent.count > Self.heldRecent { recent.removeFirst() }
    loadFirst()
    return view
  }

  func notices(_ product: String) -> NoticesView {
    if let view = liveNotices[Array(product.utf8)]?.view { return view }
    let view = NoticesView(product: product, notices: [])
    if let loaded = try? core.storageRead({ try LoadedNotices($0, of: product) }) { show(loaded, in: view) }
    liveNotices[Array(product.utf8)] = Weak(view: view)
    return view
  }

  // A notices read lands in its view. The count of stored notices it could not decode reports `storage_read` as decode once it
  // changes to a new non-zero value, and stands as reported once queued for the sink (engine.md §7.6).
  func show(_ loaded: LoadedNotices, in view: NoticesView) {
    view.notices = loaded.notices
    view.unread = loaded.unread
    if loaded.unread == 0 { reportedUnread = 0 }
    guard loaded.unread > 0, loaded.unread != reportedUnread else { return }
    core.telemetry.failure("storage_read", kind: "decode", properties: ["reads_failed": String(min(loaded.unread, 1_000))])
    reportedUnread = loaded.unread
  }

  // A failed read as a report names it, which carries no message: the store's own kinds, a row that is no JSON as decode.
  nonisolated static func failureKind(_ error: any Error) -> String {
    Store.failureKind(error) ?? (error is JSONError ? "decode" : "unexpected")
  }
}

// MARK: - Views

// The records of one type of one scope, drawn or stored, as the store holds them after every applied change: the visible
// ones, every one or only those whose top-level ref field names an id (ER-12), or every record the view folds, visible
// or not. The view is `.loading` until its first load, read off the main actor, lands, and `.failed` while that load
// fails, which is read again after a backoff until it lands. A change then reads again only
// the records of its type it touched: a change to one the view does not list costs it one read of that record, and a
// change that touches none of its type costs it no read, but the one read of its scope's first pull all the scope's
// views share when the change may have moved it.
@MainActor @Observable
public final class RecordsView {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  struct Key: Hashable, Sendable {
    let scope: ScopeRef
    let listing: Listing

    // What the changes `owed` ask of the view whose latest read is `latest`, nil before its first, `firstPullComplete`
    // being its scope's first pull where they may have moved it: every record read again after a change to its whole
    // scope or to the replicas, and when the first pull moved, so it is never shown beside records read before it; else
    // the records of its type the changes touched; else nothing.
    func read(over latest: Snapshot?, owing owed: StoreChange, firstPullComplete: Bool?) -> Read? {
      guard let latest, !owed.replicas, !owed.scopes.contains(scope) else { return .whole }
      if let firstPullComplete, firstPullComplete != latest.firstPullComplete { return .whole }
      let touched: Set<RecordKey> = owed.records[scope]?.filter { $0.type.utf8.elementsEqual(listing.type.utf8) } ?? []
      return touched.isEmpty ? nil : .records(touched, over: latest)
    }
  }

  // A loaded view whose refresh fails keeps what it shows, and reads what it missed at the retry.
  public enum State: Sendable, Equatable {
    case loading
    case loaded(Snapshot)
    case failed
  }

  // The seat a list was read in: the replica, and whether it is signed out, which a sign-in changes in place.
  public struct Seat: Sendable, Equatable {
    let replica: String
    let isAnonymous: Bool

    public init(replica: String, isAnonymous: Bool) {
      self.replica = replica
      self.isAnonymous = isAnonymous
    }
  }

  // What a loaded view lists: its records in id-byte order, as the one-shot read of the same list returns them, and
  // whether the scope's first pull is complete (§7.9). It names the seat it was read in, so a list that reads the same for
  // the next account is another one, and the view tells of it: what else the UI reads of that account may have moved.
  public struct Snapshot: Sendable, Equatable {
    let seat: Seat
    public let records: [Record]
    public let firstPullComplete: Bool

    public init(seat: Seat, records: [Record], firstPullComplete: Bool) {
      self.seat = seat
      self.records = records
      self.firstPullComplete = firstPullComplete
    }

    // The record of `id`, found by its bytes, which order the records.
    public func record(_ id: RecordID) -> Record? {
      let index = position(of: id)
      return index < records.count && records[index].id == id ? records[index] : nil
    }

    // Where `id` is or would go: the first record whose id is not below it.
    func position(of id: RecordID) -> Int {
      var (low, high) = (0, records.count)
      while low < high {
        let middle = (low + high) / 2
        if records[middle].id < id { low = middle + 1 } else { high = middle }
      }
      return low
    }

    // The snapshot once the records `touched` were read again: each one `held`, which the list still holds, in its place
    // as read, the other touched ones gone, and the records between them as they were; nil when nothing shown changes.
    func updating(_ touched: Set<RecordKey>, to held: [RecordKey: Record]) -> Snapshot? {
      guard !touched.allSatisfy({ record($0.id) == held[$0] }) else { return nil }
      var next: [Record] = []
      next.reserveCapacity(records.count + held.count)
      var kept = 0
      for key in touched.sorted(by: { $0.id < $1.id }) {
        let index = position(of: key.id)
        next += records[kept..<index]
        if let record = held[key] { next.append(record) }
        kept = index < records.count && records[index].id == key.id ? index + 1 : index
      }
      next += records[kept...]
      return Snapshot(seat: seat, records: next, firstPullComplete: firstPullComplete)
    }
  }

  // A read a view needs: every record and the first pull, or the records of its type some changes touched, the others and
  // the first pull kept as its latest read has them.
  enum Read: Sendable, Equatable {
    case whole
    case records(Set<RecordKey>, over: Snapshot)
  }

  let key: Key
  public private(set) var state = State.loading
  // What the first load read, until the next turn shows it beside the other views.
  @ObservationIgnored var arrived: Snapshot?
  // What was applied since the view's read in flight, or its last read, began: its next read reads it again.
  @ObservationIgnored var owed = StoreChange()
  // The view's reads that failed in a row; after one, it reads nothing until the hub's retry.
  @ObservationIgnored var failures = 0
  @ObservationIgnored var waitsForRetry = false

  init(key: Key) {
    self.key = key
  }

  public var scope: ScopeRef { key.scope }
  public var type: String { key.listing.type }
  public var mode: ViewMode { key.listing.mode }

  // What the view shows, or its first load read.
  var latest: Snapshot? {
    if case .loaded(let shown) = state { return shown }
    return arrived
  }

  var awaitsFirstLoad: Bool { latest == nil && !waitsForRetry }

  // A read begins: it takes what the view owes, and the view owes afresh what is applied while it runs.
  func beginRead() -> ViewTurn.Records {
    defer { owed = StoreChange() }
    return ViewTurn.Records(key: key, latest: latest, isArriving: arrived != nil, owed: owed)
  }

  // A read for the view landed, `next` nil where its latest read stands. A first load waits for the turn that shows it
  // beside the other views.
  func land(_ next: Snapshot?) {
    failures = 0
    guard latest != nil else {
      arrived = next
      return
    }
    if let next = next ?? arrived { state = .loaded(next) }
    arrived = nil
  }

  // A read for the view failed: it owes again what the read was to read, and waits for the hub's retry; one with nothing
  // loaded shows it failed, and loads whole again.
  func fail(owing read: StoreChange) {
    var owing = read
    owing.merge(owed)
    owed = owing
    arrived = nil
    failures += 1
    waitsForRetry = true
    if case .loading = state { state = .failed }
  }
}

// The durable refusals of one product in the active replica (D-17) that the person has not dismissed, in the order they
// were written.
@MainActor @Observable
public final class NoticesView {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  public let product: String
  public internal(set) var notices: [Notice]
  // How many of the active replica's stored notices this build cannot decode, which `notices` passes over (engine.md §7.6).
  public internal(set) var unread = 0

  init(product: String, notices: [Notice]) {
    self.product = product
    self.notices = notices
  }
}

// The held gestures Undo can still remove (§7.3), each until its `releaseAt` on the device clock.
@MainActor @Observable
public final class UndoOffers {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  public internal(set) var offers: [UndoOffer]

  init(offers: [UndoOffer]) {
    self.offers = offers
  }
}

// What the person may need to know about sync: who is signed in, a pause waiting for re-authentication, an upgrade the
// server requires, a server that serves another registry (§2.4 One registry a product), the network and whether the server
// answers, the unsent entries (a sent one may already have landed), and an unfinished sign-in.
// `unansweredPushes` are the scopes of `failedPushes` whose last push got no answer the engine could read. `keptWork`
// says a replica left by a sign-out with Keep (§7.10) still holds an entry, pending device work or a refused save, which
// goes when its account signs in here again.
@MainActor @Observable
public final class SyncStatus {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  struct Snapshot: Sendable, Equatable {
    var account: String?
    var authPaused = false
    var upgradeRequired = false
    var registryStop: HelloStop?
    var online = true
    var unreachable = false
    var pendingSignIn: String?
    var ready = 0
    var sent = 0
    var failedPushes: [ScopeRef: Set<RecordKey>] = [:]
    var unansweredPushes: Set<ScopeRef> = []
    var keptWork = false

    static func == (lhs: Snapshot, rhs: Snapshot) -> Bool {
      lhs.account.map { Array($0.utf8) } == rhs.account.map { Array($0.utf8) } && lhs.authPaused == rhs.authPaused
        && lhs.upgradeRequired == rhs.upgradeRequired && lhs.registryStop == rhs.registryStop && lhs.online == rhs.online
        && lhs.unreachable == rhs.unreachable
        && lhs.pendingSignIn.map { Array($0.utf8) } == rhs.pendingSignIn.map { Array($0.utf8) } && lhs.ready == rhs.ready
        && lhs.sent == rhs.sent && lhs.failedPushes == rhs.failedPushes && lhs.unansweredPushes == rhs.unansweredPushes
        && lhs.keptWork == rhs.keptWork
    }
  }

  public private(set) var account: String?
  public private(set) var authPaused = false
  public private(set) var upgradeRequired = false
  // Why a hello stopped the whole store (§2.4 One registry a product), until one names its registry: nothing is sent or pulled
  // meanwhile, and commits queue as they do offline.
  public private(set) var registryStop: HelloStop?
  public private(set) var online = true
  // The server answered none of the engine's last requests: each ended with no answer, past its deadline or with a 5xx,
  // until the server is heard again, whatever the network says. The engine asks again on a backoff while it is not.
  public private(set) var unreachable = false
  public private(set) var pendingSignIn: String?
  public private(set) var ready = 0
  public private(set) var sent = 0
  public private(set) var failedPushes: [ScopeRef: Set<RecordKey>] = [:]
  public private(set) var unansweredPushes: Set<ScopeRef> = []
  public private(set) var keptWork = false

  // A store that cannot be read yet shows the defaults until the next change.
  init(_ snapshot: Snapshot?) {
    if let snapshot { apply(snapshot) }
  }

  // Windmill can be reached: the network is up and the server answers.
  public var reachable: Bool { online && !unreachable }

  var snapshot: Snapshot {
    Snapshot(account: account, authPaused: authPaused, upgradeRequired: upgradeRequired, registryStop: registryStop, online: online,
             unreachable: unreachable, pendingSignIn: pendingSignIn, ready: ready, sent: sent, failedPushes: failedPushes, unansweredPushes: unansweredPushes,
             keptWork: keptWork)
  }

  func apply(_ next: Snapshot) {
    guard next != snapshot else { return }
    account = next.account
    authPaused = next.authPaused
    upgradeRequired = next.upgradeRequired
    registryStop = next.registryStop
    online = next.online
    unreachable = next.unreachable
    pendingSignIn = next.pendingSignIn
    ready = next.ready
    sent = next.sent
    failedPushes = next.failedPushes
    unansweredPushes = next.unansweredPushes
    keptWork = next.keptWork
  }
}
