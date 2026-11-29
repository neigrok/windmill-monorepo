import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// INV-4: a Talk value that holds a person's words, a level or a callId shows lengths and counts alone when it is printed, dumped or named in a failed test.
public protocol LengthsOnly: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {}

extension LengthsOnly {
  public var debugDescription: String { description }
  public var customMirror: Mirror { Mirror(self, children: [:]) }
}

// D-5 the device row `talkTake`: the take in progress, written at the press, with each save and at each bridge, and read by its recovery.
public struct TalkMark: Sendable, LengthsOnly {
  public static let key = "talkTake"

  public struct Session: Sendable, LengthsOnly {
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

  // A recovery's write keeps the day, the lengths before, the callIds and when each was heard, and moves the digest and each part's length.
  func saving(_ page: String, parts: [String]) -> TalkMark {
    TalkMark(day: day, bytesBefore: bytesBefore, pageDigest: Self.digest(of: page),
             sessions: zip(sessions, parts).map { Session(callId: $0.callId, bytesSaved: $1.utf8.count, heardAt: $0.heardAt) })
  }

  public var description: String { "TalkMark(\(bytesBefore) bytes before, \(sessions.count) sessions)" }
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
  // The page's text before the take with its trailing whitespace removed: what the passage follows after a blank line.
  public let head: String
  public var parts: [[Words]]

  public init(after before: String, parts: [[Words]] = []) {
    var scalars = before.unicodeScalars[...]
    while let last = scalars.last, TextWhitespace.contains(last) { scalars = scalars.dropLast() }
    self.before = before
    head = String(Substring(scalars))
    self.parts = parts
  }

  // D-5: a page that has the mark's digest, read by its lengths: the bytes before, a blank line when a part has bytes and the page had text, each part one space after another.
  public init(reading page: String, by mark: TalkMark) {
    let bytes = Array(page.utf8)
    let text = { (start: Int, count: Int) in String(decoding: bytes[min(start, bytes.count)..<min(start + count, bytes.count)], as: UTF8.self) }
    var cursor = mark.bytesBefore + (mark.bytesBefore > 0 && mark.sessions.contains { $0.bytesSaved > 0 } ? 2 : 0)
    var parts: [[Words]] = []
    var follows = false
    for session in mark.sessions {
      if session.bytesSaved > 0 && follows { cursor += 1 }
      parts.append([Words(text(cursor, session.bytesSaved))])
      follows = follows || session.bytesSaved > 0
      cursor += session.bytesSaved
    }
    self.init(after: text(0, mark.bytesBefore), parts: parts)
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

  // The page as shown: every word that holds text, the unsettled ones marked by UTF-16 offsets; the page as it was while none has arrived.
  public var shown: ShownPage {
    let words = parts.joined().filter { Self.holdsText($0.text) }
    guard !words.isEmpty else { return ShownPage(text: before) }
    var text = head.isEmpty ? "" : head + "\n\n"
    var offset = text.utf16.count
    var unsettled: [Range<Int>] = []
    for (index, word) in words.enumerated() {
      if index > 0 { text += " "; offset += 1 }
      let length = word.text.utf16.count
      if word.unsettled { unsettled.append(offset..<offset + length) }
      text += word.text
      offset += length
    }
    return ShownPage(text: text, unsettled: unsettled)
  }

  public var description: String { "Passage(\(head.utf8.count) bytes before, \(parts.count) parts)" }
}

// What a part of Talk shows: the page's text, and one half-open range of UTF-16 offsets for each turn shown and not saved.
public struct ShownPage: Sendable, LengthsOnly {
  public let text: String
  public let unsettled: [Range<Int>]

  public init(text: String, unsettled: [Range<Int>] = []) {
    self.text = text; self.unsettled = unsettled
  }

  public var description: String { "ShownPage(\(text.utf8.count) bytes, \(unsettled.count) unsettled)" }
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

  public init(day: LocalDay, body: String?, source: String = "spoken", mark: TalkMark?, whilePage: String? = nil) {
    self.day = day; self.body = body; self.source = source; self.mark = mark; self.whilePage = whilePage
  }

  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<String?, JournalRefusal> {
    guard admits(loaded.held?.body ?? "") else { return .unchanged(nil) }
    var markAlone = Plan()
    markAlone.device(TalkMark.key, mark?.json)
    guard let body else { return .write(markAlone, nil) }
    let document = PageDocument(body: body, mood: loaded.held?.mood, energy: loaded.held?.energy, source: source)
    switch try SavePage(day: day, document: document).decide(loaded, ids: ids) {
    case .write(var plan, let claim):
      plan.device(TalkMark.key, mark?.json)
      return .write(plan, claim)
    case .unchanged(let claim): return .write(markAlone, claim)
    case .refuse(let refusal): return .refuse(refusal)
    }
  }

  // The guard, read against the page's text as the device holds it, empty where the day has no page.
  func admits(_ text: String) -> Bool { whilePage.map { $0 == TalkMark.digest(of: text) } ?? true }

  public var description: String {
    "SaveSpoken(\(day), \(body.map { "\($0.utf8.count) bytes" } ?? "the mark alone"), \(mark.map { "\($0.sessions.count) sessions" } ?? "clears the mark")\(whilePage == nil ? "" : ", guarded"))"
  }
}
