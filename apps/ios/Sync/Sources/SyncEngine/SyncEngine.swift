import Foundation
import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization

public struct WriterTiming: Sendable {
  public enum Operation: String, Sendable { case commit, engine }
  public enum Outcome: String, Sendable { case success, failure }
  public let operation: Operation
  public let queue: Duration
  public let held: Duration
  public let outcome: Outcome
}

// Runs synchronously after writer release; observation is outside the measured hold.
public typealias WriterObserver = @Sendable (WriterTiming) -> Void

// The engine (design §5.3): the `Replica` products commit and read through, the loops that send, release, pull and
// follow live, and the views UI modules observe. Construction runs the start work that must precede the first frame;
// `start()` says hello and starts the loops.

public final class SyncEngine: Replica {
  // Whether the engine's storage boundary has already reported `error`: a store failure it classifies, or a commit
  // failure wrapping one. A product reports only what this leaves out.
  public static func reported(_ error: any Error) -> Bool {
    Store.failureKind(error) != nil || (error as? CommitFailure)?.alreadyReported == true
  }

  // A write that failed below the commit, as the commit's store failure; the storage boundary reported a store failure.
  static func storeFailure(_ error: any Error) -> CommitFailure {
    CommitFailure(.storeFailure, "\(error)", alreadyReported: Store.failureKind(error) != nil)
  }
  @TaskLocal package static var taskExecutor: (any TaskExecutor)?

  // iOS 18's Swift runtime crashes on a task created with a nil executor preference, so only a set one is passed.
  package static func task<Success: Sendable>(_ operation: sending @escaping () async -> Success) -> Task<Success, Never> {
    guard let taskExecutor else { return Task(operation: operation) }
    return Task(executorPreference: taskExecutor, operation: operation)
  }

  struct Loops {
    var tasks: [Task<Void, Never>] = []
    var started = false
  }

  let core: EngineCore
  let transport: any SyncTransport
  let hub: ViewHub
  package let sender: Sender
  package let releaser: Releaser
  package let puller: Puller
  package let live: LiveChannel
  package let sweeper: Sweeper
  package let prober: Prober
  let loops = Mutex(Loops())
  let holdingsByAccount = Mutex<[String: [String: HelloResponse.Holding]]>([:])

  public convenience init(config: EngineConfig, bindings: [any ProductBinding] = [], store: Store, transport: any SyncTransport,
                          tokens: any TokenStore, forkGuard: any ForkGuardStore, clock: EngineClock, random: any RandomSource,
                          connectivity: any Connectivity, telemetry: any Telemetry = NoopTelemetry(),
                          writerObserver: WriterObserver? = nil) throws {
    try self.init(config: config, bindings: bindings, store: store, transport: transport, tokens: tokens, forkGuard: forkGuard,
                  clock: clock, random: random, identities: Identities(random: random), connectivity: connectivity, telemetry: telemetry,
                  writerObserver: writerObserver)
  }

  // Construction runs engine start's first half (`EngineCore.launch`). `identities` mints every id and actor; the
  // transcript runner hands the corpus's queues. `tap` receives every event from the first transaction on, inside the
  // transaction's turn that published it.
  package init(config: EngineConfig, bindings: [any ProductBinding], store: Store, transport: any SyncTransport,
               tokens: any TokenStore, forkGuard: any ForkGuardStore, clock: EngineClock, random: any RandomSource,
               identities: any IdentitySource & Sendable, connectivity: any Connectivity,
               tap: (@Sendable (EngineEvent) -> Void)? = nil, telemetry: any Telemetry = NoopTelemetry(),
               writerObserver: WriterObserver? = nil) throws {
    let core = EngineCore(config: config, bindings: bindings, store: store, tokens: tokens, clock: clock, random: random,
                          identities: identities, connectivity: connectivity, telemetry: telemetry, writerObserver: writerObserver)
    if let tap { core.publisher.tap(tap) }
    // A record the store's open could not decode was left as it stands; only how many is reported, never what.
    if store.unreadAtOpen > 0 { telemetry.failure("storage_read", kind: "decode", properties: ["reads_failed": String(store.unreadAtOpen)]) }
    try core.launch(forkGuard: forkGuard)

    self.core = core
    self.transport = transport
    hub = ViewHub(core: core)
    sender = Sender(core: core, transport: transport)
    releaser = Releaser(core: core)
    puller = Puller(core: core, transport: transport)
    live = LiveChannel(core: core, transport: transport, puller: puller)
    sweeper = Sweeper(core: core)
    prober = Prober(core: core, transport: transport)
    let (hub, changes) = (hub, core.publisher.changes)
    loops.withLock { $0.tasks.append(Task { @MainActor in await hub.run(changes) }) }
    connectivity.onChange { [weak core] _ in
      core?.connectivityGeneration.withLock { $0 &+= 1 }
      core?.wakes.kickAll()
      core?.publish(\.status)
    }
  }

  deinit {
    loops.withLock { loops in
      for task in loops.tasks { task.cancel() }
    }
    core.publisher.finish()
  }

  // Engine start's network half (design §5.1): the hello, whose sample sets the offset and whose `minSchema` may require
  // an upgrade; a pending sign-in resumes with it, completing when no decision is due any more, and otherwise waits for
  // `resumeSignIn()`. Then every subscribed scope is wanted, and the loops start, once. In step mode (`drivesLoops`
  // false) the loops stay for the caller to step.
  public func start() async {
    if let pending = try? core.storageRead({ try $0.deviceMeta()?.meta.pendingSignIn }) {
      _ = try? await continueSignIn(as: pending)
    } else {
      _ = await hello(token: core.seatToken())
    }
    core.pullWants.all()
    guard core.config.drivesLoops else { return }
    let (sender, releaser, puller, live, sweeper, prober) = (sender, releaser, puller, live, sweeper, prober)
    loops.withLock { loops in
      guard !loops.started else { return }
      loops.started = true
      loops.tasks += [
        Task { await sender.run() }, Task { await releaser.run() }, Task { await puller.run() }, Task { await live.run() },
        Task { await sweeper.run() }, Task { await prober.run() },
      ]
    }
  }

