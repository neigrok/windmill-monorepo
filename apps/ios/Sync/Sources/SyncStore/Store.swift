import GRDB
import SyncAPI
import SyncCore
import SyncReplica

// The local store (§2.5): one SQLite database, WAL with `synchronous=FULL`, behind GRDB. Every Action is one
// transaction: its loaders read through a `StoreTransaction`, a pure planner decides, and the batch it returns is
// written before the transaction commits. A planner that read what its load left out fails its transaction
// (`StoreError.unloaded`), which then writes nothing.

public final class Store: Sendable {
  let writer: any DatabaseWriter
  public let registry: Registry
  public let limits: Limits
  let crashPoints: CrashPoints
  let planners: Planners
  // How an ACK restamps a later entry over this store's SQLite, settled at the open.
  public let restampWrite: RestampWrite
  let changes: (any ChangeNaming)?

  // Classifies the boundary without exposing SQLite messages, SQL arguments, paths or corrupted column values.
  public static func failureKind(_ error: any Error) -> String? {
    if error is DatabaseError { return "sqlite" }
    switch error as? StoreError {
    case .corrupt?: return "storage"
    case .unloaded?: return "unloaded"
    default: return nil
    }
  }

  // A file store: a `DatabasePool` in WAL mode. `deviceHooks` are what the products do to their own device rows as the
  // engine applies the server's answers (§7.7 write map step 1, command results) and asks the seat's questions.
  public convenience init(path: String, registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none,
                          deviceHooks: DeviceHooks = .none, restampWrite: RestampWrite? = nil) throws {
    try self.init(writer: DatabasePool(path: path, configuration: Schema.configuration()), registry: registry, limits: limits,
                  crashPoints: crashPoints, deviceHooks: deviceHooks, restampWrite: restampWrite)
  }

  // The same schema and writer over one in-memory connection, for the step-mode harness.
  public static func inMemory(registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none,
                              deviceHooks: DeviceHooks = .none, restampWrite: RestampWrite? = nil) throws -> Store {
    try Store(writer: DatabaseQueue(configuration: Schema.configuration()), registry: registry, limits: limits, crashPoints: crashPoints,
              deviceHooks: deviceHooks, restampWrite: restampWrite)
  }

  // `restampWrite` nil takes the one the SQLite under `writer` allows (`RestampWrite.allowed`).
  init(writer: any DatabaseWriter, registry: Registry, limits: Limits, crashPoints: CrashPoints, deviceHooks: DeviceHooks,
       restampWrite: RestampWrite?) throws {
    self.writer = writer
    self.registry = registry
    self.limits = limits
    self.crashPoints = crashPoints
    changes = nil
    planners = Planners(registry: registry, limits: limits, deviceHooks: deviceHooks)
    self.restampWrite = try restampWrite ?? RestampWrite.allowed(bySQLite: writer.read { try String.fetchOne($0, sql: "SELECT sqlite_version()") ?? "" })
    // A returned commit survives an OS crash, not only an app crash (INV-3). It is set here and not in the configuration,
    // since GRDB's pool sets its writer to NORMAL as it turns the log on, after the configuration has run.
    try writer.writeWithoutTransaction { db in try db.execute(sql: "PRAGMA synchronous = FULL") }
    try Schema.migrator().migrate(writer)
    try writer.write { db in
      let built = try Int.fetchOne(db, sql: "SELECT ref_index_version FROM device")
      if let built, built != registry.version { try BatchWriter(StoreTransaction(db: db, registry: registry)).rebuildDerivedColumns() }
    }
  }

  private init(_ store: Store, naming changes: any ChangeNaming) {
    writer = store.writer
    registry = store.registry
    limits = store.limits
    crashPoints = store.crashPoints
    planners = store.planners
    restampWrite = store.restampWrite
    self.changes = changes
  }

  // This store over the same database, each commit through it told to `changes`: an engine's own, whose views read while
  // it writes.
  public func naming(to changes: any ChangeNaming) -> Store {
    Store(self, naming: changes)
  }

  // One Action: load and plan inside the transaction, write the batch, and commit.
  public func write<Value>(_ tx: TxName, _ body: (StoreTransaction) throws -> Planned<Value>) throws -> Written<Value> {
    try transaction(tx) { db in
      let tx = StoreTransaction(db: db, registry: registry, restampWrite: restampWrite)
      let planned = try tx.failingOnUnloadedReads { try body(tx) }
      try BatchWriter(tx).apply(planned.batch)
      return Written(value: planned.value, events: planned.batch.events, change: planned.batch.change)
    }
  }

  // §2.5 the deferred deletion, one transaction: up to `limit` rows no view reads any more. True while any are left.
  public func sweep(limit: Int = 512) throws -> Written<Bool> {
    try transaction(.sweep) { db in
      Written(value: try BatchWriter(StoreTransaction(db: db, registry: registry)).sweep(limit: limit), events: [], change: StoreChange())
    }
  }

