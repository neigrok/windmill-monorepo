import DomainKit
import SyncCore
import SyncSchema

// D-5 the device row `talkTake`: the take in progress, written at the press, with each save and at each bridge, and read by its recovery.
public struct TalkMark: Sendable, Equatable, LengthsOnly {
  public static let key = "talkTake"

  public struct Session: Sendable, Equatable, LengthsOnly {
    public let callId: String
    public let bytesSaved: Int
    public let heardAt: Int64

    public init(callId: String, bytesSaved: Int, heardAt: Int64) {
      self.callId = callId; self.bytesSaved = bytesSaved; self.heardAt = heardAt
    }

    public var description: String { "Session(\(bytesSaved) bytes saved)" }
  }

  // The page's day as the registry spells it; a mark whose day is no date never matches today, so its recovery drops it.
  public let day: String
  public let bytesBefore: Int
  public let pageDigest: String
  public let sessions: [Session]

  public init(day: String, bytesBefore: Int, pageDigest: String, sessions: [Session]) {
    self.day = day; self.bytesBefore = bytesBefore; self.pageDigest = pageDigest; self.sessions = sessions
  }

  // A row that is no mark throws an error that quotes nothing of it, since a mark holds callIds.
  public init(json: JSON) throws(JSONError) {
    do {
      try json.asObject().expectKeys(required: ["day", "bytesBefore", "pageDigest", "sessions"])
      day = try json.member("day").asString()
      bytesBefore = Int(try json.member("bytesBefore").asInteger(atLeast: 0))
      pageDigest = try json.member("pageDigest").asString()
      sessions = try json.member("sessions").asArray().map { session throws(JSONError) in
        try session.asObject().expectKeys(required: ["callId", "bytesSaved", "heardAt"])
        return Session(callId: try session.member("callId").asString(), bytesSaved: Int(try session.member("bytesSaved").asInteger(atLeast: 0)),
                       heardAt: try session.member("heardAt").asInteger(atLeast: 0))
      }
    } catch {
      throw .shape("the device row \(Self.key) is not a mark")
    }
  }

  public var json: JSON {
    ["day": .string(day), "bytesBefore": JSON(bytesBefore), "pageDigest": .string(pageDigest),
     "sessions": .array(sessions.map { ["callId": .string($0.callId), "bytesSaved": JSON($0.bytesSaved), "heardAt": JSON($0.heardAt)] })]
  }

  // The first 16 lowercase hexadecimal characters of the SHA-256 of the text's UTF-8 bytes.
  public static func digest(of text: String) -> String { String(SHA256Hex.of(Array(text.utf8)).prefix(16)) }

  // A recovery's write: the same day, lengths before, callIds and times heard, with the page it saved and each part's length.
  init(_ mark: TalkMark, saving page: String, parts: [String]) {
    self.init(day: mark.day, bytesBefore: mark.bytesBefore, pageDigest: Self.digest(of: page),
              sessions: zip(mark.sessions, parts).map { Session(callId: $0.callId, bytesSaved: $1.utf8.count, heardAt: $0.heardAt) })
  }

  public var description: String { "TalkMark(\(bytesBefore) bytes before, \(sessions.count) sessions)" }
}

// Today's page and the mark as the device holds them, which every step of Talk is given. A page that holds no text is no page: its text is empty.
public struct HeldPage: Sendable, LengthsOnly {
  public let page: PageDocument?
  public let mark: TalkMark?
  // Whether the page is not the account's own: a pending claim's, or one the account has yet to join.
  public let claimed: Bool

  public init(page: PageDocument?, mark: TalkMark?, claimed: Bool = false) {
    self.page = page?.hasText == true ? page : nil
    self.mark = mark
    self.claimed = claimed
  }

  // The day's page as the journal holds it, a pending claim's or else the drawn record, and the device row `talkTake`.
  public init(_ read: Reader) throws {
    let day = try JournalWriteState(read, day: read.moment.today)
    self.init(page: day.held, mark: try read.device(TalkMark.key).flatMap { $0.isNull ? nil : try TalkMark(json: $0) }, claimed: day.claimed != nil)
  }