  // §9.2 under `token`, or none: the answer's offset sample is recorded for the active replica (§10.4); an answer handled
  // as a 401 (§9.1: a 401, or a hello served as anyone but the active replica's account) pauses it while `token` is
  // still the account's; and a `minSchema` above the registry's version, or the server's 426, requires an upgrade.
  package func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    let reply = await core.hello(transport: transport, token: token)
    if case .answered(.ok(let hello)) = reply, let account = hello.servedAs, let holdings = hello.holdings {
      holdingsByAccount.withLock { $0[account] = holdings }
    }
    return reply
  }

  // §9.2 what the last hello served as `account` tallied of each product's headline records: empty before one answers.
  public func holdings(of account: String) -> [String: HelloResponse.Holding] {
    holdingsByAccount.withLock { $0[account] ?? [:] }
  }

  // MARK: Replica

  // §7.1 in one transaction: the body reads through a context over it, then the decided gesture commits; a nil gesture
  // writes nothing and ticks no clock. A committed gesture kicks the sender, and a held one the release timer. It throws
  // a `CommitFailure` as the context, the planner or the store raised it, any other error of the transaction as a store
  // failure, or the body's own error as the body threw it.
  public func commit<T>(_ scope: ScopeRef, _ body: (any CommitContext) throws -> (Gesture?, T)) throws
    -> (outcome: CommitOutcome?, value: T) {
    try commit(scope, planned: nil, body)
  }

  // The same, for a write `planned` under `activeBinding()` across awaits outside the transaction: a binding that no longer
  // stands throws `ReplicaChanged` before `body` runs, and nothing is written (§7.1 Ordered local acts, §7.12).
  public func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (Gesture?, T)) throws
    -> (outcome: CommitOutcome?, value: T) {
    let committed: (outcome: CommitOutcome?, value: T)
    do {
      committed = try core.write(operation: .commit) { store, instance in
        try core.check(planned)
        return try store.commit(in: scope, instance: instance, identities: core.identities) { [core, deviceNow = instance.deviceNow, actor = instance.actor.text] tx in
          let context = try TransactionReader(tx, core: core, scope: scope, deviceNow: deviceNow, actor: actor)
          defer { context.end() }
          let decided: (Gesture?, T)
          do {
            decided = try body(context)
          } catch {
            throw context.failure ?? BodyError(error: error)
          }
          try context.finish()
          return decided
        }
      }
    } catch let own as BodyError {
      throw own.error
    } catch let failure as CommitFailure {
      throw failure
    } catch let changed as ReplicaChanged {
      throw changed
    } catch {
      throw SyncEngine.storeFailure(error)
    }
    if case .committed(let receipt)? = committed.outcome {
      core.wakes.sender.kick()
      if receipt.releaseAt != nil { core.wakes.releaser.kick() }
    }
    return committed
  }

  public func commitAct<T>(_ prepare: (any ActContext) throws -> (ActRequest?, T),
                           segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    try commitAct(planned: nil, prepare, segment: segment)
  }

  // The same, for an act `planned` under `activeBinding()`: a binding that no longer stands throws `ReplicaChanged` before
  // `prepare` runs, and nothing of the act is written (§7.1 Ordered local acts).
  public func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T),
                           segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    let committed: (outcome: ActCommitOutcome?, value: T)
    do {
      committed = try core.write(operation: .commit) { store, instance in
        try core.check(planned)
        var newMints: Set<ScopeRef> = []
        return try store.commitAct(instance: instance, identities: core.identities, prepare: { [core] tx, staging in
          let context = try TransactionActContext(tx, core: core, instance: instance, staging: staging)
          defer { context.end() }
          let prepared: (ActRequest?, T)
          do { prepared = try prepare(context) }
          catch { throw context.failure ?? BodyError(error: error) }
          try context.finish()
          newMints = context.newMints
          return prepared
        }, segment: { [core] value, index, scope, tx in
          if newMints.contains(scope), let governing = core.registry.governingRecord(of: scope) {
            let reader = try TransactionReader(tx, core: core, scope: governing.scope, deviceNow: instance.deviceNow, actor: instance.actor.text)
            defer { reader.end() }
            guard try reader.drawn(governing.key.type, governing.key.id)?.life?.isAlive == true else {
              throw CommitFailure.malformed("an act must create the governing record before using identities in its new scope")
            }
          }
          let context = try TransactionReader(tx, core: core, scope: scope, deviceNow: instance.deviceNow, actor: instance.actor.text)
          defer { context.end() }
          let gesture: Gesture
          do { gesture = try segment(value, index, context) }
          catch { throw context.failure ?? BodyError(error: error) }
          try context.finish()
          return gesture
        })
      }
    } catch let own as BodyError { throw own.error }
    catch let failure as CommitFailure { throw failure }
    catch let changed as ReplicaChanged { throw changed }
    catch { throw SyncEngine.storeFailure(error) }
    if case .committed(let receipt)? = committed.outcome {
      core.wakes.sender.kick()
      if receipt.releaseAt != nil { core.wakes.releaser.kick() }
    }
    return committed
  }

  // An Undo's silent fold may leave sendable what the held gesture held back, so an Undo kicks the sender.
  public func cancelHeld(_ gestureId: String) throws -> Bool {
    let undone = try core.write { store, _ in try store.undo(gestureId) }
    if undone { core.wakes.sender.kick() }
    return undone
  }

  // MARK: Undo of an act (§7.3, K-3)

  // requestInverse(sourceActId, inverseSlots?): an act still wholly held is cancelled at once; otherwise its inverse slots
  // are reserved and projected, and the sender takes them from here. `slots` replace the stored recipes whole. A failure
  // of the transaction throws as a commit's does. Each request reports its outcome, never its ids.
  public func requestInverse(_ sourceActId: String, slots: [ActUndo.Segment]? = nil) throws -> InverseResult {
    let result: InverseResult
    do {
      result = try core.write(operation: .commit) { store, instance in
        try store.requestInverse(sourceActId, replacing: slots, instance: instance, identities: core.identities)
      }
    } catch {
      core.telemetry.event("sync_inverse", properties: ["outcome": "failed"])
      throw error as? CommitFailure ?? SyncEngine.storeFailure(error)
    }
    let outcome: String = switch result {
    case .cancelled, .settled: "ok"
    case .pending: "pending"
    case .unavailable: "unavailable"
    }
    core.telemetry.event("sync_inverse", properties: ["outcome": outcome])
    core.wakes.sender.kick()
    return result
  }

  public func readInverseResult(_ requestId: String) throws -> InverseResult {
    try core.storageOperation { try core.store.readInverseResult(requestId) }
  }

  // The product's stack no longer needs the act: its journal record goes once no unsettled request reads it.
  public func releaseReversibleAct(_ actId: String) throws -> Bool {
    try core.write { store, _ in try store.releaseReversibleAct(actId) }
  }

  public func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    try core.read(scope, body)
  }

  public func mintID(_ type: String) throws -> RecordID {
    try core.identities.mint(type, in: core.registry)
  }

  public func physNow() throws -> Int64 {
    try core.physNow()
  }

  // §7.12 the seat a multi-step write is planned under, handed back to `commit(_:planned:_:)` or `commitAct(planned:…)`.
  public func activeBinding() -> ActiveBinding {
    core.followedSeat.withLock { ActiveBinding(instance: core.instance, generation: $0.generation) }
  }

  // §7.12 the id of the replica commits, views, the sender and the puller act on, each change of it announced.

  public func activeReplica() throws -> String {
    try core.storageRead { try $0.activeReplica() }
  }

  // MARK: Observing (UI modules)

  // Each view is made `.loading` and loads off the main actor. Asking again for the same list answers the view already
  // live: one the UI holds, or one of the last views asked for, which the engine holds for a body that does not keep
  // its view. `visibleOnly` false lists every record of the type as the view folds it, visible or not, the list
  // `records(type, in:)` reads. A type of another scope throws malformed, as the one-shot read does.
  @MainActor public func records(_ scope: ScopeRef, _ type: String, _ mode: ViewMode = .drawn, visibleOnly: Bool = true) throws -> RecordsView {
    hub.records(RecordsView.Key(scope: scope, listing: try Listing(type, mode, visibleOnly: visibleOnly, in: scope, registry: core.registry)))
  }

  // ER-12: the records of `type` whose top-level ref `field` names `id`, the list `drawn(type, where:is:)` or
  // `stored(type, where:is:)` reads. A type of another scope, or a field that is no top-level ref of the type, throws
  // malformed, as that read does.
  @MainActor public func records(_ scope: ScopeRef, _ type: String, where field: String, is id: RecordID,
                                 _ mode: ViewMode = .drawn) throws -> RecordsView {
    let narrowing = Listing.Narrowing(field: field, id: id)
    return hub.records(RecordsView.Key(scope: scope, listing: try Listing(type, mode, where: narrowing, in: scope, registry: core.registry)))
  }

  @MainActor public func notices(_ product: String) -> NoticesView {
    hub.notices(product)
  }

  @MainActor public var undoOffers: UndoOffers { hub.undoOffers }
  @MainActor public var status: SyncStatus { hub.status }

  // The sequence of the last change committed to the store; a read begun after taking it sees that change.
  public var lastChange: UInt64 { core.publisher.lastChange }

  // §7.9 whether a pull asked since this engine started, the seat last changed and `foreground()` was last called brought
  // `scope` to its head: a copy stored before may hold what another device has changed since, which `firstPullComplete`
  // cannot tell. Answered from memory, so it never fails.
  public func pulledSinceStart(_ scope: ScopeRef) -> Bool {
    core.pulledWhole.withLock { $0.holds(scope) }
  }

  // Every event from now on, one stream per subscriber: terminal outcomes, telemetry and changes of the active replica.
  public func events() -> AsyncStream<EngineEvent> {
    core.publisher.events()
  }

  @discardableResult
  public func dismissNotice(_ id: String) throws -> Bool {
    try core.write { store, _ in try store.dismissNotice(id) }
  }

  // Returns once the views have applied every change committed before the call, and each view made before it has loaded,
  // but for a view waiting to retry a read that failed.
  package func settle() async {
    await hub.settle()
  }

  // MARK: Subscriptions (§7.9)

  // A tree or overlay scope followed beyond the products' own while a product holds it open: a scope known not found is
  // known no more, so its first pull boots it, and it is pulled at once and followed live. A scope known gone stays
  // gone, since its death is final (INV-13): the subscribe answers `.gone`, and nothing is pulled. A signed-out replica
  // follows only trees.
  @discardableResult
  public func subscribe(_ scope: ScopeRef) throws -> SubscribeOutcome {
    precondition(scope.tree != nil, "only tree and overlay scopes are subscribed by hand")
    let outcome = try core.write { store, _ in try store.subscribe(scope) }
    guard outcome == .subscribed else { return outcome }
    core.opened.withLock { opened in
      if !opened.contains(scope) { opened.append(scope) }
    }
    core.publish(\.firstPulls)
    if case .tree(let id) = scope.kind { core.pullWants.add([scope, .overlay(id)]) }
    else { core.pullWants.add([scope]) }
    core.wakes.puller.kick()
    core.wakes.live.kick()
    return outcome
  }

  // A scope that leaves the subscription set is forgotten, and its acked entries resolve.
  public func unsubscribe(_ scope: ScopeRef) throws {
    core.opened.withLock { $0.removeAll { $0 == scope } }
    try core.reconcileSubscriptions()
    core.wakes.live.kick()
  }

  // MARK: App lifecycle (§7.3)

  // Leaving the app: every held entry is released into the durable queue at once, so Undo is not offered again, and a
  // release kicks the sender (§7.3); the live socket closes and the pull timer stops until the app is back.
  public func leave() throws {
    core.lifecycleGeneration.withLock { generation in
      if core.isForeground { generation += 1; core.foreground.store(false, ordering: .relaxed) }
    }
    core.wakes.live.kick()
    if try core.write({ store, _ in try store.releaseAll() }) { core.wakes.sender.kick() }
  }

  // The leave flush: one drain, joined with the sender's loop; then the live socket is closed, unless the app came back
  // to the foreground while the flush ran and the socket it wants again is open.
  public func flushOnLeave() async {
    await sender.flushOnce()
    await live.closeInBackground()
  }

  // Back in the foreground: the sender goes again, every subscribed scope is pulled, and the live socket reopens. What
  // was pulled before counts no more (§7.9), another device having maybe written while the app was away, at every call:
  // the flag cannot tell, as a process launched into the background holds it from birth and a call made while away sets it.
  public func foreground() {
    core.lifecycleGeneration.withLock { generation in
      guard !core.isForeground else { return }
      generation += 1
      core.foreground.store(true, ordering: .relaxed)
    }
    core.pulledWhole.withLock { $0.clear() }
    core.pullWants.all()
    core.wakes.kickAll()
  }

  // MARK: The step-mode harness

  // One store Action as this instance, its changes and events published as the engine's own.
  package func write<Value>(_ action: (Store, inout Instance) throws -> Written<Value>) throws -> Value {
    try core.write(action)
  }

  // What `notices(product)` and `undoOffers` show, read from the store now rather than through the main-actor views.
  package func currentNotices(_ product: String) throws -> [Notice] {
    try core.storageRead { try ViewHub.loadNotices($0, of: product) }.notices
  }

  package func currentUndoOffers() throws -> [UndoOffer] {
    let deviceNow = core.clock.wall.nowMs()
    return try core.storageRead { try ViewHub.loadOffers($0, deviceNow: deviceNow) }
  }

  package var identities: any IdentitySource & Sendable { core.identities }

  // The scopes in doubt as they stand (§7.9).
  package var doubts: Doubts { core.doubts.withLock { $0 } }

  // The store's writer, as the engine's writes take it in turn (§2.5).
  package var writers: WriterLine { core.writers }

  // The sizes the engine's sliced steps take next (§2.5).
  package var slices: WriterSlices { core.slices.withLock { $0 } }
}

