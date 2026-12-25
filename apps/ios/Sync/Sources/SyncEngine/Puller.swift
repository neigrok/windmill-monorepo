import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization

// §7.5 the puller: one per device, for the active replica. Each step applies one live frame from its queue, or pulls
// the scopes wanted in one request and records the answer as its ordered transactions (the offset sample, the epoch,
// then each page, a rows page chunk by chunk), each revalidating the replica it was asked for and the scope's place in
// the subscription set. Each trigger wants its own scopes: engine start, foreground, a live reconnect, the fallback
// timer and a sign-in, a sign-out or a re-identify of the active replica (§7.12) want every subscribed scope; a new
// subscription, and a frame that is not admitted (a live gap), want their own; a page that stops short of the head
// wants its scope again; a scope in doubt is pulled again as its re-pull backoff draws (§7.9). Steps are single-flight
// whoever runs them, so one pull is in flight at a time, a trigger meanwhile only marks its scopes, and a frame and a
// page never race on a cursor.

package enum PullerStep: Sendable, Hashable {
  // A queued frame: its scope, and its outcome, nil when it was dropped (its replica no longer active).
  case frame(ScopeRef, FrameOutcome?)
  // One request answered: each page's scope and outcome, in the answer's order.
  case pulled([PageReport])
  // Look again now: the replica changed while the request was being built or answered, or an answer handled as a 401
  // answered a token the account has replaced since.
  case again
  // Nothing to pull (nothing wanted, no replica that pulls, offline, the store held for its registry: §2.4 One registry
  // a product) and no fallback pull ahead, or the caller was cancelled before its turn: wait for a trigger.
  case idle
  // Nothing to pull now, in the foreground: wait for a trigger, or `ms` until the fallback pull.
  case fallback(ms: Int64)
  // Nothing to pull now, in the foreground: wait for a trigger, or `ms` until a re-pull (§7.9) due before the fallback.
  case repull(ms: Int64)
  // An answer handled as a 401 (§9.1), or no token for the account: wait for re-authentication's kick.
  case paused
  // 426: nothing more is pulled by this process.
  case stopped
  // A failure, or the pause a 503 asked for: wait for a kick or `ms`.
  case backoff(ms: Int64)
}

package struct PageReport: Sendable, Hashable {
  package let scope: ScopeRef
  package let outcome: PageOutcome

  package init(scope: ScopeRef, outcome: PageOutcome) {
    self.scope = scope
    self.outcome = outcome
  }
}

// The puller's transactions a failure names: a chunk of a pull's page, whole pages that shared one and then each landed
// alone, a live frame's own, and a settling slice after either.
enum PullTransaction: String, Sendable, Hashable {
  case pageChunk = "page_chunk"
  case pagePack = "page_pack"
  case frame
  case settle
}

// A failure of one of the puller's transactions, as `sync_pull` reports it and the request's outcome carries its kind:
// sqlite, storage, unloaded with the part of the replica its planner read that its load left out, or unexpected. Its
// site stays on the phone: no record, scope id or error text leaves it.
struct PullFailure: Error, Hashable {
  struct Site: Hashable {
    let scope: ScopeRef
    let transaction: PullTransaction
  }

  let site: Site
  let kind: String
  let unloaded: LoadedPart?

  init(_ error: any Error, at site: Site) {
    self.site = site
    kind = Store.failureKind(error) ?? "unexpected"
    if case .unloaded(let part)? = error as? StoreError { unloaded = part } else { unloaded = nil }
  }

  var properties: [String: String] {
    guard let unloaded else { return ["pull_step": site.transaction.rawValue] }
    return ["pull_step": site.transaction.rawValue, "unloaded_part": unloaded.telemetryLabel]
  }
}

// The failure last reported at each site of the active replica whose transaction has not landed since: one report per
// stuck run. A change of the active replica ends every run (`clear`).
struct StuckPulls {
  var reported: [PullFailure.Site: PullFailure] = [:]

  // Whether `failure` differs from the one last reported at its site, which holds it from now on.
  mutating func isNew(_ failure: PullFailure) -> Bool {
    reported.updateValue(failure, forKey: failure.site) != failure
  }

