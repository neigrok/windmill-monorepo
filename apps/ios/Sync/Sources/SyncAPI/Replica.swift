import SyncCore

// The engine as a product sees it: the `Replica` port, and the readers valid inside one of its calls.

// A scope's views, read inside the call that passed the reader; using it after that call returns throws.
public protocol ScopeReader {
  var isAnonymous: Bool { get }
  // The folded record, visible or not; nil only when no confirmed row, delta or prediction names it.
  func drawn(_ type: String, _ id: RecordID) throws -> Record?
  func stored(_ type: String, _ id: RecordID) throws -> Record?
  // The visible records of a type.
  func drawn(_ type: String) throws -> [Record]
  func stored(_ type: String) throws -> [Record]
  // Every record of a type as the view folds it, visible or not, in id-byte order.
  func records(_ type: String, in view: ViewMode) throws -> [Record]
  // The visible records of a type whose top-level ref `field` names `id`, in id-byte order; any other field throws.
  func drawn(_ type: String, where field: String, is id: RecordID) throws -> [Record]
  func stored(_ type: String, where field: String, is id: RecordID) throws -> [Record]
  // §2.5, §7.5: the born of the scope's spent id of a record, all the device keeps of a derived record deleted elsewhere
  // once its row is gone; nil where the scope keeps none.
  func spentBorn(_ type: String, _ id: RecordID) throws -> Stamp?
  // §2.5: the `seq` of the dead row that spent id came from, the server's order of the delete; nil where the scope keeps
  // no spent id of the record, or one that keeps no `seq`.
  func spentSeq(_ type: String, _ id: RecordID) throws -> Int64?
  // A row of `device/<product>` of the scope's product.
  func device(_ key: String) throws -> JSON?
  // §7.9: the scope's first pull is complete, or the replica does not pull it.
  func firstPullComplete() throws -> Bool
  func freshness() throws -> SyncFreshness
  // The scope's confirmed row of a record, the server's copy as the device pulled it, no queued entry folded in; nil
  // where the scope holds none.
  func confirmed(_ type: String, _ id: RecordID) throws -> Record?
  // §6.11 the server's copy of a text field, whose `rev` a write typed over that text names as its base; nil where the
  // scope holds no confirmed row of the record, or the row holds no such text.
  func confirmedText(_ type: String, _ id: RecordID, _ field: String) throws -> TextState?
  // The gestures that wrote a record signed out, oldest first, none of which was ever sent: a save that says them all
  // supersedes them (§7.1 step 4). None once signed in.
  func unsentWrites(_ type: String, _ id: RecordID) throws -> [String]
  func checkpoint() throws -> ScopeCheckpoint
  func devices(prefix: String) throws -> JSON.Object
}

// The reader of a read-and-commit body (§7.1), inside the commit's own transaction.
public protocol CommitContext: ScopeReader {
  // physNow() for this commit; the same value fills a create's unset time fields.
  var now: Int64 { get }
  // The id of the replica the commit writes to, the active one (§7.12), which a record that names its writer carries.
  var replica: String { get }
  var actor: String { get }
  func commands() throws -> [QueuedCommand]
  func opaqueID() throws -> String
  // A CSPRNG id by the type's registry `mint`, never one taken in the views. A type that mints none, or a mint after the
  // call that passed the context returned, throws malformed.
  func mintID(_ type: String) throws -> RecordID
}

// The context an act prepares through (§7.1 Ordered local acts). A composed act decides in parts: `stage` ends the current
// load, commits the gesture `segment` decides over the views through every segment staged so far to the act's tentative
// copy, and answers its local refusal, or nil; `beginPart` opens the next part's load, whose reads and identities go
// through the staged segments. Staging writes nothing durable: the request's segments commit afresh.
public protocol ActContext {
  var now: Int64 { get }
  var replica: String { get }
  var actor: String { get }
  var isAnonymous: Bool { get }
  func finishLoad() throws
  func inScope<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T
  func mintID(_ type: String, in scope: ScopeRef) throws -> RecordID
  func opaqueID() throws -> String
  func stage(_ scope: ScopeRef, _ segment: (any CommitContext) throws -> Gesture) throws -> StagedRefusal?
  func beginPart() throws
}

// A staged segment the engine refuses locally, as its commit would.
public struct StagedRefusal: Sendable, Hashable {
  public let code: RefusalCode
  public let detail: JSON?

  public init(code: RefusalCode, detail: JSON?) {
    self.code = code
    self.detail = detail
  }
}

// §7.1 a commit that throws, before its transaction commits, throws this, of one of three kinds told apart by where it
// arises. A `Refused` outcome is a result, never a failure.
public struct CommitFailure: Error, Hashable, Sendable, CustomStringConvertible {
  public enum Kind: String, Hashable, Sendable {
    // Step 1: the replica's state forbids writes.
    case notWritable = "not-writable"
    // A programming error: a check before step 2, a throw of steps 2 to 10, or a misuse of the read-and-commit context.
    case malformed
    // Anything else: the transaction could not commit, and nothing is written.
    case storeFailure = "store-failure"
  }