// MARK: - The core

// How a scope's last failed push ended: answered with a failure, or with no answer the engine could read — no network, a
// refused connection, a deadline, a reply that is not a push response.
enum PushFailure: Sendable { case answered, unanswered }

// What every part of the engine shares: the store, the session tokens, this instance's actor (D-2), the clocks, ids and
// randomness, connectivity, the app's foreground, the scopes opened by hand, those wanted pulled and those pulled whole
// since the start, the product bindings, every loop's wake-up, and the pipe to the views. Every write runs as this
// instance and is published in commit order.
final class EngineCore: Sendable {
  // The actor until the start transaction mints the instance's own; nothing is stamped with it.
  static let provisionalActor = try! Stamp.Actor("r_provisional")

  let config: EngineConfig
  let bindings: [any ProductBinding]
  let store: Store
  let tokens: any TokenStore
  let clock: EngineClock
  let random: any RandomSource
  let identities: any IdentitySource & Sendable
  let connectivity: any Connectivity
  let connectivityGeneration = Mutex(0)
  let lifecycleGeneration = Mutex(0)
  let telemetry: any Telemetry
  // The engine's own sync failures, a request's deadline and the live heartbeat, each filed once per outage.
  let diagnostics: TransportDiagnostics
  let publisher = Publisher()
  let wakes = Wakes()
  let pullWants = PullWants()
  // A re-authentication cleared the pause: the live channel's next step opens its socket at once, with `k` reset.
  let liveReopensAtOnce = Atomic(false)
  let liveReadiness = Mutex<LiveReadiness?>(nil)
  let seatTransitions = Mutex(0)
  let actor = Mutex(EngineCore.provisionalActor)
  let upgrade = Atomic(false)
  // The server answered none of the engine's last requests, as the status says (`SyncStatus.unreachable`).
  let unreachable = Atomic(false)
  let foreground = Atomic(true)
  let opened = Mutex<[ScopeRef]>([])
  let doubts = Mutex(Doubts())
  let pullFaults = Mutex(PullFaults())
  let stuckPulls = Mutex(StuckPulls())
  let pulledWhole = Mutex(PulledWhole())
  let failedPushScopes = Mutex<[[UInt8]: [ScopeRef: PushFailure]]>([:])
  let writers = WriterLine()
  let writerObserver: WriterObserver?
  let slices: Mutex<WriterSlices>
  // The thread inside a write, 0 when none: a write nested in one on the same thread (an engine call from a commit's
  // body) stops with a message instead of waiting on itself.
  let writingThread = Atomic<UInt64>(0)
  // §7.12 the active replica's row and account, and how many times they changed in this instance: what `activeBinding()`
  // answers. A store reuses a deleted replica's row, so the count, not the row, tells one seat from the next.
  static let instances = Atomic<Int64>(0)
  let instance = EngineCore.instances.wrappingAdd(1, ordering: .relaxed).newValue
  let followedSeat = Mutex<(active: ActiveSeat?, generation: Int64)>((nil, 0))

