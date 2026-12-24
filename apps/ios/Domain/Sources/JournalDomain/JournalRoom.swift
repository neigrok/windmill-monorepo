import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

public struct RetireJournalInvitation: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let field: String
  public init(_ field: String) { self.field = field }
  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: read.moment.today) }
  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    guard loaded.state.fields[field] != nil else { throw Violation(rule: "journalState", path: Path(field), reason: .custom("unknownState")) }
    var plan = Plan()
    if var pending = loaded.pending.first(where: { $0.day == loaded.moment.today }) {
      pending.retirements[field] = "retired"; plan.device(pending.key, pending.json)
    } else {
      try JournalWriting.retire([field: "retired"], in: &plan, at: loaded.moment)
    }
    return .write(plan)
  }
}

public struct JournalRoom: Sendable, Equatable {
  public enum Stance: Sendable { case unknown, empty, holding }
  public enum Backup: Sendable { case savedHere, pending, backedUp, refused }
  public struct Day: Sendable, Equatable {
    public let day: LocalDay
    public let document: PageDocument
    public let backup: Backup
  }
  public let stance: Stance
  public let days: [Day]
  public let state: JournalState
  public let firstRunKnown: Bool
  public let isAnonymous: Bool
  // The account has yet to answer or cover a claim of this phone's.
  public let awaitsClaim: Bool
  // Keep is offered once the first page is kept; the phone asks no scales question before it.
  public var keepDue: Bool { isAnonymous && firstRunKnown && !days.isEmpty && state.firstPage == "retired" }

  public init(_ read: Reader) throws {
    let complete = try read.firstPullComplete()
    isAnonymous = read.isAnonymous; firstRunKnown = isAnonymous || complete
    var state = try read.repository(JournalState.self).find(ID(RecordID("journalState")), in: .drawn) ?? JournalState()
    let stored = try read.repository(Page.self).all(in: .stored)
    stance = !stored.contains(where: { $0.document.isWritten }) ? (firstRunKnown ? .empty : .unknown) : .holding
    var byDay: [LocalDay: Day] = [:]
    for record in try read.repository(Page.self).records(in: .drawn) where record.isVisible {
      let page = try Page(Fields(record))
      guard let day = page.id.day, page.document.isWritten else { continue }

      let backup: Backup = isAnonymous ? .savedHere : complete && !record.isPending ? .backedUp : .pending
      byDay[day] = Day(day: day, document: page.document, backup: backup)
    }
    var claimWaits = false
    for (key, value) in try read.devices(prefix: "pendingClaim:").members where key != EditorDraft.key {
      let pending = try PendingClaim(json: value)
      if pending.refusal == nil { claimWaits = true }
      if pending.latest.isWritten {
        byDay[pending.day] = Day(day: pending.day, document: pending.latest, backup: pending.refusal == nil ? .savedHere : .refused)
      } else { byDay[pending.day] = nil }
      let retirements = pending.retirements
      if retirements["placeholder"] == "retired" { state.placeholder = "retired" }
      if retirements["privacyLine"] == "retired" { state.privacyLine = "retired" }
      if retirements["firstPage"] == "retired" { state.firstPage = "retired" }
      if retirements["scales"] == "retired" { state.scales = "retired" }
    }
    self.state = state
    awaitsClaim = !isAnonymous && claimWaits
    days = byDay.values.sorted { $0.day < $1.day }
  }
}