  // `transaction` of `scope` landed. A page landed whole repairs its scope, so it ends the scope's frame run too: a failed
  // frame is never tried again, its scope is pulled instead.
  mutating func landed(_ transaction: PullTransaction, of scope: ScopeRef) {
    reported[PullFailure.Site(scope: scope, transaction: transaction)] = nil
    guard transaction == .pageChunk else { return }
    reported[PullFailure.Site(scope: scope, transaction: .frame)] = nil
  }

  mutating func keep(_ scopes: Set<ScopeRef>) {
    reported = reported.filter { scopes.contains($0.key.scope) }
  }

  mutating func clear() {
    reported = [:]
  }
}

// §7.9 the scopes a pull brought to their head since this process started, the seat last changed or the engine was last
// told the app is in the foreground, each of which begins a generation (`clear`). A pull counts only in the generation it
// was asked in: one asked before a beginning and landing after it may miss what another device wrote meanwhile.
struct PulledWhole {
  // What a page at its scope's head comes to: the scope's first time in this generation, one more, or none, the page
  // having been asked in a generation before.
  enum Reached {
    case first, again, stale
  }

  private(set) var generation = 0
  private var scopes: Set<ScopeRef> = []

  mutating func reached(_ scope: ScopeRef, askedIn generation: Int) -> Reached {
    guard generation == self.generation else { return .stale }
    return scopes.insert(scope).inserted ? .first : .again
  }

  func holds(_ scope: ScopeRef) -> Bool {
    scopes.contains(scope)
  }

  mutating func clear() {
    generation += 1
    scopes = []
  }
}

// The scopes the puller is asked to pull next, which any thread adds to: every subscribed scope, or some. Beside them, the
// tree and overlay scopes that wait for their governing record's create (§7.9), or that a round is reading and may find
// waiting: while any is marked, an outbox change wakes the puller, which pulls each once it waits no more. A round marks
// its scopes before it reads the outbox, so a create's result landing while it reads is never missed.
package final class PullWants: Sendable {
  struct State {
    // A process starts wanting every subscribed scope.
    var all = true
    var scopes: Set<ScopeRef> = []
    var waiting: Set<ScopeRef> = []
  }

  let state = Mutex(State())

  package func all() {
    state.withLock { $0.all = true }
  }

  package func add(_ scopes: some Sequence<ScopeRef>) {
    state.withLock { $0.scopes.formUnion(scopes) }
  }

  package var isWaiting: Bool { state.withLock { !$0.waiting.isEmpty } }

  // Takes every want: whether every subscribed scope is wanted, and the scopes wanted, the waiting ones among them. The
  // waiting stay marked until the round has read them.
  package func take() -> (all: Bool, scopes: Set<ScopeRef>) {
    state.withLock { state in
      defer {
        state.all = false
        state.scopes = []
      }
      return (state.all, state.scopes.union(state.waiting))
    }
  }

  // A round's tree and overlay scopes, marked before it reads whether they wait.
  package func reading(_ scopes: some Sequence<ScopeRef>) {
    state.withLock { $0.waiting.formUnion(scopes.filter { $0.tree != nil }) }
  }

  // The round has read `scopes`: those in `waiting` stay marked, the rest are marked no more.
  package func read(_ scopes: some Sequence<ScopeRef>, waiting: some Sequence<ScopeRef>) {
    state.withLock { state in
      state.waiting.subtract(scopes)
      state.waiting.formUnion(waiting)
    }
  }
}