  init(config: EngineConfig, bindings: [any ProductBinding], store: Store, tokens: any TokenStore, clock: EngineClock,
       random: any RandomSource, identities: any IdentitySource & Sendable, connectivity: any Connectivity,
       telemetry: any Telemetry = NoopTelemetry(), writerObserver: WriterObserver? = nil) {
    self.config = config
    self.bindings = bindings
    self.store = store
    self.tokens = tokens
    self.clock = clock
    self.random = random
    self.identities = identities
    self.connectivity = connectivity
    self.writerObserver = writerObserver
    let telemetry: any Telemetry = telemetry is NoopTelemetry || telemetry is BoundedTelemetry ? telemetry : BoundedTelemetry(telemetry)
    self.telemetry = telemetry
    diagnostics = TransportDiagnostics(telemetry)
    slices = Mutex(WriterSlices(config.slicing))
    publisher.tap { event in
      switch event {
      case .digestMismatch(let kind, _):
        let kind = ["product", "tree", "overlay"].contains(kind) ? kind : "unknown"
        telemetry.failure("sync_digest", kind: "digest_mismatch", properties: ["scope_kind": kind])
      case .pushMalformed:
        telemetry.failure("sync_admission", kind: "malformed")
      case .orphanOriginGone:
        telemetry.failure("sync_refusal", kind: "orphan_origin_gone")
      case .inverseSettled(let applied, let skipped, let reason):
        telemetry.event("sync_inverse", properties: ["outcome": "settled", "applied": String(applied), "skipped": String(skipped),
                                                     "skip_reason": reason.rawValue])
      case .adoptionGaveUp(let targets):
        telemetry.event("sync_inverse", properties: ["outcome": "adopted", "given_up": String(targets)])
      case .ended, .activeReplicaChanged: break
      }
    }
  }

