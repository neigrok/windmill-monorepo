import Synchronization
import SyncAPI
import SyncCore

// The engine as a room reads it, counted: reads of the store, the loads inside them, which lists they read whole, commits and
// reads of the clock. A test states how many a path makes, so what a room pays is pinned without a clock.
nonisolated final class ReadCountingReplica: Replica {
  struct Counts: Equatable {
    var reads = 0
    var loads = 0
    var commits = 0
    var clockReads = 0
  }

  let base: any Replica
  let counts = Mutex(Counts())
  let lists = Mutex<[String: Int]>([:])
  // Answers as before the store was bound to an account, for a bind that falls between two reads of a room.
  let beforeBind = Mutex(false)
  init(_ base: any Replica) { self.base = base }

  // What the store was asked since the last `forget`.
  var asked: Counts { counts.withLock { $0 } }
  // How often each whole list was read since then: a type in a view, as `set drawn`, or the queue.
  var listed: [String: Int] { lists.withLock { $0 } }
  func forget() { counts.withLock { $0 = Counts() }; lists.withLock { $0 = [:] } }

  func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (SyncAPI.Gesture?, T)) throws -> (outcome: CommitOutcome?, value: T) {
    counts.withLock { $0.commits += 1 }
    return try base.commit(scope, planned: planned, body)
  }
  func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T), segment: (T, Int, any CommitContext) throws -> SyncAPI.Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    counts.withLock { $0.commits += 1 }
    return try base.commitAct(planned: planned, prepare, segment: segment)
  }
  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    counts.withLock { $0.reads += 1 }
    return try base.read(scope) { reader in
      guard let context = reader as? any CommitContext else { return try body(CountingReader(reader, in: self)) }
      return try body(CountingContext(context, in: self))
    }
  }
  func physNow() throws -> Int64 {
    counts.withLock { $0.clockReads += 1 }
    return try base.physNow()
  }
  func cancelHeld(_ gestureId: String) throws -> Bool { try base.cancelHeld(gestureId) }
  func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult { try base.requestInverse(actId, slots: slots) }
  func readInverseResult(_ requestId: String) throws -> InverseResult { try base.readInverseResult(requestId) }
  func releaseReversibleAct(_ actId: String) throws -> Bool { try base.releaseReversibleAct(actId) }
  func mintID(_ type: String) throws -> RecordID { try base.mintID(type) }
  func dismissNotice(_ id: String) throws -> Bool { try base.dismissNotice(id) }
}

nonisolated class CountingReader: ScopeReader {
  let source: any ScopeReader
  let counter: ReadCountingReplica
  init(_ source: any ScopeReader, in counter: ReadCountingReplica) { self.source = source; self.counter = counter }

  func counted<T>(_ load: () throws -> T) rethrows -> T {
    counter.counts.withLock { $0.loads += 1 }
    return try load()
  }
  func listing<T>(_ list: String, _ load: () throws -> T) rethrows -> T {
    counter.lists.withLock { $0[list, default: 0] += 1 }
    return try counted(load)
  }

  var isAnonymous: Bool { counter.beforeBind.withLock { $0 } || source.isAnonymous }
  func drawn(_ type: String, _ id: RecordID) throws -> Record? { try counted { try source.drawn(type, id) } }
  func stored(_ type: String, _ id: RecordID) throws -> Record? { try counted { try source.stored(type, id) } }
  func drawn(_ type: String) throws -> [Record] { try listing("\(type) drawn") { try source.drawn(type) } }
  func stored(_ type: String) throws -> [Record] { try listing("\(type) stored") { try source.stored(type) } }
  func records(_ type: String, in view: ViewMode) throws -> [Record] { try listing("\(type) \(view)") { try source.records(type, in: view) } }
  func drawn(_ type: String, where field: String, is id: RecordID) throws -> [Record] { try counted { try source.drawn(type, where: field, is: id) } }
  func stored(_ type: String, where field: String, is id: RecordID) throws -> [Record] { try counted { try source.stored(type, where: field, is: id) } }
  func spentBorn(_ type: String, _ id: RecordID) throws -> Stamp? { try counted { try source.spentBorn(type, id) } }
  func spentSeq(_ type: String, _ id: RecordID) throws -> Int64? { try counted { try source.spentSeq(type, id) } }
  func device(_ key: String) throws -> JSON? { try counted { try source.device(key) } }
  func firstPullComplete() throws -> Bool { try source.firstPullComplete() }
  func freshness() throws -> SyncFreshness { try source.freshness() }
  func confirmed(_ type: String, _ id: RecordID) throws -> Record? { try counted { try source.confirmed(type, id) } }
  func confirmedText(_ type: String, _ id: RecordID, _ field: String) throws -> TextState? { try counted { try source.confirmedText(type, id, field) } }
  func unsentWrites(_ type: String, _ id: RecordID) throws -> [String] { try counted { try source.unsentWrites(type, id) } }
  func checkpoint() throws -> ScopeCheckpoint { try source.checkpoint() }
  func devices(prefix: String) throws -> JSON.Object { try counted { try source.devices(prefix: prefix) } }
}

nonisolated final class CountingContext: CountingReader, CommitContext {
  let context: any CommitContext
  init(_ context: any CommitContext, in counter: ReadCountingReplica) {
    self.context = context
    super.init(context, in: counter)
  }

  var replica: String { context.replica }
  var now: Int64 { context.now }
  var actor: String { context.actor }
  func commands() throws -> [QueuedCommand] { try listing("queue") { try context.commands() } }
  func opaqueID() throws -> String { try context.opaqueID() }
  func mintID(_ type: String) throws -> RecordID { try context.mintID(type) }
}
