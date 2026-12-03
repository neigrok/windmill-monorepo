import DomainKitTesting
import SyncAPI
import SyncCore
import Synchronization

// A replica over a vector's records, which it never changes by itself, read in each call's scope as the engine reads it.
// Its commits answer as the vector says: the receipt or refusal of `answer`, or `g<k>` for its k-th committed gesture;
// `failNextCommit` throws before committing, whether or not the body decides a gesture.
final class VectorReplica: Replica {
  struct State {
    var scopes: [ScopeRef: VectorRecords] = [:]
    var commitScopes: [ScopeRef] = []
    var records: VectorRecords
    var answer: CommitOutcome?
    var failNext = false
    var gestures: [Gesture] = []
  }

  let now: Int64
  let registry: Registry
  let state: Mutex<State>

  init(_ records: VectorRecords, now: Int64, registry: Registry, answer: CommitOutcome? = nil) {
    self.now = now
    self.registry = registry
    state = Mutex(State(records: records, answer: answer))
  }

  var scopes: [ScopeRef: VectorRecords] {
    get { state.withLock(\.scopes) }
    set { state.withLock { $0.scopes = newValue } }
  }

  var commitScopes: [ScopeRef] { state.withLock(\.commitScopes) }

  var records: VectorRecords {
    get { state.withLock(\.records) }
    set { state.withLock { $0.records = newValue } }
  }

  func failNextCommit() {
    state.withLock { $0.failNext = true }
  }

  var gestures: [Gesture] { state.withLock(\.gestures) }

  func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (Gesture?, T)) throws -> (outcome: CommitOutcome?, value: T) {
    let (gesture, value) = try body(VectorReader(records: scopes[scope] ?? records, now: now, scope: (scope, registry)))
    let (failing, answer, k) = state.withLock { state in
      defer { state.failNext = false }
      if let gesture, !state.failNext { state.gestures.append(gesture); state.commitScopes.append(scope) }
      return (state.failNext, state.answer, state.gestures.count)
    }
    if failing { throw CommitFailure(.storeFailure, "the disk is full") }
    guard gesture != nil else { return (nil, value) }
    let receipt = CommitReceipt(gestureId: "g\(k)", stamp: .unset, localIds: ["g\(k)/0"], ids: [], releaseAt: nil, retired: [])
    return (answer ?? .committed(receipt), value)
  }

  func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T), segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    throw ContractError("act vectors use the real engine")
  }

  func cancelHeld(_ gestureId: String) throws -> Bool { false }

  func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult {
    throw ContractError("Undo of an act runs on the real engine")
  }

  func readInverseResult(_ requestId: String) throws -> InverseResult {
    throw ContractError("Undo of an act runs on the real engine")
  }

  func releaseReversibleAct(_ actId: String) throws -> Bool {
    throw ContractError("Undo of an act runs on the real engine")
  }

  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    try body(VectorReader(records: scopes[scope] ?? records, now: now, scope: (scope, registry)))
  }

  func mintID(_ type: String) throws -> RecordID {
    throw CommitFailure.malformed("a vector mints no id")
  }

  func physNow() throws -> Int64 { now }

  func dismissNotice(_ id: String) throws -> Bool {
    throw ContractError("a vector's commit writes no notice, and \(id) was dismissed")
  }
}