  var registry: Registry { store.registry }

  // One of the store's Actions, as this instance: its actor and the device clock now. Writes take the writer in the
  // order they asked for it, so a commit waiting while a pull's chunk holds it goes before the pull's next chunk
  // (§2.5). The actor is held for the whole transaction, so an actor a re-identify mints serves every later write, and
  // changes and events go out in commit order. A sign-in, a sign-out or a re-identify of the active replica ends every
  // doubt and every stuck pull, and wants every scope (§7.12). A write that renames or swaps the replicas, or changes
  // the seat, wakes the puller and the live channel, which then reconnects for the replica now active. A write that
  // changes the outbox while a scope waits for its governing record's create, or that touches a governing record and so
  // may change the subscription set, wakes both, which pull and follow the scopes that joined it (§7.9). One that takes
  // rows out of every view wakes the sweep.
  func write<Value>(operation: WriterTiming.Operation = .engine, _ action: (Store, inout Instance) throws -> Written<Value>) throws -> Value {
    try timedWrite(operation: operation, action).value
  }

  // The same, and how long it held the writer on the engine's clock, which sizes the next sliced step (§2.5). A store
  // failure reports `storage_write`, unless the caller reports its own (`reportsStorage` false).
  func timedWrite<Value>(operation: WriterTiming.Operation = .engine, reportsStorage: Bool = true,
                         _ action: (Store, inout Instance) throws -> Written<Value>) throws -> (value: Value, held: Duration) {
    var thread: UInt64 = 0
    pthread_threadid_np(nil, &thread)
    precondition(writingThread.load(ordering: .acquiring) != thread,
                 "an engine write inside another: a commit's body reads through its context and writes nothing")
    let queued = writerObserver.map { _ in ContinuousClock.now }
    writers.enter()
    let acquired = queued.map { _ in ContinuousClock.now }
    var outcome = WriterTiming.Outcome.failure
    defer {
      let completed = acquired.map { _ in ContinuousClock.now }
      writers.leave()
      if let writerObserver, let queued, let acquired, let completed {
        writerObserver(WriterTiming(operation: operation, queue: acquired - queued, held: completed - acquired, outcome: outcome))
      }
    }
    var written: (value: Value, change: StoreChange)?
    let held: Duration
    do {
      held = try clock.sleeper.measure {
        written = try actor.withLock { actor in
          writingThread.store(thread, ordering: .releasing)
          defer { writingThread.store(0, ordering: .releasing) }
          var instance = Instance(actor: actor, deviceNow: clock.wall.nowMs(), appVersion: config.appVersion)
          let written = try action(store, &instance)
          actor = instance.actor
          publisher.publish(written.change, written.events)
          return (written.value, written.change)
        }
      }
    } catch {
      if reportsStorage { reportStorage(error, operation: "storage_write") }
      throw error
    }
    let (value, change) = written!
    if change.seat || change.replicas { followSeat() }
    if change.seat {
      doubts.withLock { $0.clear() }
      pullFaults.withLock { $0.clear() }
      stuckPulls.withLock { $0.clear() }
      pulledWhole.withLock { $0.clear() }
      pullWants.all()
    }
    if change.replicas || change.seat || change.outbox && pullWants.isWaiting || touchesGoverningRecords(change) {
      wakes.puller.kick()
      wakes.live.kick()
    }
    if change.released { wakes.sweeper.kick() }
    outcome = .success
    return (value, held)
  }

  // After a write that may have moved the seat, still holding the writer: a new active replica or account counts one more,
  // and so does a seat the store could not read, which only refuses writes planned before it.
  func followSeat() {
    let active = try? storageRead { try $0.activeSeat() }
    followedSeat.withLock { seat in
      if active == nil || seat.active != active { seat = (active, seat.generation + 1) }
    }
  }

  // A write planned under `planned` lands only while it stands; checked holding the writer, so no seat change comes between
  // the check and the write (§7.1 Ordered local acts). The refusal is a `not-writable` commit, never a failure.
  func check(_ planned: ActiveBinding?) throws {
    guard let planned, planned != ActiveBinding(instance: instance, generation: followedSeat.withLock { $0.generation }) else { return }
    telemetry.event("sync_commit", properties: ["outcome": "refused", "code": CommitFailure.Kind.notWritable.rawValue])
    throw ReplicaChanged()
  }

  // A governing record changed, or a whole scope was swapped or forgotten, so the set may hold other trees now (§7.9).
  func touchesGoverningRecords(_ change: StoreChange) -> Bool {
    guard let governing = registry.governingType?.name else { return false }
    return !change.scopes.isEmpty || change.records.values.contains { $0.contains { $0.type.utf8.elementsEqual(governing.utf8) } }
  }

