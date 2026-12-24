import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// The journal's writes (engine A.3): a page saved over the one it was typed over, a page deleted, a first-run invitation retired.

// What a save changes: a page beside the one it was typed over, the document its editor saved last or took from the store last.
public struct PageEdit: Equatable, Sendable {
  public let document: PageDocument
  public let typedOver: PageDocument

  public init(_ typed: PageDocument, typedOver: PageDocument) {
    document = typed
    self.typedOver = typedOver
  }

  // The edit of a save the server refused, read from its change as the notice keeps it. A text write names the text it was typed
  // over, or that text's version where it was `confirmed`, the account's own; its answers stand beside `page`'s.
  public static func refused(_ change: Delta, confirmed: TextState?, page: PageDocument) throws(DecodeError) -> PageEdit {
    let answered = change.lattice.fields.mapValues(\.value)
    let values = page.fields.merging(answered) { _, refused in refused }
    var typed = try Page(Fields(type: Page.type, id: change.key.id, values: values)).document
    guard let write = change.texts["body"] else { return PageEdit(typed, typedOver: page) }

    typed.body = write.text
    var typedOver = page
    switch write.base {
    case .text(let text): typedOver.body = text
    case .rev(let rev): typedOver.body = confirmed.flatMap { $0.rev == rev ? $0.text : nil } ?? ""
    }
    return PageEdit(typed, typedOver: typedOver)
  }

  // Whitespace over a page without writing is no words.
  public var changesWords: Bool {
    document.changed(from: typedOver).contains("body") && (document.isWritten || typedOver.isWritten)
  }

  // The fields it writes; the source is the words' own, so it goes with them alone.
  public var changed: [String] {
    document.changed(from: typedOver).filter { changesWords || ($0 != "body" && $0 != "source") }
  }

  // The first-run fields it retires.
  public var retires: [String] {
    let keepsWords = changesWords && document.isWritten
    let answers = changed.contains("mood") && document.mood != nil || changed.contains("energy") && document.energy != nil
    return (keepsWords ? ["placeholder", "privacyLine", "firstPage"] : []) + (answers ? ["scales"] : [])
  }

  // Whether `page`, the device's own, draws the words it changes already, byte for byte: a save then writes none of them, and
  // those of a refused save among them stand in its notice alone.
  public func isDrawn(in page: PageDocument) -> Bool {
    changesWords && !document.changed(from: page).contains("body")
  }

  // A page with this edit in it, whatever has come to it since: its words join by the engine's one text merge (engine §6.11),
  // and each register the edit writes takes the edit's value.
  public func joinedTo(_ page: PageDocument) -> PageDocument {
    let written = changed
    return PageDocument(
      body: changesWords ? TextMerge.diff3(base: typedOver.body, head: page.body, mine: document.body).text : page.body,
      mood: written.contains("mood") ? document.mood : page.mood,
      energy: written.contains("energy") ? document.energy : page.energy,
      source: written.contains("source") ? document.source : page.source)
  }

  // `page` without this edit's words, whichever of them it holds.
  public func removedFrom(_ page: PageDocument) -> PageDocument {
    guard changesWords else { return page }
    var removed = page
    removed.body = TextMerge.diff3(base: document.body, head: page.body, mine: typedOver.body).text
    return removed
  }
}

// A day as the device holds it in the write's own transaction: its page, and, signed out, where no server joins two edits, the
// day's saves that wait for a sign-in and what the first run has retired.
public struct HeldDay: Sendable {
  let day: LocalDay
  let moment: Moment
  let page: PageDocument
  let isAnonymous: Bool
  let waitingSaves: [String]
  let retired: [String]

  init(_ read: Reader, day: LocalDay) throws {
    self.day = day
    moment = read.moment
    page = try PageDocument.drawn(read, on: day)
    isAnonymous = read.isAnonymous
    waitingSaves = try read.unsentWrites(ID<Page>(day))
    retired = try JournalState.drawn(read).retired
  }

  // The write of an edit, or nil where it changes nothing. Signed in, its words go with the text they were typed over and the
  // engine merges them with whatever has come since. Signed out, the day is written whole over an empty page in the place of its
  // earlier saves, with everything the device holds retired, so one write a day waits for a sign-in.
  func plan(_ edit: PageEdit) throws(Violation) -> Plan? {
    let changed = edit.changed
    guard !changed.isEmpty else { return nil }

    var plan = Plan()
    let typed = try Valid(Page(day: day, document: edit.document), fields: changed, at: moment)
    guard isAnonymous else {
      plan.update(typed, from: Page(day: day, document: edit.typedOver))
      try plan.retire(edit.retires, at: moment)
      return plan
    }

    let joined = edit.joinedTo(page)
    guard joined != page else { return nil }

    let whole = joined.changed(from: PageDocument())
    if !whole.isEmpty { plan.create(try Valid(Page(day: day, document: joined), fields: whole, at: moment), fields: whole) }
    try plan.retire(retired + edit.retires, at: moment)
    plan.supersede(waitingSaves)
    return plan
  }
}

extension Plan {
  // The first-run fields a write retires; the engine drops one retired before.
  mutating func retire(_ names: [String], at moment: Moment) throws(Violation) {
    guard !names.isEmpty else { return }
    create(try Valid(JournalState(retiring: names), fields: names, at: moment), fields: names)
  }
}

// A page saved as its editor holds it, on the day its words were typed. One left without writing where there was some is deleted:
// it saves the empty page, whatever its answers. The document it saved is what the next words are typed over.
public struct SavePage: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  public let edit: PageEdit

  public init(day: LocalDay, document: PageDocument, typedOver: PageDocument) {
    let isDeleted = typedOver.isWritten && !document.isWritten
    self.day = day
    edit = PageEdit(isDeleted ? PageDocument() : document, typedOver: typedOver)
  }

  public func load(_ read: Reader) throws -> HeldDay { try HeldDay(read, day: day) }

  public func decide(_ held: HeldDay, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    guard let plan = try held.plan(edit) else { return .unchanged(()) }
    return .write(plan)
  }
}

// The empty page saved over the one the device draws, which one without writing already is.
public struct DeletePage: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay

  public init(day: LocalDay) { self.day = day }

  public func load(_ read: Reader) throws -> HeldDay { try HeldDay(read, day: day) }

  public func decide(_ held: HeldDay, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    guard held.page.isWritten else { return .unchanged(()) }
    return try SavePage(day: day, document: PageDocument(), typedOver: held.page).decide(held, ids: ids)
  }
}

public struct RetireJournalInvitation: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let field: String

  public init(_ field: String) { self.field = field }

  public func load(_ read: Reader) throws -> Moment { read.moment }

  public func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    guard JournalState.names.contains(field) else {
      throw Violation(rule: "journalState", path: Path(field), reason: .custom("unknownState"))
    }

    var plan = Plan()
    try plan.retire([field], at: moment)
    return .write(plan)
  }
}