package actor Puller {
  // A transaction that stores a cursor settles the first entry it covers and slices the rest, so a chunk's hold is its rows' (§2.5).
  static let settledWithCursor = 1

  let core: EngineCore
  let transport: any SyncTransport
  let pages: PageApplier
  package nonisolated let turns = Turns()
  var frames: [(frame: LiveFrame, replica: String)] = []
  var backoff = Backoff()
  // The re-pulls a round took as due whose pull has not ended.
  var repulling: Set<ScopeRef> = []
  // The subscription set as the last round read it: a scope that joins it since is pulled, as a subscribe's is (§7.9).
  var joined: Set<ScopeRef> = []
  var kicksSeen: UInt64 = 0
  var serverAskEnd: Int64?
  var fallbackDue: Int64?
  // One report per unbroken doubt, after re-pulls reach the 30-second retry ceiling.
  var reportedDoubts: Set<ScopeRef> = []
  // Whether the last request was a batch, so a scope that holds joined predictions takes the next turn (§7.7).
  var batchPulledLast = false
  // Whether a pack's own failure has been reported: once a process.
  var packFailureReported = false

  init(core: EngineCore, transport: any SyncTransport) {
    self.core = core
    self.transport = transport
    pages = PageApplier(registry: core.registry)
  }

  package nonisolated var wake: Wake { core.wakes.puller }
  package nonisolated var wants: PullWants { core.pullWants }

  // The production driver: a kick ends any sleep early.
  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch await step() {
      case .frame, .pulled, .again: continue
      case .idle, .paused, .stopped: await wake.wait(past: seen)
      case .fallback(let ms), .repull(let ms), .backoff(let ms):
        await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // A live frame received for `replica`, applied by a later step in the order frames came.
  package func enqueue(_ frame: LiveFrame, for replica: String) {
    frames.append((frame, replica))
    wake.kick()
  }

  // One frame or one request, once the step in flight has ended. A round with nothing to pull in the foreground waits for
  // the fallback pull, or for a re-pull when that is due first; in the background it waits for a trigger, and a round
  // then takes the re-pulls already due (§7.9 Timers).
  package func step() async -> PullerStep {
    guard await turns.take() else { return .idle }
    defer { turns.pass() }
    guard frames.isEmpty else { return apply(frames.removeFirst()) }
    let pulled = await round()
    guard pulled == .idle, core.isForeground, !core.holdsRequests else { return pulled }
    let mono = now()
    if let repull = core.doubts.withLock(\.nextDue), repull < fallbackDue ?? .max { return .repull(ms: max(0, repull - mono)) }
    guard let fallbackDue else { return .idle }
    return .fallback(ms: max(0, fallbackDue - mono))
  }

  // MARK: Frames

  // §7.5 step 3: a frame's transaction, then its settling slices; it wants what it leaves to pull, and may wake the channel.
  func apply(_ queued: (frame: LiveFrame, replica: String)) -> PullerStep {
    guard let scope = queued.frame.scope else { return .again }
    do {
      let applied = try core.timedWrite(reportsStorage: false) { store, instance in
        try store.apply(queued.frame, replica: queued.replica, subscribed: core.subscriptions(), settling: Self.settledWithCursor,
                        instance: instance)
      }.value
      guard let applied else { return .frame(scope, nil) }
      core.stuckPulls.withLock { $0.landed(.frame, of: scope) }
      if applied.unsettled { _ = try settle(scope, in: queued.replica) }
      wants.add(applied.next)
      if applied.outcome == .ignored { core.doubts.withLock { $0.end(scope, at: now(), random: core.random) } }
      let brought = applied.next.contains { $0 != scope }
      if brought || [.gone, .notFound, .ignored, .paused, .outside].contains(applied.outcome) { core.wakes.live.kick() }
      return .frame(scope, applied.outcome)
    } catch {
      _ = reported(error, in: .frame, of: scope)
      wants.add([scope])
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
  }

  // A failure of `transaction` of `scope`, reported as `sync_pull` once per stuck run: one like the failure last reported
  // at its site files nothing until that transaction lands. It goes on as a `PullFailure`, which reports nothing more.
  func reported(_ error: any Error, in transaction: PullTransaction, of scope: ScopeRef) -> any Error {
    if let failure = error as? PullFailure { return failure }
    let failure = PullFailure(error, at: PullFailure.Site(scope: scope, transaction: transaction))
    guard core.stuckPulls.withLock({ $0.isNew(failure) }) else { return failure }
    core.telemetry.failure("sync_pull", kind: failure.kind, properties: failure.properties)
    return failure
  }

  // Pages that failed a transaction together each landed alone: a failure of their pack's own, an engine bug, reported as
  // `sync_pull` once a process.
  func reportPackFailure(_ failure: PullFailure) {
    guard !packFailureReported else { return }
    packFailureReported = true
    core.telemetry.failure("sync_pull", kind: failure.kind, properties: failure.properties)
  }

  // MARK: One request

  // One request: its scopes, the wanted ones of the subscription set in its order, less those that wait for their
  // governing record's create, which stay wanted and marked; a round left with none sends nothing. The re-pulls due are
  // wanted from then on, and a scope that joined the set since the last round is wanted. The subscription set is
  // reconciled first, so an entry acked in a scope no longer followed resolves (§7.9). The wants are taken after the
  // set is read, and a subscribe opens its scope before it wants it, so a scope wanted is in the set, and a subscribe
  // that lands later leaves its want for the next round.
  func round() async -> PullerStep {
    let mono = now()
    if wake.kicks != kicksSeen {
      kicksSeen = wake.kicks
      backoff.reset()
    }
    guard !core.upgradeRequired else { return .stopped }
    guard !core.holdsRequests else { return .idle }
    if core.isForeground, let fallbackDue, mono >= fallbackDue {
      self.fallbackDue = nil
      wants.all()
    }
    let due = core.doubts.withLock { $0.due(by: mono) }
    wants.add(due)
    repulling.formUnion(due)
    if let serverAskEnd, serverAskEnd > mono { return .backoff(ms: serverAskEnd - mono) }
    guard core.connectivity.isOnline else { return .idle }
    var taken: [ScopeRef] = []
    var requestStart: Int64?
    let generation = core.pulledWhole.withLock(\.generation)
    do {
      guard let meta = try core.seat() else { return .idle }
      var token: SessionToken?
      if meta.state == .bound {
        guard !meta.authPaused, let account = meta.account else { return .paused }
        guard let found = core.tokens.token(for: account) else { return try core.pauseAuth(meta.replica, sentUnder: nil) ? .paused : .again }
        token = found
      }
      let set = try core.reconcileSubscriptions()
      let stillExhausted = core.doubts.withLock { doubts in
        doubts.keep(Set(set))
        return set.filter { doubts.inDoubt($0) && doubts.k($0) >= 6 }
      }
      reportedDoubts.formIntersection(stillExhausted)
      repulling.formIntersection(set)
      wants.add(Set(set).subtracting(joined))
      joined = Set(set)
      core.stuckPulls.withLock { $0.keep(joined) }
      let wanted = wants.take()
      taken = wanted.all ? set : set.filter(wanted.scopes.contains)
      if wanted.all { fallbackDue = set.isEmpty ? nil : mono + Constants.pullFallbackMs }
      wants.reading(taken)
      guard let planned = try core.storageOperation({
        try core.store.pullPlan(taken, replica: meta.replica, joined: .apart(turn: batchPulledLast))
      }) else {
        wants.add(taken)
        return .again
      }
      wants.add(planned.later)
      wants.read(wanted.scopes.union(taken), waiting: planned.waiting)
      guard let request = planned.request else { return .idle }
      batchPulledLast = !planned.joinedAlone
      let send = core.clock.wall.reading()
      requestStart = send.mono
      let exchange = await core.answered(operation: "sync_pull") { [transport, token] in await transport.pull(request, token: token) }
      let next = try record(exchange.reply, to: request, for: meta, askedIn: generation, under: token,
                            timing: Timing(send: send, recv: core.clock.wall.reading()))
      core.outcome("sync_pull_outcome", reply: exchange.reply, since: send.mono, failureKind: exchange.failureKind)
      return next
    } catch {
      if let requestStart { core.failedOutcome("sync_pull_outcome", error: error, since: requestStart) }
      wants.add(taken)
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
  }

  // §7.5 steps 1–2: the answer's transactions in order, each page's settling slices after its last chunk; a 401 pauses (§9.1).
  // A scope it brings to its head counts as pulled whole (§7.9) in the generation the request was asked in alone.
  func record(_ reply: Reply<PullResponse>, to request: PullRequest, for meta: ReplicaMeta, askedIn generation: Int,
              under token: SessionToken?, timing: Timing) throws -> PullerStep {
    let scopes = request.scopes.map(\.scope)
    defer { endRepulls(scopes) }
    guard case .answered(let answer) = reply else {
      wants.add(scopes)
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
    defer { core.wakes.live.kick() }
    var replica = meta.replica
    var reports: [PageReport] = []
    var steps = pages.steps(for: answer, to: request, account: meta.account)
    // A pack that failed, while its pages go again apart: its failure and the pages still to land.
    var failedPack: (failure: PullFailure, left: Int)?
    while let transaction = steps.nextTransaction(sizes: core.slices.withLock { $0 }, settles: Self.settledWithCursor) {
      if transaction == [.pauseAuth] {
        wants.add(scopes)
        return try unauthenticated(replica, under: token)
      }
      let asked = replica
      let chunkOf: ScopeRef? = if case .page(let page, _, _) = transaction[0] { page.scope } else { nil }
      let written: (value: (applied: [AppliedStep], replica: String)?, held: Duration)
      do {
        written = try core.timedWrite(reportsStorage: chunkOf == nil) { store, instance in
          try store.apply(transaction, replica: asked, account: meta.account, subscribed: core.subscriptions(), instance: &instance,
                          timing: timing, identities: core.identities)
        }
      } catch {
        guard let chunkOf else { throw error }
        guard transaction.count > 1 else { throw reported(error, in: .pageChunk, of: chunkOf) }
        // Pages that failed a transaction together go again apart, so those ahead of the failing one land and it fails
        // and reports as a page alone does; where every one lands, the failure was the pack's own.
        failedPack = (PullFailure(error, at: PullFailure.Site(scope: chunkOf, transaction: .pagePack)), transaction.count)
        steps.retryApart(transaction)
        continue
      }
      let (applied, held) = written
      guard let applied else { return .again }
      replica = applied.replica
      if let pack = failedPack {
        failedPack = pack.left > 1 ? (pack.failure, pack.left - 1) : nil
        if failedPack == nil { reportPackFailure(pack.failure) }
      }
      steps.putBack(transaction.dropFirst(applied.applied.count))
      // §7.5 step 1: an epoch the replica did not hold wakes the sender, for a slot that waited for one and for the
      // entries an epoch change returned to ready.
      if case .epoch(let epoch) = transaction[0], meta.serverEpoch?.utf8.elementsEqual(epoch.utf8) != true { core.wakes.sender.kick() }
      core.slices.withLock { $0.record(transaction, applied: applied.applied, held: held) }
      let chunks = zip(transaction, applied.applied).compactMap { step, result -> (page: PullPage, chunk: PageChunk, result: AppliedStep)? in
        guard case .page(let page, _, let chunk) = step else { return nil }
        return (page, chunk, result)
      }
      for (page, chunk, result) in chunks {
        wants.add(result.next)
        guard let outcome = result.outcome else { continue }
        core.stuckPulls.withLock { $0.landed(.pageChunk, of: page.scope) }
        core.pullFaults.withLock { $0.ended(page.scope) }
        if !chunk.isLast { steps.skipRest(of: page.scope) }
        reports.append(PageReport(scope: page.scope, outcome: outcome))
        doubt(page, outcome)
        if result.unsettled, try !settle(page.scope, in: replica) { return .again }
        // The views hear of a scope newly at its head, which no row of the store holds; a page that stops short, ends its
        // scope or lands outside the set does not count, nor one whose digest check reset its cursor. A page asked before a
        // beginning of the generation is pulled again, since that beginning's want of every scope may have gone to this
        // very round.
        if outcome == .applied, !result.next.contains(page.scope) {
          switch core.pulledWhole.withLock({ $0.reached(page.scope, askedIn: generation) }) {
          case .first: core.publish(\.pulledWhole)
          case .again: break
          case .stale: wants.add([page.scope])
          }
        }
      }
    }
    switch answer {
    case .ok:
      backoff.reset()
      return .pulled(reports)
    case .failed(let failure):
      wants.add(scopes)
      try releaseFaultedJoins(scopes, status: failure.status, in: replica)
      return next(after: failure)
    }
  }

  // §7.7: a failed pull of one scope extends its run of failures; a run due releases what waited on the scope's joined
  // projections in one transaction, reported once, and the sender goes. A release that did not commit keeps the run, so
  // the next failure tries again.
  func releaseFaultedJoins(_ scopes: [ScopeRef], status: Int, in replica: String) throws {
    guard let due = core.pullFaults.withLock({ $0.failed(scopes, status: status, at: now()) }) else { return }
    let released = try core.write { store, _ in try store.releaseJoined(due, replica: replica) }
    core.pullFaults.withLock { $0.ended(due) }
    guard released else { return }
    core.telemetry.failure("sync_joined", kind: "pull_fault", properties: ["scope_kind": due.telemetryKind])
    core.wakes.sender.kick()
  }

  // §7.5 step 2 the settling slices after `scope`'s cursor is stored, until none is left; false once `replica` is gone. A
  // slice that fails is reported as the settle's.
  func settle(_ scope: ScopeRef, in replica: String) throws -> Bool {
    do {
      while true {
        let count = core.slices.withLock { $0.size(.settle) }
        let (settled, held) = try core.timedWrite(reportsStorage: false) { store, _ in
          try store.settle(scope, replica: replica, count: count)
        }
        guard let settled else { return false }
        core.slices.withLock { $0.record(.settle, took: settled.resolved, held: held) }
        guard settled.left else {
          core.stuckPulls.withLock { $0.landed(.settle, of: scope) }
          return true
        }
      }
    } catch {
      throw reported(error, in: .settle, of: scope)
    }
  }

  // §7.9: an ignored end puts its scope in doubt; an applied rows page ends the doubt.
  func doubt(_ page: PullPage, _ outcome: PageOutcome) {
    switch (outcome, page.body) {
    case (.ignored, _): core.doubts.withLock { $0.end(page.scope, at: now(), random: core.random) }
    case (.applied, .rows):
      core.doubts.withLock { $0.rows(page.scope, at: now()) }
      reportedDoubts.remove(page.scope)
    default: break
    }
  }

  // The re-pulls among `scopes` have ended: each scope still in doubt draws its next.
  func endRepulls(_ scopes: [ScopeRef]) {
    let ended = repulling.intersection(scopes)
    repulling.subtract(ended)
    let mono = now()
    let exhausted = core.doubts.withLock { doubts -> [ScopeRef] in
      for scope in ended.sorted() { doubts.repulled(scope, at: mono, random: core.random) }
      return ended.filter { doubts.inDoubt($0) && doubts.k($0) >= 6 }
    }
    for scope in exhausted where reportedDoubts.insert(scope).inserted {
      core.telemetry.failure("sync_doubt", kind: "backoff_exhausted", properties: ["scope_kind": scope.telemetryKind])
    }
  }

  // Design §6.3's puller column for an answer handled as a 401: it paused the replica, unless the token changed while the
  // pull was in flight, and the pull goes again under the new one. One to a signed-out pull, which pauses nothing, backs
  // off.
  func unauthenticated(_ replica: String, under token: SessionToken?) throws -> PullerStep {
    guard token != nil else { return .backoff(ms: nextBackoff(floorMs: 0)) }
    return try core.pauseAuth(replica, sentUnder: token) ? .paused : .again
  }

  // The puller column's other failures: the server's 426 stops; a 503 pauses every pull for its `retryAfterMs`, a pause
  // no kick cuts short, and backs off no less; anything else backs off.
  func next(after failure: HTTPFailure) -> PullerStep {
    if failure.requiresUpgrade {
      core.requireUpgrade()
      return .stopped
    }
    switch failure.status {
    case 503:
      let asked = failure.retryAfterMs ?? 0
      serverAskEnd = now() + asked
      return .backoff(ms: nextBackoff(floorMs: asked))
    default:
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
  }

  func nextBackoff(floorMs: Int64) -> Int64 {
    backoff.next(ceilingMs: core.backoffCeilingMs(), floorMs: floorMs, random: core.random)
  }

  func now() -> Int64 {
    core.clock.wall.reading().mono
  }
}

extension LoadedPart {
  // The part as a failure's `unloaded_part` names it.
  var telemetryLabel: String {
    switch self {
    case .rows: "rows"
    case .spentIds: "spent_ids"
    case .entries: "entries"
    case .notices: "notices"
    case .deviceRows: "device_rows"
    case .journal: "journal"
    }
  }
}

extension ScopeRef {
  // The scope's kind as a failure's `scope_kind` names it; a device scope is never pulled.
  var telemetryKind: String {
    switch kind {
    case .product: "product"
    case .tree: "tree"
    case .overlay: "overlay"
    case .device: "unknown"
    }
  }
}