  // §7.9: a scope's first pull is complete once its cursor is booted, or while the subscription set does not hold it, so
  // it moves with a cursor, a known scope, the replica's state, the governing records and the scopes opened by hand.
  func movesFirstPulls(_ change: StoreChange) -> Bool {
    change.firstPulls || change.replicas || touchesGoverningRecords(change)
  }

  // Whether `scope`'s first pull is complete in `replica`, or the replica does not pull it (§7.9).
  func firstPullComplete(_ tx: StoreTransaction, of scope: ScopeRef, in replica: String) throws -> Bool {
    let lifecycle = ReplicaLifecycle(registry: registry)
    let subscriptions = subscriptions()
    guard let loaded = try tx.replica(replica, reads: lifecycle.reads(of: subscriptions), entries: EntrySelection(projectionTargets: true),
                                      journal: .unread) else {
      throw StoreError.noReplica(replica)
    }
    return lifecycle.firstPullComplete(scope, in: loaded, subscribed: Set(try lifecycle.subscriptionSet(of: loaded, subscriptions)))
  }

  // Deadlines abandon the request; a cancelled push can record a late reply until its deadline, while hello ends at once.
  func answered<Body: Sendable>(operation: String, method: String = "POST", abandonOnCancellation: Bool = false,
                               _ call: @escaping @Sendable () async -> Reply<Body>) async
    -> (reply: Reply<Body>, failureKind: String?) {
    guard !Task.isCancelled else { return (.unreachable, nil) }
    let invocation = TransportDiagnostics.Invocation()
    let start = clock.wall.reading().mono
    return await TransportDiagnostics.$invocation.withValue(invocation) {
      let race = RequestRace<Body>()
      let request = SyncEngine.task {
        guard !Task.isCancelled else { return race.settle(.stopped) }
        race.settle(.answered(await call()))
      }
      let deadline = SyncEngine.task { [sleeper = clock.sleeper] in
        do {
          try await sleeper.sleep(for: .milliseconds(Constants.requestTimeoutMs))
          race.settle(.timedOut)
        } catch {}
      }
      defer { request.cancel(); deadline.cancel() }
      let outcome = await withTaskCancellationHandler {
        await race.outcome()
      } onCancel: {
        if abandonOnCancellation {
          race.settle(.stopped)
          deadline.cancel()
        }
        request.cancel()
      }
      switch outcome {
      case .answered(let reply):
        if case .answered(.ok) = reply {
          diagnostics.succeeded(operation)
          pullFaults.withLock { $0.served(at: clock.wall.reading().mono) }
        }
        if !Task.isCancelled { heard(answered: reply.fromServer) }
        return (reply, invocation.kind.withLock { $0 })
      case .timedOut:
        if !Task.isCancelled {
          diagnostics.report(operation: operation, method: method, kind: "timeout",
                             durationMs: max(0, clock.wall.reading().mono - start))
          heard(answered: false)
        }
        return (.unreachable, invocation.kind.withLock { $0 })
      case .stopped: return (.unreachable, nil)
      }
    }
  }

  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    try storageRead { tx in
      let reader = try TransactionReader(tx, core: self, scope: scope, deviceNow: clock.wall.nowMs())
      defer { reader.end() }
      return try body(reader)
    }
  }

  func hello(transport: any SyncTransport, token: SessionToken?) async -> Reply<HelloResponse> {
    guard connectivity.isOnline, !Task.isCancelled else { return .unreachable }
    let before = try? seat()
    let send = clock.wall.reading()
    let reply = await answered(operation: "sync_hello", method: "GET", abandonOnCancellation: true) { [transport] in
      await transport.hello(token: token)
    }.reply
    guard !Task.isCancelled else { return .unreachable }
    let current = try? seat()
    guard before?.replica == current?.replica, before?.account == current?.account, before?.state == current?.state else { return .unreachable }
    if let account = before?.account, tokens.token(for: account) != token { return .unreachable }
    let timing = Timing(send: send, recv: clock.wall.reading())
    guard case .answered(let answer) = reply else { return reply }
    _ = try? write { store, _ in try store.hear(answer, timing: timing) }
    if let seat = try? seat(), answer.isUnauthenticated(for: seat.account) {
      _ = try? pauseAuth(seat.replica, sentUnder: token)
    }
    switch answer {
    case .ok(let hello):
      if hello.minSchema > registry.version { requireUpgrade() }
    case .failed(let failure): if failure.requiresUpgrade { requireUpgrade() }
    }
    return reply
  }


  struct LiveReadiness: Sendable {
    let replica: String
    let token: SessionToken
    let scopes: Set<ScopeRef>
    let connectivity: Int
    let lifecycle: Int
  }

  func freshness(_ scope: ScopeRef, meta: ReplicaMeta) -> SyncFreshness {
    guard seatTransitions.withLock({ $0 == 0 }), isForeground, connectivity.isOnline, !upgradeRequired,
          meta.state == .bound, !meta.authPaused, let account = meta.account,
          let live = liveReadiness.withLock({ $0 }), live.replica == meta.replica,
          live.token == tokens.token(for: account), live.scopes.contains(scope),
          live.connectivity == connectivityGeneration.withLock({ $0 }),
          live.lifecycle == lifecycleGeneration.withLock({ $0 }),
          !doubts.withLock({ $0.inDoubt(scope) }), !meta.offset.samples.isEmpty,
          let sample = meta.offset.clockReading else { return SyncFreshness() }
    let now = clock.wall.reading()
    guard !now.jumped(since: sample) else { return SyncFreshness() }
    return SyncFreshness(serverNow: meta.physNow(deviceNow: now.wall), live: true)
  }

  // The active replica's meta.
  func seat() throws -> ReplicaMeta? {
    try storageRead { tx in try tx.meta(of: tx.activeReplica()) }
  }

  // The token a hello of the seat goes under: its account's while the active replica is bound to it and not paused, and
  // none otherwise.
  func seatToken() -> SessionToken? {
    guard let seat = try? seat(), seat.state == .bound, !seat.authPaused, let account = seat.account else { return nil }
    return tokens.token(for: account)
  }

  // The central read/write boundaries report only storage failures, preserving product/body errors as thrown.
  func storageRead<T>(_ body: (StoreTransaction) throws -> T) throws -> T {
    try storageOperation { try store.read(body) }
  }

  func storageOperation<T>(_ body: () throws -> T) throws -> T {
    do { return try body() }
    catch {
      reportStorage(error, operation: "storage_read")
      throw error
    }
  }

  func reportStorage(_ error: any Error, operation: String) {
    if let kind = Store.failureKind(error) { telemetry.failure(operation, kind: kind) }
  }

  func outcome<Body: Sendable>(_ name: String, reply: Reply<Body>, since start: Int64, failureKind: String? = nil) {
    guard !Task.isCancelled else { return }
    let properties: [String: String]
    switch reply {
    case .answered(.ok): properties = ["outcome": "ok"]
    case .answered(.failed(let failure)):
      properties = ["outcome": "failed", "failure_kind": "http", "status": String(failure.status)]
    case .unreadable: properties = ["outcome": "failed", "failure_kind": failureKind ?? "decode"]
    case .unreachable: properties = ["outcome": "failed", "failure_kind": failureKind ?? "transport"]
    }
    telemetry.event(name, properties: properties, durationMs: max(0, clock.wall.reading().mono - start))
  }

  func failedOutcome(_ name: String, error: any Error, since start: Int64) {
    guard !Task.isCancelled else { return }
    let kind = (error as? PullFailure)?.kind ?? Store.failureKind(error) ?? "unexpected_admission"
    telemetry.event(name, properties: ["outcome": "failed", "failure_kind": kind],
                    durationMs: max(0, clock.wall.reading().mono - start))
    if kind == "unexpected_admission" { telemetry.failure("sync_admission", kind: kind) }
  }

  // §10.2: the device wall clock plus the active replica's offset.
  func physNow() throws -> Int64 {
    guard let meta = try seat() else { throw StoreError.noDevice }
    return meta.physNow(deviceNow: clock.wall.nowMs())
  }

  // §7.4: a 401 to a call made under `sent`, or no token to call under (`sent` nil), pauses the bound replica, and the
  // live socket closes; unless the account holds another token by now, which a re-authentication saved while the call
  // was in flight (design §4.4 rule 2). The token is read inside the write, so a re-authentication's own write follows
  // this one, or finds the token changed. True when the replica is paused.
  @discardableResult
  func pauseAuth(_ replica: String, sentUnder sent: SessionToken?) throws -> Bool {
    let paused = try write { store, _ in
      try store.write(.authPause) { tx in
        guard var loaded = try tx.replica(replica), let account = loaded.meta.account, tokens.token(for: account) == sent else {
          return Planned(false, ReplicaBatch())
        }
        loaded.update { $0.authPaused = true }
        return Planned(true, loaded.batch)
      }
    }
    if paused { wakes.live.kick() }
    return paused
  }

  // §7.9 "When a scope leaves the subscription set, its acked entries resolve": every scope outside the set is forgotten,
  // and every acked entry outside it resolves, since no pull will bring its row. The set is read inside the write, so a
  // scope subscribed meanwhile stays. It runs when a scope is closed, and at each pull round: a scope the last process
  // held open is not open in this one, and an entry may be acked in a scope no longer followed. Answers the set.
  @discardableResult
  func reconcileSubscriptions() throws -> [ScopeRef] {
    try write { store, _ in try store.reconcile(subscriptions()) }
  }

  // §7.9 the active replica's own subscription set: the products its build carries for its surface, the trees its
  // governing records hold alive, and the scopes opened by hand. A transaction reads it against the replica as it then
  // stands.
  func subscriptions() -> SubscriptionSet {
    .own(Subscriptions(products: config.products(of: registry), opened: opened.withLock { $0 }))
  }

  var isForeground: Bool { foreground.load(ordering: .relaxed) }

  // 426: nothing more is sent or pulled until the app is upgraded; the status says so.
  var upgradeRequired: Bool { upgrade.load(ordering: .relaxed) }

  func requireUpgrade() {
    upgrade.store(true, ordering: .relaxed)
    publish(\.status)
    wakes.live.kick()
  }

  // Whether the server answers, as the web engine's `connection` learns it: a request that ends with no answer, past its
  // deadline or with a 5xx marks it unreachable until the server is heard again, by an answer below 500, a 200 the engine
  // cannot read among them, or by the live socket opening or delivering a frame; a request stopped tells nothing. Each
  // change wakes the prober, which asks again while the server stays unreachable.
  func heard(answered: Bool) {
    let unreachableNow = !answered
    guard unreachable.exchange(unreachableNow, ordering: .relaxed) != unreachableNow else { return }
    publish(\.status)
    wakes.prober.kick()
  }

  // What the store does not hold changed: the status (connectivity, an upgrade required), the first pulls (the scopes
  // opened by hand), or the scopes pulled whole since the engine started.
  func publish(_ changed: WritableKeyPath<StoreChange, Bool>) {
    var change = StoreChange()
    change[keyPath: changed] = true
    publisher.publish(change, [])
  }

  // How a push of the request's scopes ended, for the status: nil when it was taken, or changed so the next push differs.
  func recordPushFailure(_ request: PushRequest, _ failure: PushFailure?) {
    let scopes = Set(request.intents.map(\.scope))
    let changed = failedPushScopes.withLock { failures in
      let id = Array(request.replica.utf8), before = failures[id] ?? [:]
      var next = before
      for scope in scopes { next[scope] = failure }
      guard next != before else { return false }
      failures[id] = next.isEmpty ? nil : next
      return true
    }
    if changed { publish(\.status) }
  }

  // A backoff's ceiling (§7.4): 30 s while any product's live hint holds, else 300 s; a hint that cannot be read does not
  // hold.
  func backoffCeilingMs() -> Int64 {
    guard let physNow = try? physNow() else { return Constants.backoffCeilingMs }
    let live = bindings.contains { binding in
      (try? read(.product(binding.product)) { try binding.liveHint($0, physNow: physNow) }) == true
    }
    return live ? Constants.backoffLiveCeilingMs : Constants.backoffCeilingMs
  }
}