  // One transaction, its change named once nothing but the commit is left, and published or withdrawn as the commit ends,
  // all while SQLite's one writer is held, so no two commits are named at once. A crash point before the commit rolls the
  // transaction back; one after it stands for death between transactions.
  func transaction<Value>(_ tx: TxName, _ body: (Database) throws -> Written<Value>) throws -> Written<Value> {
    let written = try writer.write { db in
      let written = try body(db)
      if let changes {
        changes.name(written.change)
        db.afterNextTransaction(onCommit: { _ in changes.publishNamed() }, onRollback: { _ in changes.withdrawNamed() })
      }
      try crashPoints.hit(.beforeCommit(tx))
      return written
    }
    try crashPoints.hit(.afterCommit(tx))
    return written
  }

  // A consistent snapshot. Its read point comes once the body has read, while the read still holds its connection.
  public func read<Value>(_ body: (StoreTransaction) throws -> Value) throws -> Value {
    try writer.read { db in
      let tx = StoreTransaction(db: db, registry: registry, restampWrite: restampWrite)
      let value = try tx.failingOnUnloadedReads { try body(tx) }
      try crashPoints.hit(.read)
      return value
    }
  }

  // The device rows that hold unsaved work, for a load, and that work of a replica loaded with them.
  public var pendingRows: DeviceRowSelection { planners.lifecycle.pendingRows }
  public func pendingWork(in replica: LoadedReplica) -> [String] { planners.lifecycle.pendingWork(in: replica) }

  // A setting of the connection that writes, as SQLite reports it.
  func pragma(_ name: String) throws -> String {
    try writer.writeWithoutTransaction { db in try String.fetchOne(db, sql: "PRAGMA \(name)") ?? "" }
  }
}

// Told of each commit's change before any reader can find the commit in the store: named while the transaction is still
// open, then published once it is committed, or withdrawn if it was rolled back. It is told holding SQLite's writer, so it
// reads and writes no store.
public protocol ChangeNaming: Sendable {
  func name(_ change: StoreChange)
  func publishNamed()
  func withdrawNamed()
}

// How an ACK restamps a later queued entry (§2.5, §7.7). `inPlace` reads it at its receipt's records alone and patches
// those deltas and guards in the stored blobs with SQLite's JSON functions; `whole` reads, patches and writes it as an
// entry. A patch is byte for byte the blob a whole write leaves only on a SQLite whose JSON rendering the byte-fidelity
// tests have passed on (`RestampTests`), so in place needs at least that version, and every other SQLite writes whole.
public enum RestampWrite: Sendable {
  case inPlace
  case whole

  // The lowest SQLite version the byte-fidelity tests have passed on: 3.51.0, the iOS 26.3 simulator's.
  static let provenFrom = [3, 51, 0]

  static func allowed(bySQLite version: String) -> RestampWrite {
    let parts = version.split(separator: ".").map { Int($0) ?? -1 }
    guard parts.count == 3, !parts.contains(-1) else { return .whole }
    return parts.lexicographicallyPrecedes(provenFrom) ? .whole : .inPlace
  }
}

// A planner's decision inside an Action: its answer, and the batch to write.
public struct Planned<Value> {
  public let value: Value
  public let batch: ReplicaBatch

  public init(_ value: Value, _ batch: ReplicaBatch) {
    self.value = value
    self.batch = batch
  }
}

// A committed Action: its answer, the events to publish, and what views must refresh.
public struct Written<Value> {
  public let value: Value
  public let events: [EngineEvent]
  public let change: StoreChange
}

// The transactions of the design's §3.5 table, by name.
public enum TxName: String, Sendable, Hashable, CaseIterable {
  case firstLaunch, commit, undo, release, engineStart, number, offset, results, localRefusal, authPause, authResume, reidentify
  case epochChange, pullPage, liveFrame, subscriptions, signInBegin, signInAsk, signInComplete, signInCancel, signOutRelease, signOutCount
  case signOutFinish, discardDormant, dismissNotice, sweep, settle, inverse
}

public enum CrashPoint: Sendable, Hashable {
  case beforeCommit(TxName)
  case afterCommit(TxName)
  case read

  // Each side of an Action's commit, which a process dies between; a read is no such point.
  public var isCommit: Bool {
    switch self {
    case .beforeCommit, .afterCommit: true
    case .read: false
    }
  }
}

// The store's fault hook, a no-op in production: a test throws at a commit's point to kill the process there, and at a
// read's to fail that read as a damaged page would, or holds the read there.
public struct CrashPoints: Sendable {
  let hit: @Sendable (CrashPoint) throws -> Void

  public init(_ hit: @escaping @Sendable (CrashPoint) throws -> Void) {
    self.hit = hit
  }

  public static let none = CrashPoints { _ in }
}

// The pure planners an Action calls, built once from the registry and limits.
struct Planners: Sendable {
  let commits: CommitPlanner
  let hold: Hold
  let pushes: PushPlanner
  let pages: PageApplier
  let lifecycle: ReplicaLifecycle
  let inverses: Inverses

  init(registry: Registry, limits: Limits, deviceHooks: DeviceHooks) {
    commits = CommitPlanner(registry: registry, limits: limits)
    hold = Hold(registry: registry)
    pushes = PushPlanner(registry: registry, limits: limits, hooks: deviceHooks)
    pages = PageApplier(registry: registry)
    lifecycle = ReplicaLifecycle(registry: registry, hooks: deviceHooks)
    inverses = Inverses(registry: registry)
  }
}