  public let kind: Kind
  public let description: String
  // The engine has already reported the store failure this wraps, so a product reports it no more.
  public let alreadyReported: Bool

  public init(_ kind: Kind, _ description: String, alreadyReported: Bool = false) {
    self.kind = kind
    self.description = description
    self.alreadyReported = alreadyReported
  }

  public static func malformed(_ description: String) -> CommitFailure {
    CommitFailure(.malformed, description)
  }

  public static func == (lhs: CommitFailure, rhs: CommitFailure) -> Bool {
    lhs.kind == rhs.kind && lhs.description.utf8.elementsEqual(rhs.description.utf8)
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(kind)
    hasher.combine(Array(description.utf8))
  }
}

// §7.12 the seat a write is planned under: the engine instance, and how many times the active replica or its account
// changed in it. A switch of replica, a sign-in (one that binds the anon replica in place included) and a sign-out change
// it; a re-identify does not. It is good only to the engine instance that answered it.
public struct ActiveBinding: Hashable, Sendable {
  let instance: Int64
  let generation: Int64

  package init(instance: Int64, generation: Int64) {
    self.instance = instance
    self.generation = generation
  }
}

// §7.1 a commit planned under a binding that no longer stands when its transaction runs: nothing is written.
public struct ReplicaChanged: Error, Hashable, Sendable {
  package init() {}
}

public protocol Replica: Sendable {
  // §7.1 read-and-commit: the body decides a gesture from the views, or nil to write nothing and tick no clock. Throws a
  // `CommitFailure`, or the body's own error as it threw it. A write `planned` under a binding that no longer stands throws
  // `ReplicaChanged` before the body runs, and nothing is written; a nil `planned` checks the binding standing when it runs.
  func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (Gesture?, T)) throws
    -> (outcome: CommitOutcome?, value: T)
  func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T),
                    segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T)
  // §7.3: the held-only Undo, true iff every entry of the gesture was still held, and so removed.
  func cancelHeld(_ gestureId: String) throws -> Bool
  // §7.3 Undo of an act (K-3): the inverse of a journaled act, `slots` replacing its stored recipes whole by source
  // ordinal; the result as it stands; and the act's release from the product's stack, false when nothing held it.
  func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult
  func readInverseResult(_ requestId: String) throws -> InverseResult
  func releaseReversibleAct(_ actId: String) throws -> Bool
  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T
  // A CSPRNG id by the type's registry `mint`; a type that mints none throws malformed.
  func mintID(_ type: String) throws -> RecordID
  // §10.2: the device wall clock plus the active replica's server offset.
  func physNow() throws -> Int64
  // D-17: hides a notice of the active replica, as its product does once it has told the person; true iff the replica
  // holds it. A notice it does not hold is left alone: false, with no throw.
  @discardableResult func dismissNotice(_ id: String) throws -> Bool
}

extension Replica {
  public func commit<T>(_ scope: ScopeRef, _ body: (any CommitContext) throws -> (Gesture?, T)) throws -> (outcome: CommitOutcome?, value: T) {
    try commit(scope, planned: nil, body)
  }

  public func commitAct<T>(_ prepare: (any ActContext) throws -> (ActRequest?, T),
                           segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    try commitAct(planned: nil, prepare, segment: segment)
  }

  public func commitAct(_ segments: [ScopedGesture], gestureId: String? = nil) throws -> ActCommitOutcome? {
    try commitAct({ _ in
      (ActRequest(scopes: segments.map(\.scope), hold: segments.contains { $0.gesture.hold }, gestureId: gestureId), segments)
    }, segment: { segments, index, _ in segments[index].gesture }).outcome
  }

  public func commit(_ scope: ScopeRef, _ gesture: Gesture) throws -> CommitOutcome {
    let (outcome, _) = try commit(scope) { _ in (gesture, ()) }
    guard let outcome else { preconditionFailure("a commit of a gesture always has an outcome") }
    return outcome
  }
}

public struct ScopeCheckpoint: Sendable {
  public let epoch: String?
  public let cleanSeq: Int64?
  public init(epoch: String? = nil, cleanSeq: Int64? = nil) { self.epoch = epoch; self.cleanSeq = cleanSeq }
}

public struct QueuedCommand: Sendable {
  public let gestureId: String
  public let command: Command
  public let canSupersede: Bool
  public let isAdmitted: Bool
  public init(gestureId: String, command: Command, canSupersede: Bool, isAdmitted: Bool = false) {
    self.gestureId = gestureId; self.command = command; self.canSupersede = canSupersede; self.isAdmitted = isAdmitted
  }
}

public struct SyncFreshness: Sendable, Equatable {
  public let serverNow: Int64?
  public let live: Bool
  public init(serverNow: Int64? = nil, live: Bool = false) { self.serverNow = serverNow; self.live = live }
}

extension ScopeReader {
  public func freshness() throws -> SyncFreshness { SyncFreshness() }
}