// The first answer, deadline or cancellation settles the caller; late replies cannot settle it again.
final class RequestRace<Body: Sendable>: Sendable {
  enum Outcome: Sendable {
    case answered(Reply<Body>)
    case timedOut
    case stopped
  }

  struct State {
    var outcome: Outcome?
    var waiter: CheckedContinuation<Outcome, Never>?
  }

  let state = Mutex(State())

  func outcome() async -> Outcome {
    await withCheckedContinuation { continuation in
      let settled = state.withLock { state -> Outcome? in
        if state.outcome == nil { state.waiter = continuation }
        return state.outcome
      }
      if let settled { continuation.resume(returning: settled) }
    }
  }

  func settle(_ outcome: Outcome) {
    let waiter = state.withLock { state -> CheckedContinuation<Outcome, Never>? in
      guard state.outcome == nil else { return nil }
      state.outcome = outcome
      defer { state.waiter = nil }
      return state.waiter
    }
    waiter?.resume(returning: outcome)
  }
}

// MARK: - The release timer

package enum ReleaserStep: Sendable, Hashable {
  case again
  case idle
  case wait(ms: Int64)
}

// §7.3: sleeps until the earliest held `releaseAt`, reading the device clock again on waking, so a wall-clock jump
// neither loses a release nor fires one early. Each release kicks the sender.
package final class Releaser: Sendable {
  let core: EngineCore

  init(core: EngineCore) {
    self.core = core
  }

  package var wake: Wake { core.wakes.releaser }

  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch step() {
      case .again: continue
      case .idle: await wake.wait(past: seen)
      case .wait(let ms): await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // Releases every held entry that is due, or answers how long until the next one; a store that fails is tried again in
  // a second.
  package func step() -> ReleaserStep {
    do {
      let deviceNow = core.clock.wall.nowMs()
      let due = try core.storageRead { tx in try tx.nextRelease(of: tx.activeReplica()) }
      guard let due else { return .idle }
      guard due <= deviceNow else { return .wait(ms: due - deviceNow) }
      try core.write { store, instance in try store.releaseDue(at: instance.deviceNow) }
      core.wakes.sender.kick()
      return .again
    } catch {
      return .wait(ms: Constants.backoffBaseMs)
    }
  }
}

// MARK: - The sweep

package enum SweeperStep: Sendable, Hashable {
  case again
  case idle
  case wait(ms: Int64)
}

// §2.5 deletes the rows no view reads any more, a slice a transaction, each taking the writer in its turn beside commits.
package final class Sweeper: Sendable {
  let core: EngineCore

  init(core: EngineCore) {
    self.core = core
  }

  package var wake: Wake { core.wakes.sweeper }

  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch step() {
      case .again: continue
      case .idle: await wake.wait(past: seen)
      case .wait(let ms): await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // One slice; a store that fails is tried again in a second.
  package func step() -> SweeperStep {
    do {
      return try core.write { store, _ in try store.sweep() } ? .again : .idle
    } catch {
      return .wait(ms: Constants.backoffBaseMs)
    }
  }
}

// MARK: - The reprobe

package enum ProberStep: Sendable, Hashable {
  // Look again now: a hello has just been answered, or has not.
  case again
  // The server answers, or nothing may ask it now (offline, in the background, an upgrade required, a sign-in pending):
  // wait for a kick.
  case idle
  // The server cannot be reached: ask it again in `ms`, or at a kick.
  case wait(ms: Int64)
}

// While the server is marked unreachable (`EngineCore.heard`), a hello asks it again on the backoff ladder, so the status
// turns back even on a phone whose loops have nothing to send or pull; a network change asks at once, on a fresh ladder.
// The ladder starts afresh too once the server has been heard `settledMs` on end, so a server that answers hellos and
// fails the rest is asked ever more slowly, and the status turns no faster than the ladder. A pending sign-in sends
// nothing but its own hello, which its owner asks again, so the prober stands aside until it completes or is given up.
package actor Prober {
  static let settledMs: Int64 = 30_000

  let core: EngineCore
  let transport: any SyncTransport
  var backoff = Backoff()
  var due: Int64?
  var network: Int
  // When the server was first seen heard in this stretch of it being heard.
  var heardSince: Int64?

  init(core: EngineCore, transport: any SyncTransport) {
    self.core = core
    self.transport = transport
    network = core.connectivityGeneration.withLock { $0 }
  }

  package nonisolated var wake: Wake { core.wakes.prober }

  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch await step() {
      case .again: continue
      case .idle: await wake.wait(past: seen)
      case .wait(let ms): await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // Asks the server under the seat's token once the next hello is due, or answers how long until it is.
  package func step() async -> ProberStep {
    let mono = core.clock.wall.reading().mono
    let network = core.connectivityGeneration.withLock { $0 }
    if network != self.network {
      self.network = network
      backoff.reset()
      due = mono
    }
    guard core.unreachable.load(ordering: .relaxed) else {
      heardSince = heardSince ?? mono
      due = nil
      return .idle
    }
    if let heardSince, mono - heardSince >= Self.settledMs { backoff.reset() }
    heardSince = nil
    guard core.isForeground, core.connectivity.isOnline, !core.upgradeRequired,
          (try? core.storageRead { try $0.deviceMeta()?.meta.pendingSignIn }) == nil else { return .idle }
    let due = self.due ?? mono + backoff.next(ceilingMs: core.backoffCeilingMs(), floorMs: 0, random: core.random)
    guard due <= mono else {
      self.due = due
      return .wait(ms: due - mono)
    }
    self.due = nil
    _ = await core.hello(transport: transport, token: core.seatToken())
    return .again
  }
}