  public var text: String { page?.body ?? "" }

  // Whether two holdings are one: the page's text byte for byte, and the same mark.
  func same(as other: HeldPage) -> Bool { text.utf8.elementsEqual(other.text.utf8) && mark == other.mark }

  // What a save leaves standing, as SaveSpoken writes it: nothing where its guard fails, else its page and its mark.
  func applying(_ save: SaveSpoken) -> HeldPage {
    guard save.admits(self) else { return self }
    guard let spoken = save.document(over: page) else { return HeldPage(page: page, mark: save.mark, claimed: claimed) }
    guard let page, let typedOver = save.typedOver else { return HeldPage(page: spoken, mark: save.mark, claimed: claimed) }
    return HeldPage(page: PendingClaim.reconcile(page, base: typedOver, latest: spoken), mark: save.mark, claimed: claimed)
  }

  public var description: String { "HeldPage(\(text.utf8.count) bytes, \(mark == nil ? "no mark" : "a mark"))" }
}

// D-4 the span of today's page a take writes: each session's words, in the order the sessions opened, after the page's text before the take.
public struct Passage: Sendable, LengthsOnly {
  // A turn's words, or a session's last text: unsettled words are shown and never saved.
  public struct Words: Sendable, LengthsOnly {
    public let text: String
    public let unsettled: Bool

    public init(_ text: String, unsettled: Bool = false) {
      self.text = text; self.unsettled = unsettled
    }

    public var description: String { "Words(\(text.utf8.count) bytes\(unsettled ? ", unsettled" : ""))" }
  }

  public let before: String
  // What the passage follows after a blank line: the page's text before the take with its trailing whitespace removed.
  public let head: String
  public var parts: [[Words]]

  init(before: String, head: String, parts: [[Words]]) {
    self.before = before; self.head = head; self.parts = parts
  }

  public init(after before: String, parts: [[Words]] = []) {
    self.init(before: before, head: JournalWriting.trim(before, leading: false), parts: parts)
  }

  // D-5: a page read by the mark's lengths, its head, a blank line and each part one space after another; nil where the mark does not fit the page.
  public init?(reading page: String, by mark: TalkMark) {
    let bytes = Array(page.utf8)
    var cursor = mark.bytesBefore + (mark.bytesBefore > 0 && mark.sessions.contains { $0.bytesSaved > 0 } ? 2 : 0)
    var spans: [Range<Int>] = []
    for session in mark.sessions {
      if session.bytesSaved > 0 && spans.contains(where: { !$0.isEmpty }) { cursor += 1 }
      spans.append(cursor..<cursor + session.bytesSaved)
      cursor += session.bytesSaved
    }
    guard mark.bytesBefore <= bytes.count, cursor <= bytes.count, let head = String(validating: bytes[..<mark.bytesBefore], as: UTF8.self),
          let tail = String(validating: bytes[mark.bytesBefore...], as: UTF8.self) else { return nil }
    var parts: [[Words]] = []
    for span in spans {
      guard let part = String(validating: bytes[span], as: UTF8.self) else { return nil }
      parts.append([Words(part)])
    }
    // It fits only the page it gives back byte for byte: the head, the blank line and the parts that have bytes one space apart, or, while none has, the head and whitespace.
    let pieces = spans.filter { !$0.isEmpty }.map { bytes[$0] }
    let rebuilt = Array(bytes[..<mark.bytesBefore]) + (mark.bytesBefore > 0 ? Array("\n\n".utf8) : []) + Array(pieces.joined(separator: [UInt8(ascii: " ")]))
    guard pieces.isEmpty ? !Self.holdsText(tail) : rebuilt == bytes else { return nil }
    self.init(before: head, head: head, parts: parts)
  }

  // Text holds text when it has a character that is not whitespace, as the journal decides that a page holds text.
  public static func holdsText(_ text: String) -> Bool { !TextWhitespace.isBlank(text) }

  // Each session's part as a save writes it: its settled words that hold text, joined by one space.
  public var savedParts: [String] {
    parts.map { words in words.filter { !$0.unsettled && Self.holdsText($0.text) }.map(\.text).joined(separator: " ") }
  }

