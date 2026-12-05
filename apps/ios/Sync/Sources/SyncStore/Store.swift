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
  // The records the open's reindex could not decode, left as they stand (`BatchWriter.reindex`); the engine reports them.
  public let unreadAtOpen: Int
  // How an ACK restamps a later entry over this store's SQLite, settled at the open.
  public let restampWrite: RestampWrite

  // Classifies the boundary without exposing SQLite messages, SQL arguments, paths or corrupted column values.
  public static func failureKind(_ error: any Error) -> String? {
    if error is DatabaseError { return "sqlite" }
    switch error as? StoreError {
    case .corrupt?: return "storage"
    case .unloaded?: return "unloaded"
    default: return nil
    }
  }

  // A file store: a `DatabasePool` in WAL mode. `rewriteDeviceValue` and `renameDeviceKey` are the products' hooks for a
  // write map's joined id in their device rows' values and keys (§7.7 write map step 1).
  public convenience init(path: String, registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none,
                          rewriteDeviceValue: @escaping DeviceValueRewrite = PushPlanner.keepDeviceValue,
                          renameDeviceKey: @escaping DeviceKeyRename = PushPlanner.keepDeviceKey,
                          commandResultWrites: @escaping CommandResultDeviceWrites = { _, _, _, _ in [] },
                          pendingDeviceWork: @escaping PendingDeviceWork = { _, _ in [] }, restampWrite: RestampWrite? = nil) throws {
    try self.init(writer: DatabasePool(path: path, configuration: Schema.configuration()), registry: registry, limits: limits,
                  crashPoints: crashPoints, rewriteDeviceValue: rewriteDeviceValue, renameDeviceKey: renameDeviceKey,
                  commandResultWrites: commandResultWrites, pendingDeviceWork: pendingDeviceWork, restampWrite: restampWrite)
  }

  // The same schema, migrations and writer over one in-memory connection, for the step-mode harness.
  public static func inMemory(registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none,
                              rewriteDeviceValue: @escaping DeviceValueRewrite = PushPlanner.keepDeviceValue,
                              renameDeviceKey: @escaping DeviceKeyRename = PushPlanner.keepDeviceKey,
                              commandResultWrites: @escaping CommandResultDeviceWrites = { _, _, _, _ in [] },
                              pendingDeviceWork: @escaping PendingDeviceWork = { _, _ in [] }, restampWrite: RestampWrite? = nil) throws -> Store {
    try Store(writer: DatabaseQueue(configuration: Schema.configuration()), registry: registry, limits: limits, crashPoints: crashPoints,
              rewriteDeviceValue: rewriteDeviceValue, renameDeviceKey: renameDeviceKey, commandResultWrites: commandResultWrites,
              pendingDeviceWork: pendingDeviceWork, restampWrite: restampWrite)
  }

  // `restampWrite` nil takes the one the SQLite under `writer` allows (`RestampWrite.allowed`).
  init(writer: any DatabaseWriter, registry: Registry, limits: Limits, crashPoints: CrashPoints,
       rewriteDeviceValue: @escaping DeviceValueRewrite, renameDeviceKey: @escaping DeviceKeyRename,
       commandResultWrites: @escaping CommandResultDeviceWrites, pendingDeviceWork: @escaping PendingDeviceWork,
       restampWrite: RestampWrite?) throws {
    self.writer = writer
    self.registry = registry
    self.limits = limits
    self.crashPoints = crashPoints
    planners = Planners(registry: registry, limits: limits, rewriteDeviceValue: rewriteDeviceValue, renameDeviceKey: renameDeviceKey,
                        commandResultWrites: commandResultWrites, pendingDeviceWork: pendingDeviceWork)
    self.restampWrite = try restampWrite ?? RestampWrite.allowed(bySQLite: writer.read { try String.fetchOne($0, sql: "SELECT sqlite_version()") ?? "" })
    try Schema.migrator(crashPoints: crashPoints).migrate(writer)
    unreadAtOpen = try writer.write { db in
      let batchWriter = BatchWriter(StoreTransaction(db: db, registry: registry))
      let unread = try batchWriter.reindex()
      let built = try Int.fetchOne(db, sql: "SELECT ref_index_version FROM device")
      if let built, built != registry.version { try batchWriter.rebuildDerivedColumns() }
      try crashPoints.hit(.open("reindex"))
      return unread
    }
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

  // A crash point before the commit rolls the transaction back; one after it stands for death between transactions.
  func transaction<Value>(_ tx: TxName, _ body: (Database) throws -> Value) throws -> Value {
    let value = try writer.write { db in
      let value = try body(db)
      try crashPoints.hit(.beforeCommit(tx))
      return value
    }
    try crashPoints.hit(.afterCommit(tx))
    return value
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

  public func pendingWork(in replica: LoadedReplica) -> [String] { planners.lifecycle.pendingWork(in: replica) }

  // A connection setting as SQLite reports it.
  func pragma(_ name: String) throws -> String {
    try writer.read { db in try String.fetchOne(db, sql: "PRAGMA \(name)") ?? "" }
  }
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
  case epochChange, pullPage, liveFrame, subscriptions, signInBegin, signInComplete, signInCancel, signOutRelease, signOutCount
  case signOutFinish, discardDormant, dismissNotice, sweep, settle, inverse
}

public enum CrashPoint: Sendable, Hashable {
  case beforeCommit(TxName)
  case afterCommit(TxName)
  case read
  // The end of a step of opening the store, inside its transaction: a schema migration by its id (`Schema.migrator`), or
  // `reindex`, the indexes brought up to what the store holds and to the registry.
  case open(String)

  // Each side of an Action's commit, which a process dies between; a read and the steps of opening are no such point.
  public var isCommit: Bool {
    switch self {
    case .beforeCommit, .afterCommit: true
    case .read, .open: false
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

  init(registry: Registry, limits: Limits, rewriteDeviceValue: @escaping DeviceValueRewrite, renameDeviceKey: @escaping DeviceKeyRename,
       commandResultWrites: @escaping CommandResultDeviceWrites, pendingDeviceWork: @escaping PendingDeviceWork) {
    commits = CommitPlanner(registry: registry, limits: limits)
    hold = Hold(registry: registry)
    pushes = PushPlanner(registry: registry, limits: limits, rewriteDeviceValue: rewriteDeviceValue, renameDeviceKey: renameDeviceKey,
                         commandResultWrites: commandResultWrites)
    pages = PageApplier(registry: registry)
    lifecycle = ReplicaLifecycle(registry: registry, pendingDeviceWork: pendingDeviceWork)
    inverses = Inverses(registry: registry)
  }
}
