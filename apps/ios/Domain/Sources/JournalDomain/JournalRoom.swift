import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// The journal as the device draws it: every day's page, one answered without writing among them, and the first run.
public struct JournalRoom: Sendable, Equatable {
  public enum Stance: Sendable { case unknown, empty, holding }
  public enum Backup: Sendable { case savedHere, pending, backedUp, refused }

  // A day of the room: the document it shows, the device's page, which what is typed next is saved over, and the notices of the
  // refused saves shown in it, which stop speaking once a save of the day is kept.
  public struct Day: Sendable, Equatable {
    public let day: LocalDay
    public let document: PageDocument
    public let typedOver: PageDocument
    public let refusals: [String]
    public let backup: Backup
  }

  public let state: JournalState
  public let firstRunKnown: Bool
  public let isAnonymous: Bool
  let pages: [Day]

  // A refused save has left its page and stands only in its notice, so the room joins its words and answers back in, and the next
  // save carries them. A save typed over the refused one draws its words until the account's page comes; the account never had
  // them, so what is typed next is not typed over them.
  public init(_ read: Reader, refused notices: [Notice]) throws {
    let isPulled = try read.firstPullComplete()
    isAnonymous = read.isAnonymous
    firstRunKnown = isAnonymous || isPulled
    state = try JournalState.drawn(read)

    var pages: [LocalDay: Day] = [:]
    for record in try read.repository(Page.self).records(in: .drawn) {
      let page = try Page(Fields(record))
      let backup: Backup = read.isAnonymous ? .savedHere : isPulled && !record.isPending ? .backedUp : .pending
      pages[page.day] = Day(day: page.day, document: page.document, typedOver: page.document, refusals: [], backup: backup)
    }

    for notice in notices where !notice.isDismissed {
      guard let change = notice.content.deltas.first(where: { $0.key.type == Page.type }), let day = ID<Page>(change.key.id).day else { continue }
      let page = pages[day] ?? JournalRoom.empty(day)
      let confirmed = try read.confirmedText(ID<Page>(day), "body")
      let edit = try PageEdit.refused(change, confirmed: confirmed, page: page.document)
      pages[day] = Day(
        day: day, document: edit.joinedTo(page.document), typedOver: edit.removedFrom(page.typedOver),
        refusals: page.refusals + [notice.id], backup: .refused)
    }
    self.pages = pages.values.sorted { $0.day < $1.day }
  }

  // The written pages, oldest first: what the room lists, search reads and the export writes.
  public var days: [Day] { pages.filter(\.document.isWritten) }

  // The page an editor of a day shows: its answers where it holds no writing, and an empty one where the device holds none.
  public func page(on day: LocalDay) -> Day { pages.first { $0.day == day } ?? JournalRoom.empty(day) }

  public var stance: Stance {
    guard days.isEmpty else { return .holding }
    return firstRunKnown ? .empty : .unknown
  }

  // Keep is offered once the first page is kept; the phone asks no scales question before it.
  public var keepDue: Bool { isAnonymous && !days.isEmpty && state.firstPage == "retired" }

  static func empty(_ day: LocalDay) -> Day {
    Day(day: day, document: PageDocument(), typedOver: PageDocument(), refusals: [], backup: .pending)
  }
}