  // The page as saved: the parts that hold text after the head and a blank line, or alone on a page that had none; nil while no part holds text.
  public var page: String? {
    let passage = savedParts.filter(Self.holdsText).joined(separator: " ")
    guard !passage.isEmpty else { return nil }
    return head.isEmpty ? passage : head + "\n\n" + passage
  }

  // The page as shown: every word that holds text, the unsettled ones and the whole passage marked by UTF-16 offsets, with the page as
  // saved; the page as it was while none has arrived.
  public var shown: ShownPage {
    let words = parts.joined().filter { Self.holdsText($0.text) }
    guard !words.isEmpty else { return ShownPage(text: before) }
    var text = head.isEmpty ? "" : head + "\n\n"
    let start = text.utf16.count
    var offset = start
    var unsettled: [Range<Int>] = []
    for (index, word) in words.enumerated() {
      if index > 0 { text += " "; offset += 1 }
      let length = word.text.utf16.count
      if word.unsettled { unsettled.append(offset..<offset + length) }
      text += word.text
      offset += length
    }
    return ShownPage(text: text, unsettled: unsettled, passage: start..<offset, saved: page ?? before)
  }

  // Where a page this passage's take saved holds the passage: after the head and its blank line, to the end, when text follows; nil for the page as it was.
  func range(in page: String) -> Range<Int>? {
    let separator = head.isEmpty ? "" : "\n\n"
    let opening = Array((head + separator).utf8)
    let bytes = Array(page.utf8)
    guard bytes.starts(with: opening), Self.holdsText(String(decoding: bytes[opening.count...], as: UTF8.self)) else { return nil }
    return (head + separator).utf16.count..<page.utf16.count
  }

  public var description: String { "Passage(\(head.utf8.count) bytes before, \(parts.count) parts)" }
}

// §5.3 the one write of a take and of a recovery: the page as SavePage saves it, with the day's ratings as the phone holds them, and the mark in the same local write.
public struct SaveSpoken: Action, LengthsOnly {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  // nil leaves the page as it is, and the mark alone is written.
  public let body: String?
  public let source: String
  // nil clears the mark.
  public let mark: TalkMark?
  // The digest the page's text must have for anything to be written; nil writes whatever the page holds.
  public let whilePage: String?
  // The page the words were spoken over where it was not the account's own, as SavePage takes it.
  public let typedOver: PageDocument?

  public init(day: LocalDay, body: String?, source: String = "spoken", mark: TalkMark?, whilePage: String? = nil, typedOver: PageDocument? = nil) {
    self.day = day; self.body = body; self.source = source; self.mark = mark; self.whilePage = whilePage; self.typedOver = typedOver
  }

  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<String?, JournalRefusal> {
    guard admits(HeldPage(page: loaded.held, mark: nil)) else { return .unchanged(nil) }
    var markAlone = Plan()
    markAlone.device(TalkMark.key, mark?.json)
    guard let document = document(over: loaded.held) else { return .write(markAlone, nil) }
    switch try SavePage(day: day, document: document, typedOver: typedOver).decide(loaded, ids: ids) {
    case .write(var plan, let saved):
      plan.device(TalkMark.key, mark?.json)
      return .write(plan, saved.claimId)
    case .unchanged(let saved): return .write(markAlone, saved.claimId)
    case .refuse(let refusal): return .refuse(refusal)
    }
  }

  // The page as spoken, with the ratings of the page the device holds; nil where the mark is written alone.
  func document(over held: PageDocument?) -> PageDocument? {
    body.map { PageDocument(body: $0, mood: held?.mood, energy: held?.energy, source: source) }
  }

  // The guard, read against the page's text as the device holds it.
  func admits(_ held: HeldPage) -> Bool { whilePage.map { $0 == TalkMark.digest(of: held.text) } ?? true }

  public var description: String {
    "SaveSpoken(\(day), \(body.map { "\($0.utf8.count) bytes" } ?? "the mark alone"), \(mark.map { "\($0.sessions.count) sessions" } ?? "clears the mark")\(whilePage == nil ? "" : ", guarded"))"
  }
}
